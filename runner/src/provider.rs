use crate::stream::{Decoder, Preview};
use serde_json::{json, Value};
use std::{
    fs,
    io::{self, BufRead, BufReader, Read, Write},
    os::fd::AsRawFd,
    os::unix::{fs::PermissionsExt, process::CommandExt},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Stdio},
    sync::mpsc::{self, RecvTimeoutError},
    thread,
    time::{Duration, Instant},
};

pub fn tool(provider: &str) -> Option<PathBuf> {
    let name = match provider {
        "CLAUDE" => "claude",
        "ANTIGRAVITY" => "agy",
        "CODEX" => "codex",
        _ => return None,
    };
    std::env::split_paths(&std::env::var_os("PATH")?)
        .filter(|p| p.is_absolute())
        .map(|d| d.join(name))
        .find(|p| {
            p.metadata()
                .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        })
}

struct Group(Child);
impl Drop for Group {
    fn drop(&mut self) {
        if self.0.try_wait().ok().flatten().is_some() {
            return;
        }
        // Only signal the private process group while its leader is still unreaped.
        let pg = -(self.0.id() as i32);
        unsafe {
            libc::kill(pg, libc::SIGTERM);
        }
        thread::sleep(Duration::from_millis(250));
        unsafe {
            libc::kill(pg, libc::SIGKILL);
        }
        let _ = self.0.wait();
    }
}

fn nonblocking(stdin: ChildStdin) -> io::Result<ChildStdin> {
    let fd = stdin.as_raw_fd();
    // This is the parent's write end, separate from the child's stdin.
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
    if flags == -1 || unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) } == -1 {
        return Err(io::Error::last_os_error());
    }
    Ok(stdin)
}

fn remaining(base: &Path, state: &Value, deadline: Instant) -> Result<Duration, String> {
    crate::check(base, state)?;
    deadline
        .checked_duration_since(Instant::now())
        .filter(|time| !time.is_zero())
        .ok_or_else(|| "timeout".into())
}

fn write_codex(
    stdin: &mut ChildStdin,
    mut bytes: &[u8],
    base: &Path,
    state: &Value,
    deadline: Instant,
) -> Result<(), String> {
    let mut fd = libc::pollfd {
        fd: stdin.as_raw_fd(),
        events: libc::POLLOUT,
        revents: 0,
    };
    while !bytes.is_empty() {
        let time = remaining(base, state, deadline)?;
        match stdin.write(bytes) {
            Ok(0) => return Err(classify("Codex stdin wrote zero bytes")),
            Ok(n) => bytes = &bytes[n..],
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                let millis = time.as_millis().clamp(1, 50) as libc::c_int;
                // The descriptor stays open for the duration of this bounded poll.
                if unsafe { libc::poll(&mut fd, 1, millis) } < 0 {
                    let error = io::Error::last_os_error();
                    if error.kind() != io::ErrorKind::Interrupted {
                        return Err(classify(&error.to_string()));
                    }
                }
            }
            Err(e) => return Err(classify(&e.to_string())),
        }
    }
    Ok(())
}

pub(crate) const CREDIT_REQUIRED: &str = "선택한 모델에 별도 사용 크레딧이 필요합니다.";
fn classify(text: &str) -> String {
    let m = text.to_lowercase();
    if m.contains("requires usage credits") {
        return CREDIT_REQUIRED.into();
    }
    if [
        "quota",
        "usage limit",
        "hit your limit",
        "session limit reached",
        "weekly limit reached",
        "rate_limit",
        "rate limit",
        "429",
        "resource_exhausted",
    ]
    .iter()
    .any(|v| m.contains(v))
    {
        "quota".into()
    } else if ["login", "unauthorized", "authentication", "401", "sign in"]
        .iter()
        .any(|v| m.contains(v))
    {
        "로그인이 필요합니다.".into()
    } else if ["timeout", "timed out", "deadline exceeded"]
        .iter()
        .any(|v| m.contains(v))
    {
        "timeout".into()
    } else {
        "AI 실행 실패".into()
    }
}

fn envelope(text: &str) -> &str {
    let trimmed = text.trim().trim_start_matches('\u{feff}').trim();
    // Only unwrap a complete envelope. Never extract tool requests from prose.
    let fence = "```";
    if let Some(inner) = trimmed
        .strip_prefix(fence)
        .and_then(|v| v.strip_suffix(fence))
    {
        let inner = inner.trim_start();
        if inner
            .get(..4)
            .is_some_and(|v| v.eq_ignore_ascii_case("json"))
        {
            &inner[4..]
        } else {
            inner
        }
    } else {
        trimmed
    }
}

fn decode(text: &str) -> Result<Value, String> {
    serde_json::from_str::<Value>(envelope(text))
        .ok()
        .filter(Value::is_object)
        .ok_or_else(|| "invalid_json".into())
}

// Recovery can synthesize display text only. Never repair an action, a
// verdict, a file manifest, or JSON embedded in a surrounding explanation.
fn response(text: &str, allow_answer: bool) -> Result<Value, String> {
    let strict = decode(text);
    if !allow_answer || text.len() > 120_000 {
        return strict;
    }
    if let Ok(v) = &strict {
        if v.get("tool").is_some() || v.get("summary").is_none() {
            return strict;
        }
    }
    let raw = envelope(text).trim();
    // Match the entire answer envelope before escaping raw controls. This
    // excludes duplicate keys, trailing objects and truncated strings.
    static ANSWER: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r#"(?s)^\{\s*(?:"tool"\s*:\s*"answer"\s*,\s*)?"summary"\s*:\s*"((?:[^"\\]|\\.)*)"\s*(?:,\s*"needs_review"\s*:\s*(true|false)\s*)?,?\s*\}$"#).unwrap()
    });
    if let Some(c) = ANSWER.captures(raw) {
        let body = c[1]
            .replace('\r', "\\r")
            .replace('\n', "\\n")
            .replace('\t', "\\t");
        if let Ok(summary) = serde_json::from_str::<String>(&format!("\"{body}\"")) {
            if !summary.trim().is_empty() {
                return Ok(
                    json!({"tool":"answer","summary":summary,"needs_review":c.get(2).is_some_and(|v| v.as_str()=="true")}),
                );
            }
        }
    }
    // Accept a complete Markdown code answer, never a partial JSON envelope.
    if complete_code_answer(text.trim()) {
        return Ok(json!({"tool":"answer","summary":text.trim()}));
    }
    strict
}

fn complete_code_answer(markdown: &str) -> bool {
    if markdown.starts_with(['{', '[', '"'])
        || markdown.matches("```").count() != 2
        || markdown.contains(r#""tool""#)
        || markdown.contains(r#""command""#)
    {
        return false;
    }
    let Some((before, rest)) = markdown.split_once("```") else {
        return false;
    };
    let Some((block, after)) = rest.split_once("```") else {
        return false;
    };
    let Some((language, code)) = block.split_once('\n') else {
        return false;
    };
    (before.is_empty() || before.ends_with('\n'))
        && (after.is_empty() || after.starts_with(['\r', '\n']))
        && matches!(
            language.trim().to_ascii_lowercase().as_str(),
            "python"
                | "py"
                | "swift"
                | "rust"
                | "js"
                | "javascript"
                | "ts"
                | "typescript"
                | "java"
                | "go"
                | "cpp"
                | "c"
                | "sql"
        )
        && !code.trim().is_empty()
        && code.ends_with('\n')
}

pub struct Request<'a> {
    pub base: &'a Path,
    pub state: &'a Value,
    pub provider: &'a str,
    pub model: &'a str,
    pub effort: &'a str,
    pub prompt: &'a str,
    pub images: &'a [String],
    pub tag: &'a str,
    pub timeout: u64,
    pub maximum: u64,
}
impl Request<'_> {
    pub fn send(&self, exe: &Path, job: &Path, receipt: &mut Value) -> Result<Value, String> {
        let Self {
            base,
            state,
            provider,
            model,
            effort,
            prompt,
            images,
            tag,
            timeout,
            maximum,
        } = *self;
        if !tag
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
            || tag.is_empty()
            || tag.len() > 160
            || prompt.len() > 240000
        {
            return Err("요청 크기와 작업 ID를 확인하세요.".into());
        }
        let mut workspace = crate::vision::Workspace::default();
        let mut message = None;
        let mut request = prompt.to_owned();
        let dir = job.join("empty").join(tag);
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        if dir.canonicalize().ok().as_ref() != Some(&dir) {
            return Err("작업 경로 오류".into());
        }
        let mut cmd = Command::new(exe);
        cmd.current_dir(&dir)
            .process_group(0)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        match provider {
            "CODEX" => {
                cmd.args(["app-server", "--listen", "stdio://"])
                    .stdin(Stdio::piped());
            }
            "CLAUDE" => {
                if !images.is_empty() {
                    message = Some(crate::vision::claude(images, prompt)?);
                    cmd.stdin(Stdio::piped())
                        .args(["--input-format", "stream-json"]);
                }
                cmd.args([
                    "--tools",
                    "",
                    "--strict-mcp-config",
                    "--no-chrome",
                    "--disable-slash-commands",
                    "--no-session-persistence",
                    "--verbose",
                    "--include-partial-messages",
                ]);
            }
            "ANTIGRAVITY" => {
                let policy = if images.is_empty() {
                    r#"{"toolPermission":"strict","allowNonWorkspaceAccess":false,"agentMode":""}"#
                        .to_owned()
                } else {
                    let (policy, note) = workspace.stage(images)?;
                    cmd.current_dir(workspace.root()?);
                    request.push_str(&note);
                    policy
                };
                cmd.args([
                    "--sandbox",
                    "--settings",
                    &policy,
                    "--disable-slash-commands",
                    "--print-timeout",
                    "585s",
                ]);
            }
            _ => return Err("지원하지 않는 제공자".into()),
        }
        if provider != "CODEX" {
            if model != "default" {
                cmd.args(["--model", model]);
            }
            if effort != "default" {
                cmd.args(["--effort", effort]);
            }
            cmd.args(["--output-format", "stream-json", "-p"]);
            if message.is_none() {
                cmd.arg(&request);
            }
        }
        crate::check(base, state)?;
        let mut group = Group(cmd.spawn().map_err(|e| e.to_string())?);
        let child = &mut group.0;
        let mut input = child
            .stdin
            .take()
            .map(nonblocking)
            .transpose()
            .map_err(|e| e.to_string())?;
        let mut decoder = Decoder::default();
        let mut parts = images
            .iter()
            .map(|path| json!({"type":"localImage","path":path}))
            .collect::<Vec<_>>();
        parts.push(json!({"type":"text","text":prompt}));
        let parts = Value::Array(parts);
        let (writer, rx) = mpsc::sync_channel(32);
        let stdout = child.stdout.take().ok_or("No stdout")?;
        let mut stderr = child.stderr.take().ok_or("No stderr")?;
        let (diag, errors) = mpsc::channel();
        thread::spawn(move || {
            let mut buf = Vec::new();
            let _ = (&mut stderr).take(32768).read_to_end(&mut buf);
            let _ = diag.send(String::from_utf8_lossy(&buf).into_owned());
            let _ = std::io::copy(&mut stderr, &mut std::io::sink());
        });
        thread::spawn(move || {
            let mut reader = BufReader::new(stdout);
            let mut total = 0;
            loop {
                let mut line = Vec::new();
                let Ok(n) = (&mut reader)
                    .take(4 * 1024 * 1024)
                    .read_until(b'\n', &mut line)
                else {
                    break;
                };
                total += n;
                if n == 0 || !line.ends_with(b"\n") || total > 64 * 1024 * 1024 {
                    break;
                }
                if let Ok(event) = serde_json::from_slice::<Value>(&line) {
                    if writer.send(event).is_err() {
                        break;
                    }
                }
            }
        });
        let mut preview = Preview::new(job, tag, state);
        let start = Instant::now();
        let mut deadline = start + Duration::from_secs(timeout.min(600));
        let hard = start + Duration::from_secs(maximum.min(600));
        // Hold only the outgoing messages generated by one incoming event.
        if let Some(data) = message {
            let mut pipe = input.take().ok_or("Missing CLI input")?;
            write_codex(&mut pipe, &data, base, state, deadline)?;
        }
        let mut frame = Vec::new();
        if let Some(stdin) = &mut input {
            decoder.begin(&mut frame).map_err(|e| e.to_string())?;
            write_codex(stdin, &frame, base, state, deadline)?;
        }
        loop {
            let time = remaining(base, state, deadline)?;
            let e = match rx.recv_timeout(time.min(Duration::from_millis(150))) {
                Ok(e) => e,
                Err(RecvTimeoutError::Timeout) => {
                    if let Some(p) = &mut preview {
                        p.flush();
                    }
                    continue;
                }
                Err(RecvTimeoutError::Disconnected) => break,
            };
            if deadline < hard {
                deadline = deadline.max((Instant::now() + Duration::from_secs(45)).min(hard));
            }
            if let Some(stdin) = &mut input {
                frame.clear();
                decoder
                    .rpc(&e, &mut frame, model, effort, &parts, &dir)
                    .map_err(|e| classify(&e))?;
                write_codex(stdin, &frame, base, state, deadline)?;
            }
            workspace.observe(&e)?;
            crate::meter::observe(receipt, provider, &e);
            if let Some((delta, reset)) = decoder.feed(provider, &e) {
                if let Some(p) = &mut preview {
                    p.append(delta, reset)
                }
            }
            if let Some(error) = decoder.failure.as_ref() {
                return Err(classify(error));
            }
            if provider == "CODEX" && decoder.done.is_some() {
                break;
            }
        }
        drop(input);
        if provider != "CODEX" || decoder.done.is_none() {
            let until = Instant::now() + Duration::from_secs(2);
            loop {
                if let Some(exit) = child.try_wait().map_err(|e| e.to_string())? {
                    if !exit.success() {
                        return Err(classify(
                            &errors
                                .recv_timeout(Duration::from_millis(100))
                                .unwrap_or_default(),
                        ));
                    }
                    break;
                }
                if Instant::now() > until {
                    return Err("CLI 종료 지연".into());
                }
                thread::sleep(Duration::from_millis(20));
            }
        }
        crate::check(base, state)?;
        if !workspace.complete() {
            return Err("이미지를 모두 읽지 못했습니다.".into());
        }
        let text = decoder
            .done
            .as_deref()
            .ok_or("최종 답변을 받지 못했습니다.")?;
        let answer =
            tag == "agent-1" && images.is_empty() && crate::routing::answer_recovery(state);
        response(text, answer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recover_only_completed_display_answers() {
        let code = "Two checks agree.\n```python\ndef f():\n    return 4\n```";
        assert_eq!(response(code, true).unwrap()["summary"], code);
        assert!(response(code, false).is_err());
        let raw = "{\"tool\":\"answer\",\"summary\":\"한글\nA\tB\",\"needs_review\":true,}";
        let v = response(raw, true).unwrap();
        assert_eq!(v["tool"], "answer");
        assert_eq!(v["summary"], "한글\nA\tB");
        assert_eq!(v["needs_review"], true);
        assert!(response(raw, false).is_err());
        let missing = r#"{"summary":"no tool key"}"#;
        assert_eq!(response(missing, true).unwrap()["tool"], "answer");
        assert!(response(missing, false).unwrap()["tool"].is_null());
        for bad in [
            r#"{"tool":"shell","command":"echo 1",}"#,
            r#"{"summary":"x","tool":"finish",}"#,
            r#"{"summary":"x","summary":"y",}"#,
            r#"{"tool":"answer","summary":"cut"#,
            r#"{"summary":"x"}{}"#,
            "```python\ncut",
            "```sh\necho 1\n```",
            "```python\nx\n```\n```python\ny\n```",
        ] {
            assert!(response(bad, true).is_err(), "{bad}");
        }
    }

    #[test]
    fn exact_structured_response_only() {
        let fence = "```";
        for label in ["json", "JSON", "", "Json"] {
            let body = format!("\u{feff}{fence}{label}\r\n{{\"summary\":\"ok\"}}\r\n{fence}");
            assert_eq!(super::decode(&body).unwrap()["summary"], "ok");
            assert!(super::decode(&format!("example: {body}")).is_err());
            assert!(super::decode(&format!("{body}{body}")).is_err());
        }
        for malformed in ["[]", "{\"tool\":", "{}{}", "text {}", "{} tail"] {
            assert!(super::decode(malformed).is_err());
        }
    }
    #[test]
    fn exhausted_session_is_not_a_generic_cli_failure() {
        assert_eq!(classify("You've hit your limit · resets 9:30pm"), "quota");
        assert_eq!(classify("Session limit reached"), "quota");
        assert_eq!(
            classify("Fable 5.2 requires usage credits."),
            CREDIT_REQUIRED
        );
        assert_eq!(classify("Weekly limit reached"), "quota");
        assert_eq!(classify("Output token limit exceeded"), "AI 실행 실패");
        assert_eq!(classify("Authentication required"), "로그인이 필요합니다.");
    }

    struct TestDir(PathBuf);

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn stalled_codex(stop: bool) {
        let name = if stop { "stop" } else { "timeout" };
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .canonicalize()
            .unwrap()
            .join(format!(".codex-{name}-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let root = TestDir(root);
        let id = "dev-20261215-120000-123abc";
        let attempt = "00000000000000000000000000000000";
        let state = json!({"info":{"run_id":id},"attempt_id":attempt});
        fs::create_dir_all(root.0.join("runs").join(id)).unwrap();
        let stop_command = if stop {
            format!("/bin/sleep 0.1\n: > '../../runs/{id}/stop-{attempt}'")
        } else {
            String::new()
        };
        let exe = root.0.join("codex-fixture");
        let script = r#"#!/bin/sh
set -eu
IFS= read -r line
case "$line" in *'"method":"initialize"'*) ;; *) exit 1 ;; esac
printf '%s\n' '{"id":1,"result":{}}'
IFS= read -r line
case "$line" in *'"method":"initialized"'*) ;; *) exit 1 ;; esac
IFS= read -r line
case "$line" in *'"method":"thread/start"'*) ;; *) exit 1 ;; esac
printf '%s\n' '{"id":2,"result":{"sandbox":{"type":"readOnly","networkAccess":false},"approvalPolicy":"never","thread":{"id":"t"}}}'
/bin/dd bs=1 count=1 > ../../turn-byte 2>/dev/null
printf '%s\n' "$$" > ../../child-pid
"#;
        // The watchdog bounds the test even if a blocking write is reintroduced.
        fs::write(&exe, format!("{script}{stop_command}\nexec /bin/sleep 6\n")).unwrap();
        fs::set_permissions(&exe, fs::Permissions::from_mode(0o700)).unwrap();
        // Each NUL serializes as six ASCII bytes, exceeding the stdin pipe capacity.
        let prompt = "\0".repeat(240_000);
        let start = Instant::now();
        let result = Request {
            base: &root.0,
            state: &state,
            provider: "CODEX",
            model: "default",
            effort: "low",
            prompt: &prompt,
            images: &[],
            tag: "agent-1",
            maximum: if stop { 30 } else { 1 },
            timeout: if stop { 30 } else { 1 },
        }
        .send(&exe, &root.0, &mut Value::Null);
        let elapsed = start.elapsed();
        assert_eq!(fs::read(root.0.join("turn-byte")).unwrap(), b"{");
        let pid = fs::read_to_string(root.0.join("child-pid"))
            .unwrap()
            .trim()
            .parse::<libc::pid_t>()
            .unwrap();
        let mut status = 0;
        assert_eq!(
            unsafe { libc::waitpid(pid, &mut status, libc::WNOHANG) },
            -1
        );
        assert_eq!(
            io::Error::last_os_error().raw_os_error(),
            Some(libc::ECHILD)
        );
        assert_eq!(
            result,
            Err(if stop { "작업 중지" } else { "timeout" }.into())
        );
        assert!(
            elapsed < Duration::from_secs(4),
            "returned after {elapsed:?}"
        );
    }

    #[test]
    fn stalled_codex_write_observes_stop() {
        stalled_codex(true);
    }

    #[test]
    fn stalled_codex_write_observes_deadline() {
        stalled_codex(false);
    }

    #[test]
    #[ignore = "Consumes a small amount of CLI quota. Set LIDRELAY_TEST_PROVIDER explicitly."]
    fn live_cli() {
        let key = std::env::var("LIDRELAY_TEST_PROVIDER").unwrap();
        let exe = tool(&key).unwrap();
        let root = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("lr-stream-test-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let s = json!({"attempt_id":"00000000000000000000000000000000"});
        let result=Request{base:&root,state:&s,provider:&key,model:"default",effort:"low",prompt:r#"No tools. Respond only with this exact JSON: {"tool":"answer","summary":"OK"}"#,images:&[],tag:"agent-1",timeout:65,maximum:65}.send(&exe,&root,&mut Value::Null);
        fs::remove_dir_all(root).unwrap();
        assert_eq!(result.unwrap()["summary"], "OK");
    }
}
