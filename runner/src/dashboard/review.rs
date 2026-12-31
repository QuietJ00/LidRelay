use super::files::*;
use super::*;
use std::fs;
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::thread;

mod outputs;

pub(super) fn record(base: &Path, id: &str) -> Reply<Value> {
    let value = optional_json(
        &job(base, id)?.join("human-review.json"),
        json!({"version":0,"archived":false,"events":[]}),
    )?;
    if value.is_object() {
        Ok(value)
    } else {
        Err("Invalid review record".into())
    }
}

pub(super) fn runner(base: &Path) -> Reply<Command> {
    let binary = base.join("lidrelay-runner");
    regular(&binary).map_err(io_error)?;
    let mut command = Command::new(binary);
    command.current_dir(base);
    Ok(command)
}

pub(super) fn launch(base: &Path, args: &[&str]) -> Reply<()> {
    let mut child = runner(base)?
        .args(args)
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(io_error)?;
    thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

fn decision(base: &Path, req: &Value) -> Reply<Value> {
    let id = string(&req["id"]);
    let nonce = string(&req["text"]);
    let mode = req["permission"].as_str();
    if !RUN_ID.is_match(id)
        || !(hex(nonce, 16) || hex(nonce, 32))
        || (!req["permission"].is_null() && !matches!(mode, Some("auto" | "manual" | "turbo")))
    {
        return Err("Invalid approval".into());
    }
    let mut command = runner(base)?;
    command.args([string(&req["action"]), id, nonce]);
    if let Some(mode) = mode.filter(|_| req["action"] == "allow") {
        command.arg(mode);
    }
    if !command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(io_error)?
        .success()
    {
        return Err("Approval failed".into());
    }
    Ok(json!({"ok":true}))
}

fn error(message: &str) -> Reply<Value> {
    Ok(json!({"error":message}))
}

pub(super) fn action(base: &Path, req: &Value) -> Reply<Value> {
    let action = string(&req["action"]);
    if matches!(action, "allow" | "deny") {
        return decision(base, req);
    }
    let id = string(&req["id"]);
    let dir = job(base, id)?;
    let Some(_lock) = lock(&dir.join("run.lock"), true)? else {
        return error("작업이 실행 중입니다.");
    };
    let s = state::snapshot(base, id)?;
    if !truth(&s["finished"]) {
        return error("종료된 작업만 처리할 수 있습니다.");
    }
    let mut m = record(base, id)?;
    let version = m["version"].as_u64().ok_or("Invalid review version")?;
    if req["version"] != version {
        return error("상태가 변경됐습니다. 새로고침 후 다시 확인하세요.");
    }
    let next_version = version.checked_add(1).ok_or("Invalid review version")?;
    if !m["events"].is_array() {
        return Err("Invalid review events".into());
    }
    let mut event = json!({"action":action,"at":utc()});
    let mut child = None;
    match action {
        "approve" => {
            if truth(&m["approved_at"]) {
                return error("이미 승인한 작업입니다.");
            }
            m["approved_at"] = event["at"].clone();
            m["archived"] = json!(true);
        }
        "archive" | "restore" => m["archived"] = json!(action == "archive"),
        "revise" => {
            let requested = text(&req["text"]);
            let requested = requested.trim();
            if !(1..=1000).contains(&requested.chars().count())
                || requested.contains('\0')
                || SECRET.is_match(requested)
            {
                return error("민감정보를 제외한 수정사항을 1~1000자로 입력하세요.");
            }
            if string(&s["task"]).len() + requested.len() + 90 > 30_000 {
                return error("누적 요청 길이 한도를 초과했습니다.");
            }
            if let Some(child) = m["child"].as_str() {
                if !truth(&state::snapshot(base, child)?["finished"]) {
                    return error(
                        "이미 재작업이 진행 중이거나 중단되어 있습니다. 목록에서 확인하세요.",
                    );
                }
            }
            let new_id = format!(
                "dev-{}-{}",
                chrono::Utc::now().format("%Y%m%d-%H%M%S"),
                random(3)?
            );
            let next = revision_checkpoint(&s, id, &new_id, requested)?;
            let path = base.join("runs").join(&new_id);
            event["child"] = json!(new_id);
            m["child"] = json!(new_id);
            child = Some((new_id, path, next));
        }
        _ => return error("지원하지 않는 작업입니다."),
    }
    m["version"] = json!(next_version);
    m["events"]
        .as_array_mut()
        .ok_or("Invalid review events")?
        .push(event);
    let review_path = dir.join("human-review.json");
    if let Some((id, path, mut next)) = child {
        mkdir(&path)?;
        let setup = (|| {
            if truth(&next["refs_digest"]) {
                copy_references(&dir.join("refs"), &path.join("refs"))?;
            }
            if next["source_assets"]
                .as_object()
                .is_some_and(|a| !a.is_empty())
            {
                copy_references(&dir.join("assets"), &path.join("assets"))?;
            }
            atomic_json(&path.join("checkpoint.json"), &next)?;
            projects::register_child(base, &next, || atomic_json(&review_path, &m))
        })();
        if setup.is_err() {
            let _ = fs::remove_dir_all(&path);
        }
        setup?;
        if launch(base, &["resume", &id]).is_err() {
            let instance = if base.ends_with("lidrelay-local") {
                "lidrelay-local"
            } else {
                "lidrelay"
            };
            next["info"]["status"] = json!("failed");
            next["info"]["error"] = json!(format!("Unable to start worker; use {instance} resume"));
            atomic_json(&path.join("checkpoint.json"), &next)?;
            return error(&format!("실행 실패 · 실행 Mac에서 {instance} resume {id}"));
        }
        Ok(json!({"ok":true,"child":id}))
    } else {
        atomic_json(&review_path, &m)?;
        Ok(json!({"ok":true,"child":null}))
    }
}

fn copy_references(from: &Path, to: &Path) -> Reply<()> {
    directory(from)?;
    mkdir(to)?;
    for item in fs::read_dir(from).map_err(io_error)? {
        let item = item.map_err(io_error)?;
        let src = item.path();
        let dest = to.join(item.file_name());
        let kind = item.file_type().map_err(io_error)?;
        if kind.is_dir() {
            copy_references(&src, &dest)?;
        } else if kind.is_file() {
            use std::os::unix::fs::OpenOptionsExt;
            let mut input = regular(&src).map_err(io_error)?;
            let mut output = fs::OpenOptions::new()
                .create_new(true)
                .write(true)
                .mode(0o600)
                .open(dest)
                .map_err(io_error)?;
            io::copy(&mut input, &mut output).map_err(io_error)?;
        } else {
            return Err("Invalid reference path".into());
        }
    }
    Ok(())
}

fn revision_checkpoint(s: &Value, parent: &str, id: &str, requested: &str) -> Reply<Value> {
    let s = timeline::retained(s);
    let previous = s["task"].as_str().ok_or("Missing task")?;
    let task = format!(
        "{previous}\n\nUser revision request (apply to the supplied previous result):\n{requested}"
    );
    if task.len() > 30_000 {
        return Err("Revision length limit".into());
    }
    let mut next = Value::Object(fields(
        &s,
        &[
            "version",
            "profile",
            "model_policy",
            "original",
            "files",
            "kind",
            "document_formats",
            "slide_source",
            "slide_runs",
            "tool_evidence",
            "automatic",
            "deck_digest",
            "deck_runs",
            "web_root",
            "scopes",
            "project",
            "source_index",
            "source_assets",
            "supplement_digest",
            "slide_ref",
            "indexed_refs",
            "refs_digest",
            "auto_wait",
            "history",
        ],
    ));
    let mut feedback: Vec<_> = ruby_array(&s["feedback"]).into_iter().cloned().collect();
    let lower = string(&s["turn_text"]).to_lowercase();
    if ["앞으로", "다음부터", "항상", "선호", "always", "prefer"]
        .iter()
        .any(|word| lower.contains(word))
    {
        feedback.push(json!(clean(&s["turn_text"], 600)));
    }
    let mut unique = Vec::new();
    for note in feedback {
        if !unique.contains(&note) {
            unique.push(note);
        }
    }
    next["feedback"] = json!(&unique[unique.len().saturating_sub(5)..]);
    next["turn_text"] = json!(requested);
    next["parent_run"] = json!(parent);
    next["task"] = json!(task);
    next["next"] = json!(0);
    next["quota"] = json!({});
    next["verified_once"] = json!(false);
    next["finished"] = json!(false);
    let mut info = fields(
        &s["info"],
        &[
            "mode",
            "document_formats",
            "model_profile",
            "base_commit",
            "references",
        ],
    );
    if let Value::Object(data) = json!({"run_id":id,"started_utc":utc(),"stages":[],"status":"queued",
        "verification":"not run","parent_run":parent,"cycle":1,"cycles":[]})
    {
        info.extend(data);
    }
    next["info"] = Value::Object(info);
    let profile = string(&next["profile"]);
    let (limit, agent_limit) = match profile {
        "economy" => (2, 8),
        "balanced" => (3, 16),
        "deep" => (5, 26),
        _ => return Err("Invalid profile".into()),
    };
    next["info"]["max_cycles"] = json!(limit);
    let deliverables = outputs::requirements(requested)?;
    let mut agent = next["kind"] == "agent";
    if next["kind"] == "document" && truth(&deliverables["formats"]) {
        let formats = array(&deliverables["formats"]);
        if formats != [json!("pptx")] {
            let map = next.as_object_mut().ok_or("Invalid checkpoint")?;
            map.remove("slide_source");
            map.remove("slide_runs");
        }
        if outputs::separate(&deliverables) {
            next["previous_document"] = s["files"]["document.json"].clone();
            next["automatic"] = json!(true);
            agent = true;
        } else {
            next["document_formats"] = deliverables["formats"].clone();
            next["info"]["document_formats"] = deliverables["formats"].clone();
        }
    }
    if agent {
        let names = array(&deliverables["names"]).len() as u64;
        let count = if names > 0 {
            names
        } else {
            deliverables["count"].as_u64().unwrap_or(0)
        };
        let units = count + deliverables["questions"].as_u64().unwrap_or(0).div_ceil(10);
        next["deliverables"] = deliverables;
        next["kind"] = json!("agent");
        next["project"] = json!("자율 실행");
        next["files"] = json!({});
        next["original"] = json!({});
        next["next"] = json!(1);
        next["steps"] = json!([]);
        next["history"] = json!([]);
        next["info"]["mode"] = json!("agent");
        next["info"]["max_cycles"] =
            json!(agent_limit + if units > 1 { (units * 2).min(30) } else { 0 });
    }
    next["intent"] = json!({"goal":clean_str(requested,1000),"input":parent,
        "version":either(&next["refs_digest"],&next["info"]["base_commit"]),
        "scope":next["scopes"],"profile":next["profile"],"mode":next["kind"],
        "completion":if agent { "answer or confirmed tool result" } else {"review and artifact checks"},
        "check":either(&next["document_formats"],&json!(if truth(&next["web_root"]) { "web" } else { "supported isolated checks" }))});
    Ok(next)
}
