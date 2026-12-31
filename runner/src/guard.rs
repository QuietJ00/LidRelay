//! Approval and execution boundary for a single LidRelay run.
//!
//! The worker owns run.lock for its checkpoint. Each guard operation also
//! serializes its own transition so callers cannot race an approval or replay
//! a stale copy of the state.
macro_rules! rx {
    ($pattern:literal) => {{
        static RE: std::sync::LazyLock<regex::Regex> =
            std::sync::LazyLock::new(|| regex::Regex::new($pattern).expect("guard pattern"));
        &*RE
    }};
}

pub(crate) mod android;
mod external;
mod files;
mod install;
mod policy;
mod process;
mod resource;
mod shell;

use self::external::{
    catalog, check_description, extension_request, external_request, impact, mutating,
};
use self::files::{
    checkpoint, compact, error, exists, hex, job, json_at, lock, marker, member, nonce,
    ruby_pretty, run_id, sha, snapshot, state_job, utc,
};
use self::policy::{clean_note, sanitized_failure, secret};
use self::process::{launch, Control, Failure};
use serde_json::{json, Value};
use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

pub use self::install::{install, request_install};
use self::policy::failure_key;
#[cfg(test)]
use self::policy::verification_state;

/// A short reason for the job record. Lines with private text are left out.
pub(crate) fn cause(text: &str) -> String {
    clean_note(&sanitized_failure(text), 300)
}

fn truth(value: &Value) -> bool {
    !matches!(value, Value::Null | Value::Bool(false))
}

fn remove(obj: &mut Value, key: &str) -> Value {
    obj.as_object_mut()
        .and_then(|o| o.remove(key))
        .unwrap_or(Value::Null)
}

fn includes(value: &Value, member: &str) -> bool {
    value
        .as_array()
        .is_some_and(|values| values.iter().any(|v| v == member))
}

fn push(state: &mut Value, key: &str, item: Value) -> Result<(), String> {
    if state[key].is_null() {
        state[key] = json!([]);
    }
    state[key]
        .as_array_mut()
        .ok_or("잘못된 체크포인트 배열입니다.")?
        .push(item);
    Ok(())
}

fn guard_lock(job: &Path) -> Result<File, String> {
    lock(&job.join("guard.lock"), "실행 중인 작업입니다.")
}

fn finish(state: &mut Value, status: &str, reason: &str) {
    state["finished"] = json!(true);
    state["info"]["status"] = json!(status);
    state["info"]["agent_summary"] = json!(reason);
    state["info"]["finished_utc"] = json!(utc());
}

fn web_time() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn valid_web_time(value: &Value) -> bool {
    value.as_u64().is_some_and(|at| {
        at > 0
            && web_time()
                .checked_sub(at)
                .is_some_and(|elapsed| elapsed <= 300)
    })
}

fn pending(request: &Value, message: &str, bytes: usize) -> Result<Value, String> {
    let serialized = request.to_string();
    let description = ruby_pretty(&serialized);
    check_description(&description)?;
    let mut prompt = json!({
        "action": request, "digest": sha(&serialized), "description": description,
        "impact": message, "nonce": nonce(bytes)?,
    });
    if request["tool"] == "browser" && mutating(request) {
        prompt["web_created"] = json!(web_time());
    }
    Ok(prompt)
}

fn check_disk_fence(job: &Path, state: &Value) -> Result<(), String> {
    if let Some((disk, _)) = snapshot(job)? {
        let changed = [
            "pending",
            "active_command",
            "inflight",
            "installing_items",
            "authorized_digest",
            "install_grant",
        ]
        .into_iter()
        .any(|key| truth(&disk[key]) && disk[key] != state[key]);
        let stale_steps = disk["steps"].as_array().is_some_and(|committed| {
            !committed.is_empty()
                && !state["steps"]
                    .as_array()
                    .is_some_and(|steps| steps.starts_with(committed))
        });
        if changed || stale_steps || (truth(&disk["finished"]) && !truth(&state["finished"])) {
            return Err("작업 상태가 변경됐습니다.".into());
        }
    }
    Ok(())
}

fn verify_authorized(job: &Path, state: &Value, request: &Value) -> Result<bool, String> {
    let digest = state["authorized_digest"].as_str();
    if !hex(digest, 64) || (truth(&state["authorized"]) && state["authorized"] != *request) {
        return Ok(false);
    }
    let digest = digest.unwrap_or_default();
    let sorted = sha(request.to_string());
    let Some((disk, raw)) = snapshot(job)? else {
        return Ok(digest == sorted);
    };
    if disk["authorized_digest"] != digest
        || (truth(&disk["authorized"]) && disk["authorized"] != *request)
    {
        return Ok(false);
    }
    if digest == sorted {
        return Ok(true);
    }
    // A previously queued Ruby approval used the checkpoint's original key order.
    Ok(disk["authorized"] == *request
        && member(&raw, "authorized").is_some_and(|entry| sha(compact(entry)) == digest))
}

fn normalized_mode(base: &Path, state: &Value) -> &'static str {
    let grant = &state["permission"];
    let run = grant["run"].as_str().unwrap_or_default();
    let id = grant["id"].as_str();
    if grant["run"] != state["info"]["run_id"]
        || !run_id(run)
        || !hex(id, 24)
        || exists(
            &base
                .join("runs")
                .join(run)
                .join(format!("revoked-{}", id.unwrap_or_default())),
        )
    {
        return "manual";
    }
    match grant["mode"].as_str() {
        Some("auto") => "auto",
        Some("turbo") => "turbo",
        _ => "manual",
    }
}

fn set_mode(state: &mut Value, mode: &str, approved: &Value) -> Result<(), String> {
    if !matches!(mode, "manual" | "auto" | "turbo") {
        return Err("잘못된 권한 모드입니다.".into());
    }
    let mut grant = json!({"id": nonce(12)?, "run": state["info"]["run_id"], "mode": mode});
    if mode == "auto" {
        let source = if truth(&state["turn_text"]) {
            state["turn_text"].as_str().unwrap_or_default()
        } else if truth(&state["parent_run"]) {
            ""
        } else {
            state["task"].as_str().unwrap_or_default()
        };
        let mut urls: Vec<&str> = rx!(r#"https://[^\s<>"'`]+"#)
            .find_iter(source)
            .take(64)
            .map(|m| m.as_str().trim_end_matches([')', ',', '.', ']']))
            .collect();
        let mut repos: Vec<String> = urls
            .iter()
            .filter_map(|u| {
                rx!(r"(?i)\Ahttps://github\.com/([A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+)(?:[/?#]|\z)")
                    .captures(u)
                    .map(|capture| capture[1].to_owned())
            })
            .collect();
        if !mutating(approved) {
            match approved["tool"].as_str() {
                Some("web") => {
                    if let Some(url) = approved["url"].as_str() {
                        urls.push(url);
                    }
                }
                Some("github") => {
                    let path = approved["path"].as_str().unwrap_or_default();
                    if let Some(repo) = path.strip_prefix("repos/") {
                        repos.push(repo.split('/').take(2).collect::<Vec<_>>().join("/"));
                    }
                }
                _ => {}
            }
        }
        let mut unique_repos = Vec::new();
        for repo in repos {
            let lower = repo.to_ascii_lowercase();
            let repo = lower.strip_suffix(".git").unwrap_or(&lower).to_owned();
            if !unique_repos.contains(&repo) {
                unique_repos.push(repo);
            }
        }
        let mut unique_urls = Vec::new();
        for url in urls {
            if !unique_urls.contains(&url) {
                unique_urls.push(url);
            }
        }
        grant["repos"] = json!(unique_repos);
        grant["urls"] = json!(unique_urls);
    }
    state["permission"] = grant;
    Ok(())
}

/// Built-in web search has no address to approve. Allow it when the user turned approvals off, or
/// chose automatic approval and asked for current or outside information.
pub(crate) fn may_search(base: &Path, state: &Value) -> bool {
    let task = state["turn_text"]
        .as_str()
        .or_else(|| state["task"].as_str())
        .unwrap_or_default();
    match normalized_mode(base, state) {
        "turbo" => true,
        "auto" => rx!(r"(?i)/research\b|검색|최신|찾아|조사|출처|자료\s*수집|\b(?:search|look up|latest|current|sources?|research)\b").is_match(task),
        _ => false,
    }
}

fn automatic(base: &Path, state: &Value, request: &Value) -> Option<&'static str> {
    let mode = normalized_mode(base, state);
    let tool = request["tool"].as_str();
    if !matches!(tool, Some("web" | "github" | "browser")) || mode == "manual" {
        return None;
    }
    if tool == Some("browser") && mutating(request) {
        return None;
    }
    if mode == "turbo" || (tool == Some("browser") && request.get("file").is_some()) {
        return Some(mode);
    }
    if mutating(request) {
        return None;
    }
    let grant = &state["permission"];
    match tool {
        Some("web") => request["url"]
            .as_str()
            .filter(|url| includes(&grant["urls"], url))
            .map(|_| mode),
        Some("github") => {
            let path = request["path"].as_str()?;
            // The parameters only choose a page or a version in the same repository.
            let path = path.split('?').next().unwrap_or_default();
            let repo = rx!(r"\Arepos/([A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+)(?:/(?:contents(?:/[A-Za-z0-9_.-]+)*|git/(?:trees|blobs|commits)/[A-Za-z0-9_.-]+|readme|branches(?:/[A-Za-z0-9_.-]+)?|commits(?:/[A-Za-z0-9_.-]+)?|languages|tags))?\z").captures(path)?;
            includes(&grant["repos"], &repo[1].to_ascii_lowercase()).then_some(mode)
        }
        _ => None,
    }
}

fn decision(
    base: &Path,
    id: &str,
    code: &str,
    answer: &str,
    mode: Option<&str>,
    start: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    let job = job(base, id)?;
    let is_install;
    let approved;
    let continues;
    {
        let _lock = lock(&job.join("run.lock"), "실행 중인 작업입니다.")?;
        let _guard = guard_lock(&job)?;
        let (mut state, _) = snapshot(&job)?.ok_or("체크포인트를 찾지 못했습니다.")?;
        let pending = state["pending"].clone();
        approved = pending["action"].clone();
        is_install = approved["tool"] == "homebrew" || approved["tool"] == "android";
        // A code job with one owner can finish without the declined request.
        let owned = state["kind"] == "run" && state["flow"] == 2 && !is_install;
        // Declining only the APK build must not discard the code that was written before it.
        let written = approved["tool"] == "android"
            && [
                &state["files"],
                &state["last_pass"]["files"],
                &state["best_checked"]["files"],
            ]
            .iter()
            .any(|files| files.is_object() && **files != state["original"]);
        continues = (owned || written) && answer == "deny";
        if truth(&state["finished"])
            || (state["kind"] != "agent" && !is_install && !owned)
            || truth(&state["authorized"])
            || truth(&state["authorized_digest"])
            || truth(&state["inflight"])
            || truth(&state["active_command"])
            || truth(&state["installing_items"])
            || !approved.is_object()
            || !hex(Some(code), if is_install { 32 } else { 16 })
            || pending["nonce"] != code
            || !matches!(answer, "allow" | "deny")
        {
            return Err("만료된 승인 요청입니다.".into());
        }
        let sorted_digest = sha(approved.to_string());
        let audit_digest = if answer == "allow" {
            if approved["tool"] == "download" && mode.is_some() {
                return Err("다운로드는 매번 승인이 필요합니다.".into());
            }
            if is_install && mode.is_some() {
                return Err("설치는 매번 승인이 필요합니다.".into());
            }
            let description = pending["description"]
                .as_str()
                .ok_or("변경된 요청입니다.")?;
            check_description(description)?;
            let ordered = compact(description);
            if serde_json::from_str::<Value>(&ordered).as_ref().ok() != Some(&approved)
                || ruby_pretty(&ordered) != description
            {
                return Err("변경된 요청입니다.".into());
            }
            let described_digest = sha(&ordered);
            if pending
                .get("digest")
                .is_some_and(|v| v != &described_digest)
            {
                return Err("변경된 요청입니다.".into());
            }
            if !is_install {
                let expected = match approved["tool"].as_str() {
                    Some("github" | "web" | "download") => external_request(&approved),
                    Some("browser" | "mcp") => extension_request(base, &mut state, &approved, &job),
                    Some("shell") => validate_shell(&approved).map(|_| approved.clone()),
                    _ => Err("허용되지 않은 요청입니다.".into()),
                }?;
                if approved["tool"] == "browser" && mutating(&expected) {
                    // Older clients classified clicks as GET. Reissue only if
                    // the method is the sole change; never silently rebind files.
                    let mut canonical = approved.clone();
                    canonical["method"] = expected["method"].clone();
                    if canonical == expected
                        && (approved != expected || !valid_web_time(&pending["web_created"]))
                    {
                        state["pending"] = self::pending(&expected, impact(&expected), 8)?;
                        checkpoint(&job, &mut state)?;
                        return Err(
                            "승인 시간이 지나 새 요청을 만들었습니다. 다시 확인하세요.".into()
                        );
                    }
                }
                if approved != expected {
                    return Err("변경된 요청입니다.".into());
                }
            }
            let db = catalog(base)?;
            if db["runs"][id]
                .as_str()
                .is_some_and(|root| truth(&db["threads"][root]["trashed_at"]))
            {
                return Err("휴지통에서 대화를 복원하세요.".into());
            }
            if let Some(mode) = mode {
                set_mode(&mut state, mode, &approved)?;
            }
            if is_install {
                // This approval starts a new attempt. An earlier install's
                // stop token must not cancel the newly approved attempt.
                remove(&mut state, "attempt_id");
                state["install_grant"] = json!({"nonce": code, "digest": sorted_digest});
            }
            state["authorized_digest"] = json!(sorted_digest);
            described_digest
        } else {
            pending["digest"]
                .as_str()
                .filter(|v| hex(Some(v), 64))
                .unwrap_or(&sorted_digest)
                .to_owned()
        };
        let permission_mode = normalized_mode(base, &state);
        push(
            &mut state,
            "decisions",
            json!({
                "digest": audit_digest, "decision": answer, "mode": permission_mode, "at": utc(),
            }),
        )?;
        remove(&mut state, "pending");
        if continues {
            push(&mut state, "declined", approved["tool"].clone())?;
            state["info"]["status"] = json!("queued");
        } else if answer == "deny" {
            let reason = if approved["tool"] == "android" && approved["mode"] != "install" {
                "APK 빌드를 거절했습니다."
            } else if is_install {
                "개발 도구 설치를 거절했습니다."
            } else {
                "사용자가 외부 요청을 거절했습니다."
            };
            finish(&mut state, "agent_denied", reason);
        } else {
            state["authorized"] = approved.clone();
            state["info"]["status"] = json!("queued");
        }
        checkpoint(&job, &mut state)?;
    }
    if (answer == "allow" || continues) && start().is_err() {
        if is_install {
            let _lock = lock(&job.join("run.lock"), "실행 중인 작업입니다.")?;
            let _guard = guard_lock(&job)?;
            if let Some((mut state, _)) = snapshot(&job)? {
                if state["authorized"] == approved && state["info"]["status"] == "queued" {
                    install::clear_grant(&mut state);
                    if approved["tool"] == "android" {
                        android::ask(&mut state, &approved)?;
                    } else {
                        install::request(
                            &mut state,
                            approved["packages"].clone(),
                            "설치 확인 실패 · 실행기를 시작할 수 없습니다.",
                            approved["upgrades"].clone(),
                        )?;
                    }
                    checkpoint(&job, &mut state)?;
                }
            }
        }
        let instance = base
            .file_name()
            .and_then(|v| v.to_str())
            .unwrap_or("lidrelay");
        return Err(format!("{instance} resume {id}"));
    }
    Ok(())
}

fn interrupt(state: &mut Value) {
    state["info"]["status"] = json!("interrupted");
    state["info"]["finished_utc"] = json!(utc());
    state["info"]["agent_summary"] = json!("작업을 중지했습니다.");
    remove(&mut state["info"], "wake_at");
    remove(state, "auto_wait");
    if let Some(rows) = state["info"]["stages"].as_array_mut() {
        for row in rows.iter_mut().filter(|r| r["status"] == "running") {
            row["status"] = json!("interrupted");
        }
    }
    if matches!(
        state["collaboration"]["status"].as_str(),
        Some("planning" | "analyzing")
    ) {
        state["collaboration"]["status"] = json!("fallback");
    }
    if truth(&state["inflight"])
        && !mutating(&state["inflight"])
        && state["inflight"]["tool"] != "mcp"
    {
        // A lookup changed nothing, so the job can simply ask again.
        remove(state, "inflight");
        remove(state, "agent_dispatch");
    } else if truth(&state["inflight"]) {
        finish(
            state,
            "needs_user",
            "외부 요청 결과를 확인하세요. 자동으로 다시 보내지 않습니다.",
        );
    } else if truth(&state["authorized"]) || truth(&state["authorized_digest"]) {
        install::clear_grant(state);
        finish(
            state,
            "needs_user",
            "승인한 요청을 실행하기 전에 중지했습니다.",
        );
    }
}

fn stop_requested(job: &Path, state: &mut Value) -> Result<bool, String> {
    if Control::new(job, state).stopped() {
        interrupt(state);
        checkpoint(job, state)?;
        return Ok(true);
    }
    Ok(false)
}

fn yield_to_steering(base: &Path, job_dir: &Path, state: &mut Value) -> Result<bool, String> {
    let id = state["info"]["run_id"].as_str().ok_or("작업 ID 오류")?;
    let db = catalog(base)?;
    let Some(root) = db["runs"][id].as_str() else {
        return Ok(false);
    };
    if truth(&db["threads"][root]["trashed_at"]) {
        return Err("휴지통에서 대화를 복원하세요.".into());
    }
    let inbox = job(base, root)?.join("inbox.json");
    if !exists(&inbox) {
        return Ok(false);
    }
    let rows = json_at(&inbox, 1024 * 1024)?;
    let rows = rows.as_array().ok_or("대기열 설정을 확인하세요.")?;
    if rows
        .iter()
        .any(|r| r["parent"] == id && r["state"] == "waiting" && r["mode"] == "steer")
    {
        push(
            state,
            "steps",
            json!({"tool": "steer", "summary": "User redirected the task before execution."}),
        )?;
        checkpoint(job_dir, state)?;
        return Ok(true);
    }
    Ok(false)
}

fn validate_shell(action: &Value) -> Result<&str, String> {
    action["command"]
        .as_str()
        .filter(|cmd| !cmd.is_empty() && cmd.len() <= 40_000 && !cmd.contains('\0') && !secret(cmd))
        .ok_or_else(|| "명령 길이나 민감정보를 확인하세요.".into())
}

fn previous_step(state: &Value) -> &Value {
    state["steps"]
        .as_array()
        .and_then(|steps| steps.last())
        .unwrap_or(&Value::Null)
}

fn duplicate(state: &Value, request: &Value) -> bool {
    mutating(request)
        && state["steps"].as_array().is_some_and(|steps| {
            steps
                .iter()
                .any(|step| step["request"] == *request && step["result"]["exit"] == 0)
        })
}

fn record_result(state: &mut Value, mut step: Value, result: &mut Value) -> Result<(), String> {
    let exit = result["exit"]
        .as_i64()
        .ok_or("도구 실행 결과를 확인할 수 없습니다.")?;
    let explained = truth(&result["explained"]);
    remove(result, "explained");
    let last = previous_step(state);
    if exit == 0 {
        remove(state, "repair");
        remove(state, "changed_strategy");
    } else {
        let tool = step["tool"].as_str().unwrap_or_default();
        let output = result["output"].as_str().unwrap_or_default();
        // The runner wrote this text itself. It is no program output with unknown content.
        let diagnostic = if explained {
            clean_note(output, 400)
        } else {
            sanitized_failure(output)
        };
        let verification = json!(format!("failed: {tool} exit {exit}"));
        let key =
            failure_key(&verification, &json!(diagnostic)).expect("failed verification has a key");
        // Another page or another repository is a new attempt, not the same error again.
        let same =
            last["failure_key"] == key && (tool == "shell" || last["request"] == step["request"]);
        let repeated = same && (!diagnostic.is_empty() || last["command"] == step["command"]);
        result["output"] = if diagnostic.is_empty() {
            json!(format!("exit {exit} · 표시할 수 있는 오류 줄이 없습니다. Print the cause as a short line with relative paths."))
        } else {
            json!(diagnostic)
        };
        step["failure_key"] = json!(key);
        state["repair"] = json!([clean_note(&diagnostic, 1800)]);
        if same && !truth(&state["changed_strategy"]) {
            state["changed_strategy"] = json!(true);
            push(
                state,
                "repair",
                json!("Switch tools or algorithm now. Repeating this operation is forbidden."),
            )?;
        } else if repeated {
            state["info"]["verification"] = json!("failed: repeated tool error");
            finish(
                state,
                "tests_failed",
                "같은 도구 오류가 반복되어 실행을 중단했습니다.",
            );
        }
    }
    step["result"] = result.clone();
    push(state, "steps", step)
}

fn shell_step(
    base: &Path,
    job: &Path,
    state: &mut Value,
    command: &str,
    mut step: Value,
    seconds: Option<u64>,
) -> Result<Value, String> {
    let cleaned = clean_note(command, 1800);
    let last = previous_step(state);
    if truth(&state["changed_strategy"])
        && truth(&last["failure_key"])
        && last["command"] == cleaned
    {
        state["info"]["verification"] = json!("failed: repeated tool error");
        finish(
            state,
            "tests_failed",
            "반복 실패한 명령을 다시 실행하지 않고 중단했습니다.",
        );
        checkpoint(job, state)?;
        return Err("반복 실패한 명령을 다시 실행하지 않고 중단했습니다.".into());
    }
    let work = shell::ensure_workspace(job)?;
    let before = shell::outputs(&work);
    step["command"] = json!(cleaned);
    state["info"]["phase"] = json!("격리 명령 실행");
    state["active_command"] = json!(sha(command));
    checkpoint(job, state)?;
    let result = shell::run(
        base,
        job,
        Control::new(job, state),
        command,
        &state["tool_roots"],
        seconds,
    );
    if matches!(result, Err(Failure::Stopped)) {
        remove(state, "active_command");
        state["unknown_authorship"] = json!(true);
        step["error"] =
            json!("Stopped by user. Inspect the workspace for partial writes before continuing.");
        push(state, "steps", step)?;
        interrupt(state);
        checkpoint(job, state)?;
        return Err(Failure::Stopped.to_string());
    }
    let mut result = result.map_err(error)?;
    remove(state, "active_command");
    let after = shell::outputs(&work);
    let provider = state["answer_provider"].clone();
    if let (Some(before), Some(after)) = (&before, &after) {
        for (name, stamp) in after {
            if before.get(name) != Some(stamp) {
                state["output_authors"][name] = provider.clone();
            }
        }
    } else {
        state["unknown_authorship"] = json!(true);
    }
    if result["exit"] == 0 && (!truth(&state["primary_writer"]) || before != after) {
        state["primary_writer"] = provider;
    } else if result["exit"] != 0 && state["kind"] != "run" {
        // In a code job a failing command is a finding, not a failed AI call.
        if let Some(last) = state["info"]["stages"]
            .as_array_mut()
            .and_then(|rows| rows.last_mut())
        {
            last["status"] = json!("failed");
        }
    }
    record_result(state, step, &mut result)?;
    checkpoint(job, state)?;
    Ok(result)
}

/// The project whose skill settings apply to a run.
pub(crate) fn project_scope(base: &Path, state: &Value) -> String {
    external::folder(base, state).unwrap_or_default()
}

/// Validates and executes one guard tool action. The caller supplies the
/// current run checkpoint and holds the worker's run.lock.
pub fn execute(base: &Path, state: &mut Value, action: &Value) -> Result<Value, String> {
    let job = state_job(base, state)?;
    let base = job
        .parent()
        .and_then(Path::parent)
        .ok_or("작업 경로 오류")?;
    let _guard = guard_lock(&job)?;
    check_disk_fence(&job, state)?;
    if truth(&state["finished"]) {
        return Err("종료된 작업입니다.".into());
    }
    if truth(&state["active_command"]) || truth(&state["inflight"]) {
        let message = if truth(&state["active_command"]) {
            "중단된 명령의 결과를 확인할 수 없어 재실행을 보류했습니다."
        } else {
            "이전 외부 요청의 처리 결과를 먼저 확인하세요. 중복 실행을 중단했습니다."
        };
        finish(state, "needs_user", message);
        checkpoint(&job, state)?;
        return Err(message.into());
    }
    if truth(&state["installing_items"]) || state["authorized"]["tool"] == "homebrew" {
        return Err("설치 상태를 먼저 확인하세요.".into());
    }
    if stop_requested(&job, state)? {
        return Err(Failure::Stopped.to_string());
    }
    if truth(&state["pending"]) {
        return Ok(pending_response(base, state));
    }
    let authorized = truth(&state["authorized"]) || truth(&state["authorized_digest"]);
    if !authorized && yield_to_steering(base, &job, state)? {
        return Ok(json!({"steered": true}));
    }

    let tool = action["tool"].as_str().ok_or("도구를 확인하세요.")?;
    if authorized && !verify_authorized(&job, state, action)? {
        let current = snapshot(&job)?.is_none_or(|(disk, _)| {
            truth(&disk["authorized_digest"])
                && disk["authorized_digest"] == state["authorized_digest"]
        });
        if current {
            install::clear_grant(state);
            finish(state, "needs_user", "승인 대상이 변경되었습니다.");
            checkpoint(&job, state)?;
        }
        return Err("승인 대상이 변경되었습니다.".into());
    }
    if !authorized {
        state["info"]["agent_summary"] = json!(clean_note(
            action["summary"].as_str().unwrap_or_default(),
            500
        ));
    }
    let mut step = json!({"tool": tool, "summary": state["info"]["agent_summary"]});
    if matches!(
        action["next_load"].as_str(),
        Some("light" | "normal" | "full")
    ) {
        step["next_load"] = action["next_load"].clone();
    }
    if tool == "shell" {
        let text = validate_shell(action)?;
        if state["kind"] == "run" {
            // Running a project is asked once per job. Turbo already covers it.
            let run = state["info"]["run_id"].clone();
            if authorized {
                state["run_grant"] = run;
            } else if state["run_grant"] != run && normalized_mode(base, state) != "turbo" {
                state["pending"] = pending(
                    action,
                    "네트워크가 차단된 격리 환경에서 실행합니다. 허용하면 이 작업의 다음 명령도 실행합니다.",
                    8,
                )?;
                state["info"]["status"] = json!("awaiting_action");
                state["info"]["phase"] = json!("실행 승인 대기");
                checkpoint(&job, state)?;
                return Ok(pending_response(base, state));
            }
        }
        if let Some(ids) = action["next_visuals"].as_array() {
            let mut unique = Vec::new();
            for id in ids
                .iter()
                .filter_map(Value::as_str)
                .filter(|id| rx!(r"\AV[1-9][0-9]{0,3}\z").is_match(id))
            {
                if !unique.contains(&id) && unique.len() < 12 {
                    unique.push(id);
                }
            }
            step["next_visuals"] = json!(unique);
        }
        if authorized {
            install::clear_grant(state);
        }
        let seconds = (state["kind"] == "run")
            .then(|| action["seconds"].as_u64())
            .flatten();
        return shell_step(base, &job, state, text, step, seconds);
    }
    let request = match tool {
        "web" | "github" | "download" => external_request(action),
        "browser" | "mcp" => extension_request(base, state, action, &job),
        _ => return Err("허용되지 않은 도구입니다.".into()),
    };
    let request = match request {
        Ok(request) if !authorized || request == *action => request,
        Err(e) if !authorized => return Err(e),
        _ => {
            install::clear_grant(state);
            let result = json!({"exit": 1, "output": "도구 설정 또는 입력이 변경되었습니다.", "not_started": true});
            step["result"] = result.clone();
            push(state, "steps", step)?;
            checkpoint(&job, state)?;
            return Ok(result);
        }
    };
    if duplicate(state, &request)
        || snapshot(&job)?.is_some_and(|(disk, _)| duplicate(&disk, &request))
    {
        if authorized {
            install::clear_grant(state);
            checkpoint(&job, state)?;
        }
        return Err("이미 성공한 변경입니다. 다시 실행하지 마세요.".into());
    }
    let approval = pending(&request, impact(&request), 8)?;
    if stop_requested(&job, state)? {
        return Err(Failure::Stopped.to_string());
    }
    if !authorized && yield_to_steering(base, &job, state)? {
        return Ok(json!({"steered": true}));
    }
    if authorized {
        install::clear_grant(state);
        step["permission"] = json!("manual");
    } else if let Some(mode) = automatic(base, state, &request) {
        step["permission"] = json!(mode);
        push(
            state,
            "decisions",
            json!({"digest": approval["digest"], "decision": "automatic", "mode": mode, "at": utc()}),
        )?;
    } else {
        state["pending"] = approval;
        state["info"]["status"] = json!("awaiting_action");
        state["info"]["phase"] = json!("외부 요청 확인");
        checkpoint(&job, state)?;
        return Ok(pending_response(base, state));
    }
    state["info"]["phase"] = json!("외부 요청 실행");
    state["inflight"] = request.clone();
    checkpoint(&job, state)?;
    let mut result = match external::dispatch(base, &job, state, &request) {
        Ok(result) => result,
        Err(Failure::Stopped) => {
            interrupt(state);
            checkpoint(&job, state)?;
            return Err(Failure::Stopped.to_string());
        }
        Err(e) => return Err(e.to_string()),
    };
    remove(state, "inflight");
    step["request"] = request.clone();
    record_result(state, step, &mut result)?;
    if tool == "browser" && result["exit"] == 81 {
        remove(state, "agent_dispatch");
        interrupt(state);
        state["info"]["agent_summary"] = json!("웹 조작을 중지했습니다.");
    } else if tool == "browser" && result["exit"] == 82 {
        finish(
            state,
            "needs_user",
            "로그인이 필요해 웹 조작을 멈췄습니다. 암호를 채팅에 입력하지 마세요.",
        );
    } else if tool == "browser" && result["exit"] == 83 {
        finish(
            state,
            "needs_user",
            "웹 제어 시간이 끝났습니다. 현재 상태를 확인하세요.",
        );
    } else if tool != "browser"
        && result["exit"] != 0
        && !truth(&result["not_started"])
        && mutating(&request)
    {
        finish(
            state,
            "needs_user",
            "해당 서비스에서 변경 결과를 확인하세요. 중복 실행을 중단했습니다.",
        );
    }
    checkpoint(&job, state)?;
    Ok(result)
}

fn pending_response(base: &Path, state: &Value) -> Value {
    let approval = &state["pending"];
    json!({"pending": {
        "description": approval["description"], "nonce": approval["nonce"],
        "impact": approval["impact"], "mode": normalized_mode(base, state),
    }})
}

fn resumable(state: &Value) -> bool {
    [
        "finished",
        "pending",
        "inflight",
        "active_command",
        "authorized",
        "authorized_digest",
    ]
    .into_iter()
    .all(|key| !truth(&state[key]))
        && matches!(
            state["info"]["status"].as_str(),
            Some("interrupted" | "failed" | "paused_quota")
        )
}

fn controls(base: &Path, action: &str, request: &Value) -> Result<Value, String> {
    let id = request["thread"].as_str().ok_or("작업 ID 오류")?;
    let job = job(base, id)?;
    let (state, _) = snapshot(&job)?.ok_or("체크포인트를 찾지 못했습니다.")?;
    if action == "revoke" {
        if truth(&state["finished"]) || normalized_mode(base, &state) == "manual" {
            return Err("권한 상태가 변경되었습니다.".into());
        }
        let grant = state["permission"]["id"]
            .as_str()
            .ok_or("권한 상태가 변경되었습니다.")?;
        marker(&job.join(format!("revoked-{grant}")), utc().as_bytes())?;
        return Ok(json!({"ok": true}));
    }
    let attempt = request["name"].as_str().unwrap_or_default();
    if !hex(Some(attempt), 32) || state["attempt_id"] != attempt {
        return Err("작업 상태가 변경됐습니다.".into());
    }
    if action == "stopRun" {
        if truth(&state["finished"])
            || !matches!(
                state["info"]["status"].as_str(),
                Some("running" | "waiting_reset")
            )
        {
            return Err("실행 중인 작업이 없습니다.".into());
        }
        let path = job.join(format!("stop-{attempt}"));
        if !exists(&path) {
            marker(&path, b"")?;
        }
    } else {
        if !resumable(&state) {
            return Err("중단된 작업 상태를 확인하세요.".into());
        }
        launch(base, &["resume", id, "--attempt", attempt]).map_err(|_| "재개 실패".to_owned())?;
    }
    Ok(json!({}))
}

fn user_action(base: &Path, action: &str, request: &Value) -> Result<Value, String> {
    match action {
        "allow" | "deny" => {
            let id = request["id"].as_str().ok_or("작업 ID 오류")?;
            let code = request["text"].as_str().ok_or("만료된 승인 요청입니다.")?;
            let mode = request
                .get("permission")
                .filter(|v| !v.is_null())
                .map(|v| v.as_str().ok_or("잘못된 권한 모드입니다."))
                .transpose()?;
            decision(base, id, code, action, mode, || {
                launch(base, &["resume", id])
            })?;
            Ok(json!({"ok": true}))
        }
        "stopRun" | "resumeRun" | "revoke" => controls(base, action, request),
        _ => Err("허용되지 않은 요청입니다.".into()),
    }
}

/// Handles positional allow/deny and the menu's stdin JSON action protocol.
pub fn run(base: &Path, args: &[String]) -> Result<(), String> {
    let mode = args
        .first()
        .map(String::as_str)
        .ok_or("Usage: allow|deny RUN_ID CODE")?;
    if matches!(mode, "allow" | "deny") && args.len() > 1 {
        let id = args.get(1).ok_or("작업 ID 오류")?;
        let code = args.get(2).ok_or("만료된 승인 요청입니다.")?;
        return decision(
            base,
            id,
            code,
            mode,
            args.get(3).map(String::as_str),
            || launch(base, &["resume", id]),
        );
    }
    if !matches!(
        mode,
        "allow" | "deny" | "action" | "projects" | "stopRun" | "resumeRun" | "revoke"
    ) {
        return Err("Usage: allow|deny RUN_ID CODE".into());
    }
    let limit = if mode == "projects" { 65_536 } else { 16_384 };
    let mut raw = Vec::new();
    io::stdin()
        .lock()
        .take(limit as u64 + 1)
        .read_to_end(&mut raw)
        .map_err(error)?;
    let result = if raw.len() > limit {
        Err("요청 크기 한도를 초과했습니다.".into())
    } else {
        serde_json::from_slice::<Value>(&raw)
            .map_err(error)
            .and_then(|request| {
                let action = if matches!(mode, "action" | "projects") {
                    request["action"].as_str().unwrap_or_default()
                } else {
                    mode
                };
                user_action(base, action, &request)
            })
    };
    let reply = result.unwrap_or_else(|e| {
        if mode == "projects" {
            json!({"error": e})
        } else {
            json!({"error": "처리 상태를 확인할 수 없습니다. 새로고침해 주세요."})
        }
    });
    use std::io::Write;
    writeln!(io::stdout().lock(), "{reply}").map_err(error)
}

#[cfg(test)]
mod tests;

// Only fixed parsers see candidate bytes. Neither paths nor model output
// are interpolated into a command or executed as a test suite.
pub(crate) fn probe_candidates(
    base: &Path,
    state: &Value,
    files: &serde_json::Map<String, Value>,
) -> Value {
    let mut notes = json!({});
    if files.is_empty() {
        return notes;
    }
    let Ok(job) = crate::job_path(base, state) else {
        return notes;
    };
    for (name, value) in files {
        let Some(content) = value.as_str() else {
            continue;
        };
        let suffix = Path::new(name)
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or_default();
        let script = match suffix {
            "py" => r#""$PYEXE" -IS -c 'compile(open("input","rb").read(),"input","exec")'"#,
            "json" => r#""$PYEXE" -IS -c 'import json; json.load(open("input","rb"))'"#,
            "swift" => {
                "/Library/Developer/CommandLineTools/usr/bin/swift-frontend -parse input.swift"
            }
            "sh" => "/bin/sh -n input",
            _ => {
                notes[name] = json!("not checked");
                continue;
            }
        };
        let Ok(id) = crate::nonce() else { continue };
        let tmp = job.join(format!("candidate-{id}"));
        if std::fs::create_dir(&tmp).is_err() {
            continue;
        }
        let result = (|| {
            let work = shell::ensure_workspace(&tmp).ok()?;
            let file = work.join(if suffix == "swift" {
                "input.swift"
            } else {
                "input"
            });
            std::fs::write(file, content).ok()?;
            let cmd = shell::command(base, &tmp, script, &Value::Null, true, 40).ok()?;
            let outcome = process::capture(cmd, Control::new(&job, state), 8, true).ok()?;
            Some(match outcome.exit {
                0 => "syntax passed",
                1 | 2 if !outcome.timed_out => "parser failed",
                _ => "unavailable",
            })
        })();
        let _ = std::fs::remove_dir_all(tmp);
        notes[name] = json!(result.unwrap_or("unavailable"));
    }
    notes
}

#[cfg(test)]
#[test]
fn isolated_check_smoke() {
    let Some(path) = std::env::var_os("LIDRELAY_TEST_SANDBOX") else {
        return;
    };
    let base = std::path::PathBuf::from(path);
    let state = json!({"info":{"run_id":"dev-20261215-000000-abc123"}});
    let rows = json!({"one.py":"raise Exception('must never execute')","two.py":"def bad(","a.json":"{}","x.sh":"exit 42"});
    let result = probe_candidates(&base, &state, rows.as_object().unwrap());
    assert_eq!(
        result,
        json!({"one.py":"syntax passed","two.py":"parser failed","a.json":"syntax passed","x.sh":"syntax passed"})
    );
}
