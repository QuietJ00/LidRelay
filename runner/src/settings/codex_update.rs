use super::{process, storage, Result, Settings};
use regex::Regex;
use serde_json::{json, Value};
use std::fs::{self, File};
use std::mem::MaybeUninit;
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::fs::MetadataExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::LazyLock;

pub(super) const IDS: [&str; 3] = ["claude", "codex", "agy"];
const ERROR: &str = "지원되는 CLI 설치를 찾지 못했습니다.";
const JOB_FD: i32 = 198;
static NUMBER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\A[0-9]{1,9}\.[0-9]{1,9}\.[0-9]{1,9}\z").unwrap());

fn directory(s: &Settings) -> Result<PathBuf> {
    let share = s.home.join(".local/share");
    if !storage::exact(&share) {
        return Err("설정 폴더를 확인하세요.".into());
    }
    let dir = share.join(".lidrelay-updates");
    storage::private_dir(&dir)?;
    Ok(dir)
}

pub(super) fn run_guard(s: &Settings) -> Result<File> {
    storage::lock(&directory(s)?.join("active"), libc::LOCK_SH).map_err(|_| ERROR.into())
}

fn filename(id: &str, kind: &str) -> String {
    if id == "codex" {
        kind.into()
    } else {
        format!("{id}-{kind}")
    }
}

fn standalone(s: &Settings, id: &str) -> Option<PathBuf> {
    if !IDS.contains(&id) {
        return None;
    }
    let path = s.home.join(".local/bin").join(id);
    let exe = process::trusted(&path)?;
    let meta = fs::metadata(&exe).ok()?;
    if meta.uid() != storage::uid() {
        return None;
    }
    let safe = match id {
        "claude" => exe.starts_with(s.home.join(".local/share/claude/versions")),
        "agy" => exe == path,
        _ => {
            let root = s.home.join(".codex/packages/standalone");
            exe.starts_with(root.join("releases"))
                && fs::metadata(root.join("current/bin/codex"))
                    .is_ok_and(|m| m.dev() == meta.dev() && m.ino() == meta.ino())
        }
    };
    safe.then_some(path)
}

fn invoke(s: &Settings, id: &str, arg: &str, seconds: u64) -> Result<String> {
    let exe = standalone(s, id).ok_or(ERROR)?;
    let dir = storage::TempDir::new(&directory(s)?, "cli")?;
    let mut cmd = process::command(s, &exe, dir.path());
    cmd.arg(arg).env_remove("DISABLE_AUTOUPDATER");
    let max = if arg == "--version" { 512 } else { 1024 * 1024 };
    let bytes = process::capture(cmd, seconds, max)?;
    String::from_utf8(bytes).map_err(|_| ERROR.into())
}

fn number(v: &str) -> Option<Vec<u32>> {
    NUMBER
        .is_match(v)
        .then(|| v.split('.').map(|v| v.parse().unwrap()).collect())
}

fn newer(candidate: &str, current: &str) -> bool {
    number(candidate)
        .zip(number(current))
        .is_some_and(|(a, b)| a > b)
}

fn version(s: &Settings, id: &str) -> Option<String> {
    parse_version(id, &invoke(s, id, "--version", 8).ok()?)
}

fn parse_version(id: &str, raw: &str) -> Option<String> {
    let raw = raw.trim();
    let v = match id {
        "claude" => raw.strip_suffix(" (Claude Code)").unwrap_or(raw),
        "codex" => raw.strip_prefix("codex-cli ").unwrap_or(raw),
        _ => raw,
    };
    NUMBER.is_match(v).then(|| v.into())
}

fn source(s: &Settings, id: &str) -> Result<String> {
    match id {
        "claude" => {
            let config =
                storage::json(&s.home.join(".claude/settings.json"), 1048576)?.unwrap_or_default();
            let channel = if config["autoUpdatesChannel"] == "stable" {
                "stable"
            } else {
                "latest"
            };
            Ok(format!(
                "https://downloads.claude.ai/claude-code-releases/{channel}"
            ))
        }
        "codex" => Ok("https://releases.openai.com/codex/channels/latest".into()),
        "agy" => {
            let arch = if cfg!(target_arch = "aarch64") {
                "arm64"
            } else {
                "amd64"
            };
            Ok(format!("https://antigravity-cli-auto-updater-974169037036.us-central1.run.app/manifests/darwin_{arch}.json"))
        }
        _ => Err(ERROR.into()),
    }
}

fn parse_release(id: &str, raw: &[u8]) -> Option<String> {
    let v = if id == "claude" {
        std::str::from_utf8(raw).ok()?.trim().to_owned()
    } else {
        let doc: Value = serde_json::from_slice(raw).ok()?;
        if id == "codex" {
            let tag = doc["tag_name"].as_str()?;
            tag.strip_prefix("rust-v").unwrap_or(tag).into()
        } else {
            doc["version"].as_str()?.into()
        }
    };
    NUMBER.is_match(&v).then_some(v)
}

fn cached_release(doc: &Value, url: &str, now: i64) -> Option<String> {
    let version = doc["version"].as_str()?;
    let age = now.checked_sub(doc["time"].as_i64()?)?;
    (doc["url"] == url && (0..21600).contains(&age) && NUMBER.is_match(version))
        .then(|| version.into())
}

fn latest(s: &Settings, id: &str, force: bool) -> Option<String> {
    let url = source(s, id).ok()?;
    let dir = directory(s).ok()?;
    let path = dir.join(filename(id, "release"));
    // The release file itself is the lock used by older releases.
    let mut locked = storage::lock(&path, libc::LOCK_EX).ok()?;
    let prior = storage::bounded(locked.try_clone().ok()?, 2048)
        .ok()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .unwrap_or_default();
    let now = chrono::Utc::now().timestamp();
    if !force {
        if let Some(v) = cached_release(&prior, &url, now) {
            return Some(v);
        }
    }
    use std::io::{Seek, Write};
    locked.set_len(0).ok()?;
    locked.rewind().ok()?;
    let curl = process::trusted(Path::new("/usr/bin/curl"))?;
    let mut cmd = process::command(s, &curl, &dir);
    cmd.args([
        "-q",
        "-fsSL",
        "--proto",
        "=https",
        "--proto-redir",
        "=https",
        "--max-time",
        "6",
        "--max-filesize",
        "1048576",
        &url,
    ]);
    let raw = process::capture(cmd, 7, 1048576).ok()?;
    let version = parse_release(id, &raw)?;
    let data = json!({"time":now,"url":url,"version":version});
    locked.write_all(data.to_string().as_bytes()).ok()?;
    Some(version)
}

pub(super) fn automatic(s: &Settings, value: Option<bool>) -> Result<bool> {
    use std::io::{Read, Write};
    let path = directory(s)?.join("automatic");
    let mut lock = storage::lock(&path, libc::LOCK_EX).map_err(|_| ERROR)?;
    if let Some(v) = value {
        lock.set_len(0)
            .and_then(|()| lock.write_all(if v { b"1" } else { b"0" }))
            .map_err(|_| ERROR)?;
        return Ok(v);
    }
    let mut byte = [0];
    Ok(lock.read(&mut byte).map_err(|_| ERROR)? == 1 && byte[0] == b'1')
}

fn report(dir: &Path, id: &str, state: &str) -> Result<()> {
    storage::write(&dir.join(filename(id, "state")), state.as_bytes())
}

fn state(s: &Settings, id: &str) -> Result<Option<String>> {
    let dir = directory(s)?;
    let job = storage::lock(
        &dir.join(filename(id, "job")),
        libc::LOCK_NB | libc::LOCK_SH,
    );
    let idle = match &job {
        Ok(_) => true,
        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => false,
        Err(_) => return Err(ERROR.into()),
    };
    let state = storage::read(&dir.join(filename(id, "state")), 32)?
        .and_then(|v| String::from_utf8(v).ok());
    let state = state.filter(|v| {
        matches!(
            v.as_str(),
            "waiting" | "updating" | "failed" | "cancelled" | "complete"
        )
    });
    Ok(match (idle, state.as_deref()) {
        (true, Some("waiting" | "updating")) => Some("failed".into()),
        (false, Some("updating")) => state,
        (false, _) => Some("waiting".into()),
        _ => state,
    })
}

pub(super) fn inspect(s: &Settings, id: &str, check: &str, manual: bool) -> Result<Value> {
    let state = state(s, id)?;
    let version = if state.as_deref() == Some("updating") {
        None
    } else {
        version(s, id)
    };
    let mut row = json!({"id":id,"state":state,"version":version});
    let Some(version) = version else {
        return Ok(row);
    };
    if state.as_deref() == Some("waiting") {
        return Ok(row);
    }
    let latest = latest(s, id, check == "refresh");
    let available = latest.as_deref().is_some_and(|v| newer(v, &version));
    row["latest"] = json!(latest);
    row["available"] = json!(available);
    let auto =
        !manual && check == "periodic" && state.as_deref() != Some("failed") && automatic(s, None)?;
    if let Some(target) = latest.filter(|_| available && (auto || manual)) {
        launch(s, id, &target, auto)?;
        row["state"] = json!("waiting");
    }
    Ok(row)
}

fn launch(s: &Settings, id: &str, target: &str, auto: bool) -> Result<()> {
    standalone(s, id).ok_or(ERROR)?;
    let dir = directory(s)?;
    let job = storage::lock(
        &dir.join(filename(id, "job")),
        libc::LOCK_EX | libc::LOCK_NB,
    )
    .map_err(|_| "이미 업데이트를 확인 중입니다.")?;
    let runner = process::trusted(&s.base.join("lidrelay-runner")).ok_or(ERROR)?;
    let tmp = storage::TempDir::new(&dir, "update-job")?;
    let path = tmp.path().join("request");
    let req = json!({"action":"toolchain","_updateWorker":id,"target":target,"auto":auto});
    storage::write(&path, req.to_string().as_bytes())?;
    let input = storage::open(&path).map_err(|_| ERROR)?;
    // Duplicate before spawn so the source can never coincide with the destination.
    let fd = unsafe { libc::fcntl(job.as_raw_fd(), libc::F_DUPFD_CLOEXEC, JOB_FD + 1) };
    if fd < 0 {
        return Err(ERROR.into());
    }
    let shared = unsafe { File::from_raw_fd(fd) };
    let mut cmd = process::command(s, &runner, &s.base);
    cmd.args(["menu", "toolchain"])
        .process_group(0)
        .stdin(input)
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    unsafe {
        cmd.pre_exec(move || {
            if libc::dup2(shared.as_raw_fd(), JOB_FD) < 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    report(&dir, id, "waiting")?;
    match cmd.spawn() {
        Ok(mut child) => {
            std::thread::spawn(move || {
                let _ = child.wait();
            });
            Ok(())
        }
        Err(_) => {
            report(&dir, id, "failed")?;
            Err(ERROR.into())
        }
    }
}

fn inherited_job(dir: &Path, id: &str) -> Result<File> {
    let expected = storage::open(&dir.join(filename(id, "job")))
        .and_then(|f| f.metadata())
        .map_err(|_| ERROR)?;
    let mut st = MaybeUninit::<libc::stat>::uninit();
    if unsafe { libc::fstat(JOB_FD, st.as_mut_ptr()) } != 0 {
        return Err(ERROR.into());
    }
    let st = unsafe { st.assume_init() };
    if (st.st_dev as u64, { st.st_ino }) != (expected.dev(), expected.ino()) {
        return Err(ERROR.into());
    }
    let flags = unsafe { libc::fcntl(JOB_FD, libc::F_GETFD) };
    if flags < 0 || unsafe { libc::fcntl(JOB_FD, libc::F_SETFD, flags | libc::FD_CLOEXEC) } < 0 {
        return Err(ERROR.into());
    }
    let fd = unsafe { libc::fcntl(JOB_FD, libc::F_DUPFD_CLOEXEC, JOB_FD + 1) };
    if fd < 0 {
        return Err(ERROR.into());
    }
    let job = unsafe { File::from_raw_fd(fd) };
    storage::flock(&job, libc::LOCK_EX | libc::LOCK_NB).map_err(|_| ERROR)?;
    Ok(job)
}

fn wait_legacy(s: &Settings) -> Result<()> {
    for base in [
        s.base.clone(),
        s.home.join(".local/share/lidrelay"),
        s.home.join(".local/share/lidrelay-local"),
    ] {
        let runs = base.join("runs");
        if !storage::exact(&runs) {
            continue;
        }
        for entry in fs::read_dir(runs).into_iter().flatten().flatten() {
            if !entry
                .file_name()
                .to_str()
                .is_some_and(super::toolchain::run_id)
                || !storage::exact(&entry.path())
            {
                continue;
            }
            if let Ok(file) = storage::open(&entry.path().join("run.lock")) {
                storage::flock(&file, libc::LOCK_SH).map_err(|_| ERROR)?;
            }
        }
    }
    Ok(())
}

pub(super) fn worker(s: &Settings, req: &Value) -> Result<Value> {
    let id = req["_updateWorker"]
        .as_str()
        .filter(|v| IDS.contains(v))
        .ok_or(ERROR)?;
    let target = req["target"]
        .as_str()
        .filter(|v| NUMBER.is_match(v))
        .ok_or(ERROR)?;
    let auto = req["auto"].as_bool().ok_or(ERROR)?;
    if req != &json!({"action":"toolchain","_updateWorker":id,"target":target,"auto":auto}) {
        return Err(ERROR.into());
    }
    let dir = directory(s)?;
    let _job = inherited_job(&dir, id)?;
    let update = || {
        wait_legacy(s)?;
        let _active = storage::lock(&dir.join("active"), libc::LOCK_EX).map_err(|_| ERROR)?;
        if auto && !automatic(s, None)? {
            return report(&dir, id, "cancelled");
        }
        report(&dir, id, "updating")?;
        let before = version(s, id).ok_or(ERROR)?;
        if newer(target, &before) {
            invoke(s, id, "update", 600)?;
            let after = version(s, id).ok_or(ERROR)?;
            if newer(target, &after) || newer(&before, &after) {
                return Err(ERROR.into());
            }
        }
        report(&dir, id, "complete")
    };
    if let Err(error) = update() {
        report(&dir, id, "failed")?;
        return Err(error);
    }
    Ok(json!({"ok":true}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn update_validation_and_local_state() {
        let (_root, s) = super::super::tests::fixture();
        assert!(newer("1.10.0", "1.9.9"));
        assert!(!newer("1.10.0-beta", "1.9.9"));
        assert_eq!(
            parse_version("codex", "codex-cli 1.2.3\n").as_deref(),
            Some("1.2.3")
        );
        assert_eq!(
            parse_release("codex", br#"{"tag_name":"rust-v1.2.3"}"#).as_deref(),
            Some("1.2.3")
        );
        assert_eq!(parse_release("agy", br#"{"version":"../1.2.3"}"#), None);
        assert_eq!(
            cached_release(
                &json!({"time":10,"url":"url","version":"1.2.3"}),
                "url",
                21610
            ),
            None
        );
        assert!(!automatic(&s, None).unwrap());
        assert!(automatic(&s, Some(true)).unwrap());
        assert!(automatic(&s, None).unwrap());
        let dir = directory(&s).unwrap();
        let guard = storage::lock(&dir.join("job"), libc::LOCK_EX).unwrap();
        report(&dir, "codex", "waiting").unwrap();
        assert_eq!(state(&s, "codex").unwrap().as_deref(), Some("waiting"));
        drop(guard);
        // A child that another test is starting can hold a copy of the lock until it runs.
        let until = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while state(&s, "codex").unwrap().as_deref() == Some("waiting")
            && std::time::Instant::now() < until
        {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert_eq!(state(&s, "codex").unwrap().as_deref(), Some("failed"));
        assert!(worker(
            &s,
            &json!({"action":"toolchain","_updateWorker":"codex","target":"1.2.3","auto":false})
        )
        .is_err());
    }
}
