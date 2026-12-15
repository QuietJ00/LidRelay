use super::{
    fsutil, packet,
    project::{self, Context, INTAKE_ENV},
    route::{self, re, DOC_TYPES},
    state::{self, Flags, Job},
};
use chrono::Local;
use serde_json::Value;
use std::{
    fs,
    io::{self, IsTerminal, Read, Write},
    os::unix::{fs::PermissionsExt, process::CommandExt},
    path::Path,
    process::{Command, Stdio},
};

pub(super) fn run(base: &Path, args: &[String]) -> Result<(), String> {
    let id = match args.first().map(String::as_str) {
        Some("receive") => {
            let context = Context::from_env(base)?;
            packet::receive(base, io::stdin().lock(), &context)?
        }
        Some("submit") => return extract(base, args),
        Some("run")
            if args.iter().skip(3).any(|arg| {
                re!(r"^--(?:ref(?:-pages|-lines)?|preview|text-only|yes)(?:=|$)").is_match(arg)
            }) =>
        {
            return extract(base, args)
        }
        Some(kind @ ("pilot" | "run")) => {
            let (repo, task, tail) = if kind == "run" {
                let [_, repo, task, tail @ ..] = args else {
                    return Err("Provide the project path and requested change".into());
                };
                (Some(Path::new(repo)), Some(task.as_str()), tail)
            } else {
                (None, None, &args[1..])
            };
            let flags = Flags::parse(tail, kind)?;
            let context = Context::from_env(base)?;
            let state = state::initial(base, repo, task, flags, &context.options["solo"])?;
            let request = state::text(&state["task"]).to_owned();
            if context.bundle.is_some() {
                return Err("새 작업으로 소스 폴더를 제출하세요.".into());
            }
            let job = Job::create(base, &state)?;
            packet::finish(
                base,
                job,
                state,
                &context,
                &request,
                Vec::new(),
                &Value::Null,
            )?
        }
        _ => return general(base, args),
    };
    // Registration and parent locks have been released before the worker starts.
    announce(base, &id)
}

fn say(line: &str) -> Result<(), String> {
    let mut stdout = io::stdout().lock();
    writeln!(stdout, "{line}")
        .and_then(|_| stdout.flush())
        .map_err(fsutil::io_error)
}

fn announce(base: &Path, id: &str) -> Result<(), String> {
    say(&format!("RUN_ID {id}"))?;
    let mut command = Command::new(base.join("lidrelay-runner"));
    command
        .args(["resume", id])
        .current_dir(project::home()?)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .env("LC_ALL", "en_US.UTF-8");
    for key in INTAKE_ENV {
        command.env_remove(key);
    }
    // Only async-signal-safe system calls run between fork and exec.
    unsafe {
        command.pre_exec(|| {
            if libc::setsid() == -1 {
                return Err(io::Error::last_os_error());
            }
            libc::umask(0o077);
            Ok(())
        });
    }
    let mut child = command.spawn().map_err(|_| {
        format!(
            "Worker launch failed. Run {} resume {id}",
            project::instance(base)
        )
    })?;
    let _ = std::thread::Builder::new().spawn(move || {
        let _ = child.wait();
    });
    say(&format!("{} status {id}", project::instance(base)))
}

fn extract(base: &Path, args: &[String]) -> Result<(), String> {
    let python = base.join("doc-runtime/bin/python");
    if !fs::metadata(&python)
        .is_ok_and(|info| info.is_file() && info.permissions().mode() & 0o111 != 0)
    {
        return Err("Run bash setup.sh for this host first".into());
    }
    let script = base.join("ref-process.py");
    let output = Command::new(&python)
        .env("LC_ALL", "en_US.UTF-8")
        .args(["-I", "-B"])
        .arg(script)
        .args(args)
        .stdin(Stdio::inherit())
        .stdout(Stdio::inherit())
        .output()
        .map_err(fsutil::io_error)?;
    let stderr = String::from_utf8_lossy(&output.stderr);
    if output.status.success() {
        io::stderr()
            .write_all(stderr.as_bytes())
            .map_err(fsutil::io_error)?;
        Ok(())
    } else {
        let (earlier, last) = stderr
            .trim_end()
            .rsplit_once('\n')
            .unwrap_or(("", stderr.trim_end()));
        if !earlier.is_empty() {
            eprintln!("{earlier}");
        }
        Err(if last.is_empty() {
            format!("Reference intake failed ({})", output.status)
        } else {
            last.to_owned()
        })
    }
}

fn general(base: &Path, args: &[String]) -> Result<(), String> {
    let agent = args.first().is_some_and(|arg| arg == "agent");
    let skip = usize::from(args.first().is_some_and(|arg| arg == "ask" || agent));
    let error = "요청을 따옴표로 묶어 입력하세요.";
    let task = args.get(skip).ok_or(error)?;
    let mut args = args[skip + 1..].to_vec();
    let stdin_task;
    let task = if task == "-" {
        let stdin = io::stdin();
        if stdin.is_terminal() {
            say("요청을 붙여넣고 새 줄에서 Ctrl-D를 누르세요.")?;
        }
        let mut bytes = Vec::new();
        stdin
            .lock()
            .take(30001)
            .read_to_end(&mut bytes)
            .map_err(fsutil::io_error)?;
        let message = "UTF-8 텍스트를 30000바이트 이내로 입력하세요.";
        if bytes.len() > 30000 {
            return Err(message.into());
        }
        stdin_task = String::from_utf8(bytes).map_err(|_| message)?;
        stdin_task.trim()
    } else {
        task
    };
    if task.len() > 30000 || task.trim().is_empty() {
        return Err(error.into());
    }
    if state::secret(task) {
        return Err("요청에 민감정보 의심".into());
    }
    if agent {
        return extracted(
            base,
            vec!["agent".into(), "Agent".into(), task.into()],
            args,
        );
    }
    if let Some(m) = re!(r#"(?i)^(?:깃허브|github)(?:에)?\s+(?:테스트용\s+)?비공개\s+(?:레포(?:지토리)?|저장소)(?:를)?\s+["']?([A-Za-z0-9][A-Za-z0-9_.-]{0,99})["']?(?:을|를)?\s+(?:생성|만들)(?:해|어)?\s*(?:줘|주세요)?[.!]?$"#).captures(task.trim()) {
        if !args.is_empty() && args != ["--preview"] { return Err("저장소 생성에는 --preview 옵션만 사용할 수 있습니다.".into()); }
        let name = &m[1];
        if name.ends_with(".git") || name.ends_with('.') { return Err("저장소 이름을 확인하세요.".into()); }
        if args == ["--preview"] { return say(&format!("GitHub · 비공개 저장소 {name} 생성 예정")); }
        return extracted(base, vec!["agent".into(),"Agent".into(),task.into()], args);
    }
    if re!(r"(?i)^(?:깃허브|github)(?:에)?\s+(?:테스트용\s+)?비공개\s+(?:레포(?:지토리)?|저장소)(?:를)?\s*(?:생성|만들)").is_match(task.trim()) {
        return Err(format!("저장소 이름을 지정하세요. 예시  {} \"깃허브에 비공개 레포 my-project 만들어줘\"", project::instance(base)));
    }
    let explicit = if let Some(i) = args
        .iter()
        .position(|arg| arg == "--format" || arg.starts_with("--format="))
    {
        let arg = args.remove(i);
        let value = if let Some((_, value)) = arg.split_once('=') {
            value.to_owned()
        } else if i < args.len() {
            args.remove(i)
        } else {
            String::new()
        };
        if value.trim().is_empty() || value.starts_with('-') {
            return Err("형식을 지정하세요.".into());
        }
        Some(value)
    } else {
        None
    };
    if explicit.is_none()
        && !args.iter().any(|arg| {
            [
                "--keep-layout",
                "--new-layout",
                "--scope",
                "--verify-web",
                "--new",
            ]
            .contains(&arg.as_str())
        })
    {
        return extracted(
            base,
            vec![
                "agent".into(),
                "Agent".into(),
                task.into(),
                "--automatic".into(),
            ],
            args,
        );
    }
    let mut preserve = args.iter().any(|arg| arg == "--keep-layout");
    let deck = args.iter().enumerate().any(|(i, arg)| {
        let path = if arg == "--ref" {
            args.get(i + 1).map(String::as_str)
        } else {
            arg.strip_prefix("--ref=")
        };
        path.is_some_and(|path| path.to_ascii_lowercase().ends_with(".pptx"))
    });
    let editing = re!(r"(?i)문체|교정|윤문|맞춤법|오탈자|텍스트만|문구만|글자만|어투|표현만|글만|문장만|다듬|proofread|reword|text.only").is_match(task);
    let new_layout = args.iter().any(|arg| arg == "--new-layout");
    args.retain(|arg| arg != "--new-layout");
    if !new_layout
        && !preserve
        && deck
        && editing
        && explicit
            .as_ref()
            .is_none_or(|value| value.eq_ignore_ascii_case("pptx"))
        && !re!(r"(?i)새로|재구성|재디자인|redesign").is_match(task)
    {
        args.push("--keep-layout".into());
        preserve = true;
    }
    let formats = match explicit.as_deref().or(preserve.then_some("pptx")) {
        Some(value) => route::explicit(value)?,
        None => route::infer(task),
    };
    if preserve && formats != ["pptx"] {
        return Err("--keep-layout은 PPTX 단독 출력용입니다.".into());
    }
    if formats == ["code"] {
        let name = format!(
            "Project-{}-{}",
            Local::now().format("%Y%m%d-%H%M%S"),
            fsutil::random(2)?
        );
        say(&format!(
            "새 개발 프로젝트 · {name} (기존 프로젝트는 {} run 사용)",
            project::instance(base)
        ))?;
        extracted(
            base,
            vec!["submit".into(), name, task.into(), "--new".into()],
            args,
        )
    } else {
        if formats.is_empty() || formats.iter().any(|format| !DOC_TYPES.contains(format)) {
            return Err("문서와 코드 요청을 분리하세요.".into());
        }
        extracted(
            base,
            vec![
                "document".into(),
                "Document".into(),
                task.into(),
                "--formats".into(),
                formats.join(","),
            ],
            args,
        )
    }
}

fn extracted(base: &Path, mut prefix: Vec<String>, args: Vec<String>) -> Result<(), String> {
    prefix.extend(args);
    extract(base, &prefix)
}
