use super::Result;
use serde_json::Value;
use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

pub(super) fn open(path: &Path) -> io::Result<File> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "expected regular file",
        ));
    }
    Ok(file)
}

pub(super) fn read(path: &Path, max: usize) -> Result<Option<Vec<u8>>> {
    let file = match open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err("설정 파일을 확인하세요.".into()),
    };
    bounded(file, max).map(Some)
}

pub(super) fn bounded(file: File, max: usize) -> Result<Vec<u8>> {
    let mut buf = Vec::new();
    file.take(max as u64 + 1)
        .read_to_end(&mut buf)
        .map_err(|_| "설정 파일을 확인하세요.")?;
    if buf.len() > max {
        return Err("설정 크기 한도 초과".into());
    }
    Ok(buf)
}

pub(super) fn json(path: &Path, max: usize) -> Result<Option<Value>> {
    read(path, max)?
        .map(|data| serde_json::from_slice(&data).map_err(|_| "설정 파일을 확인하세요.".into()))
        .transpose()
}

pub(super) fn lock(path: &Path, flags: i32) -> io::Result<File> {
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    let meta = file.metadata()?;
    if !meta.is_file() || meta.uid() != uid() || meta.nlink() != 1 || meta.mode() & 0o022 != 0 {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "unsafe lock",
        ));
    }
    flock(&file, flags)?;
    Ok(file)
}

pub(super) fn flock(file: &File, flags: i32) -> io::Result<()> {
    loop {
        if unsafe { libc::flock(file.as_raw_fd(), flags) } == 0 {
            return Ok(());
        }
        let e = io::Error::last_os_error();
        if e.kind() != io::ErrorKind::Interrupted {
            return Err(e);
        }
    }
}

pub(super) fn uid() -> u32 {
    unsafe { libc::geteuid() }
}

pub(super) fn executable(path: &Path) -> bool {
    fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

pub(super) fn exact(path: &Path) -> bool {
    path.canonicalize().is_ok_and(|v| v == path)
}

pub(super) fn private_dir(dir: &Path) -> Result<()> {
    match DirBuilder::new().mode(0o700).create(dir) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
        Err(_) => return Err("설정 폴더를 확인하세요.".into()),
    }
    if !exact(dir)
        || !fs::metadata(dir).is_ok_and(|m| m.is_dir() && m.uid() == uid() && m.mode() & 0o077 == 0)
    {
        return Err("설정 폴더를 확인하세요.".into());
    }
    Ok(())
}

pub(super) fn write(path: &Path, data: &[u8]) -> Result<()> {
    let tmp = TempDir::new(path.parent().ok_or("설정 폴더를 확인하세요.")?, "write")?;
    let file = tmp.path().join("data");
    let mut w = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&file)
        .map_err(|_| "설정 파일을 저장할 수 없습니다.")?;
    w.write_all(data)
        .and_then(|()| w.sync_all())
        .and_then(|()| fs::rename(&file, path))
        .map_err(|_| "설정 파일을 저장할 수 없습니다.".into())
}

static NEXT: AtomicU64 = AtomicU64::new(0);

pub(super) fn unique() -> String {
    format!(
        "{}-{}-{}",
        std::process::id(),
        chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0),
        NEXT.fetch_add(1, Ordering::Relaxed)
    )
}

pub(super) struct TempDir(PathBuf);

impl TempDir {
    pub(super) fn new(parent: &Path, label: &str) -> Result<Self> {
        let path = parent.join(format!(".{label}-{}", unique()));
        DirBuilder::new()
            .mode(0o700)
            .create(&path)
            .map_err(|_| "임시 폴더를 만들 수 없습니다.")?;
        Ok(Self(path))
    }

    pub(super) fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
