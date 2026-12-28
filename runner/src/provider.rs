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
impl Group {
    /// Leaves the leader unreaped, so its group ID stays reserved for the final signal.
    fn exit(&self) -> Option<bool> {
        // SAFETY: waitid initializes the siginfo of our own child.
        unsafe {
            let mut info: libc::siginfo_t = std::mem::zeroed();
            (libc::waitid(
                libc::P_PID,
                self.0.id() as libc::id_t,
                &mut info,
                libc::WEXITED | libc::WNOHANG | libc::WNOWAIT,
            ) == 0
                && info.si_pid() != 0)
                .then(|| info.si_code == libc::CLD_EXITED && info.si_status() == 0)
        }
    }
}
impl Drop for Group {
    fn drop(&mut self) {
        // Helpers can outlive the CLI itself. Signal the whole private group while
        // its leader is still unreaped.
        let pg = -(self.0.id() as i32);
        let alive = unsafe { libc::kill(pg, libc::SIGTERM) } == 0;
        if alive {
            let until = Instant::now() + Duration::from_millis(250);
            while Instant::now() < until && unsafe { libc::kill(pg, 0) } == 0 {
                thread::sleep(Duration::from_millis(10));
            }
        }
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
    bytes: &[u8],
    base: &Path,
    state: &Value,
    deadline: Instant,
) -> Result<(), String> {
    if write_pipe(stdin, bytes, base, state, deadline)? {
        Ok(())
    } else {
        Err(classify("Broken pipe"))
    }
}

/// False when the reader closed its end before taking everything.
fn write_pipe(
    stdin: &mut ChildStdin,
    mut bytes: &[u8],
    base: &Path,
    state: &Value,
    deadline: Instant,
) -> Result<bool, String> {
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
            Err(e) if e.kind() == io::ErrorKind::BrokenPipe => return Ok(false),
            Err(e) => return Err(classify(&e.to_string())),
        }
    }
    Ok(true)
}

pub(crate) const TOO_LONG: &str = "요청과 첨부가 이 모델의 입력 한도를 넘었습니다.";
pub(crate) const CREDIT_REQUIRED: &str = "선택한 모델에 별도 사용 크레딧이 필요합니다.";
fn classify(text: &str) -> String {
    static ID: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r#"request[_ -]?id["':= ]*[a-z0-9_-]+|\breq_[a-z0-9]+"#).unwrap()
    });
    static QUOTA: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"(?:^|[^a-z0-9.,])429(?:[^a-z0-9.,]|[.,]?$|[.,]\s|,\x22)").unwrap()
    });
    static LOGIN: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"(?:^|[^a-z0-9.,])401(?:[^a-z0-9.,]|[.,]?$|[.,]\s|,\x22)|authentication_|\b(?:login|log in|logged out|not logged in|unauthorized|authentication|sign in)\b").unwrap()
    });
    // An identifier or a token count can contain any status code.
    let m = text.to_lowercase();
    let m = ID.replace_all(&m, "");
    if [
        "prompt is too long",
        "context_length",
        "context length",
        "context window",
        "maximum context",
    ]
    .iter()
    .any(|v| m.contains(v))
    {
        return TOO_LONG.into();
    }
    if ["disk quota", "no space left"]
        .iter()
        .any(|v| m.contains(v))
    {
        return "실행 Mac의 저장 공간이 부족합니다.".into();
    }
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
        "resource_exhausted",
    ]
    .iter()
    .any(|v| m.contains(v))
        || QUOTA.is_match(&m)
    {
        "quota".into()
    } else if LOGIN.is_match(&m) {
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
    pub options: Options<'a>,
}
/// Per-call features that a provider may support. The default uses none.
#[derive(Default, Clone, Copy)]
pub struct Options<'a> {
    pub schema: Option<&'a Value>,
    pub fallback: Option<&'a str>,
    pub fast: bool,
}

/// A strict object schema. Codex requires every property and rejects unknown ones.
pub fn schema(fields: Value) -> Value {
    let names: Vec<_> = fields
        .as_object()
        .into_iter()
        .flatten()
        .map(|(k, _)| k.clone())
        .collect();
    json!({"type":"object","properties":fields,"required":names,"additionalProperties":false})
}
pub fn summary_schema() -> Value {
    schema(json!({"summary":{"type":"string"}}))
}

/// Used only while Claude reports the requested model as busy or unavailable.
/// The CLI reports the model that answered, and the stage record shows that one.
pub fn fallback(provider: &str, model: &str, solo: &Value) -> Option<&'static str> {
    match (provider, model) {
        _ if !solo.is_null() => None,
        ("CLAUDE", "fable") => Some("opus"),
        ("CLAUDE", "opus") => Some("sonnet"),
        _ => None,
    }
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
            options,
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
                // Other users of this Mac can read process arguments, so send the prompt by pipe.
                message = Some(crate::vision::claude(images, prompt)?);
                cmd.stdin(Stdio::piped())
                    .args(["--input-format", "stream-json"]);
                // Hooks are the user's own automation. Our calls must not trigger them.
                cmd.args(["--settings", r#"{"disableAllHooks":true}"#]);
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
                if let Some(schema) = options.schema {
                    cmd.args(["--json-schema", &schema.to_string()]);
                }
                if let Some(other) = options.fallback {
                    cmd.args(["--fallback-model", other]);
                }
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
                    "--input-format",
                    "stream-json",
                ]);
                // agy repeats the whole turn for --json-schema, even after a valid reply.
                // Its replies are checked on receipt instead.
                let mut line = serde_json::to_vec(
                    &json!({"event":"user","message":{"role":"user","content":request}}),
                )
                .map_err(|e| e.to_string())?;
                line.push(b'\n');
                message = Some(line);
                cmd.stdin(Stdio::piped());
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
            cmd.args(["--output-format", "stream-json"]);
            if provider == "CLAUDE" {
                cmd.arg("-p");
            }
        }
        crate::check(base, state)?;
        let mut group = Group(cmd.spawn().map_err(|e| e.to_string())?);
        let _marker = crate::liveness::Marker::new(job, group.0.id());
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
                if n == 0 || total > 64 * 1024 * 1024 {
                    break;
                }
                // The last event may lack a newline. A cut line does not parse.
                let last = !line.ends_with(b"\n");
                if let Ok(event) = serde_json::from_slice::<Value>(&line) {
                    if writer.send(event).is_err() {
                        break;
                    }
                }
                if last {
                    break;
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
            // A CLI without a login or quota can stop before it reads everything. Its output
            // and exit status say why, so a closed pipe is not reported as the error.
            write_pipe(&mut pipe, &data, base, state, deadline)?;
        }
        let mut frame = Vec::new();
        // A helper that keeps stdout open must not turn a finished answer into a timeout.
        let mut settled: Option<Instant> = None;
        if let Some(stdin) = &mut input {
            decoder.begin(&mut frame).map_err(|e| e.to_string())?;
            write_codex(stdin, &frame, base, state, deadline)?;
        }
        loop {
            if decoder.done.is_some() {
                let until = *settled.get_or_insert_with(|| Instant::now() + Duration::from_secs(2));
                if Instant::now() >= until {
                    break;
                }
            }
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
                    .rpc(&e, &mut frame, model, effort, &parts, &dir, options)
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
                if let Some(success) = group.exit() {
                    if !success {
                        return Err(classify(
                            &errors
                                .recv_timeout(Duration::from_millis(100))
                                .unwrap_or_default(),
                        ));
                    }
                    break;
                }
                if Instant::now() > until {
                    if decoder.done.is_some() {
                        break;
                    }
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
    fn errors_are_not_classified_by_substrings() {
        for text in [
            "API Error: 429 Too Many Requests",
            "error 429",
            "HTTP 429.",
            "rate_limit_error",
            "You've hit your limit",
            "RESOURCE_EXHAUSTED: quota exceeded",
            "Quota exceeded for this model",
        ] {
            assert_eq!(classify(text), "quota", "{text}");
        }
        for text in [
            "401 Unauthorized",
            "Please login first",
            "Invalid authentication credentials",
        ] {
            assert_eq!(classify(text), "로그인이 필요합니다.", "{text}");
        }
        for text in [
            "API Error: 500 internal (request_id: req_0114298xyz)",
            "API Error: 500 {\"request_id\":\"req_401429\"}",
            "read 214290 bytes",
            "took 1.429 s",
        ] {
            assert_eq!(classify(text), "AI 실행 실패", "{text}");
        }
        assert_eq!(
            classify("prompt is too long: 214290 tokens > 200000"),
            TOO_LONG
        );
        assert_ne!(classify("disk quota exceeded"), "quota");
    }

    fn call(
        name: &str,
        provider: &str,
        script: &str,
        seconds: u64,
    ) -> (Result<Value, String>, Duration) {
        let base = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("lr-provider-{name}-{}", std::process::id()));
        let id = "dev-20260101-000000-abcdef";
        let job = base.join("runs").join(id);
        fs::create_dir_all(&job).unwrap();
        let state = json!({"version":1,"attempt_id":"a".repeat(32),"info":{"run_id":id,"status":"running"}});
        fs::write(job.join("checkpoint.json"), state.to_string()).unwrap();
        let exe = base.join("cli");
        fs::write(&exe, format!("#!/bin/sh\n{script}\n")).unwrap();
        fs::set_permissions(&exe, fs::Permissions::from_mode(0o700)).unwrap();
        let start = Instant::now();
        let result = Request {
            base: &base,
            state: &state,
            provider,
            model: "default",
            effort: "default",
            // Larger than a pipe holds, so a CLI that does not read it always closes it early.
            prompt: &"x".repeat(200_000),
            images: &[],
            tag: "phase-1",
            timeout: seconds,
            maximum: seconds,
            options: Options::default(),
        }
        .send(&exe, &job, &mut Value::Null);
        let time = start.elapsed();
        assert_eq!(
            fs::read_dir(job.join("empty")).unwrap().count(),
            1,
            "marker left behind"
        );
        fs::remove_dir_all(base).unwrap();
        (result, time)
    }

    #[test]
    fn finished_answer_survives_a_helper_and_a_missing_newline() {
        let event = r#"{"type":"result","is_error":false,"result":"{\"summary\":\"ok\"}"}"#;
        let (result, time) = call(
            "helper",
            "CLAUDE",
            &format!("sleep 30 &\necho '{event}'"),
            20,
        );
        assert_eq!(result.unwrap()["summary"], "ok");
        assert!(time < Duration::from_secs(10), "{time:?}");
        let (result, _) = call("newline", "CLAUDE", &format!("printf '%s' '{event}'"), 20);
        assert_eq!(result.unwrap()["summary"], "ok");
        let (result, _) = call("exit", "CLAUDE", &format!("echo '{event}'; exit 3"), 20);
        assert!(result.is_err());
        let (result, _) = call("cut", "CLAUDE", "printf '{\"type\":\"result\"'", 20);
        assert!(result.is_err());
    }

    #[test]
    fn antigravity_reads_the_request_from_its_input_only() {
        let event =
            r#"{"event":"result","result":{"status":"SUCCESS","response":"{\"summary\":\"ok\"}"}}"#;
        // Fail when an argument holds the request, or the input is not one user message.
        let script = format!(
            "case \"$*\" in *xxxxxxxx*) echo 'leaked' >&2; exit 1 ;; esac\n\
             case \"$*\" in *'--input-format stream-json'*) ;; *) exit 1 ;; esac\n\
             IFS= read -r line\n\
             case \"$line\" in *'\"event\":\"user\"'*) ;; *) exit 1 ;; esac\n\
             [ ${{#line}} -gt 200000 ] || exit 1\n\
             echo '{event}'"
        );
        let (result, _) = call("agy-input", "ANTIGRAVITY", &script, 20);
        assert_eq!(result.unwrap()["summary"], "ok");
    }

    #[test]
    fn a_structured_reply_is_used_and_strict_schemas_require_every_field() {
        let event = r#"{"type":"result","is_error":false,"result":"done","structured_output":{"summary":"ok"}}"#;
        let (result, _) = call("structured", "CLAUDE", &format!("echo '{event}'"), 20);
        assert_eq!(result.unwrap()["summary"], "ok");
        let s = schema(json!({"b":{"type":"string"},"a":{"type":"boolean"}}));
        assert_eq!(s["required"].as_array().unwrap().len(), 2);
        assert_eq!(s["additionalProperties"], false);
    }

    #[test]
    fn a_fixed_model_never_falls_back() {
        assert_eq!(fallback("CLAUDE", "opus", &Value::Null), Some("sonnet"));
        assert_eq!(fallback("CLAUDE", "fable", &Value::Null), Some("opus"));
        assert_eq!(fallback("CLAUDE", "sonnet", &Value::Null), None);
        assert_eq!(fallback("CODEX", "opus", &Value::Null), None);
        assert_eq!(fallback("CLAUDE", "opus", &json!({"model":"opus"})), None);
    }

    #[test]
    fn a_cli_that_exits_before_reading_the_request_keeps_its_own_error() {
        for (name, script, expected) in [
            (
                "login",
                "echo 'Not logged in' >&2; exit 1",
                "로그인이 필요합니다.",
            ),
            ("limit", "echo 'Weekly limit reached' >&2; exit 1", "quota"),
            ("silent", "exit 0", "최종 답변을 받지 못했습니다."),
        ] {
            let (result, time) = call(name, "CLAUDE", script, 20);
            assert_eq!(result.unwrap_err(), expected, "{name}");
            assert!(time < Duration::from_secs(10), "{time:?}");
        }
    }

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
        assert_eq!(classify(r#"{"code":429,"message":"busy"}"#), "quota");
        assert_eq!(
            classify(r#"{"code":401,"message":"expired"}"#),
            "로그인이 필요합니다."
        );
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
        fs::write(
            &exe,
            format!("{script}{stop_command}\nexec /bin/sleep 40\n"),
        )
        .unwrap();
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
            maximum: if stop { 30 } else { 10 },
            timeout: if stop { 30 } else { 10 },
            options: Options::default(),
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
            elapsed < Duration::from_secs(25),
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
        let send = |prompt: &str, images: &[String], tag: &str, options| {
            Request {
                base: &root,
                state: &s,
                provider: &key,
                model: "default",
                effort: "low",
                prompt,
                images,
                tag,
                timeout: 65,
                maximum: 65,
                options,
            }
            .send(&exe, &root, &mut Value::Null)
        };
        let plain = send(
            r#"No tools. Respond only with this exact JSON: {"tool":"answer","summary":"OK"}"#,
            &[],
            "agent-1",
            Options::default(),
        );
        let shape = schema(json!({"steps":{"type":"array","items":{"type":"string"}}}));
        let options = Options {
            schema: Some(&shape),
            fast: key == "CODEX",
            ..Default::default()
        };
        let shaped = send(
            r#"No tools. Return JSON {"steps":["boil","pour"]}."#,
            &[],
            "plan-1",
            options,
        );
        // An image whose color is not named in the request, from LIDRELAY_TEST_IMAGE.
        let seen = std::env::var("LIDRELAY_TEST_IMAGE").ok().map(|image| {
            send(
                r#"Name the main color of the image in one English word. Return JSON {"summary":"color"}."#,
                &[image],
                "visual-1",
                Options::default(),
            )
        });
        fs::remove_dir_all(root).unwrap();
        assert_eq!(plain.unwrap()["summary"], "OK");
        assert_eq!(shaped.unwrap()["steps"].as_array().unwrap().len(), 2);
        if let Some(seen) = seen {
            let color = seen.unwrap()["summary"].to_string().to_lowercase();
            assert!(color.contains("green"), "{color}");
        }
    }
}
