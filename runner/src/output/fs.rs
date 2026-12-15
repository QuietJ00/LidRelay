use std::ffi::{CString, OsStr};
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::{
    ffi::OsStrExt,
    fs::{MetadataExt, OpenOptionsExt},
};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

const DIR_FLAGS: i32 = libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC;
static NEXT: AtomicU64 = AtomicU64::new(0);

fn name(part: &OsStr) -> std::io::Result<CString> {
    CString::new(part.as_bytes()).map_err(|_| std::io::ErrorKind::InvalidInput.into())
}

fn file(fd: i32) -> std::io::Result<File> {
    if fd < 0 {
        Err(std::io::Error::last_os_error())
    } else {
        // A successful open transfers ownership of this descriptor.
        Ok(unsafe { File::from_raw_fd(fd) })
    }
}

fn open(parent: &File, part: &OsStr, flags: i32) -> std::io::Result<File> {
    let part = name(part)?;
    // All relative operations use a held directory descriptor and a single component.
    file(unsafe { libc::openat(parent.as_raw_fd(), part.as_ptr(), flags, 0o600) })
}

fn mkdir(parent: &File, part: &OsStr) -> std::io::Result<()> {
    let part = name(part)?;
    if unsafe { libc::mkdirat(parent.as_raw_fd(), part.as_ptr(), 0o700) } == 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}

pub(super) fn dir(path: &Path, create: bool) -> std::io::Result<File> {
    let path = std::path::absolute(path)?;
    let mut parent = OpenOptions::new()
        .read(true)
        .custom_flags(DIR_FLAGS)
        .open("/")?;
    for component in path.components() {
        match component {
            Component::RootDir => continue,
            Component::Normal(part) => parent = child(&parent, part, create)?,
            _ => return Err(std::io::ErrorKind::InvalidInput.into()),
        }
    }
    Ok(parent)
}

fn child(parent: &File, part: &OsStr, create: bool) -> std::io::Result<File> {
    if create {
        match mkdir(parent, part) {
            Ok(()) => parent.sync_all()?,
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => (),
            Err(err) => return Err(err),
        }
    }
    open(parent, part, DIR_FLAGS)
}

fn parent_leaf<'a>(
    root: &File,
    relative: &'a Path,
    create: bool,
) -> std::io::Result<(File, &'a OsStr)> {
    let mut parent = root.try_clone()?;
    let mut parts = relative.components().peekable();
    while let Some(Component::Normal(part)) = parts.next() {
        if parts.peek().is_none() {
            return Ok((parent, part));
        }
        parent = child(&parent, part, create)?;
    }
    Err(std::io::ErrorKind::InvalidInput.into())
}

pub(super) fn read(root: &File, relative: &Path, limit: usize) -> std::io::Result<Vec<u8>> {
    let (parent, leaf) = parent_leaf(root, relative, false)?;
    let leaf_name = name(leaf)?;
    let mut entry = std::mem::MaybeUninit::<libc::stat>::uninit();
    // Avoid opening devices or pipes even for metadata, then recheck the opened inode.
    let found = unsafe {
        libc::fstatat(
            parent.as_raw_fd(),
            leaf_name.as_ptr(),
            entry.as_mut_ptr(),
            libc::AT_SYMLINK_NOFOLLOW,
        )
    };
    if found != 0 {
        return Err(std::io::Error::last_os_error());
    }
    let entry = unsafe { entry.assume_init() };
    if entry.st_mode & libc::S_IFMT != libc::S_IFREG || entry.st_nlink != 1 {
        return Err(std::io::ErrorKind::InvalidData.into());
    }
    let file = open(
        &parent,
        leaf,
        libc::O_RDONLY | libc::O_NONBLOCK | libc::O_NOFOLLOW | libc::O_CLOEXEC,
    )?;
    let before = file.metadata()?;
    if !before.is_file()
        || before.nlink() != 1
        || before.len() > limit as u64
        || before.ino() != entry.st_ino
        || before.dev() != entry.st_dev as u64
    {
        return Err(std::io::ErrorKind::InvalidData.into());
    }
    let mut bytes = Vec::new();
    (&file).take(limit as u64 + 1).read_to_end(&mut bytes)?;
    let after = file.metadata()?;
    if bytes.len() > limit
        || bytes.len() as u64 != before.len()
        || before.nlink() != after.nlink()
        || (
            before.mtime(),
            before.mtime_nsec(),
            before.ctime(),
            before.ctime_nsec(),
        ) != (
            after.mtime(),
            after.mtime_nsec(),
            after.ctime(),
            after.ctime_nsec(),
        )
    {
        return Err(std::io::ErrorKind::InvalidData.into());
    }
    Ok(bytes)
}

pub(super) fn write(root: &File, relative: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let (parent, leaf) = parent_leaf(root, relative, true)?;
    let mut file = open(
        &parent,
        leaf,
        libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL | libc::O_NOFOLLOW | libc::O_CLOEXEC,
    )?;
    file.write_all(bytes)?;
    file.sync_all()?;
    parent.sync_all()
}

pub(super) struct Stage {
    pub path: PathBuf,
    pub root: File,
    leaf: String,
    parent: File,
    keep: bool,
}

impl Stage {
    pub fn new(path: &Path, prefix: &str) -> std::io::Result<Self> {
        let parent = dir(path, false)?;
        for _ in 0..64 {
            let now = chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default();
            let leaf = format!(
                "{prefix}{}-{now:x}-{:x}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            );
            let part = OsStr::new(&leaf);
            match mkdir(&parent, part) {
                Ok(()) => {
                    return Ok(Self {
                        path: path.join(part),
                        root: child(&parent, part, false)?,
                        parent,
                        leaf,
                        keep: false,
                    })
                }
                Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => (),
                Err(err) => return Err(err),
            }
        }
        Err(std::io::ErrorKind::AlreadyExists.into())
    }

    pub fn retain(mut self) -> std::io::Result<String> {
        self.root.sync_all()?;
        self.parent.sync_all()?;
        self.keep = true;
        Ok(self.leaf.clone())
    }

    pub fn commit(mut self, dest: &OsStr) -> std::io::Result<()> {
        let from = name(OsStr::new(&self.leaf))?;
        let to = name(dest)?;
        let fd = self.parent.as_raw_fd();
        self.root.sync_all()?;
        // Exclusive rename avoids replacing an existing result, including an empty directory.
        #[cfg(target_os = "macos")]
        let result =
            unsafe { libc::renameatx_np(fd, from.as_ptr(), fd, to.as_ptr(), libc::RENAME_EXCL) };
        #[cfg(target_os = "linux")]
        let result =
            unsafe { libc::renameat2(fd, from.as_ptr(), fd, to.as_ptr(), libc::RENAME_NOREPLACE) };
        if result != 0 {
            return Err(std::io::Error::last_os_error());
        }
        self.keep = true;
        self.parent.sync_all()
    }

    pub fn replace_file(
        &self,
        source: &OsStr,
        dest_dir: &File,
        dest: &OsStr,
    ) -> std::io::Result<()> {
        let source = name(source)?;
        let dest = name(dest)?;
        if unsafe {
            libc::renameat(
                self.root.as_raw_fd(),
                source.as_ptr(),
                dest_dir.as_raw_fd(),
                dest.as_ptr(),
            )
        } != 0
        {
            return Err(std::io::Error::last_os_error());
        }
        dest_dir.sync_all()
    }
}

impl Drop for Stage {
    fn drop(&mut self) {
        if !self.keep {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }
}
