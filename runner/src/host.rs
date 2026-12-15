use sha2::{Digest, Sha256};
use std::{
    fs, io,
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::{Path, PathBuf},
};

pub fn python_root(base: &Path) -> Result<PathBuf, String> {
    let venv = base.join("doc-runtime");
    if venv.canonicalize().ok().as_ref() != Some(&venv) {
        return Err("Invalid Python runtime directory".into());
    }
    let real = venv
        .join("bin/python")
        .canonicalize()
        .map_err(|e| e.to_string())?;
    let root = real
        .parent()
        .and_then(Path::parent)
        .ok_or("Invalid Python runtime")?;
    let sibling_storage = base.parent().is_some_and(|p| {
        p.ends_with(".local/share")
            && root.starts_with(p)
            && !root.starts_with(p.join("uv/python"))
            && root != venv
    });
    if sibling_storage
        || base.starts_with(root)
        || root.starts_with(base) && root != venv
        || root.parent().and_then(Path::parent).is_none()
    {
        return Err(
            "Python installation overlaps private storage. Choose a dedicated Python installation."
                .into(),
        );
    }
    Ok(root.to_owned())
}

// Install in dependency order from private copies. Never resolve a mutable formula
// name between verifying a bottle and pouring it.
pub fn order<'a>(deps: &'a str, target: &'a str) -> impl Iterator<Item = &'a str> {
    deps.split_whitespace()
        .map(|v| v.strip_prefix("homebrew/core/").unwrap_or(v))
        .filter(move |name| *name != target)
        .chain(std::iter::once(target))
}
pub fn pour(
    path: &Path,
    expected: &str,
    run: impl FnOnce(&[&str]) -> Result<String, String>,
) -> Result<(), String> {
    let file = path
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or("Invalid bottle")?;
    let name = file
        .split_once("--")
        .filter(|(prefix, _)| prefix.len() == 64 && prefix.bytes().all(|b| b.is_ascii_hexdigit()))
        .map_or(file, |(_, n)| n);
    if !name.ends_with(".tar.gz") || !name.contains(".bottle.") {
        return Err("Invalid bottle".into());
    }
    let dir = std::env::temp_dir()
        .canonicalize()
        .map_err(|e| e.to_string())?
        .join(format!("lr-pour-{}", crate::nonce()?));
    fs::DirBuilder::new()
        .mode(0o700)
        .create(&dir)
        .map_err(|e| e.to_string())?;
    let staged = dir.join(name);
    let copy = || -> io::Result<String> {
        let mut src = fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(path)?;
        if !src.metadata()?.is_file() {
            return Err(io::Error::other("Invalid bottle"));
        }
        let mut dest = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o400)
            .open(&staged)?;
        io::copy(&mut src, &mut dest)?;
        drop(dest);
        let mut hash = Sha256::new();
        io::copy(&mut fs::File::open(&staged)?, &mut hash)?;
        Ok(format!("{:x}", hash.finalize()))
    };
    let result = match (copy(), staged.to_str()) {
        (Ok(sha), Some(p)) if sha == expected => {
            run(&["install", "--ignore-dependencies", "--formula", p]).map(|_| ())
        }
        _ => Err("설치 파일이 변경되었습니다.".into()),
    };
    let _ = fs::remove_file(staged);
    let _ = fs::remove_dir(dir);
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn excludes_shared_python_installation() {
        let root = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(crate::nonce().unwrap());
        let base = root.join("share/worker");
        let bin = base.join("doc-runtime/bin");
        fs::create_dir_all(&bin).unwrap();
        fs::create_dir(root.join("bin")).unwrap();
        fs::write(root.join("bin/python"), "").unwrap();
        std::os::unix::fs::symlink(root.join("bin/python"), bin.join("python")).unwrap();
        assert!(python_root(&base).is_err());
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn exact_bottle_only() {
        assert_eq!(
            order("homebrew/core/a b", "c").collect::<Vec<_>>(),
            ["a", "b", "c"]
        );
        let path = std::env::temp_dir().join(format!(
            "{}--{}--1.arm64.bottle.tar.gz",
            "a".repeat(64),
            crate::nonce().unwrap()
        ));
        fs::write(&path, b"data").unwrap();
        assert!(pour(&path, "mismatch", |_| panic!()).is_err());
        pour(&path, &format!("{:x}", Sha256::digest(b"data")), |args| {
            assert_eq!(
                &args[..3],
                ["install", "--ignore-dependencies", "--formula"]
            );
            fs::write(&path, b"changed").unwrap();
            assert_eq!(fs::read(args[3]).unwrap(), b"data");
            Ok(String::new())
        })
        .unwrap();
        fs::remove_file(path).unwrap()
    }
}
