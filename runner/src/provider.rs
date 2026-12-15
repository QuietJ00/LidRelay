use crate::stream::{Decoder, Preview};
use serde_json::{json, Value};
use std::{
    fs,
    io::{BufRead, BufReader, Read},
    os::unix::{fs::PermissionsExt, process::CommandExt},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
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

fn classify(text: &str) -> String {
    let m = text.to_lowercase();
    if [
        "quota",
        "usage limit",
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

fn decode(text: &str) -> Result<Value, String> {
    let trimmed = text.trim();
    let raw = trimmed
        .strip_prefix("```json")
        .and_then(|v| v.strip_suffix("```"))
        .unwrap_or(trimmed);
    serde_json::from_str::<Value>(raw)
        .ok()
        .filter(Value::is_object)
        .ok_or_else(|| "invalid_json".into())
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
}
impl Request<'_> {
    pub fn send(&self, exe: &Path, job: &Path) -> Result<Value, String> {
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
        if !images.is_empty() && provider != "CODEX" {
            return Err("이미지 입력이 필요합니다.".into());
        }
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
                cmd.args([
                    "--sandbox",
                    "--settings",
                    r#"{"toolPermission":"strict","allowNonWorkspaceAccess":false,"agentMode":""}"#,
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
            cmd.args([
                "--effort",
                effort,
                "--output-format",
                "stream-json",
                "-p",
                prompt,
            ]);
        }
        crate::check(base, state)?;
        let mut group = Group(cmd.spawn().map_err(|e| e.to_string())?);
        let child = &mut group.0;
        let mut input = child.stdin.take();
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
        if let Some(stdin) = &mut input {
            decoder.begin(stdin).map_err(|e| e.to_string())?
        }
        let start = Instant::now();
        let mut deadline = start + Duration::from_secs(timeout.min(600));
        let hard = if tag.starts_with("team-") {
            let cap = if timeout < 180 && prompt.contains("You allocate work.") {
                180
            } else if state["profile"] == "deep" {
                480
            } else {
                360
            };
            start + Duration::from_secs(cap)
        } else {
            deadline
        };
        loop {
            crate::check(base, state)?;
            if Instant::now() > deadline {
                return Err("timeout".into());
            }
            let e = match rx.recv_timeout(Duration::from_millis(150)) {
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
                decoder
                    .rpc(&e, stdin, model, effort, &parts, &dir)
                    .map_err(|e| classify(&e))?;
            }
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
        decode(
            decoder
                .done
                .as_deref()
                .ok_or("최종 답변을 받지 못했습니다.")?,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
        let result=Request{base:&root,state:&s,provider:&key,model:"default",effort:"low",prompt:r#"No tools. Respond only with this exact JSON: {"tool":"answer","summary":"OK"}"#,images:&[],tag:"agent-1",timeout:65}.send(&exe,&root);
        fs::remove_dir_all(root).unwrap();
        assert_eq!(result.unwrap()["summary"], "OK");
    }
}
