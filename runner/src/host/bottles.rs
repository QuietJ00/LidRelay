// Cache only transport bytes. Neither a cache hit nor a local fingerprint authorizes a pour.
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    io::{self, Read},
    os::unix::{
        ffi::OsStrExt,
        fs::{DirBuilderExt, MetadataExt, OpenOptionsExt},
    },
    path::{Path, PathBuf},
    sync::Mutex,
};

fn regular(p: &Path) -> io::Result<fs::File> {
    let f = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(p)?;
    if !f.metadata()?.is_file() {
        return Err(io::Error::other("Invalid file"));
    }
    Ok(f)
}
fn atomic(p: &Path, mut src: impl Read) -> io::Result<()> {
    let tmp = p.with_file_name(crate::nonce().map_err(io::Error::other)?);
    let mut out = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(&tmp)?;
    let result = io::copy(&mut src, &mut out)
        .and_then(|_| out.sync_all())
        .and_then(|_| fs::rename(&tmp, p));
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}
fn private(dir: &Path) -> bool {
    dir.canonicalize().is_ok_and(|v| v == dir)
        && fs::metadata(dir).is_ok_and(|m| {
            m.is_dir() && m.uid() == unsafe { libc::geteuid() } && m.mode() & 0o077 == 0
        })
}
fn directory(base: &Path) -> PathBuf {
    base.join("verified-bottles-v1")
}
pub fn progress(base: &Path, owner: &str) -> Option<Value> {
    let dir = directory(base);
    if !private(&dir) {
        return None;
    }
    let f = regular(&dir.join("progress")).ok()?;
    let v: Value = serde_json::from_reader(f.take(4096)).ok()?;
    if v["owner"] != owner
        || v["pid"].as_i64().is_none_or(|n| {
            n <= 0 || n > i32::MAX as i64 || unsafe { libc::kill(n as i32, 0) } != 0
        })
    {
        return None;
    }
    Some(v["detail"].clone())
}

#[derive(Default)]
struct Progress {
    done: usize,
    hits: usize,
    active: BTreeMap<String, String>,
}

pub struct Session {
    dir: PathBuf,
    owner: String,
    progress: Mutex<Progress>,
    total: usize,
}
impl Session {
    // Call only under the cross-process toolchain lock.
    pub fn new(base: &Path, owner: &str, total: usize) -> Result<Self, String> {
        let dir = directory(base);
        let _ = fs::DirBuilder::new().mode(0o700).create(&dir);
        if !private(&dir) {
            return Err("설치 캐시 권한을 확인하세요.".into());
        }
        // Only the toolchain lock holder writes these nonce-named staging files.
        for entry in fs::read_dir(&dir).into_iter().flatten().flatten() {
            let name = entry.file_name();
            if name.len() == 32
                && name.as_bytes().iter().all(u8::is_ascii_hexdigit)
                && entry.file_type().is_ok_and(|kind| kind.is_file())
            {
                let _ = fs::remove_file(entry.path());
            }
        }
        let _ = fs::remove_file(dir.join("progress"));
        Ok(Self {
            dir,
            owner: owner.into(),
            progress: Mutex::default(),
            total,
        })
    }
    pub fn hits(&self) -> usize {
        self.progress.lock().unwrap().hits
    }
    pub fn report(&self, token: &str, stage: &str) {
        let mut state = self.progress.lock().unwrap();
        if stage == "cache" {
            state.hits += 1;
        }
        if stage == "verified" {
            state.done += 1;
            state.active.remove(token);
        } else {
            state.active.insert(token.into(), stage.into());
        }
        // A short parallel check can finish while a large archive is still downloading.
        let (package, phase) = if stage == "verified" {
            state
                .active
                .first_key_value()
                .map(|(k, v)| (k.as_str(), v.as_str()))
                .unwrap_or((token, stage))
        } else {
            (token, stage)
        };
        self.publish(package, phase, state.done, self.total);
    }
    pub fn installing(&self, package: &str, index: usize, total: usize) {
        self.publish(package, "install", index, total);
    }
    fn publish(&self, package: &str, phase: &str, done: usize, total: usize) {
        let detail = json!({"package":package,"stage":phase,"done":done,"total":total});
        let v = json!({"owner":self.owner,"pid":std::process::id(),"detail":detail});
        let _ = atomic(&self.dir.join("progress"), v.to_string().as_bytes());
    }
    fn archive(&self, file: &str, sha: &str) -> PathBuf {
        self.dir.join(format!(
            "{:x}--{file}",
            Sha256::digest(format!("{sha}:{file}"))
        ))
    }
    pub fn hit(
        &self,
        file: &str,
        info: &Value,
        hash: impl Fn(&Path) -> Result<String, String>,
    ) -> Option<PathBuf> {
        for b in info.pointer("/bottle/stable/files")?.as_object()?.values() {
            let Some(sha) = b["sha256"].as_str() else {
                continue;
            };
            let p = self.archive(file, sha);
            if fs::symlink_metadata(&p)
                .is_ok_and(|m| m.is_file() && m.nlink() == 1 && m.mode() & 0o077 == 0)
                && hash(&p).is_ok_and(|d| d == sha)
            {
                return Some(p);
            }
        }
        None
    }
    pub fn save(&self, file: &str, sha: &str, path: &Path) {
        let dest = self.archive(file, sha);
        if path != dest && fs::metadata(path).is_ok_and(|m| m.len() <= 2 << 30) {
            if let Ok(f) = regular(path) {
                let _ = atomic(&dest, f);
            }
        }
    }
    // Compare against the first locally observed tree, including relocation changes.
    // This detects subsequent drift, not authenticity of a pre-existing installation.
    pub fn check(
        &self,
        prefix: &Path,
        token: &str,
        version: &str,
        sha: &str,
    ) -> Result<(), String> {
        self.fingerprint(prefix, token, version, sha, false)
    }
    // Call only right after pouring this verified bottle. Its receipt has a new install time,
    // so the record of an earlier installation of the same version no longer applies.
    pub fn poured(
        &self,
        prefix: &Path,
        token: &str,
        version: &str,
        sha: &str,
    ) -> Result<(), String> {
        self.fingerprint(prefix, token, version, sha, true)
    }
    fn fingerprint(
        &self,
        prefix: &Path,
        token: &str,
        version: &str,
        sha: &str,
        fresh: bool,
    ) -> Result<(), String> {
        let root = prefix.join("Cellar").join(token).join(version);
        let bad = || format!("설치 파일 또는 기록이 변경되었습니다 · {token}");
        if root.canonicalize().ok().as_ref() != Some(&root) || !root.is_dir() {
            return Err(bad());
        }
        let receipt = regular(&root.join("INSTALL_RECEIPT.json")).map_err(|_| bad())?;
        let v: Value = serde_json::from_reader(receipt.take(4 << 20)).map_err(|_| bad())?;
        if v["poured_from_bottle"] != true || v["source"]["tap"] != "homebrew/core" {
            return Err(bad());
        }
        let mut digest = Sha256::new();
        tree(&root, &mut digest).map_err(|_| bad())?;
        let value = format!("{:x}", digest.finalize());
        let key = Sha256::digest(format!("{token}:{version}:{sha}"));
        let p = self.dir.join(format!("tree-{key:x}"));
        if fresh {
            return atomic(&p, value.as_bytes()).map_err(|_| bad());
        }
        match regular(&p) {
            Ok(f) => {
                let mut expected = String::new();
                f.take(65)
                    .read_to_string(&mut expected)
                    .map_err(|_| bad())?;
                if expected != value {
                    return Err(bad());
                }
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                atomic(&p, value.as_bytes()).map_err(|_| bad())?
            }
            _ => return Err(bad()),
        }
        Ok(())
    }
}
fn tree(p: &Path, h: &mut Sha256) -> io::Result<()> {
    let m = fs::symlink_metadata(p)?;
    h.update(m.mode().to_le_bytes());
    let bytes = p.file_name().unwrap().as_bytes();
    h.update((bytes.len() as u64).to_le_bytes());
    h.update(bytes);
    if m.is_dir() {
        let mut entries = fs::read_dir(p)?
            .map(|r| r.map(|v| v.path()))
            .collect::<io::Result<Vec<_>>>()?;
        entries.sort();
        h.update((entries.len() as u64).to_le_bytes());
        for v in entries {
            tree(&v, h)?
        }
    } else if m.is_symlink() {
        let link = fs::read_link(p)?;
        let target = link.as_os_str().as_bytes();
        h.update((target.len() as u64).to_le_bytes());
        h.update(target);
    } else if m.is_file() {
        h.update(m.len().to_le_bytes());
        if io::copy(&mut regular(p)?, h)? != m.len() {
            return Err(io::Error::other("Changed file"));
        }
    } else {
        return Err(io::Error::other("Unexpected entry"));
    }
    Ok(())
}
impl Drop for Session {
    fn drop(&mut self) {
        let _ = fs::remove_file(self.dir.join("progress"));
        let mut files = vec![];
        for e in fs::read_dir(&self.dir).into_iter().flatten().flatten() {
            if let Ok(m) = fs::symlink_metadata(e.path()) {
                if m.is_file() && e.file_name().as_bytes().ends_with(b".tar.gz") {
                    files.push((m.modified().ok(), e.path(), m.len()));
                }
            }
        }
        files.sort();
        let mut size = 0u64;
        for (_, p, len) in files.into_iter().rev() {
            size = size.saturating_add(len);
            if size > 2 << 30 {
                let _ = fs::remove_file(p);
            }
        }
    }
}
pub fn verify<T: Send>(
    tokens: Vec<String>,
    work: impl Fn(&str) -> Result<T, String> + Sync,
) -> Result<BTreeMap<String, T>, String> {
    let mut result = BTreeMap::new();
    for group in tokens.chunks(3) {
        std::thread::scope(|scope| {
            let tasks: Vec<_> = group
                .iter()
                .map(|token| (token, scope.spawn(|| work(token))))
                .collect();
            for (token, task) in tasks {
                result.insert(token.clone(), task.join().map_err(|_| "검증 실패")??);
            }
            Ok::<_, String>(())
        })?;
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Barrier,
    };

    #[test]
    fn bounded_groups_and_failure_before_next_batch() {
        let barrier = Barrier::new(3);
        let calls = AtomicUsize::new(0);
        let r = verify(vec!["a".into(), "b".into(), "c".into(), "d".into()], |t| {
            calls.fetch_add(1, Ordering::Relaxed);
            barrier.wait();
            if t == "b" {
                Err("stopped".into())
            } else {
                Ok(())
            }
        });
        assert_eq!(r.unwrap_err(), "stopped");
        assert_eq!(calls.load(Ordering::Relaxed), 3);
    }
    #[test]
    fn corrupt_stale_and_linked_entries_miss_and_progress_is_scoped() {
        let base = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(crate::nonce().unwrap());
        fs::create_dir(&base).unwrap();
        let data = base.join("payload");
        fs::write(&data, b"good").unwrap();
        let digest = |p: &Path| Ok(format!("{:x}", Sha256::digest(fs::read(p).unwrap())));
        let sha = digest(&data).unwrap();
        let file = "tree--1.all.bottle.tar.gz";
        let mut info = json!({"bottle":{"stable":{"files":{"all":{"sha256":sha}}}}});
        let s = Session::new(&base, "tree", 2).unwrap();
        s.report("tree", "fetch");
        s.report("dep", "verified");
        assert_eq!(progress(&base, "tree").unwrap()["package"], "tree");
        assert_eq!(progress(&base, "tree").unwrap()["done"], 1);
        assert!(progress(&base, "other").is_none());
        s.save(file, &sha, &data);
        let path = s.hit(file, &info, digest).unwrap();
        fs::write(&path, b"bad").unwrap();
        assert!(s.hit(file, &info, digest).is_none());
        fs::remove_file(&path).unwrap();
        symlink(&data, &path).unwrap();
        assert!(s.hit(file, &info, digest).is_none());
        s.save(file, &sha, &data);
        assert!(s.hit(file, &info, digest).is_some());
        info["bottle"]["stable"]["files"]["all"]["sha256"] = json!("new");
        assert!(s.hit(file, &info, digest).is_none());
        s.installing("tree", 1, 1);
        assert_eq!(progress(&base, "tree").unwrap()["total"], 1);
        let leftover = s.dir.join(crate::nonce().unwrap());
        fs::write(&leftover, b"incomplete").unwrap();
        drop(s);
        let _next = Session::new(&base, "tree", 1).unwrap();
        assert!(!leftover.exists());
        drop(_next);
        assert!(progress(&base, "tree").is_none());
        fs::remove_dir_all(base).unwrap();
    }
    #[test]
    fn a_new_pour_replaces_the_record_but_later_changes_are_found() {
        let base = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(crate::nonce().unwrap());
        let keg = base.join("Cellar/tree/1");
        fs::create_dir_all(keg.join("bin")).unwrap();
        let receipt = |time: u32| {
            let v = json!({"poured_from_bottle":true,"time":time,"source":{"tap":"homebrew/core"}});
            fs::write(keg.join("INSTALL_RECEIPT.json"), v.to_string()).unwrap();
        };
        let s = Session::new(&base, "tree", 1).unwrap();
        receipt(1);
        s.poured(&base, "tree", "1", "ab").unwrap();
        s.check(&base, "tree", "1", "ab").unwrap();
        // Removed and installed again.
        receipt(2);
        assert!(s.check(&base, "tree", "1", "ab").is_err());
        s.poured(&base, "tree", "1", "ab").unwrap();
        s.check(&base, "tree", "1", "ab").unwrap();
        fs::write(keg.join("bin/tree"), "changed").unwrap();
        assert!(s.check(&base, "tree", "1", "ab").is_err());
        drop(s);
        fs::remove_dir_all(base).unwrap();
    }
}
