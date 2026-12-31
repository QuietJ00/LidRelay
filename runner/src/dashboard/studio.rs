use super::files::*;
use super::*;
use std::fs;
use std::process::Stdio;
use std::thread;
use std::time::Duration;

fn inbox_dir(base: &Path, root: &str) -> Reply<PathBuf> {
    if !RUN_ID.is_match(root) {
        return Err("잘못된 대화입니다.".into());
    }
    job(base, root).map_err(|_| PROJECT_ERROR.into())
}

fn read_rows(path: &Path) -> Reply<Vec<Value>> {
    match optional_json(path, json!([])).map_err(|_| PROJECT_ERROR)? {
        Value::Array(rows) => Ok(rows),
        _ => Err(PROJECT_ERROR.into()),
    }
}

/// A damaged list is shown as one failed entry. It must not hide every conversation.
pub(super) fn inbox(base: &Path, root: &str) -> Reply<Vec<Value>> {
    let path = inbox_dir(base, root)?.join("inbox.json");
    Ok(read_rows(&path).unwrap_or_else(|_| {
        vec![
            json!({"id":"damaged","text":"","mode":"after","state":"error",
            "error":"대기 요청 목록이 손상됐습니다. 이 항목을 취소한 뒤 요청을 다시 보내세요."}),
        ]
    }))
}

fn queue_lock(dir: &Path) -> Reply<fs::File> {
    lock(&dir.join("inbox.json.lock"), false)
        .map_err(|_| PROJECT_ERROR)?
        .ok_or(PROJECT_ERROR.into())
}

fn edit_queue<T>(dir: &Path, f: impl FnOnce(&mut Vec<Value>) -> Reply<T>) -> Reply<T> {
    let _lock = queue_lock(dir)?;
    let path = dir.join("inbox.json");
    if set_aside(&path)? {
        atomic_json(&path, &json!([])).map_err(|_| PROJECT_ERROR)?;
    }
    let mut rows = read_rows(&path)?;
    let before = rows.clone();
    let result = f(&mut rows)?;
    if before != rows {
        atomic_json(&path, &json!(rows)).map_err(|_| PROJECT_ERROR)?;
    }
    Ok(result)
}

fn remember(dir: &Path, requests: impl IntoIterator<Item = String>) -> Reply<()> {
    let requests: Vec<_> = requests.into_iter().filter(|id| !id.is_empty()).collect();
    if requests.is_empty() {
        return Ok(());
    }
    let path = dir.join("requests.json");
    let mut seen = read_rows(&path)?;
    for request in requests {
        if !seen.iter().any(|v| *v == request) {
            seen.push(json!(request));
        }
    }
    atomic_json(&path, &json!(seen)).map_err(|_| PROJECT_ERROR.into())
}

/// A restart or a crash ends the queue worker while requests still wait.
pub(super) fn revive(base: &Path, root: &str) {
    let Ok(dir) = inbox_dir(base, root) else {
        return;
    };
    let waiting = read_rows(&dir.join("inbox.json"))
        .is_ok_and(|rows| rows.first().is_some_and(|row| row["state"] != "error"));
    if waiting {
        let _ = wake(base, &dir, root);
    }
}

fn wake(base: &Path, dir: &Path, root: &str) -> Reply<()> {
    let Some(probe) = lock(&dir.join("inbox.json.worker"), true).map_err(|_| PROJECT_ERROR)? else {
        return Ok(());
    };
    drop(probe);
    // Re-enter the same dashboard selector the invoking runner used.
    let args: Vec<_> = std::env::args().skip(1).collect();
    let prefix: Vec<_> = args
        .iter()
        .position(|arg| arg == "projects")
        .filter(|&n| n <= 2)
        .map(|n| args[..n].iter().map(String::as_str).collect())
        .unwrap_or_else(|| vec!["dashboard"]);
    let mut command = prefix;
    command.extend(["projects", "--queue-worker", root]);
    review::launch(base, &command).map_err(|_| "실행 Mac 대기열을 시작하지 못했습니다.".into())
}

pub(super) fn manage_queue(base: &Path, req: &Value) -> Reply<Value> {
    let root = string(&req["thread"]);
    let _catalog = projects::catalog_lock(base)?;
    let db = projects::catalog(base)?;
    let thread = &db["threads"][root];
    if thread.is_null() {
        return Err("대화를 찾지 못했습니다.".into());
    }
    let request = text(&req["request"]);
    if !request.is_empty() && !hex(&request, 32) {
        return Err("요청 식별자를 확인하세요.".into());
    }
    let dir = inbox_dir(base, root)?;
    edit_queue(&dir, |rows| {
        if truth(&thread["trashed_at"]) {
            return Err("휴지통에서 대화를 복원하세요.".into());
        }
        if req["action"] == "cancel" {
            if req["item"] == "damaged" {
                return Ok(json!({"ok":true}));
            }
            let index = rows
                .iter()
                .position(|row| row["id"] == req["item"] && row["state"] != "sending")
                .ok_or("이미 처리된 요청입니다.")?;
            remember(&dir, [text(&rows[index]["request"])])?;
            rows.remove(index);
        } else {
            if !request.is_empty()
                && (rows.iter().any(|row| row["request"] == request)
                    || read_rows(&dir.join("requests.json"))?
                        .iter()
                        .any(|v| *v == request))
            {
                return Ok(json!({"ok":true,"duplicate":true}));
            }
            let id = projects::members(&db, root)
                .next_back()
                .filter(|id| req["parent"] == *id)
                .ok_or("대화를 새로고침해 주세요.")?;
            let text = req["text"].as_str().ok_or(PROJECT_ERROR)?.trim();
            let mode = string(&req["mode"]);
            let profile = string(&req["profile"]);
            if !(1..=12_000).contains(&text.len())
                || SECRET.is_match(text)
                || text.starts_with('-')
                || text.contains('\0')
            {
                return Err(
                    "추가 요청은 1~12000바이트로 입력하세요. 인증정보는 제외하세요.".into(),
                );
            }
            if rows.len() >= 12 {
                return Err("대기열은 12개까지입니다.".into());
            }
            if rows.iter().any(|row| row["state"] == "error") {
                return Err("이전 요청의 접수 상태를 먼저 확인하세요.".into());
            }
            if mode == "steer" {
                let snapshot = state::snapshot(base, id).map_err(|_| PROJECT_ERROR)?;
                let size: usize = rows
                    .iter()
                    .filter(|row| row["mode"] == "steer")
                    .chain(array(&snapshot["steering"]))
                    .map(|row| string(&row["text"]).len())
                    .sum();
                if size + text.len() > 24_000 {
                    return Err(
                        "추가 지시 합계가 24KB를 넘습니다. 완료 후 실행을 선택하세요.".into(),
                    );
                }
            }
            if !matches!(mode, "steer" | "after")
                || !matches!(profile, "smart" | "economy" | "balanced" | "deep")
            {
                return Err("전송 방식을 확인하세요.".into());
            }
            if request.is_empty()
                && rows
                    .iter()
                    .any(|row| row["text"] == text && row["mode"] == mode)
            {
                return Err("중복된 대기 요청입니다.".into());
            }
            let mut row = json!({"id":random(8).map_err(|_| PROJECT_ERROR)?,"text":text,"mode":mode,
                "parent":id,"state":"waiting","profile":profile,"resume":req["resume"]=="1"});
            if req["action"] == "enqueueSolo" || !req["solo"].is_null() {
                let raw = req["solo"].as_str().ok_or(PROJECT_ERROR)?;
                let solo: Value = serde_json::from_str(raw).map_err(|_| PROJECT_ERROR)?;
                crate::settings::models::solo_policy(&solo)?;
                if mode == "steer" && state::snapshot(base, id)?["model_policy"]["solo"] != solo {
                    return Err("실행 중에는 담당 AI를 변경할 수 없습니다.".into());
                }
                row["solo"] = solo;
            }
            if !request.is_empty() {
                row["request"] = json!(request);
            }
            rows.push(row);
        }
        if !rows.is_empty() {
            wake(base, &dir, root)?;
        }
        Ok(json!({"ok":true}))
    })
}

pub(super) fn worker(base: &Path, root: &str) -> Reply<()> {
    let dir = inbox_dir(base, root)?;
    let Some(worker) = lock(&dir.join("inbox.json.worker"), true)? else {
        return Ok(());
    };
    let mut worker = Some(worker);
    loop {
        let outcome = dispatch_next(base, root, &dir);
        let stop = edit_queue(&dir, |rows| {
            if let Err(error) = &outcome {
                for row in rows.iter_mut().filter(|row| row["state"] != "error") {
                    row["state"] = json!("error");
                    row["error"] = json!(error);
                }
            }
            let stop = rows.first().is_none_or(|row| row["state"] == "error");
            // Release only after persisting changes, while still holding the
            // inbox lock, so enqueue cannot miss a worker exit.
            if stop {
                atomic_json(&dir.join("inbox.json"), &json!(rows))?;
                drop(worker.take());
            }
            Ok(stop)
        })?;
        if stop {
            return Ok(());
        }
        thread::sleep(Duration::from_secs(4));
    }
}

fn dispatch_next(base: &Path, root: &str, dir: &Path) -> Reply<()> {
    let has_work = {
        let _lock = queue_lock(dir)?;
        !read_rows(&dir.join("inbox.json"))?.is_empty()
    };
    if !has_work {
        return Ok(());
    }
    let db = projects::catalog(base)?;
    if truth(&db["threads"][root]["trashed_at"]) {
        return Err("휴지통에서 대화를 복원하세요.".into());
    }
    let parent = projects::members(&db, root)
        .next_back()
        .ok_or("이전 작업을 확인하세요.")?;
    let s = state::snapshot(base, parent).map_err(|_| "이전 작업을 확인하세요.")?;
    if !truth(&s["finished"]) {
        return Ok(());
    }
    if matches!(
        state::status(&s),
        "needs_user" | "failed" | "interrupted" | "awaiting_action" | "agent_denied"
    ) {
        return Err("이전 작업을 확인한 뒤 대기 요청을 복사하여 다시 제출하세요.".into());
    }
    let now = chrono::Utc::now().format("%Y%m%d-%H%M%S").to_string();
    if parent.get(4..19).ok_or(PROJECT_ERROR)? >= now.as_str() {
        return Ok(());
    }
    let Some(parent_lock) = lock(&job(base, parent)?.join("run.lock"), true)? else {
        return Ok(());
    };
    drop(parent_lock);
    let row = edit_queue(dir, |rows| {
        let consumed = array(&s["steering"]);
        let already_used = |row: &Value| consumed.iter().any(|old| old["id"] == row["id"]);
        remember(
            dir,
            rows.iter()
                .filter(|row| already_used(row))
                .map(|row| text(&row["request"])),
        )?;
        rows.retain(|row| !already_used(row));
        let Some(row) = rows.first_mut() else {
            return Ok(None);
        };
        if row["state"] == "error" {
            return Ok(None);
        }
        if row["state"] == "sending" {
            // A crashed worker may have registered the request. Only consult
            // the journal in this case, never retry an uncertain submission.
            return Ok(Some((row.clone(), false)));
        }
        if row["state"] != "waiting" {
            return Err("접수 상태를 확인하세요.".into());
        }
        row["state"] = json!("sending");
        Ok(Some((row.clone(), true)))
    })?;
    let Some((row, send)) = row else {
        return Ok(());
    };
    let result = submit(
        base,
        parent,
        string(&db["threads"][root]["folder"]),
        &row,
        send,
    );
    edit_queue(dir, |rows| {
        if let Some(index) = rows.iter().position(|old| old["id"] == row["id"]) {
            match result {
                Ok(_) => {
                    remember(dir, [text(&row["request"])])?;
                    rows.remove(index);
                }
                Err(error) => {
                    rows[index]["state"] = json!("error");
                    rows[index]["error"] = json!(clean_str(&error, 160));
                }
            }
        }
        Ok(())
    })
}

fn python_json(value: &Value) -> String {
    match value {
        Value::Object(object) => format!(
            "{{{}}}",
            object
                .iter()
                .map(|(k, v)| format!("{}: {}", python_json(&json!(k)), python_json(v)))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        Value::Array(list) => format!(
            "[{}]",
            list.iter().map(python_json).collect::<Vec<_>>().join(", ")
        ),
        Value::String(_) => {
            let mut output = String::new();
            for ch in value.to_string().chars() {
                if ch.is_ascii() && ch != '\u{7f}' {
                    output.push(ch);
                } else {
                    for unit in ch.encode_utf16(&mut [0; 2]) {
                        output.push_str(&format!("\\u{unit:04x}"));
                    }
                }
            }
            output
        }
        _ => value.to_string(),
    }
}

pub(super) fn submit(
    base: &Path,
    parent: &str,
    folder: &str,
    row: &Value,
    send: bool,
) -> Reply<String> {
    let request = string(&row["request"]);
    let message = "접수 상태를 확인하세요.";
    if !request.is_empty() && !hex(request, 32) {
        return Err(message.into());
    }
    let task = string(&row["text"]);
    let (profile, reason) = match string(&row["profile"]) {
        "smart" => {
            let lower = task.to_lowercase();
            let complex = [
                "보안",
                "마이그레이션",
                "리팩토링",
                "아키텍처",
                "전수",
                "인증",
                "security",
                "refactor",
                "migration",
                "architecture",
            ]
            .iter()
            .any(|s| lower.contains(s))
                || task.chars().count() > 500;
            let small = [
                "오탈자",
                "맞춤법",
                "정렬",
                "여백",
                "번역",
                "typo",
                "spelling",
                "padding",
                "translate",
            ]
            .iter()
            .any(|s| lower.contains(s));
            if complex {
                ("deep", "complex")
            } else if small && task.chars().count() < 100 {
                ("economy", "short")
            } else {
                ("balanced", "normal")
            }
        }
        profile @ ("economy" | "balanced" | "deep") => (profile, ""),
        _ => return Err(message.into()),
    };
    if task.is_empty()
        || task.len() > 12_000
        || task.starts_with('-')
        || SECRET.is_match(task)
        || task.contains('\0')
    {
        return Err(message.into());
    }
    let mut receipt = None;
    let auto_resume = row["resume"] == true;
    if !request.is_empty() {
        let receipts = base.join("receipts");
        check_or_create_dir(&receipts, true)?;
        let journal_lock =
            lock(&receipts.join(format!("{request}.lock")), false)?.ok_or(message)?;
        let path = receipts.join(request);
        let marker = receipts.join(format!("{request}.run"));
        let mut packet = json!({"requestID":request,"text":task,"profile":row["profile"],"format":"auto",
            "autoResume":auto_resume,"files":[],"preview":false,"folderID":folder,"parentID":parent});
        if !row["solo"].is_null() {
            packet["solo"] = row["solo"].clone();
        }
        let digest = sha(python_json(&packet));
        let old = optional_json(&path, Value::Null)?;
        if !old.is_null() && old["digest"] != digest && send {
            return Err("기존 요청과 입력이 다릅니다. 새 요청으로 보내세요.".into());
        }
        if RUN_ID.is_match(string(&old["id"])) {
            return Ok(text(&old["id"]));
        }
        if let Some(file) = optional_file(&marker)? {
            let raw = read_limit(file, 128)?;
            if let Ok(id) = std::str::from_utf8(&raw) {
                let id = id.trim();
                if state::snapshot(base, id).is_ok() {
                    atomic_json(
                        &path,
                        &json!({"id":id,"state":"accepted","digest":digest,
                        "message":"접수 기록을 복구했습니다. 실행 상태를 확인하세요."}),
                    )?;
                    return Ok(id.into());
                }
            }
            return Err(message.into());
        }
        if !send || !old.is_null() {
            return Err(message.into());
        }
        atomic_json(
            &path,
            &json!({"state":"pending","digest":digest,"message":"접수 확인 중입니다. 작업 목록을 확인하세요."}),
        )?;
        receipt = Some((journal_lock, path, marker, digest));
    } else if !send {
        return Err(message.into());
    }

    // Queue entries have no new attachments. Submit the same empty reference
    // packet that the Python intake would produce directly to the Rust runner.
    let body = json!({"version":1,"agent":true,"automatic":true,"project":"Agent","new":false,
        "request":task,"profile":profile,"auto_resume":auto_resume,"max_wait":null,"verify_web":false,
        "scopes":[],"items":[],"images":[],"omitted":0,"attachment_notes":[]}).to_string();
    let mut options = if reason.is_empty() {
        json!({})
    } else {
        json!({"reason":reason})
    };
    if !row["solo"].is_null() {
        options["solo"] = row["solo"].clone();
    }
    let mut command = review::runner(base)?;
    command
        .arg("receive")
        .env("LR_WORK_OPTIONS", options.to_string())
        .env("LIDRELAY_PERMISSION", "manual")
        .env("LIDRELAY_FOLDER", folder)
        .env("LIDRELAY_PARENT", parent)
        .env_remove("LIDRELAY_SOURCE")
        .env_remove("LIDRELAY_ARTIFACT")
        .env_remove("LIDRELAY_RECEIPT");
    if receipt.is_some() {
        command.env("LIDRELAY_RECEIPT", request);
    }
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(io_error)?;
    let input = child
        .stdin
        .take()
        .ok_or(message)?
        .write_all(format!("{}\n{body}", sha(&body)).as_bytes());
    let output = child.wait_with_output().map_err(io_error)?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let id = stdout.lines().find_map(|line| {
        line.strip_prefix("RUN_ID ")
            .filter(|id| RUN_ID.is_match(id))
    });
    if let Some(id) = id {
        if let Some((_guard, path, _, digest)) = receipt {
            atomic_json(
                &path,
                &json!({"id":id,"state":"accepted","digest":digest,"message":if output.status.success() {
                "작업이 등록됐습니다."
            } else { "접수 후 실행 대기 중입니다. 작업 상태를 확인하세요." }}),
            )?;
        }
        Ok(id.into())
    } else {
        if let Some((_guard, path, marker, _)) = receipt {
            if optional_file(&marker)?.is_none() && !output.status.success() {
                let _ = fs::remove_file(path);
            }
        }
        input.map_err(io_error)?;
        let stderr = String::from_utf8_lossy(&output.stderr);
        Err(stderr
            .lines()
            .last()
            .filter(|line| !line.is_empty())
            .map(|line| clean_str(line, 160))
            .unwrap_or_else(|| message.into()))
    }
}
