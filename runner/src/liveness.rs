//! Process identity. A PID alone is not enough: macOS reuses it, and after a crash or
//! a restart another program may own the number stored in a checkpoint.
use serde_json::Value;
use std::{fs, path::Path, time::UNIX_EPOCH};

/// Start time in microseconds, for a process of this user.
pub(crate) fn started(pid: libc::pid_t) -> Option<u64> {
    // SAFETY: the kernel writes at most the stated size into a zeroed plain struct.
    unsafe {
        let mut info: libc::proc_bsdinfo = std::mem::zeroed();
        let size = std::mem::size_of::<libc::proc_bsdinfo>() as libc::c_int;
        (libc::proc_pidinfo(pid, libc::PROC_PIDTBSDINFO, 0, (&raw mut info).cast(), size) == size)
            .then(|| info.pbi_start_tvsec * 1_000_000 + info.pbi_start_tvusec)
    }
}

/// The recorded worker is certainly gone. A process that started after the worker last
/// saved its checkpoint, or that belongs to another user, only inherited the number.
pub(crate) fn worker_exited(state: &Value, checkpoint: &Path) -> bool {
    let Some(pid) = state["worker_pid"]
        .as_i64()
        .and_then(|pid| libc::pid_t::try_from(pid).ok())
        .filter(|&pid| pid > 0)
    else {
        return false;
    };
    // SAFETY: signal 0 only checks for existence.
    if unsafe { libc::kill(pid, 0) } == -1 {
        return true;
    }
    let saved = fs::metadata(checkpoint)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok());
    match (started(pid), saved) {
        (Some(start), Some(saved)) => start > saved.as_micros() as u64 + 1_000_000,
        _ => false,
    }
}

/// Remember a running CLI, so that a resumed job can stop the call its killed
/// predecessor left behind instead of paying for the same request twice.
pub(crate) struct Marker(Option<std::path::PathBuf>);
impl Marker {
    pub(crate) fn new(job: &Path, pid: u32) -> Self {
        let path = job.join("empty").join(format!(".cli-{pid}"));
        Self(
            started(pid as libc::pid_t)
                .and_then(|start| fs::write(&path, start.to_string()).ok())
                .map(|_| path),
        )
    }
}
impl Drop for Marker {
    fn drop(&mut self) {
        if let Some(path) = &self.0 {
            let _ = fs::remove_file(path);
        }
    }
}

/// Call only while holding the job's run lock.
pub(crate) fn stop_orphans(job: &Path) {
    for entry in fs::read_dir(job.join("empty"))
        .into_iter()
        .flatten()
        .flatten()
    {
        let name = entry.file_name();
        let Some(pid) = name
            .to_str()
            .and_then(|n| n.strip_prefix(".cli-"))
            .and_then(|n| n.parse::<libc::pid_t>().ok())
            .filter(|&pid| pid > 1)
        else {
            continue;
        };
        let recorded = fs::read_to_string(entry.path())
            .ok()
            .and_then(|t| t.parse::<u64>().ok());
        // SAFETY: the start time proves that this is the group leader we created.
        if recorded.is_some() && started(pid) == recorded {
            unsafe { libc::kill(-pid, libc::SIGTERM) };
            std::thread::sleep(std::time::Duration::from_millis(250));
            if started(pid) == recorded {
                unsafe { libc::kill(-pid, libc::SIGKILL) };
            }
        }
        let _ = fs::remove_file(entry.path());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::os::unix::process::CommandExt;

    #[test]
    fn reused_pid_is_not_the_worker() {
        let dir = std::env::temp_dir().join(format!("lr-live-{}", std::process::id()));
        fs::create_dir_all(dir.join("empty")).unwrap();
        let file = dir.join("checkpoint.json");
        fs::write(&file, "{}").unwrap();
        let me = json!({"worker_pid":std::process::id()});
        assert!(!worker_exited(&me, &file));
        // launchd belongs to another user.
        assert!(worker_exited(&json!({"worker_pid":1}), &file));
        assert!(!worker_exited(&json!({}), &file));
        // The checkpoint is older than the process that owns the PID now.
        let old = std::time::SystemTime::now() - std::time::Duration::from_secs(864_000);
        fs::File::options()
            .write(true)
            .open(&file)
            .unwrap()
            .set_modified(old)
            .unwrap();
        assert!(worker_exited(&me, &file));

        let mut child = std::process::Command::new("/bin/sleep")
            .arg("30")
            .process_group(0)
            .spawn()
            .unwrap();
        let marker = dir.join("empty").join(format!(".cli-{}", child.id()));
        // A marker with another start time must never signal the process.
        fs::write(&marker, "1").unwrap();
        stop_orphans(&dir);
        assert!(child.try_wait().unwrap().is_none() && !marker.exists());
        std::mem::forget(Marker::new(&dir, child.id()));
        assert!(marker.exists());
        stop_orphans(&dir);
        assert!(!child.wait().unwrap().success());
        fs::remove_dir_all(dir).unwrap();
    }
}
