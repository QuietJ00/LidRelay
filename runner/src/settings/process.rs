use super::{storage, Result, Settings};
use serde_json::{json, Value};
use std::fs;
use std::io::{self, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::MetadataExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

pub(super) const PATH: &str = "/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin";
const FAILED: &str = "실행 Mac의 CLI 상태를 확인하세요.";

pub(super) fn trusted(path: &Path) -> Option<PathBuf> {
    let real = path.canonicalize().ok()?;
    let m = fs::metadata(&real).ok()?;
    (m.is_file()
        && m.mode() & 0o111 != 0
        && m.mode() & 0o022 == 0
        && (m.uid() == 0 || m.uid() == storage::uid()))
    .then_some(real)
}

pub(super) fn host(s: &Settings, name: &str) -> Option<PathBuf> {
    std::iter::once(s.home.join(".local/bin"))
        .chain(PATH.split(':').map(PathBuf::from))
        .find_map(|p| trusted(&p.join(name)))
}

/// The same search order as `host`, but keeps a link that a package manager updates.
pub(super) fn locate(s: &Settings, name: &str) -> Option<PathBuf> {
    std::iter::once(s.home.join(".local/bin"))
        .chain(PATH.split(':').map(PathBuf::from))
        .map(|p| p.join(name))
        .find(|p| trusted(p).is_some())
}

pub(super) fn command(s: &Settings, executable: &Path, dir: &Path) -> Command {
    let mut cmd = Command::new(executable);
    cmd.current_dir(dir)
        .env_clear()
        .env("HOME", &s.home)
        .env("PATH", PATH)
        .env("LANG", "en_US.UTF-8")
        .env("LC_ALL", "en_US.UTF-8")
        .env("DISABLE_AUTOUPDATER", "1")
        .env("NO_COLOR", "1");
    for key in ["USER", "LOGNAME", "TERM"] {
        if let Some(value) = std::env::var_os(key) {
            cmd.env(key, value);
        }
    }
    cmd
}

struct Session {
    child: Child,
    output: ChildStdout,
    pending: Vec<u8>,
    total: usize,
    max: usize,
    deadline: Instant,
    reaped: bool,
}

impl Session {
    fn new(mut cmd: Command, seconds: u64, max: usize, interactive: bool) -> Result<Self> {
        let mut child = cmd
            .process_group(0)
            .stdin(if interactive {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| FAILED)?;
        let output = child.stdout.take().ok_or(FAILED)?;
        let session = Self {
            child,
            output,
            pending: Vec::new(),
            total: 0,
            max,
            deadline: Instant::now() + Duration::from_secs(seconds),
            reaped: false,
        };
        if unsafe { libc::fcntl(session.output.as_raw_fd(), libc::F_SETFL, libc::O_NONBLOCK) } < 0 {
            return Err(FAILED.into());
        }
        Ok(session)
    }

    fn send(&mut self, value: Value) -> Result<()> {
        let input = self.child.stdin.as_mut().ok_or(FAILED)?;
        writeln!(input, "{value}").map_err(|_| FAILED.into())
    }

    fn read_more(&mut self) -> Result<bool> {
        let mut bytes = [0; 8192];
        while Instant::now() < self.deadline {
            match self.output.read(&mut bytes) {
                Ok(0) => return Ok(false),
                Ok(n) => {
                    self.total += n;
                    if self.total > self.max {
                        break;
                    }
                    self.pending.extend_from_slice(&bytes[..n]);
                    return Ok(true);
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(10))
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(_) => break,
            }
        }
        Err(FAILED.into())
    }

    fn packet(&mut self) -> Result<Value> {
        loop {
            if let Some(end) = self.pending.iter().position(|b| *b == b'\n') {
                if end > 1024 * 1024 {
                    return Err(FAILED.into());
                }
                let line: Vec<_> = self.pending.drain(..=end).collect();
                return serde_json::from_slice(&line).map_err(|_| FAILED.into());
            }
            if self.pending.len() > 1024 * 1024 || !self.read_more()? {
                return Err(FAILED.into());
            }
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if !self.reaped {
            // Keep the group ID reserved until the timeout cleanup is done.
            unsafe { libc::kill(-(self.child.id() as i32), libc::SIGKILL) };
            let _ = self.child.wait();
        }
    }
}

pub(super) fn capture(cmd: Command, seconds: u64, max: usize) -> Result<Vec<u8>> {
    capture_status(cmd, seconds, max, false)
}

// Some CLI versions exit 1 and still print a structured logged-out response.
pub(super) fn claude_auth(cmd: Command) -> Result<Vec<u8>> {
    capture_status(cmd, 5, 16384, true)
}

fn capture_status(cmd: Command, seconds: u64, max: usize, auth: bool) -> Result<Vec<u8>> {
    let mut session = Session::new(cmd, seconds, max, false)?;
    while session.read_more()? {}
    while Instant::now() < session.deadline {
        match session.child.try_wait().map_err(|_| FAILED)? {
            Some(status) => {
                session.reaped = true;
                return if status.success() || (auth && status.code() == Some(1)) {
                    Ok(std::mem::take(&mut session.pending))
                } else {
                    Err(FAILED.into())
                };
            }
            None => thread::sleep(Duration::from_millis(10)),
        }
    }
    Err(FAILED.into())
}

pub(super) fn codex(s: &Settings, method: &str, params: Value) -> Result<Value> {
    let exe = host(s, "codex").ok_or(FAILED)?;
    let mut cmd = command(s, &exe, Path::new("/"));
    cmd.arg("app-server");
    let mut session = Session::new(cmd, 22, 4 * 1024 * 1024, true)?;
    session.send(json!({"method":"initialize","id":1,"params":{
        "clientInfo":{"name":"lidrelay","title":"lidrelay","version":"1.0.0"}
    }}))?;
    loop {
        let packet = session.packet()?;
        if packet["method"].is_string() {
            continue;
        }
        if !packet["error"].is_null() {
            return Err(FAILED.into());
        }
        if packet["id"] == 1 {
            break;
        }
    }
    session.send(json!({"method":"initialized","params":{}}))?;
    let mut request = json!({"method":method,"id":2});
    if !params.is_null() {
        request["params"] = params;
    }
    session.send(request)?;
    loop {
        let packet = session.packet()?;
        if packet["id"] == 2 && packet["method"].is_null() {
            return packet.get("result").cloned().ok_or_else(|| FAILED.into());
        }
    }
}
