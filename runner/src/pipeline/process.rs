use super::*;
use std::ffi::OsString;
use std::io::{Seek, SeekFrom};
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

pub(super) const SANDBOX: &str = "/usr/bin/sandbox-exec";
pub(super) const NODE: &str = "node-v24.21.0-arm64";

pub(super) struct Output {
    pub code: Option<i32>,
    pub out: String,
    pub err: String,
    pub timed_out: bool,
}

pub(super) fn capture(
    mut cmd: Command,
    dir: &Path,
    tag: &str,
    seconds: u64,
    stop: impl Fn() -> Result<()>,
) -> Result<Output> {
    stop()?;
    let stdout = dir.join(format!("{tag}.out"));
    let stderr = dir.join(format!("{tag}.err"));
    let log = |p: &Path| {
        OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(p)
            .map_err(io)
    };
    let stdout = log(&stdout)?;
    let stderr = log(&stderr)?;
    let configured: Vec<_> = cmd
        .get_envs()
        .filter_map(|(k, v)| v.map(|v| (k.to_owned(), v.to_owned())))
        .collect();
    cmd.current_dir(dir)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", dir)
        .env("TMPDIR", dir)
        .env("LC_ALL", "en_US.UTF-8")
        .env("CI", "1")
        .envs(configured)
        .stdin(Stdio::null())
        .stdout(stdout.try_clone().map_err(io)?)
        .stderr(stderr.try_clone().map_err(io)?)
        .process_group(0);
    // Independent of pipe readers, cap files written by the child and descendants.
    unsafe {
        cmd.pre_exec(|| {
            let lim = libc::rlimit {
                rlim_cur: 64 * 1024 * 1024,
                rlim_max: 64 * 1024 * 1024,
            };
            if libc::setrlimit(libc::RLIMIT_FSIZE, &lim) == -1 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let mut child = cmd.spawn().map_err(io)?;
    let group = -(child.id() as i32);
    let start = Instant::now();
    let result = loop {
        if let Err(e) = stop() {
            break Err(e);
        }
        if start.elapsed() >= Duration::from_secs(seconds) {
            break Ok(true);
        }
        // Observe exit without reaping the group leader. Hold its PID until after
        // the group signal so a recycled PID cannot address another process group.
        let mut event: libc::siginfo_t = unsafe { std::mem::zeroed() };
        let wait = unsafe {
            libc::waitid(
                libc::P_PID,
                child.id() as libc::id_t,
                &mut event,
                libc::WEXITED | libc::WNOHANG | libc::WNOWAIT,
            )
        };
        if wait == 0 && event.si_signo != 0 {
            break Ok(false);
        }
        if wait != 0 {
            let err = std::io::Error::last_os_error();
            if err.kind() != std::io::ErrorKind::Interrupted {
                break Err(io(err));
            }
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    unsafe {
        libc::kill(group, libc::SIGKILL);
    }
    let status = child.wait().map_err(io);
    let timed_out = result?;
    let code = if timed_out { None } else { status?.code() };
    let read = |mut file: File, count| -> Result<String> {
        let mut bytes = Vec::new();
        file.seek(SeekFrom::Start(0)).map_err(io)?;
        file.take(count).read_to_end(&mut bytes).map_err(io)?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    };
    // Test runners print their verdict last. Keep both ends of a long log.
    let ends = |mut file: File, count: u64| -> Result<String> {
        let size = file.metadata().map_err(io)?.len();
        if size <= count {
            return read(file, count);
        }
        let mut head = vec![0; count as usize / 4];
        file.seek(SeekFrom::Start(0)).map_err(io)?;
        file.read_exact(&mut head).map_err(io)?;
        let mut tail = Vec::new();
        file.seek(SeekFrom::End(-(count as i64 * 3 / 4)))
            .map_err(io)?;
        file.take(count).read_to_end(&mut tail).map_err(io)?;
        Ok(format!(
            "{}\n[...]\n{}",
            String::from_utf8_lossy(&head),
            String::from_utf8_lossy(&tail)
        ))
    };
    Ok(Output {
        code,
        timed_out,
        out: read(stdout, 700_000)?,
        err: ends(stderr, 65_536)?,
    })
}

pub(super) fn python(base: &Path, runtime: &str, script: &str) -> Result<Command> {
    let exe = base.join(runtime).join("bin/python");
    let script = base.join(script);
    if !executable(&exe) || !checked_path(&script) || !script.is_file() {
        return Err("Run bash setup.sh for this host first".into());
    }
    let mut cmd = Command::new(exe);
    cmd.args(["-I", "-B"]).arg(script);
    Ok(cmd)
}

pub(super) fn sandbox(
    work: &Path,
    roots: &[&Path],
    program: &Path,
    args: &[OsString],
) -> Result<Command> {
    sandbox_command(work, roots, program, args, true)
}

pub(super) fn sandbox_read_only(
    work: &Path,
    roots: &[&Path],
    program: &Path,
    args: &[OsString],
) -> Result<Command> {
    sandbox_command(work, roots, program, args, false)
}

fn sandbox_command(
    work: &Path,
    roots: &[&Path],
    program: &Path,
    args: &[OsString],
    writable: bool,
) -> Result<Command> {
    if !executable(Path::new(SANDBOX)) {
        return Err("sandbox-exec unavailable".into());
    }
    let mut profile = String::from(
        r#"
        (version 1)
        (deny default)
        (import "dyld-support.sb")
        (allow sysctl-read)
        (allow process-fork)
        (allow signal (target self))
        (allow file-read-metadata)
        (allow file-write-data (literal "/dev/null"))
        (allow file-read-data (literal "/dev/null") (literal "/dev/urandom") (literal "/private/var/select/sh"))
        (allow process-exec (subpath "/bin") (subpath "/usr/bin"))
        (allow file-read* file-map-executable (subpath "/bin") (subpath "/usr/bin")
            (subpath "/usr/lib") (subpath "/usr/share") (subpath "/Library/Ruby")
            (subpath "/System/Library") (subpath "/System/Cryptexes/OS/System/Library")
            (subpath "/System/Cryptexes/OS/usr/lib")
            (subpath "/System/Volumes/Preboot/Cryptexes/OS/System/Library"))
    "#,
    );
    let mut cmd = Command::new(SANDBOX);
    cmd.arg("-D").arg(format!("WORK={}", work.display()));
    if writable {
        profile.push_str(r#"(allow file-read* file-write* (subpath (param "WORK")))"#);
    } else {
        profile.push_str(r#"(allow file-read* (subpath (param "WORK")))"#);
    }
    for (i, path) in roots.iter().enumerate() {
        cmd.arg("-D").arg(format!("ROOT{i}={}", path.display()));
        profile.push_str(&format!(
            r#"(allow file-read* file-map-executable process-exec (subpath (param "ROOT{i}")))"#
        ));
    }
    cmd.arg("-p").arg(profile).arg(program).args(args);
    Ok(cmd)
}

pub(super) fn diagnostic(raw: &str) -> String {
    let ansi = regex::Regex::new(r"\x1b\[[0-9;?]*[ -/]*[@-~]").unwrap();
    let private = regex::Regex::new(r#"(?i)authorization|cookie|bearer\s|password|passwd|private.?key|api.?key|credential|[\w-]*(?:token|secret)\s*["']?\s*[:=]|\b[A-Z][A-Z0-9_]{2,}=|https?://|[\w.+-]+@[\w.-]+\.[a-z]+|[\w+/-]{32,}|/(?:Users|home|Volumes|private|var)/"#).unwrap();
    let relevant = regex::Regex::new(r"(?i)error|fail|expected|received|actual|assert|exception|invalid|not found|cannot|missing|undefined|\.[a-z]{1,6}:\d+|^[-+]?\s*\d+(?:\s*[!=<>]+\s*\d+)?$|^[-+]\s+\d+|\bERR_[A-Z_]+").unwrap();
    let mut rows = Vec::new();
    let cleaned = ansi.replace_all(raw, "");
    let mut in_key = false;
    for line in cleaned.lines() {
        if line.contains("-----BEGIN ") && line.contains("PRIVATE KEY-----") {
            in_key = true;
        }
        if in_key {
            if line.contains("-----END ") && line.contains("PRIVATE KEY-----") {
                in_key = false;
            }
            continue;
        }
        let line = line.trim();
        if line.len() <= 1200
            && !SECRET.is_match(line)
            && !private.is_match(line)
            && relevant.is_match(line)
            && !rows.contains(&line)
        {
            rows.push(line);
        }
    }
    clean_note(&rows[rows.len().saturating_sub(24)..].join("\n"), 2000)
}

pub(super) fn unavailable(output: &Output) -> bool {
    output.timed_out
        || output.code.is_none()
        || matches!(output.code, Some(125..=127))
        // Only the launcher or the loader can say this. The same words inside a test
        // failure describe the candidate.
        || matches_regex(
            r"(?im)^sandbox-exec:|^dyld(?:\[\d+\])?:|^(?:/bin/)?(?:ba|z)?sh: .*(?:operation not permitted|permission denied|not found)",
            &format!("{}\n{}", output.out, output.err),
        )
        || only_network_denied(&format!("{}\n{}", output.out, output.err))
}

/// The sandbox has no network. A test that opens a socket cannot run here, which says
/// nothing about the candidate, but only when no other error was reported.
fn only_network_denied(text: &str) -> bool {
    let errors: Vec<_> = text
        .lines()
        .map(|line| line.trim_start_matches([' ', '\t']))
        .filter(|line| matches_regex(r"^(?:\[?[\w.]*(?:Error|Exception)\b)", line))
        .collect();
    // A refused file names its path in quotes. That is the candidate reaching outside.
    let denied = |line: &str| {
        matches_regex(
            r"\[Errno 1\] Operation not permitted\W*$|\b(?:listen|connect|bind) EPERM\b",
            line,
        )
    };
    !errors.is_empty() && errors.into_iter().all(denied)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failures_inside_a_test_are_not_an_unavailable_tool() {
        let output = |code, err: &str| Output {
            code,
            out: String::new(),
            err: err.into(),
            timed_out: false,
        };
        for text in [
            "PermissionError: [Errno 13] Permission denied: 'x'",
            "AssertionError: page not found",
            "KeyError: command not found",
            "PermissionError: [Errno 1] Operation not permitted: '/etc/x'",
            "PermissionError: [Errno 1] Operation not permitted\nAssertionError: 1 != 2",
        ] {
            assert!(!unavailable(&output(Some(1), text)), "{text}");
        }
        for text in [
            "sandbox-exec: execvp() failed",
            "sh: node: command not found",
            "Traceback:\nPermissionError: [Errno 1] Operation not permitted\nFAILED (errors=1)",
            "  Error: listen EPERM: operation not permitted 127.0.0.1",
            "dyld[12]: Library not loaded: x",
        ] {
            assert!(unavailable(&output(Some(1), text)), "{text}");
        }
        assert!(unavailable(&output(Some(127), "")));
    }

    #[test]
    fn captures_the_exit_status_and_stdout() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("target");
        let dir = temp_dir(&root, "capture-test").unwrap();
        let mut cmd = Command::new("/usr/bin/printf");
        cmd.arg("runner fixture");
        let result = capture(cmd, &dir, "trusted", 5, || Ok(()));
        fs::remove_dir_all(dir).unwrap();
        let output = result.unwrap();
        assert_eq!(output.code, Some(0));
        assert_eq!(output.out, "runner fixture");
        assert!(!output.timed_out);
    }
}
