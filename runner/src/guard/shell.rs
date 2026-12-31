use super::files::{error, executable, home};
use super::policy::clean_note;
use super::process::{capture, shell_limits, Control, Failure};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::{Path, PathBuf};
use std::process::Command;

const PROFILE: &str = r#"
    (version 1)
    (deny default)
    (import "dyld-support.sb")
    (allow sysctl-read)
    (allow file-read-metadata (literal (param "PARENT")))
    (allow file-read* (subpath (param "VERIFIED")))
    (allow file-read-metadata (literal "/Users") (literal "/Library") (literal "/System")
      (literal (param "USERHOME")) (literal (param "LOCAL")) (literal (param "SHARE"))
      (literal (param "BASE")) (literal (param "UV")) (literal (param "UVPY")))
    (allow file-read-metadata (literal "/") (literal "/usr") (literal "/dev"))
    (allow file-write-data (literal "/dev/null"))
    (allow file-read* (literal "/private/var/select/sh") (subpath "/Library/Ruby"))
    (allow file-read* file-map-executable (subpath (param "PYROOT")) (subpath (param "VENV")))
    (allow process-exec (subpath (param "PYROOT")) (subpath (param "VENV")))
    (allow process-fork)
    (allow signal (target self))
    (allow process-exec
      (subpath "/bin") (subpath "/usr/bin"))
    (allow file-read* file-map-executable
      (subpath "/bin") (subpath "/usr/bin")
      (subpath "/usr/lib") (subpath "/usr/share")
      (subpath "/System/Library")
      (subpath "/System/Cryptexes/OS/System/Library")
      (subpath "/System/Cryptexes/OS/usr/lib")
      (subpath "/System/Volumes/Preboot/Cryptexes/OS/System/Library")
      (subpath "/System/Volumes/Preboot/Cryptexes/OS/usr/lib"))
    (allow file-read* (literal "/dev/null") (literal "/dev/urandom"))
    (allow file-read* file-write* (subpath (param "WORK")))
"#;
const PARSER_PROFILE: &str = r#"
    (allow file-read-metadata (literal (param "RUNS")))
    (allow file-read* file-map-executable (subpath "/Library/Developer/CommandLineTools/usr")
      (subpath (param "NODE")))
    (allow process-exec (literal "/Library/Developer/CommandLineTools/usr/bin/swift-frontend")
      (literal (param "NODEBIN")))
"#;

pub(super) fn workspace(job: &Path) -> Result<PathBuf, String> {
    let work = job.join("work");
    if !work.is_dir() || fs::canonicalize(&work).map_err(error)? != work {
        return Err("expected a lidrelay run workspace".into());
    }
    Ok(work)
}

pub(super) fn ensure_workspace(job: &Path) -> Result<PathBuf, String> {
    let path = job.join("work");
    if !super::files::exists(&path) {
        fs::DirBuilder::new()
            .mode(0o700)
            .create(&path)
            .map_err(error)?;
    }
    workspace(job)
}

pub(super) fn command(
    base: &Path,
    job: &Path,
    text: &str,
    tools: &Value,
    parser: bool,
    cpu: u64,
) -> Result<Command, String> {
    let work = workspace(job)?;
    let sandbox = Path::new("/usr/bin/sandbox-exec");
    if !cfg!(target_os = "macos") || !executable(sandbox) {
        return Err("sandbox-exec not found".into());
    }
    let venv = base.join("doc-runtime");
    let python_root = crate::host::python_root(base)?;
    let uv_python = python_root.parent().ok_or("Invalid Python runtime path")?;
    let uv = uv_python.parent().ok_or("Invalid Python runtime path")?;
    let user_home = home()?;
    let node = base.join("node-v24.21.0-arm64");

    let mut cmd = Command::new(sandbox);
    let params = [
        ("RUNS", base.join("runs")),
        ("NODE", node.clone()),
        ("NODEBIN", node.join("bin/node")),
        ("WORK", work.clone()),
        ("VERIFIED", job.join("verified")),
        ("PARENT", job.to_path_buf()),
        ("USERHOME", user_home.clone()),
        ("LOCAL", user_home.join(".local")),
        ("SHARE", user_home.join(".local/share")),
        ("BASE", base.to_path_buf()),
        ("UV", uv.to_path_buf()),
        ("UVPY", uv_python.to_path_buf()),
        ("PYROOT", python_root.to_path_buf()),
        ("VENV", venv.clone()),
    ];
    let mut profile = PROFILE.to_owned();
    if parser {
        profile.push_str(PARSER_PROFILE);
    }
    let mut bins = Vec::new();
    let mut roots = BTreeSet::new();
    if let Some(tools) = tools.as_object() {
        for value in tools.values() {
            let root = value.as_str().ok_or("Invalid package path")?;
            if !roots.insert(root) || !Path::new(root).is_dir() {
                continue;
            }
            if !rx!(r"\A(?:/opt/homebrew|/usr/local)/Cellar/[a-z0-9+_.@-]+/[^/:]+\z").is_match(root)
                || fs::canonicalize(root).map_err(error)? != Path::new(root)
            {
                return Err("Invalid package path".into());
            }
            let key = format!("PKG{}", bins.len());
            cmd.arg("-D").arg(format!("{key}={root}"));
            profile.push_str(&format!(
                "\n(allow file-read* file-map-executable process-exec (subpath (param \"{key}\")))"
            ));
            bins.push(Path::new(root).join("bin"));
        }
    }
    for (key, path) in params {
        let path = path.to_str().ok_or("Invalid sandbox path")?;
        cmd.arg("-D").arg(format!("{key}={path}"));
    }
    bins.extend([venv.join("bin"), "/usr/bin".into(), "/bin".into()]);
    let path = std::env::join_paths(bins).map_err(error)?;
    cmd.args(["-p", &profile, "/bin/sh", "-c", text])
        .env_clear()
        .env("HOME", &work)
        .env("TMPDIR", &work)
        .env("PATH", path)
        .env("LC_ALL", "en_US.UTF-8")
        .env("PYTHONDONTWRITEBYTECODE", "1")
        .env("PYEXE", venv.join("bin/python"))
        .env("RUBYOPT", "--disable-gems")
        .current_dir(work);
    shell_limits(&mut cmd, cpu);
    Ok(cmd)
}

pub(super) fn run(
    base: &Path,
    job: &Path,
    control: Control<'_>,
    text: &str,
    tools: &Value,
    seconds: Option<u64>,
) -> Result<Value, Failure> {
    // CPU time adds up over all threads, so a longer run gets a matching allowance.
    let (wall, cpu) = seconds.map_or((45, 40), |n| (n.clamp(10, 900), n.clamp(10, 900) * 16));
    let result = command(base, job, text, tools, false, cpu);
    let failure = |message: String| json!({ "exit": 125, "output": clean_note(&format!("AgentShell: {message}\n"), 6000), "timed_out": false });
    match result {
        Ok(cmd) => match capture(cmd, control, wall, true) {
            Ok(result) => Ok(json!({
                "exit": result.exit,
                "output": clean_note(&result.out.rolling_text(), 6000),
                "timed_out": result.timed_out,
            })),
            Err(Failure::Io(e)) => Ok(failure(e.to_string())),
            Err(e) => Err(e),
        },
        Err(e) => Ok(failure(e)),
    }
}

type FileStamp = (u64, u64, i64, i64, i64, i64);

pub(super) fn outputs(work: &Path) -> Option<BTreeMap<String, FileStamp>> {
    let mut result = BTreeMap::new();
    let mut pending = vec![work.to_path_buf()];
    let mut seen = 0;
    while let Some(path) = pending.pop() {
        let info = fs::symlink_metadata(&path).ok()?;
        if info.is_dir() {
            for child in fs::read_dir(path).ok()? {
                seen += 1;
                if seen > 20_000 {
                    return None;
                }
                pending.push(child.ok()?.path());
            }
        } else if info.is_file() {
            let rel = path.strip_prefix(work).ok()?.to_str()?.to_owned();
            result.insert(
                rel,
                (
                    info.ino(),
                    info.size(),
                    info.mtime(),
                    info.mtime_nsec(),
                    info.ctime(),
                    info.ctime_nsec(),
                ),
            );
        }
    }
    Some(result)
}
