mod events;
mod host;
mod liveness;
mod meter;
mod production;
mod provider;
mod reference_page;
mod research;
mod rules;
mod stream;
mod vision;
use regex::Regex;
use serde_json::Value;
use std::{fs, io::Write, os::unix::fs::OpenOptionsExt, path::Path, sync::LazyLock};
// Keep the same scalar budget across publication, recovery and client reads.
// Model context excerpts and live previews have separate, smaller budgets.
const ANSWER_LIMIT: usize = 128_000;
fn bounded_answer(mut body: String) -> String {
    const NOTICE: &str = "\n\n[긴 답변은 앞부분만 포함됩니다.]";
    if body.len() > ANSWER_LIMIT && body.chars().nth(ANSWER_LIMIT).is_some() {
        let end = body
            .char_indices()
            .nth(ANSWER_LIMIT - NOTICE.chars().count())
            .unwrap()
            .0;
        body.truncate(end);
        body.push_str(NOTICE);
    }
    body
}
fn valid_id(id: &str) -> bool {
    static ID: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^dev-[0-9]{8}-[0-9]{6}-[a-f0-9]{6}$").unwrap());
    ID.is_match(id)
}
fn atomic(path: &Path, data: &Value) -> Result<(), String> {
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let tmp = path.with_file_name(format!(
        ".lr-{}-{}",
        std::process::id(),
        SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let mut f = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(&tmp)
        .map_err(|e| e.to_string())?;
    let mut save = || -> std::io::Result<()> {
        f.write_all(&serde_json::to_vec(data)?)?;
        if path.ends_with("checkpoint.json") {
            f.sync_all()?
        }
        fs::rename(&tmp, path)
    };
    let result = (save)();
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    if result.is_ok() {
        events::changed(path)
    }
    result.map_err(|e| e.to_string())
}
fn push(list: &mut Value, row: Value) {
    if !list.is_array() {
        *list = Value::Array(Vec::new());
    }
    if let Some(rows) = list.as_array_mut() {
        rows.push(row);
    }
}
fn check(base: &Path, s: &Value) -> Result<(), String> {
    if s["preview_live"] == true {
        let mut fd = libc::pollfd {
            fd: 0,
            events: libc::POLLIN,
            revents: 0,
        };
        if unsafe { libc::poll(&mut fd, 1, 0) } > 0 {
            return Err("취소됨".into());
        }
    }
    if let (Some(id), Some(t)) = (s["info"]["run_id"].as_str(), s["attempt_id"].as_str()) {
        if !valid_id(id) || t.len() != 32 || !t.bytes().all(|c| c.is_ascii_hexdigit()) {
            return Err("실행 ID 오류".into());
        }
        if base
            .join("runs")
            .join(id)
            .join(format!("stop-{t}"))
            .exists()
        {
            return Err("작업 중지".into());
        }
    }
    Ok(())
}
mod agent;
mod context;
mod dashboard;
mod delegate;
mod guard;
mod intake;
mod output;
mod peer;
mod pipeline;
mod plan;
mod routing;
mod runtime;
mod settings;

use runtime::ask;
use serde_json::json;
use std::{io::Read, os::unix::io::AsRawFd, path::PathBuf, process::ExitCode};

fn nonce() -> Result<String, String> {
    let mut bytes = [0; 16];
    fs::File::open("/dev/urandom")
        .and_then(|mut file| file.read_exact(&mut bytes))
        .map_err(|e| e.to_string())?;
    Ok(format!("{:032x}", u128::from_ne_bytes(bytes)))
}
fn lock(path: &Path, nonblock: bool) -> Result<fs::File, String> {
    let file = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)
        .map_err(|e| e.to_string())?;
    if !exclusive(&file, nonblock).map_err(|e| e.to_string())? {
        return Err("이미 실행 중입니다.".into());
    }
    Ok(file)
}
// Concurrent process launches can briefly inherit a lock before exec.
// Keep contention bounded and never enter a critical section without the lock.
fn exclusive(file: &fs::File, nonblocking: bool) -> std::io::Result<bool> {
    let mode = libc::LOCK_EX | if nonblocking { libc::LOCK_NB } else { 0 };
    let start = std::time::Instant::now();
    loop {
        if unsafe { libc::flock(file.as_raw_fd(), mode) } == 0 {
            return Ok(true);
        }
        let err = std::io::Error::last_os_error();
        match err.kind() {
            std::io::ErrorKind::Interrupted => continue,
            std::io::ErrorKind::WouldBlock if nonblocking => {
                if start.elapsed() >= std::time::Duration::from_millis(150) {
                    return Ok(false);
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            _ => return Err(err),
        }
    }
}
fn read_json(path: &Path) -> Result<Value, String> {
    if path.canonicalize().ok().as_deref() != Some(path) {
        return Err("실행기 경로를 확인하세요.".into());
    }
    let file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .map_err(|e| e.to_string())?;
    if !file
        .metadata()
        .is_ok_and(|m| m.is_file() && m.len() <= 256 * 1024 * 1024)
    {
        return Err("데이터 크기 또는 형식 오류".into());
    }
    serde_json::from_slice(
        &{
            let mut buf = Vec::new();
            (&file).read_to_end(&mut buf).map(|_| buf)
        }
        .map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())
}
fn job_path(base: &Path, s: &Value) -> Result<PathBuf, String> {
    let id = s["info"]["run_id"]
        .as_str()
        .filter(|id| valid_id(id))
        .ok_or("올바른 작업 ID가 필요합니다.")?;
    let path = base.join("runs").join(id);
    if path.canonicalize().ok().as_ref() != Some(&path) {
        return Err("작업 폴더 경로 오류".into());
    }
    Ok(path)
}
fn save(base: &Path, s: &Value) -> Result<(), String> {
    atomic(&job_path(base, s)?.join("checkpoint.json"), s)
}

fn menu(base: &Path, args: &[String]) -> Result<(), String> {
    let mode = args.first().map(String::as_str).unwrap_or("");
    match mode {
        "stream" => stream::watch(
            base,
            args.get(1).ok_or("ID required")?,
            args.get(2).is_some_and(|a| a == "live"),
        ),
        "proof" if args.len() == 3 => pipeline::proof(base, &args[1], &args[2]),
        "plan" => plan::run(base),
        "models" | "capabilities" | "usage" | "toolchain" => settings::run(base, args),
        "session" | "jobs" | "screen" | "recording" | "baseline" | "detail" | "action"
        | "upgrade" | "download" | "projects" => dashboard::run(base, args),
        _ => Err("올바르지 않은 명령".into()),
    }
}

fn execute(base: &Path, args: &[String]) -> Result<(), String> {
    match args.first().map(String::as_str) {
        Some("menu") => menu(base, &args[1..]),
        Some("allow" | "deny") => guard::run(base, args),
        Some("resume") => runtime::resume(base, &args[1..]),
        Some("peer") => peer::serve(base, args.get(1).map(String::as_str)),
        Some("check-web") => pipeline::run(base, args),
        Some("models" | "quota") => settings::run(base, &[&["cli".into()][..], args].concat()),
        Some("list") => dashboard::run(base, &["jobs".into()]),
        Some("status" | "watch") => {
            let id = args
                .get(1)
                .filter(|i| valid_id(i))
                .ok_or("작업 ID를 지정하세요.")?;
            loop {
                let s = read_json(&base.join("runs").join(id).join("checkpoint.json"))?;
                println!("{}", s["info"]);
                if args[0] != "watch"
                    || !matches!(
                        s["info"]["status"].as_str(),
                        Some("queued" | "running" | "waiting_reset")
                    )
                {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_secs(3));
            }
            Ok(())
        }
        Some("help" | "-h" | "--help") | None => {
            println!("LidRelay {}\n  ask REQUEST [--ref FILE] [--profile economy|balanced|deep] [--preview]\n  agent REQUEST | run REPO REQUEST | submit PROJECT REQUEST\n  list | status ID | watch ID | resume ID | allow ID CODE | deny ID CODE\n  models | quota | check-web REPO",env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        _ => intake::run(base, args),
    }
}
fn main() -> ExitCode {
    unsafe {
        libc::umask(0o077);
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    let outcome = (|| {
        let exe = std::env::current_exe()
            .and_then(|p| p.canonicalize())
            .map_err(|e| e.to_string())?;
        let base = exe.parent().ok_or("실행기 경로 오류")?;
        let home = PathBuf::from(std::env::var_os("HOME").ok_or("HOME required")?);
        if !home.is_absolute() {
            return Err("HOME required".to_string());
        }
        let paths = [
            home.join(".local/bin"),
            PathBuf::from("/opt/homebrew/bin"),
            PathBuf::from("/usr/local/bin"),
            PathBuf::from("/usr/bin"),
            PathBuf::from("/bin"),
            PathBuf::from("/usr/sbin"),
            PathBuf::from("/sbin"),
        ];
        std::env::set_var(
            "PATH",
            std::env::join_paths(paths).map_err(|e| e.to_string())?,
        );
        execute(base, &args)
    })();
    if let Err(e) = outcome {
        if args.first().is_some_and(|a| a == "menu")
            && matches!(
                args.get(1).map(String::as_str),
                Some("plan" | "models" | "action" | "capabilities" | "projects" | "toolchain")
            )
        {
            println!("{}", json!({"error":e}));
            return ExitCode::SUCCESS;
        }
        eprintln!("{e}");
        return ExitCode::from(2);
    }
    ExitCode::SUCCESS
}
