use super::policy::clean_note;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

pub(super) fn utc() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

pub(super) fn sha(data: impl AsRef<[u8]>) -> String {
    format!("{:x}", Sha256::digest(data))
}

pub(super) fn nonce(len: usize) -> Result<String, String> {
    let mut bytes = vec![0; len];
    File::open("/dev/urandom")
        .and_then(|mut file| file.read_exact(&mut bytes))
        .map_err(error)?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

pub(super) fn hex(value: Option<&str>, len: usize) -> bool {
    value.is_some_and(|v| {
        v.len() == len
            && v.bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    })
}

pub(super) fn run_id(id: &str) -> bool {
    rx!(r"\Adev-[0-9]{8}-[0-9]{6}-[a-f0-9]{6}\z").is_match(id)
}

pub(super) fn job(base: &Path, id: &str) -> Result<PathBuf, String> {
    if !run_id(id) {
        return Err("작업 ID 오류".into());
    }
    let base = fs::canonicalize(base).map_err(error)?;
    let job = base.join("runs").join(id);
    if !job.is_dir() || fs::canonicalize(&job).map_err(error)? != job {
        return Err("작업 경로 오류".into());
    }
    Ok(job)
}

pub(super) fn state_job(base: &Path, state: &Value) -> Result<PathBuf, String> {
    if super::truth(&state["attempt_id"]) && !hex(state["attempt_id"].as_str(), 32) {
        return Err("작업 시도 ID 오류".into());
    }
    job(base, state["info"]["run_id"].as_str().unwrap_or_default())
}

pub(super) fn home() -> Result<PathBuf, String> {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .ok_or_else(|| "Cannot locate the user's home directory.".into())
}

pub(super) fn executable(path: &Path) -> bool {
    fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

pub(super) fn error(e: impl std::fmt::Display) -> String {
    e.to_string()
}

pub(super) fn exists(path: &Path) -> bool {
    // A dangling link or an unreadable marker must never grant permission.
    !matches!(fs::symlink_metadata(path), Err(e) if e.kind() == io::ErrorKind::NotFound)
}

pub(super) fn lock(path: &Path, busy: &str) -> Result<File, String> {
    let file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .map_err(error)?;
    private_file(&file, false)?;
    // SAFETY: the descriptor remains open for the lifetime of this lock.
    if !crate::exclusive(&file, true).map_err(error)? {
        return Err(busy.into());
    }
    Ok(file)
}

fn private_file(file: &File, enforce_mode: bool) -> Result<(), String> {
    let meta = file.metadata().map_err(error)?;
    // SAFETY: getuid takes no arguments and cannot fail.
    // A file to read may be replaced right after it was opened. A lock must stay in place.
    if !meta.is_file()
        || meta.nlink() > 1
        || (!enforce_mode && meta.nlink() == 0)
        || meta.uid() != unsafe { libc::getuid() }
        || (enforce_mode && meta.mode() & 0o077 != 0)
    {
        return Err("파일 권한 또는 경로를 확인하세요.".into());
    }
    Ok(())
}

pub(super) fn open_regular(path: &Path) -> Result<File, String> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .map_err(error)?;
    if !file.metadata().map_err(error)?.is_file() {
        return Err("일반 파일이 필요합니다.".into());
    }
    Ok(file)
}

pub(super) fn file_sha(path: &Path) -> Result<String, String> {
    let mut file = open_regular(path)?;
    let mut digest = Sha256::new();
    io::copy(&mut file, &mut digest).map_err(error)?;
    Ok(format!("{:x}", digest.finalize()))
}

pub(super) fn read_text(path: &Path, max: usize, private: bool) -> Result<String, String> {
    let file = open_regular(path)?;
    if private {
        private_file(&file, true)?;
    }
    let mut bytes = Vec::new();
    file.take(max as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(error)?;
    if bytes.len() > max {
        return Err("파일 크기 한도를 초과했습니다.".into());
    }
    String::from_utf8(bytes).map_err(error)
}

pub(super) fn json_at(path: &Path, max: usize) -> Result<Value, String> {
    serde_json::from_str(&read_text(path, max, false)?).map_err(error)
}

pub(super) fn marker(path: &Path, text: &[u8]) -> Result<(), String> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
        .map_err(error)?;
    file.write_all(text)
        .and_then(|_| file.sync_all())
        .map_err(error)
}

pub(super) struct Scratch(PathBuf, bool);

impl Scratch {
    pub(super) fn dir(parent: &Path, prefix: &str) -> Result<Self, String> {
        let path = parent.join(format!("{prefix}-{}", nonce(12)?));
        DirBuilder::new().mode(0o700).create(&path).map_err(error)?;
        Ok(Self(path, true))
    }
    pub(super) fn file(parent: &Path, prefix: &str, data: &[u8]) -> Result<Self, String> {
        let path = parent.join(format!("{prefix}-{}.json", nonce(12)?));
        marker(&path, data)?;
        Ok(Self(path, false))
    }
    pub(super) fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        if self.1 {
            let _ = fs::remove_dir_all(&self.0);
        } else {
            let _ = fs::remove_file(&self.0);
        }
    }
}

const CHECKPOINT_LIMIT: usize = 128 * 1024 * 1024;

pub(super) fn snapshot(job: &Path) -> Result<Option<(Value, String)>, String> {
    let path = job.join("checkpoint.json");
    if !exists(&path) {
        return Ok(None);
    }
    let raw = read_text(&path, CHECKPOINT_LIMIT, false)?;
    let state: Value = serde_json::from_str(&raw).map_err(error)?;
    if state["info"]["run_id"].as_str() != job.file_name().and_then(|id| id.to_str())
        || (state.get("version").is_some() && state["version"] != 1)
    {
        return Err("체크포인트 ID 또는 형식 오류".into());
    }
    Ok(Some((state, raw)))
}

fn first<'a>(values: &[&'a Value]) -> &'a Value {
    values
        .iter()
        .copied()
        .find(|v| super::truth(v))
        .unwrap_or(&Value::Null)
}

pub(super) fn checkpoint(job: &Path, state: &mut Value) -> Result<(), String> {
    if super::truth(&state["kind"]) {
        let agent = state["kind"] == "agent";
        let check = if super::truth(&state["document_formats"]) {
            state["document_formats"].clone()
        } else if super::truth(&state["web_root"]) {
            json!("web")
        } else {
            json!("supported isolated checks")
        };
        state["intent"] = json!({
            "goal": clean_note(first(&[&state["turn_text"], &state["task"]]).as_str().unwrap_or_default(), 1000),
            "input": state["parent_run"],
            "version": first(&[&state["base_artifact"], &state["refs_digest"], &state["info"]["base_commit"]]),
            "scope": state["scopes"],
            "profile": state["profile"],
            "mode": state["kind"],
            "completion": if agent { "answer or confirmed tool result" } else { "review and artifact checks" },
            "check": check,
        });
    }
    let data = serde_json::to_vec(state).map_err(error)?;
    if data.len() > CHECKPOINT_LIMIT {
        return Err("체크포인트 크기 한도를 초과했습니다.".into());
    }
    let scratch = Scratch::file(job, ".checkpoint", &data)?;
    fs::rename(scratch.path(), job.join("checkpoint.json")).map_err(error)?;
    File::open(job)
        .and_then(|dir| dir.sync_all())
        .map_err(error)
}

// serde_json's map iteration is sorted. Preserve ordering when validating a
// Ruby checkpoint or calculating the binding of an existing MCP configuration.
pub(super) fn member<'a>(raw: &'a str, name: &str) -> Option<&'a str> {
    fn next(input: &str) -> Option<(Value, usize)> {
        let mut stream = serde_json::Deserializer::from_str(input).into_iter::<Value>();
        Some((stream.next()?.ok()?, stream.byte_offset()))
    }
    let mut raw = raw.trim_start().strip_prefix('{')?;
    let mut found = None;
    loop {
        raw = raw.trim_start();
        if raw.starts_with('}') {
            return found;
        }
        let (key, end) = next(raw)?;
        raw = raw[end..].trim_start().strip_prefix(':')?.trim_start();
        let (_, end) = next(raw)?;
        if key == name {
            // Match JSON's last-value semantics for duplicate keys.
            found = Some(&raw[..end]);
        }
        raw = raw[end..].trim_start();
        if let Some(rest) = raw.strip_prefix(',') {
            raw = rest;
        } else {
            return raw.starts_with('}').then_some(found).flatten();
        }
    }
}

pub(super) fn compact(raw: &str) -> String {
    let mut quoted = false;
    let mut escaped = false;
    raw.chars()
        .filter(|&c| {
            if quoted {
                if escaped {
                    escaped = false;
                } else if c == '\\' {
                    escaped = true;
                } else if c == '"' {
                    quoted = false;
                }
                true
            } else {
                quoted = c == '"';
                !matches!(c, ' ' | '\n' | '\r' | '\t')
            }
        })
        .collect()
}

// JSON.pretty_generate uses newlines even for empty containers.
pub(super) fn ruby_pretty(raw: &str) -> String {
    let mut out = String::new();
    let mut quoted = false;
    let mut escaped = false;
    let mut indent = 0;
    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        if quoted {
            out.push(c);
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                quoted = false;
            }
            continue;
        }
        let newline = |out: &mut String, depth| {
            out.push('\n');
            for _ in 0..depth {
                out.push_str("  ");
            }
        };
        match c {
            '"' => {
                quoted = true;
                out.push(c);
            }
            '{' | '[' => {
                out.push(c);
                indent += 1;
                if chars.peek().is_some_and(|next| !matches!(next, '}' | ']')) {
                    newline(&mut out, indent);
                } else if c == '[' {
                    out.push('\n');
                }
            }
            '}' | ']' => {
                indent -= 1;
                newline(&mut out, indent);
                out.push(c);
            }
            ',' => {
                out.push(c);
                newline(&mut out, indent);
            }
            ':' => out.push_str(": "),
            _ => out.push(c),
        }
    }
    out
}
