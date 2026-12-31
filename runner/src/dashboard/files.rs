use super::*;
use regex::Regex;
use sha2::{Digest, Sha256};
use std::ffi::CString;
use std::fs::{File, Metadata};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::Component;
use std::sync::LazyLock;

pub(super) static RUN_ID: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\Adev-[0-9]{8}-[0-9]{6}-[a-f0-9]{6}\z").unwrap());
pub(super) use crate::rules::SECRET;

pub(super) fn hex(value: &str, length: usize) -> bool {
    value.len() == length
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

pub(super) fn sha(bytes: impl AsRef<[u8]>) -> String {
    format!("{:x}", Sha256::digest(bytes.as_ref()))
}

pub(super) fn clean(value: &Value, limit: usize) -> String {
    clean_str(&text(value), limit)
}

pub(super) fn clean_str(value: &str, limit: usize) -> String {
    SECRET
        .replace_all(value, "[redacted]")
        .chars()
        .filter(|ch| !matches!(ch, '\x00'..='\x08' | '\x0b' | '\x0c' | '\x0e'..='\x1f' | '\x7f'))
        .take(limit)
        .collect()
}

pub(super) fn random(bytes: usize) -> Reply<String> {
    let mut data = vec![0; bytes];
    File::open("/dev/urandom")
        .and_then(|mut file| file.read_exact(&mut data))
        .map_err(io_error)?;
    Ok(data.iter().map(|byte| format!("{byte:02x}")).collect())
}

pub(super) fn utc() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

pub(super) fn job(base: &Path, id: &str) -> Reply<PathBuf> {
    if !RUN_ID.is_match(id) {
        return Err("올바른 RUN_ID를 입력하세요.".into());
    }
    let path = base.join("runs").join(id);
    directory(&path)?;
    Ok(path)
}

// Walk absolute paths by directory descriptor. Every component, including parent
// directories, uses O_NOFOLLOW. A replaced directory cannot redirect an open.
fn open_path(path: &Path, flags: libc::c_int, mode: libc::mode_t) -> io::Result<File> {
    let mut components = path.components().peekable();
    if components.next() != Some(Component::RootDir) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Expected absolute path",
        ));
    }
    let mut directory = File::open("/")?;
    while let Some(component) = components.next() {
        let Component::Normal(part) = component else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Invalid path component",
            ));
        };
        let name = CString::new(part.as_bytes())?;
        let flags = if components.peek().is_some() {
            libc::O_RDONLY | libc::O_DIRECTORY
        } else {
            flags
        };
        let fd = unsafe {
            libc::openat(
                directory.as_raw_fd(),
                name.as_ptr(),
                flags | libc::O_NOFOLLOW | libc::O_CLOEXEC | libc::O_NONBLOCK,
                mode as libc::c_int,
            )
        };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        directory = unsafe { File::from_raw_fd(fd) };
    }
    Ok(directory)
}

pub(super) fn directory(path: &Path) -> Reply<()> {
    open_path(path, libc::O_RDONLY | libc::O_DIRECTORY, 0)
        .map(|_| ())
        .map_err(io_error)
}

pub(super) fn validate_dir(path: &Path) -> Reply<bool> {
    match open_path(path, libc::O_RDONLY | libc::O_DIRECTORY, 0) {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(io_error(error)),
    }
}

pub(super) fn regular(path: &Path) -> io::Result<File> {
    let file = open_path(path, libc::O_RDONLY, 0)?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Expected regular file",
        ));
    }
    Ok(file)
}

pub(super) fn optional_file(path: &Path) -> Reply<Option<File>> {
    match regular(path) {
        Ok(file) => Ok(Some(file)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(io_error(e)),
    }
}

pub(super) fn parse_file(file: File) -> Reply<Value> {
    serde_json::from_reader(io::BufReader::new(file)).map_err(|_| "Invalid JSON file".into())
}

pub(super) fn read_json(path: &Path) -> Reply<Value> {
    parse_file(regular(path).map_err(io_error)?)
}

pub(super) fn optional_json(path: &Path, default: Value) -> Reply<Value> {
    optional_file(path)?.map(parse_file).unwrap_or(Ok(default))
}

/// Moves a damaged list aside, so that it can be inspected and a new one can be started.
/// Call it with the lock of that list. A file that only cannot be opened stays where it is.
pub(super) fn set_aside(path: &Path) -> Reply<bool> {
    let Some(file) = optional_file(path)? else {
        return Ok(false);
    };
    let bytes = read_limit(file, 64 * 1024 * 1024)?;
    if serde_json::from_slice::<Value>(&bytes).is_ok_and(|v| v.is_array()) {
        return Ok(false);
    }
    let mut name = path.as_os_str().to_owned();
    name.push(format!(".damaged-{}", random(4)?));
    rename(path, Path::new(&name))?;
    Ok(true)
}

pub(super) fn read_limit(file: File, limit: u64) -> Reply<Vec<u8>> {
    let mut data = Vec::new();
    file.take(limit + 1)
        .read_to_end(&mut data)
        .map_err(io_error)?;
    if data.len() as u64 > limit {
        return Err("File size limit exceeded".into());
    }
    Ok(data)
}

pub(super) fn mkdir(path: &Path) -> Reply<()> {
    let (parent, name) = parent_entry(path)?;
    system_call(unsafe { libc::mkdirat(parent.as_raw_fd(), name.as_ptr(), 0o700) })
}

fn parent_entry(path: &Path) -> Reply<(File, CString)> {
    let parent = path.parent().ok_or("Invalid parent directory")?;
    let name = path.file_name().ok_or("Missing file name")?;
    Ok((
        open_path(parent, libc::O_RDONLY | libc::O_DIRECTORY, 0).map_err(io_error)?,
        CString::new(name.as_bytes()).map_err(|_| "Invalid file name")?,
    ))
}

fn system_call(result: libc::c_int) -> Reply<()> {
    if result == 0 {
        Ok(())
    } else {
        Err(io_error(io::Error::last_os_error()))
    }
}

pub(super) fn rename(from: &Path, to: &Path) -> Reply<()> {
    let (from_dir, from_name) = parent_entry(from)?;
    let (to_dir, to_name) = parent_entry(to)?;
    system_call(unsafe {
        libc::renameat(
            from_dir.as_raw_fd(),
            from_name.as_ptr(),
            to_dir.as_raw_fd(),
            to_name.as_ptr(),
        )
    })
}

pub(super) fn remove(path: &Path, directory: bool) -> Reply<()> {
    let (parent, name) = parent_entry(path)?;
    let flags = if directory { libc::AT_REMOVEDIR } else { 0 };
    system_call(unsafe { libc::unlinkat(parent.as_raw_fd(), name.as_ptr(), flags) })
}

pub(super) fn check_or_create_dir(path: &Path, create: bool) -> Reply<()> {
    if !validate_dir(path)? && create {
        mkdir(path)?;
    }
    Ok(())
}

pub(super) fn atomic_json(path: &Path, value: &Value) -> Reply<()> {
    let bytes = serde_json::to_vec(value).map_err(|e| e.to_string())?;
    atomic_write(path, &bytes)?;
    crate::events::changed(path);
    Ok(())
}

pub(super) fn atomic_write(path: &Path, bytes: &[u8]) -> Reply<()> {
    let (dir, name) = parent_entry(path)?;
    let temp = CString::new(format!(".dashboard-{}", random(10)?))
        .map_err(|_| "Invalid temporary name")?;
    let fd = unsafe {
        libc::openat(
            dir.as_raw_fd(),
            temp.as_ptr(),
            libc::O_CREAT | libc::O_EXCL | libc::O_WRONLY | libc::O_NOFOLLOW | libc::O_CLOEXEC,
            0o600 as libc::c_int,
        )
    };
    if fd < 0 {
        return Err(io_error(io::Error::last_os_error()));
    }
    let mut file = unsafe { File::from_raw_fd(fd) };
    let result = (|| {
        file.write_all(bytes)
            .and_then(|_| file.sync_all())
            .map_err(io_error)?;
        system_call(unsafe {
            libc::renameat(
                dir.as_raw_fd(),
                temp.as_ptr(),
                dir.as_raw_fd(),
                name.as_ptr(),
            )
        })
    })();
    if result.is_err() {
        unsafe {
            libc::unlinkat(dir.as_raw_fd(), temp.as_ptr(), 0);
        }
    }
    result
}

pub(super) fn marker(path: &Path, exclusive: bool, bytes: &[u8]) -> Reply<()> {
    let flags = libc::O_WRONLY | libc::O_CREAT | if exclusive { libc::O_EXCL } else { 0 };
    let mut file = open_path(path, flags, 0o600).map_err(io_error)?;
    if !file.metadata().map_err(io_error)?.is_file() {
        return Err("Invalid marker".into());
    }
    file.write_all(bytes).map_err(io_error)
}

pub(super) fn lock(path: &Path, nonblocking: bool) -> Reply<Option<File>> {
    let file = open_path(path, libc::O_RDWR | libc::O_CREAT, 0o600).map_err(io_error)?;
    if !file.metadata().map_err(io_error)?.is_file() {
        return Err("Invalid lock file".into());
    }
    Ok(crate::exclusive(&file, nonblocking)
        .map_err(io_error)?
        .then_some(file))
}

pub(super) fn stamp(path: &Path, dir: bool) -> Reply<Value> {
    let file = if dir {
        open_path(path, libc::O_RDONLY | libc::O_DIRECTORY, 0)
    } else {
        regular(path)
    };
    match file {
        Ok(f) => Ok(stamp_meta(&f.metadata().map_err(io_error)?)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Value::Null),
        Err(error) => Err(io_error(error)),
    }
}

fn stamp_meta(meta: &Metadata) -> Value {
    json!([meta.ino(), meta.size(), meta.mtime(), meta.mtime_nsec()])
}

pub(super) fn media(base: &Path, mode: &str, id: &str, index: &str) -> Reply<Vec<u8>> {
    static LAYOUT: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\Alayout-[A-Za-z0-9_-]+\z").unwrap());
    static IMAGE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\A[A-Za-z0-9_-]+\.png\z").unwrap());
    let state = state::snapshot(base, id)?;
    let (row, name, digest, limit) = if mode == "recording" {
        let row = &state["walkthrough"];
        (row, "walkthrough.webm", string(&row[1]), 4_000_000)
    } else {
        let n = index
            .parse::<usize>()
            .ok()
            .filter(|n| *n <= 11 && n.to_string() == index)
            .ok_or("Invalid screen index")?;
        let row = &state[if mode == "baseline" {
            "baseline_images"
        } else {
            "platform_images"
        }][n];
        let name = string(&row[1]);
        if !IMAGE.is_match(name) {
            return Err("Invalid screen name".into());
        }
        (row, name, string(&row[2]), 3_000_000)
    };
    let folder = string(&row[0]);
    if !LAYOUT.is_match(folder) {
        return Err("Invalid layout path".into());
    }
    let data = read_limit(
        regular(&job(base, id)?.join(folder).join(name)).map_err(io_error)?,
        limit,
    )?;
    if (mode == "recording" && !data.starts_with(b"\x1a\x45\xdf\xa3")) || sha(&data) != digest {
        return Err("Invalid media digest".into());
    }
    Ok(data)
}

pub(super) fn upgrade(base: &Path, suffix: &str, output: &mut dyn Write) -> Reply<()> {
    let limit = match suffix {
        "json" => 4096,
        "zip" => 64 * 1024 * 1024,
        _ => return Err("Invalid update type".into()),
    };
    if let Some(file) = optional_file(&base.join("updates").join(format!("app.{suffix}")))? {
        output
            .write_all(&read_limit(file, limit)?)
            .map_err(io_error)?;
    }
    Ok(())
}

fn allowed_change(key: &str, agent: bool) -> bool {
    if agent {
        crate::rules::deliverable(key)
    } else {
        crate::rules::project(key)
    }
}

struct Published {
    info: Value,
    file: File,
}

// JSON objects in the existing manifest are ordered by the publisher. Keep that
// order for the index-based download protocol even though Value maps sort keys.
fn ordered_object(mut raw: &str) -> Reply<Vec<(String, &str)>> {
    raw = raw
        .trim_start()
        .strip_prefix('{')
        .ok_or("Expected object")?
        .trim_start();
    let mut entries = Vec::new();
    while !raw.starts_with('}') {
        let mut key = serde_json::Deserializer::from_str(raw).into_iter::<String>();
        let name = key
            .next()
            .ok_or("Missing key")?
            .map_err(|_| "Invalid key")?;
        raw = raw[key.byte_offset()..]
            .trim_start()
            .strip_prefix(':')
            .ok_or("Missing separator")?
            .trim_start();
        let mut value = serde_json::Deserializer::from_str(raw).into_iter::<Value>();
        value
            .next()
            .ok_or("Missing value")?
            .map_err(|_| "Invalid value")?;
        let end = value.byte_offset();
        entries.push((name, &raw[..end]));
        raw = raw[end..].trim_start();
        if raw.starts_with('}') {
            break;
        }
        raw = raw
            .strip_prefix(',')
            .ok_or("Missing separator")?
            .trim_start();
    }
    Ok(entries)
}

fn published(base: &Path, id: &str) -> Reply<Vec<Published>> {
    Ok(listed(base, id)?.0)
}

/// The files that can be opened, and how many recorded ones are gone.
fn listed(base: &Path, id: &str) -> Reply<(Vec<Published>, usize)> {
    static TITLE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[^\pL\pN ._()-]").unwrap());
    let root = result_path(base, id)?;
    let raw = fs_read_string(&root.join("run.json"))?;
    let info: Value = serde_json::from_str(&raw).map_err(|_| "Invalid manifest")?;
    if info["run_id"] != id {
        return Ok((Vec::new(), 0));
    }
    let doc = info["mode"] == "document";
    let field = if doc { "artifacts" } else { "changes" };
    let Some((_, entries)) = ordered_object(&raw)?
        .into_iter()
        .find(|(key, _)| key == field)
    else {
        return Ok((Vec::new(), 0));
    };
    let mut title = String::new();
    if doc {
        if let Ok(Some(draft)) = optional_file(&root.join("changes/document.json")) {
            let data = parse_file(draft)?;
            title = TITLE
                .replace_all(&text(&data["title"]), " ")
                .trim()
                .chars()
                .take(54)
                .collect();
        }
        if title.is_empty() || title.starts_with('.') {
            title = format!("작업 결과 {}", &id[20..]);
        }
    }
    let mut files = Vec::new();
    let mut lost = 0;
    for (key, raw_sha) in ordered_object(entries)? {
        let allowed = if doc {
            matches!(
                key.as_str(),
                "document.pdf"
                    | "document.docx"
                    | "document.pptx"
                    | "document.xlsx"
                    | "document.txt"
                    | "document.md"
            )
        } else {
            allowed_change(&key, info["mode"] == "agent")
        };
        if !allowed {
            continue;
        }
        let digest: String = match serde_json::from_str::<String>(raw_sha) {
            Ok(digest) if hex(&digest, 64) => digest,
            _ => continue,
        };
        let path = if doc {
            root.join(&key)
        } else {
            root.join("changes").join(&key)
        };
        let Ok(file) = regular(&path) else {
            lost += 1;
            continue;
        };
        let bytes = file.metadata().map_err(io_error)?.len();
        let name = if doc {
            // The name was read from the request. The record is still checked like a title.
            let chosen = TITLE.replace_all(string(&info["requested_names"][&key[9..]]), "");
            let chosen = chosen.trim();
            let stem = if chosen.is_empty() || chosen.starts_with('.') || chosen.len() > 200 {
                &title
            } else {
                chosen
            };
            format!("{stem}{}", &key[8..])
        } else {
            key.clone()
        };
        files.push(Published {file, info:json!({"key":key,"name":name,"bytes":bytes,"sha":digest,"baseSHA":info["base_digests"][&key]})});
    }
    let apk = "app-debug.apk";
    if !doc && info["artifacts"][apk].is_string() && info["android_sha"] == info["artifacts"][apk] {
        let digest = string(&info["android_sha"]);
        if hex(digest, 64) {
            if let Ok(file) = regular(&root.join(apk)) {
                let bytes = file.metadata().map_err(io_error)?.len();
                files.insert(
                    0,
                    Published {
                        file,
                        info: json!({"key":apk,"name":apk,"bytes":bytes,"sha":digest}),
                    },
                );
            } else {
                lost += 1
            }
        }
    }
    Ok((files, lost))
}

fn fs_read_string(path: &Path) -> Reply<String> {
    let mut result = String::new();
    regular(path)
        .and_then(|mut file| file.read_to_string(&mut result))
        .map_err(io_error)?;
    Ok(result)
}

// Only trusted render outputs, never the agent workspace, attachments or arbitrary paths.
fn available(base: &Path, id: &str, s: &Value) -> Reply<Vec<Published>> {
    if truth(&s["finished"]) {
        return published(base, id);
    }
    if s["kind"] != "document" || s["finished"] != false {
        return Ok(vec![]);
    }
    let candidate = if s["verified_once"] == true && s["info"]["check_state"] == "passed" {
        s
    } else if s["last_pass"].is_object() {
        &s["last_pass"]
    } else {
        &s["best_checked"]
    };
    let info = &candidate["info"];
    if !string(&info["verification"]).starts_with("passed:") {
        return Ok(vec![]);
    }
    let root = job(base, id)?.join(crate::pipeline::working_folder(s, candidate)?);
    let mut outputs = Vec::new();
    for ext in array(&s["document_formats"]).iter().map(string) {
        let key = format!("document.{ext}");
        let digest = string(&info["artifacts"][&key]);
        if !hex(digest, 64) {
            continue;
        }
        let Ok(file) = regular(&root.join(&key)) else {
            continue;
        };
        let meta = file.metadata().map_err(io_error)?;
        let bytes = meta.len();
        if bytes == 0 || bytes > crate::output::artifact_limit(s) as u64 || meta.nlink() != 1 {
            continue;
        }
        let name = format!("Draft-{}-{}.{ext}", &id[20..], &digest[..8]);
        outputs.push(Published {
            file,
            info: json!({"key":key,"name":name,"bytes":bytes,"sha":digest,"working":true}),
        });
    }
    Ok(outputs)
}

pub(super) fn available_info(base: &Path, id: &str, s: &Value) -> Vec<Value> {
    available(base, id, s)
        .unwrap_or_default()
        .into_iter()
        .map(|entry| entry.info)
        .collect()
}

/// One published change by its recorded name.
pub(super) fn published_file(base: &Path, id: &str, key: &str) -> Reply<File> {
    published(base, id)?
        .into_iter()
        .find(|entry| entry.info["key"] == key)
        .map(|entry| entry.file)
        .ok_or_else(|| "결과 파일을 찾을 수 없습니다.".into())
}

/// Explains result files that the record lists but the folder no longer holds.
pub(super) fn missing(base: &Path, id: &str, s: &Value) -> Option<String> {
    if !truth(&s["finished"]) {
        return None;
    }
    let recorded = ["artifacts", "changes"]
        .iter()
        .any(|key| s["info"][key].as_object().is_some_and(|m| !m.is_empty()));
    match listed(base, id) {
        Err(_) if recorded => Some(
            "결과 폴더를 읽을 수 없습니다. 실행 Mac에서 이동 또는 삭제됐는지 확인하세요.".into(),
        ),
        Ok((_, lost)) if lost > 0 => Some(format!(
            "결과 파일 {lost}개를 찾을 수 없습니다. 실행 Mac에서 이동 또는 삭제됐는지 확인하세요."
        )),
        _ => None,
    }
}

pub(super) fn download(base: &Path, req: &Value, output: &mut dyn Write) -> Reply<()> {
    let id = string(&req["id"]);
    let s = state::snapshot(base, id)?;
    let index = req["index"]
        .as_u64()
        .and_then(|n| usize::try_from(n).ok())
        .ok_or("Invalid download index")?;
    let item = available(base, id, &s)?
        .into_iter()
        .nth(index)
        .ok_or("Unknown download")?;
    let size = item.info["bytes"].as_u64().ok_or("Invalid download size")?;
    if item.info["sha"] != req["sha"] || size > 512 * 1024 * 1024 {
        return Err("Invalid download".into());
    }
    if item.info["working"] == true || item.info["key"] == "app-debug.apk" {
        let mut bytes = Vec::new();
        item.file
            .take(size)
            .read_to_end(&mut bytes)
            .map_err(io_error)?;
        if bytes.len() as u64 != size || sha(&bytes) != item.info["sha"] {
            return Err("Output changed".into());
        }
        output.write_all(&bytes).map_err(io_error)?;
    } else {
        io::copy(&mut item.file.take(size), output).map_err(io_error)?;
    }
    Ok(())
}
