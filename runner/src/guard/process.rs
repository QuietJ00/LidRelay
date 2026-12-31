use super::files::{error, exists, hex, home};
use serde_json::Value;
use std::fs::{self, File};
use std::io::{self, Read};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

#[derive(Clone, Copy)]
pub(super) struct Control<'a> {
    job: &'a Path,
    attempt: Option<&'a str>,
}

impl<'a> Control<'a> {
    pub(super) fn new(job: &'a Path, state: &'a Value) -> Self {
        let attempt = state["attempt_id"].as_str().filter(|id| hex(Some(id), 32));
        Self { job, attempt }
    }

    pub(super) fn stopped(self) -> bool {
        self.attempt
            .is_some_and(|id| exists(&self.job.join(format!("stop-{id}"))))
    }

    pub(super) fn check(self) -> Result<(), Failure> {
        if self.stopped() {
            return Err(Failure::Stopped);
        }
        Ok(())
    }
}

#[derive(Debug)]
pub(super) enum Failure {
    Stopped,
    Timeout,
    Io(io::Error),
}

impl From<io::Error> for Failure {
    fn from(value: io::Error) -> Self {
        Self::Io(value)
    }
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Stopped => f.write_str("작업을 중지했습니다."),
            Self::Timeout => f.write_str("Process timed out."),
            Self::Io(e) => e.fmt(f),
        }
    }
}

pub(super) fn trusted_command(executable: &Path, cwd: &Path) -> Result<Command, String> {
    let mut command = Command::new(executable);
    command
        .env_clear()
        .env("HOME", home()?)
        .env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin")
        .env("LC_ALL", "en_US.UTF-8")
        .env("TMPDIR", cwd)
        .current_dir(cwd);
    Ok(command)
}

/// The limit of a shell can be "unlimited". The system still has one, and no descriptor is above it.
fn open_files(shell: libc::rlim_t, system: Option<libc::c_int>) -> libc::c_int {
    let system = system.filter(|n| *n > 0).unwrap_or(1 << 20);
    libc::c_int::try_from(shell).map_or(system, |shell| shell.min(system))
}

#[cfg(target_os = "macos")]
fn system_open_files() -> Option<libc::c_int> {
    let mut value: libc::c_int = 0;
    let mut size = std::mem::size_of_val(&value);
    // SAFETY: the name ends with a zero byte and the size matches the value.
    let status = unsafe {
        libc::sysctlbyname(
            c"kern.maxfilesperproc".as_ptr(),
            (&raw mut value).cast(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    (status == 0).then_some(value)
}

#[cfg(not(target_os = "macos"))]
fn system_open_files() -> Option<libc::c_int> {
    None
}

fn close_inherited(command: &mut Command) -> io::Result<()> {
    // SAFETY: getrlimit writes to the supplied rlimit on success.
    let mut limit: libc::rlimit = unsafe { std::mem::zeroed() };
    if unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &mut limit) } != 0 {
        return Err(io::Error::last_os_error());
    }
    let limit = open_files(limit.rlim_cur, system_open_files());
    // SAFETY: this hook uses only async-signal-safe calls before exec.
    // FD_CLOEXEC also preserves Rust's error-reporting pipe until exec.
    unsafe {
        command.pre_exec(move || {
            #[cfg(target_os = "linux")]
            if libc::syscall(
                libc::SYS_close_range,
                3u32,
                u32::MAX,
                libc::CLOSE_RANGE_CLOEXEC,
            ) == 0
            {
                return Ok(());
            }
            for fd in 3..limit {
                let flags = libc::fcntl(fd, libc::F_GETFD);
                if flags >= 0
                    && flags & libc::FD_CLOEXEC == 0
                    && libc::fcntl(fd, libc::F_SETFD, flags | libc::FD_CLOEXEC) != 0
                {
                    return Err(io::Error::last_os_error());
                }
            }
            Ok(())
        });
    }
    Ok(())
}

fn nonblocking_pipe() -> io::Result<(File, File)> {
    let mut fd = [-1; 2];
    // SAFETY: pipe initializes two descriptors, which are immediately owned by Files.
    unsafe {
        if libc::pipe(fd.as_mut_ptr()) == -1 {
            return Err(io::Error::last_os_error());
        }
        let reader = File::from_raw_fd(fd[0]);
        let writer = File::from_raw_fd(fd[1]);
        if libc::fcntl(fd[0], libc::F_SETFD, libc::FD_CLOEXEC) == -1
            || libc::fcntl(fd[1], libc::F_SETFD, libc::FD_CLOEXEC) == -1
            || libc::fcntl(fd[0], libc::F_SETFL, libc::O_NONBLOCK) == -1
        {
            return Err(io::Error::last_os_error());
        }
        Ok((reader, writer))
    }
}

struct Group(Child, bool);

impl Group {
    fn signal(&self, signal: libc::c_int) {
        // SAFETY: the child was spawned as group leader, and we have not reaped it.
        unsafe { libc::kill(-(self.0.id() as libc::pid_t), signal) };
    }

    fn exited(&self) -> io::Result<bool> {
        // SAFETY: waitid initializes the siginfo when a child has exited.
        // WNOWAIT keeps the PID reserved until all group signals have been sent.
        unsafe {
            let mut info: libc::siginfo_t = std::mem::zeroed();
            if libc::waitid(
                libc::P_PID,
                self.0.id() as libc::id_t,
                &mut info,
                libc::WEXITED | libc::WNOHANG | libc::WNOWAIT,
            ) == 0
            {
                Ok(info.si_pid() != 0)
            } else {
                let err = io::Error::last_os_error();
                if err.raw_os_error() == Some(libc::ECHILD) {
                    // Another handler reaped the leader. Avoid signalling a reused PID.
                    return Err(err);
                }
                if err.kind() == io::ErrorKind::Interrupted {
                    return Ok(false);
                }
                Err(err)
            }
        }
    }

    fn wait(&mut self) -> io::Result<i32> {
        let status = self.0.wait()?;
        self.1 = true;
        Ok(status
            .code()
            .or_else(|| status.signal().map(|s| 128 + s))
            .unwrap_or(125))
    }

    fn terminate(&mut self, grace: Duration) {
        if self
            .exited()
            .is_err_and(|e| e.raw_os_error() == Some(libc::ECHILD))
        {
            self.1 = true;
            return;
        }
        self.signal(libc::SIGTERM);
        std::thread::sleep(grace);
        self.signal(libc::SIGKILL);
        let _ = self.wait();
    }
}

impl Drop for Group {
    fn drop(&mut self) {
        if !self.1
            && !self
                .exited()
                .is_err_and(|e| e.raw_os_error() == Some(libc::ECHILD))
        {
            self.signal(libc::SIGKILL);
            let _ = self.wait();
        }
    }
}

pub(super) struct Buffer {
    front: Vec<u8>,
    tail: Vec<u8>,
    limited: bool,
    limit: usize,
    keep_tail: usize,
}

impl Buffer {
    pub(super) fn new(limit: usize, keep_tail: usize) -> Self {
        Self {
            front: Vec::new(),
            tail: Vec::new(),
            limited: false,
            limit,
            keep_tail,
        }
    }

    pub(super) fn append(&mut self, bytes: &[u8]) {
        let front = bytes.len().min(self.limit - self.front.len());
        self.front.extend_from_slice(&bytes[..front]);
        let overflow = &bytes[front..];
        self.limited |= !overflow.is_empty();
        if self.keep_tail > 0 && !overflow.is_empty() {
            let take = self.keep_tail.min(overflow.len());
            self.tail
                .drain(..(self.tail.len() + take).saturating_sub(self.keep_tail));
            self.tail
                .extend_from_slice(&overflow[overflow.len() - take..]);
        }
    }

    pub(super) fn bytes(&self) -> &[u8] {
        &self.front
    }

    pub(super) fn rolling_text(&self) -> String {
        let mut text = Vec::new();
        if self.limited {
            text.extend_from_slice(&self.front[..3500]);
            text.extend_from_slice(
                b"\n[output truncated: save to a workspace file and query smaller ranges]\n",
            );
            let from_front = self.keep_tail - self.tail.len();
            text.extend_from_slice(&self.front[self.front.len() - from_front..]);
            text.extend_from_slice(&self.tail);
        } else {
            text.extend_from_slice(&self.front);
        }
        text.truncate(6000);
        // Ruby's shell capture removes malformed UTF-8 bytes.
        let mut output = String::new();
        let mut rest = text.as_slice();
        while let Err(err) = std::str::from_utf8(rest) {
            let n = err.valid_up_to();
            output.push_str(std::str::from_utf8(&rest[..n]).unwrap_or_default());
            rest = &rest[n + err.error_len().unwrap_or(rest.len() - n)..];
        }
        output.push_str(std::str::from_utf8(rest).unwrap_or_default());
        output
    }
}

pub(super) struct Captured {
    pub(super) exit: i32,
    pub(super) out: Buffer,
    pub(super) err: Buffer,
    pub(super) timed_out: bool,
}

fn drain(reader: &mut File, output: &mut Buffer) -> io::Result<bool> {
    let mut bytes = [0; 8192];
    // Bound work per poll even when a child floods the pipe.
    for _ in 0..8 {
        match reader.read(&mut bytes) {
            Ok(0) => return Ok(true),
            Ok(n) => output.append(&bytes[..n]),
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
    Ok(false)
}

pub(super) fn capture(
    mut command: Command,
    control: Control<'_>,
    seconds: u64,
    shell: bool,
) -> Result<Captured, Failure> {
    control.check()?;
    let (mut out, writer) = nonblocking_pipe()?;
    let err = if shell {
        None
    } else {
        Some(nonblocking_pipe()?)
    };
    let error_writer = match err.as_ref() {
        Some((_, writer)) => writer.try_clone()?,
        None => writer.try_clone()?,
    };
    command
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(Stdio::from(writer))
        .stderr(Stdio::from(error_writer));
    close_inherited(&mut command)?;
    let mut group = Group(command.spawn()?, false);
    drop(command);
    let mut err = err.map(|(reader, _)| reader);
    let mut result = Captured {
        exit: 125,
        out: if shell {
            Buffer::new(6000, 2400)
        } else {
            Buffer::new(700_000, 0)
        },
        err: Buffer::new(30_000, 0),
        timed_out: false,
    };
    let deadline = Instant::now() + Duration::from_secs(seconds);
    let grace = if shell {
        Duration::from_millis(250)
    } else {
        Duration::from_secs(2)
    };
    loop {
        let out_done = drain(&mut out, &mut result.out)?;
        let err_done = match &mut err {
            Some(reader) => drain(reader, &mut result.err)?,
            None => true,
        };
        if control.stopped() {
            group.terminate(grace);
            return Err(Failure::Stopped);
        }
        if out_done && err_done && group.exited()? {
            group.signal(libc::SIGKILL);
            result.exit = group.wait()?;
            return Ok(result);
        }
        if Instant::now() >= deadline {
            group.terminate(grace);
            if !shell {
                return Err(Failure::Timeout);
            }
            result.exit = 124;
            result.timed_out = true;
            drain(&mut out, &mut result.out)?;
            return Ok(result);
        }
        let mut descriptors = [
            libc::pollfd {
                fd: if out_done { -1 } else { out.as_raw_fd() },
                events: libc::POLLIN,
                revents: 0,
            },
            libc::pollfd {
                fd: if err_done {
                    -1
                } else {
                    err.as_ref().map_or(-1, AsRawFd::as_raw_fd)
                },
                events: libc::POLLIN,
                revents: 0,
            },
        ];
        // SAFETY: both entries remain valid during this bounded poll.
        let n = unsafe {
            libc::poll(
                descriptors.as_mut_ptr(),
                descriptors.len() as libc::nfds_t,
                25,
            )
        };
        if n < 0 && io::Error::last_os_error().kind() != io::ErrorKind::Interrupted {
            return Err(io::Error::last_os_error().into());
        }
    }
}

pub(super) fn fixed_executable(paths: &[PathBuf]) -> Option<&Path> {
    paths
        .iter()
        .find(|path| super::files::executable(path))
        .map(PathBuf::as_path)
}

pub(super) fn shell_limits(command: &mut Command, cpu_seconds: u64) {
    // SAFETY: the pre-exec hook uses only async-signal-safe system calls.
    unsafe {
        command.pre_exec(move || {
            let file_size = libc::rlimit {
                rlim_cur: 32 * 1024 * 1024,
                rlim_max: 32 * 1024 * 1024,
            };
            let cpu = libc::rlimit {
                rlim_cur: cpu_seconds,
                rlim_max: cpu_seconds,
            };
            if libc::setrlimit(libc::RLIMIT_FSIZE, &file_size) != 0
                || libc::setrlimit(libc::RLIMIT_CPU, &cpu) != 0
            {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        });
    }
}

pub(super) fn launch(base: &Path, args: &[&str]) -> Result<(), String> {
    let dir = home()?;
    let path = std::env::join_paths([
        dir.join(".local/bin"),
        "/opt/homebrew/bin".into(),
        "/usr/local/bin".into(),
        "/usr/bin".into(),
        "/bin".into(),
        "/usr/sbin".into(),
        "/sbin".into(),
    ])
    .map_err(error)?;
    let mut command = Command::new(
        fs::canonicalize(base)
            .map_err(error)?
            .join("lidrelay-runner"),
    );
    command
        .args(args)
        .env("LC_ALL", "en_US.UTF-8")
        .env("PATH", path)
        .current_dir(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0);
    close_inherited(&mut command).map_err(error)?;
    let mut child = command.spawn().map_err(error)?;
    // A persistent caller may keep serving requests, so reap the detached worker.
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

#[test]
fn an_unlimited_shell_still_has_a_descriptor_limit() {
    assert_eq!(open_files(256, Some(10_000)), 256);
    assert_eq!(open_files(20_000, Some(10_000)), 10_000);
    assert_eq!(open_files(libc::RLIM_INFINITY, Some(10_000)), 10_000);
    assert_eq!(open_files(libc::RLIM_INFINITY, None), 1 << 20);
    #[cfg(target_os = "macos")]
    assert!(system_open_files().is_some_and(|n| n >= 256));
}
