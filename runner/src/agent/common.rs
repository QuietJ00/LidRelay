use serde_json::Value;
use sha2::{Digest, Sha256};
use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

macro_rules! re {
    ($pattern:literal) => {{
        static RE: std::sync::LazyLock<regex::Regex> =
            std::sync::LazyLock::new(|| regex::Regex::new($pattern).expect("valid regex"));
        &*RE
    }};
}
pub(super) use re;

pub(super) use crate::rules::SECRET;

pub(super) fn clean(text: &str, limit: usize) -> String {
    let text =
        re!(r"(?s)-----BEGIN [A-Z ]*PRIVATE KEY-----.*?(?:-----END [A-Z ]*PRIVATE KEY-----|\z)")
            .replace_all(text, "[redacted]");
    SECRET
        .replace_all(&text, "[redacted]")
        .chars()
        .filter(|c| !c.is_control() || matches!(c, '\n' | '\r' | '\t'))
        .take(limit)
        .collect()
}

pub(super) fn text(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}

pub(super) fn list(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}

pub(super) fn push(v: &mut Value, item: Value) {
    if !v.is_array() {
        *v = Value::Array(Vec::new());
    }
    v.as_array_mut().unwrap().push(item);
}

pub(super) fn remove(v: &mut Value, key: &str) -> Value {
    v.as_object_mut()
        .and_then(|obj| obj.remove(key))
        .unwrap_or_default()
}

pub(super) fn enabled(v: &Value) -> bool {
    !v.is_null() && v != false
}

pub(super) fn request(s: &Value) -> &str {
    s["turn_text"].as_str().unwrap_or_else(|| text(&s["task"]))
}

pub(super) fn extension(name: &str) -> String {
    Path::new(name)
        .extension()
        .and_then(|v| v.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
}

pub(super) fn output_path(name: &str) -> bool {
    crate::rules::deliverable(name)
}

pub(super) fn run_id(id: &str) -> bool {
    re!(r"\Adev-[0-9]{8}-[0-9]{6}-[a-f0-9]{6}\z").is_match(id)
}

pub(super) fn utc() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

pub(super) fn sha(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

pub(super) fn ensure_dir(path: &Path) -> io::Result<()> {
    if !path.exists() {
        let parent = path
            .parent()
            .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
        if parent.canonicalize()? != parent {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "작업 경로 오류",
            ));
        }
        match DirBuilder::new().mode(0o700).create(path) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    if !path.is_dir() || path.canonicalize()? != path {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "작업 경로 오류",
        ));
    }
    Ok(())
}

pub(super) fn open_regular(path: &Path, single_link: bool) -> io::Result<File> {
    if path.canonicalize()? != path || !fs::symlink_metadata(path)?.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "파일 경로 오류",
        ));
    }
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    let metadata = file.metadata()?;
    // Another job may replace a shared file right after it was opened. The opened copy is
    // complete and has no link left. Only an additional link is unsafe.
    if !metadata.is_file() || (single_link && metadata.nlink() > 1) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "파일 경로 오류",
        ));
    }
    Ok(file)
}

pub(super) fn read_bytes(path: &Path, max: u64, single_link: bool) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    open_regular(path, single_link)?
        .take(max + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > max {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "파일 크기 한도 초과",
        ));
    }
    Ok(bytes)
}

pub(super) fn atomic_write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    atomic_file(path, |file| file.write_all(bytes))
}

pub(super) fn atomic_file(
    path: &Path,
    write: impl FnOnce(&mut File) -> io::Result<()>,
) -> io::Result<()> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let (tmp, mut file) = loop {
        let suffix = NEXT.fetch_add(1, Ordering::Relaxed);
        let tmp = path.with_file_name(format!(".lr-tmp-{}-{suffix}", std::process::id()));
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&tmp)
        {
            Ok(file) => break (tmp, file),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    };
    let result = write(&mut file)
        .and_then(|()| file.sync_all())
        .and_then(|()| fs::rename(&tmp, path));
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}

#[test]
fn a_shared_file_can_be_replaced_while_it_is_read() {
    let dir = std::env::temp_dir()
        .canonicalize()
        .unwrap()
        .join(format!("replaced-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let path = dir.join("projects.json");
    fs::write(&path, "{}").unwrap();
    let stop = std::sync::atomic::AtomicBool::new(false);
    let wrong = std::thread::scope(|scope| {
        scope.spawn(|| {
            while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                let next = dir.join("next");
                fs::write(&next, "{}").unwrap();
                fs::rename(&next, &path).unwrap();
            }
        });
        let wrong = (0..20_000)
            .filter(|_| !matches!(read_bytes(&path, 9, true), Ok(b) if b == b"{}"))
            .count();
        stop.store(true, std::sync::atomic::Ordering::Relaxed);
        wrong
    });
    fs::hard_link(&path, dir.join("second")).unwrap();
    let linked = read_bytes(&path, 9, true);
    fs::remove_dir_all(&dir).unwrap();
    assert_eq!(wrong, 0);
    assert!(linked.is_err(), "a second link stays refused");
}
