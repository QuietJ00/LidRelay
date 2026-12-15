use sha2::{Digest, Sha256};
use std::{
    fs::{self, DirBuilder, File, OpenOptions},
    io::{self, Read, Write},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::Path,
};

pub(super) fn io_error(error: io::Error) -> String {
    error.to_string()
}

pub(super) fn random(bytes: usize) -> Result<String, String> {
    let mut data = vec![0; bytes];
    File::open("/dev/urandom")
        .and_then(|mut file| file.read_exact(&mut data))
        .map_err(io_error)?;
    Ok(data.iter().map(|byte| format!("{byte:02x}")).collect())
}

pub(super) fn sha(data: &[u8]) -> String {
    format!("{:x}", Sha256::digest(data))
}

pub(super) fn create_dir(path: &Path) -> Result<(), String> {
    DirBuilder::new().mode(0o700).create(path).map_err(io_error)
}

pub(super) fn ensure_dir(path: &Path) -> Result<(), String> {
    if !path.is_dir() {
        DirBuilder::new()
            .mode(0o700)
            .recursive(true)
            .create(path)
            .map_err(io_error)?;
    }
    real_path(path)
}

pub(super) fn real_path(path: &Path) -> Result<(), String> {
    if path.canonicalize().map_err(io_error)? != path {
        return Err("Invalid or symlinked path".into());
    }
    Ok(())
}

pub(super) fn open_regular(path: &Path) -> Result<File, String> {
    real_path(path)?;
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .map_err(io_error)?;
    if !file.metadata().map_err(io_error)?.is_file() {
        return Err("Invalid file".into());
    }
    Ok(file)
}

pub(super) fn read(path: &Path, cap: u64) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    open_regular(path)?
        .take(cap + 1)
        .read_to_end(&mut bytes)
        .map_err(io_error)?;
    if bytes.len() as u64 > cap {
        return Err("File exceeds size limit".into());
    }
    Ok(bytes)
}

pub(super) fn verified(
    path: &Path,
    cap: u64,
    size: Option<u64>,
    digest: &str,
    dest: Option<&Path>,
) -> Result<(), String> {
    let file = open_regular(path)?;
    let len = file.metadata().map_err(io_error)?.len();
    if len > cap || size.is_some_and(|size| size != len) {
        return Err("Invalid file size".into());
    }
    let mut reader = file.take(len + 1);
    let mut target = dest.map(new_file).transpose()?;
    let mut hash = Sha256::new();
    let mut count = 0;
    let mut buffer = [0; 65536];
    loop {
        let n = reader.read(&mut buffer).map_err(io_error)?;
        if n == 0 {
            break;
        }
        count += n as u64;
        hash.update(&buffer[..n]);
        if let Some(out) = &mut target {
            out.write_all(&buffer[..n]).map_err(io_error)?;
        }
    }
    if count != len || format!("{:x}", hash.finalize()) != digest {
        return Err("File digest mismatch".into());
    }
    Ok(())
}

pub(super) fn new_file(path: &Path) -> Result<File, String> {
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
        .map_err(io_error)
}

pub(super) fn write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    new_file(path)?.write_all(bytes).map_err(io_error)
}

pub(super) fn atomic(path: &Path, prefix: &str, bytes: &[u8]) -> Result<(), String> {
    let temp = path.with_file_name(format!("{prefix}{}", random(8)?));
    let mut file = new_file(&temp)?;
    let result = file
        .write_all(bytes)
        .and_then(|_| file.sync_all())
        .and_then(|_| fs::rename(&temp, path));
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result.map_err(io_error)?;
    crate::events::changed(path);
    Ok(())
}

pub(super) fn lock(path: &Path, busy: Option<&str>) -> Result<File, String> {
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)
        .map_err(io_error)?;
    if crate::exclusive(&file, busy.is_some()).map_err(io_error)? {
        Ok(file)
    } else {
        Err(busy.unwrap_or("Busy").into())
    }
}

pub(super) fn json_file(path: &Path) -> Result<serde_json::Value, String> {
    serde_json::from_reader(open_regular(path)?).map_err(|error| error.to_string())
}
