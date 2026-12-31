//! Validation, read-only review, and publication of run outputs.
mod archive;
pub(crate) use archive::crc_after as crc;
mod constraints;
pub(crate) use constraints::{inline_json, json_only};
mod deliverables;
pub use deliverables::{mentioned, mentions, requirements};
mod fs;
mod inspect;
mod publish;
mod review;

use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use crate::save;

type Files = BTreeMap<String, Vec<u8>>;
type Result<T> = std::result::Result<T, String>;

const MAX_FILES: usize = 20;
pub(crate) const DECK_LIMIT: usize = 512 * 1024 * 1024;
pub(crate) fn artifact_limit(s: &Value) -> usize {
    if s["kind"] == "document" && s["slide_source"].is_string() {
        DECK_LIMIT
    } else {
        128 * 1024 * 1024
    }
}
const MAX_BYTES: usize = 32 * 1024 * 1024;
static RUN: LazyLock<regex::Regex> = LazyLock::new(|| re(r"\Adev-[0-9]{8}-[0-9]{6}-[a-f0-9]{6}\z"));
use crate::rules::{SECRET_BYTES as SECRET, SENSITIVE};
static REF: LazyLock<regex::Regex> = LazyLock::new(|| re(r"\AR[0-9]+\.txt\z"));
static DRAFT: LazyLock<regex::Regex> = LazyLock::new(|| re(r"\Acandidate-[A-Za-z0-9-]+\z"));

pub(crate) fn secret(text: &str) -> bool {
    SECRET.is_match(text.as_bytes())
}

pub(crate) fn redact(text: &str, limit: usize) -> String {
    let text = SECRET.replace_all(text.as_bytes(), &b"[redacted]"[..]);
    clean(&String::from_utf8_lossy(&text), limit)
}

/// One short line of model text for the task record.
pub(crate) fn plain(text: &str, limit: usize) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if SECRET.is_match(text.as_bytes()) {
        return String::new();
    }
    clean(&text, limit)
}

fn re(pattern: &str) -> regex::Regex {
    regex::Regex::new(pattern).expect("valid output regex")
}
fn rows(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], Vec::as_slice)
}
fn strings(v: &Value) -> impl Iterator<Item = &str> {
    rows(v).iter().filter_map(Value::as_str)
}
fn word(list: &str, value: &str) -> bool {
    list.split_ascii_whitespace().any(|x| x == value)
}
fn ext(name: &str) -> String {
    Path::new(name)
        .extension()
        .and_then(|x| x.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
}
fn leaf(name: &str) -> &str {
    name.rsplit('/').next().unwrap_or(name)
}
fn sha(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
fn hashes(files: &Files) -> BTreeMap<&String, String> {
    files.iter().map(|(k, v)| (k, sha(v))).collect()
}
fn clean(text: &str, limit: usize) -> String {
    let redacted = SECRET.replace_all(text.as_bytes(), &b"[redacted]"[..]);
    String::from_utf8_lossy(&redacted)
        .chars()
        .filter(|&c| !matches!(c, '\x00'..='\x08' | '\x0b' | '\x0c' | '\x0e'..='\x1f' | '\x7f'))
        .take(limit)
        .collect()
}
fn remove(v: &mut Value, key: &str) {
    if let Some(map) = v.as_object_mut() {
        map.remove(key);
    }
}
fn empty(v: &Value) -> bool {
    v.is_null() || v.as_object().is_some_and(|m| m.is_empty())
}
fn truth(v: &Value) -> bool {
    !v.is_null() && v != false
}
pub(crate) fn request(s: &Value) -> &str {
    s["turn_text"]
        .as_str()
        .or_else(|| s["task"].as_str())
        .unwrap_or("")
}
fn cycle(s: &Value) -> u64 {
    s["info"]["cycle"].as_u64().unwrap_or(0)
}
fn max_cycles(s: &Value) -> u64 {
    s["info"]["max_cycles"].as_u64().unwrap_or(0)
}
fn utc() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

fn id(s: &Value) -> Result<&str> {
    s["info"]["run_id"]
        .as_str()
        .filter(|id| RUN.is_match(id))
        .ok_or_else(|| "Invalid run ID / 작업 ID를 확인하세요.".into())
}

fn job(base: &Path, s: &Value) -> Result<PathBuf> {
    let id = id(s)?;
    let root = base
        .canonicalize()
        .map_err(|e| format!("Execution directory: {e}"))?;
    let job = root.join("runs").join(id);
    fs::dir(&job, false).map_err(|e| format!("작업 경로 오류: {e}"))?;
    Ok(job)
}

fn output_path(name: &str, agent: bool) -> bool {
    if agent {
        crate::rules::deliverable(name)
    } else {
        crate::rules::project(name)
    }
}

fn allowed_agent(name: &str, s: &Value) -> bool {
    output_path(name, true)
        && !word("references.json previous-document.json", name)
        && !(truth(&s["indexed_refs"]) && REF.is_match(name))
}

fn validate_requirements(req: &Value, names: &[String]) -> Result<()> {
    if empty(req) {
        return Ok(());
    }
    let formats = req["formats"]
        .as_array()
        .filter(|v| !v.is_empty() && v.iter().all(Value::is_string))
        .ok_or("Invalid deliverables format list")?;
    let count = req["count"]
        .as_u64()
        .filter(|c| *c <= MAX_FILES as u64)
        .ok_or("Invalid deliverables count")? as usize;
    if req["exact"] == true && names.len() != count {
        return Err("정확한 파일 개수를 확인하세요.".into());
    }
    if !req["names"].is_null()
        && !req["names"].as_array().is_some_and(|items| {
            items.iter().all(|item| {
                item.as_str()
                    .is_some_and(|name| names.iter().any(|p| leaf(p) == name))
            })
        })
    {
        return Err("지정한 파일명을 사용하세요.".into());
    }
    let exts: Vec<_> = names.iter().map(|name| ext(name)).collect();
    let wanted: Vec<_> = formats.iter().filter_map(Value::as_str).collect();
    let matches = |fmt: &str, ext: &str| {
        fmt == ext
            || (fmt == "image" && word("png jpg jpeg webp gif", ext))
            || (word("jpg jpeg", fmt) && word("jpg jpeg", ext))
    };
    if !wanted.iter().all(|f| exts.iter().any(|e| matches(f, e)))
        || exts
            .iter()
            .filter(|e| wanted.iter().any(|f| matches(f, e)))
            .count()
            < count
    {
        return Err(format!(
            "요청한 결과 파일이 부족합니다. {} · {count}개",
            wanted.join(", ")
        ));
    }
    if req["interactive"] == true && !exts.iter().any(|e| e == "html") {
        return Err("인터랙티브 결과에 HTML 파일이 필요합니다.".into());
    }
    Ok(())
}

fn names(value: &Value, s: &Value) -> Result<Vec<String>> {
    let list = value
        .as_array()
        .filter(|list| list.len() <= MAX_FILES)
        .ok_or("결과 파일은 배열로 최대 20개까지 지정하세요.")?;
    let mut seen = BTreeSet::new();
    let mut names = Vec::new();
    for item in list {
        let name = item
            .as_str()
            .filter(|name| allowed_agent(name, s))
            .ok_or("결과 파일 경로를 확인하세요. 작업 폴더 안의 상대 경로만 사용할 수 있습니다.")?;
        if !seen.insert(name) {
            return Err(format!("결과 파일이 중복됐습니다: {name}"));
        }
        names.push(name.into());
    }
    validate_requirements(&s["deliverables"], &names)?;
    Ok(names)
}

fn read_outputs(job: &Path, names: &[String]) -> Result<Files> {
    if names.is_empty() {
        return Ok(Files::new());
    }
    let root = fs::dir(&job.join("work"), false).map_err(|e| format!("작업 경로 오류: {e}"))?;
    let mut bytes_left = MAX_BYTES;
    let mut changes = Files::new();
    for name in names {
        let bytes = fs::read(&root, Path::new(name), bytes_left)
            .map_err(|_| format!("{name}: 결과 파일이 없거나 링크입니다. 일반 파일만 사용하고 합계 32MB를 확인하세요."))?;
        bytes_left -= bytes.len();
        if SECRET.is_match(&bytes) {
            return Err(format!("{name}: 결과 파일에 민감정보가 포함됐습니다."));
        }
        changes.insert(name.clone(), bytes);
    }
    validate_tree(&changes)?;
    Ok(changes)
}

/// The same files, with the results of formulas stored in workbooks that lack them.
fn with_results(base: &Path, s: &Value, job: &Path, mut files: Files) -> Result<Files> {
    if s["kind"] != "agent" {
        return Ok(files);
    }
    for (name, bytes) in &mut files {
        if ext(name) == "xlsx" && inspect::validate_artifact(name, bytes, false).is_ok() {
            if let Some(filled) = crate::pipeline::workbook_results(base, job, s, bytes) {
                *bytes = filled;
            }
            crate::check(base, s)?;
        }
    }
    let total: usize = files.values().map(Vec::len).sum();
    if total > MAX_BYTES {
        return Err("결과 파일은 합계 32MB까지입니다.".into());
    }
    Ok(files)
}

fn validate_tree(files: &Files) -> Result<()> {
    for key in files.keys() {
        for (offset, _) in key.match_indices('/') {
            if files.contains_key(&key[..offset]) {
                return Err(format!("{key}: 파일 경로가 다른 파일과 충돌합니다."));
            }
        }
    }
    Ok(())
}

fn infer_requirements(s: &mut Value) -> Result<()> {
    if s["deliverables"].is_null() {
        let req = requirements(request(s))?;
        if !empty(&req) {
            s["deliverables"] = req;
        }
    }
    Ok(())
}

fn direct(s: &Value) -> bool {
    can_answer(s, false)
}
fn can_answer(s: &Value, visual: bool) -> bool {
    empty(&s["deliverables"])
        && s["automatic"] == true
        && rows(&s["steps"])
            .iter()
            .all(|step| matches!(step["tool"].as_str(), Some("answer" | "steer")))
        && !truth(&s["base_artifact"])
        && rows(&s["previous_outputs"]).is_empty()
        && ((rows(&s["info"]["references"]["ids"]).is_empty()
            && rows(&s["info"]["references"]["visuals"]).is_empty())
            || (visual
                && !rows(&s["info"]["references"]["visuals"]).is_empty()
                && rows(&s["info"]["references"]["visuals"])
                    .iter()
                    .all(|v| rows(&s["observed_visuals"]).contains(&v[0]))))
}

fn summary(text: &str) -> Result<String> {
    let text = crate::bounded_answer(clean(text, crate::ANSWER_LIMIT + 1));
    if text.trim().is_empty() {
        Err("결과 요약이 필요합니다.".into())
    } else {
        Ok(text)
    }
}

fn pending(s: &Value) -> bool {
    ["pending", "active_command", "inflight"]
        .iter()
        .any(|key| truth(&s[*key]))
}

/// Validate the agent's explicitly named files and reject material review findings for rework.
pub fn finish(base: &Path, s: &mut Value, action: &Value) -> Result<()> {
    if pending(s) || s["finished"] == true {
        return Err("현재 작업 상태에서 결과를 게시할 수 없습니다.".into());
    }
    if !action.is_object() || (action.get("tool").is_some() && action["tool"] != "finish") {
        return Err("Invalid finish action".into());
    }
    if resume_publication(base, s)? {
        return Ok(());
    }
    let summary = summary(action["summary"].as_str().unwrap_or(""))?;
    s["attempted_answer"] = json!(summary);
    infer_requirements(s)?;
    let result = finish_candidate(base, s, action, summary);
    if result.is_err()
        && s["finish_reserve"] != true
        && cycle(s) >= max_cycles(s)
        && s["rejected_versions"].is_null()
    {
        review::extend(s, "finish");
        s["finish_reserve"] = json!(true);
    }
    result
}

fn finish_candidate(base: &Path, s: &mut Value, action: &Value, mut summary: String) -> Result<()> {
    let steps = rows(&s["steps"]);
    let latest = steps
        .iter()
        .rev()
        .find(|step| step["result"].is_object() && step["tool"] != "read")
        .or_else(|| {
            empty(&s["deliverables"])
                .then(|| steps.iter().rev().find(|step| step["tool"] == "read"))
                .flatten()
        });
    if latest.is_none_or(|step| step["result"]["exit"] != 0) {
        return Err("먼저 도구로 작업을 수행하고 결과를 검증하세요.".into());
    }
    review::coverage(s, &summary)?;
    let list = names(action.get("files").unwrap_or(&json!([])), s)?;
    let job = job(base, s)?;
    let files = with_results(base, s, &job, read_outputs(&job, &list)?)?;
    if !files.is_empty()
        && s["unchanged_retry"] != true
        && cycle(s).saturating_add(1) < max_cycles(s)
        && draft_entries(s).is_some_and(|entries| {
            entries.len() == files.len()
                && entries
                    .iter()
                    .all(|(k, digest)| files.get(*k).is_some_and(|b| sha(b) == *digest))
        })
    {
        s["unchanged_retry"] = json!(true);
        return Err("결과 파일이 변경되지 않았습니다. 수정 내용을 반영해 다시 생성하세요.".into());
    }
    // A command may have written the final file and then failed its test.
    // Inspect the bytes selected for delivery, never stale previews.
    if s["kind"] == "agent" {
        if let Some((name, bytes)) = files.iter().find(|(name, _)| ext(name) == "html") {
            if let Ok(source) = std::str::from_utf8(bytes) {
                let _ = crate::pipeline::render_artifact(base, s, name, source, None, true);
                crate::check(base, s)?;
            }
        }
    }
    let inspection = inspect::outputs(&job, s, &list, &files)?;
    if files.is_empty() {
        summary = review::choose(base, s, summary);
    }
    s["answer_candidate"] = json!(summary);
    let verdict = review::audit(base, s, &summary, &files, &inspection);
    inspect::record_recheck(s, &inspection);
    finalize(base, s, &job, summary, &files, verdict, false)
}

/// Complete a direct informational answer through the read-only review path.
pub fn answer(base: &Path, s: &mut Value, summary_text: &str) -> Result<()> {
    answer_with_evidence(base, s, summary_text, false)
}
pub(crate) fn answer_with_evidence(
    base: &Path,
    s: &mut Value,
    summary_text: &str,
    visual: bool,
) -> Result<()> {
    infer_requirements(s)?;
    if !can_answer(s, visual) || pending(s) || s["finished"] == true {
        return Err("A direct answer cannot replace requested actions or files. Use finish with evidence or a suitable handoff.".into());
    }
    id(s)?;
    let raw = summary(summary_text)?;
    let files = Files::new();
    let scoped = !visual
        && s["steering"].as_array().is_none_or(Vec::is_empty)
        && s["mission"].is_null()
        && s["steps"]
            .as_array()
            .is_none_or(|steps| steps.iter().all(|x| x["tool"] == "answer"));
    let summary = if scoped && (s["format_issue"].is_string() || !s["rejected_versions"].is_null())
    {
        raw
    } else {
        review::choose(base, s, raw)
    };
    let summary = if scoped {
        constraints::normalize(request(s), summary)
    } else {
        summary
    };
    s["answer_candidate"] = json!(summary);
    if scoped {
        if let Some(issue) = constraints::violation(request(s), &summary) {
            let count = s["format_failures"].as_u64().unwrap_or_default() + 1;
            s["format_failures"] = json!(count);
            s["format_issue"] = json!(issue);
            return Err(issue);
        }
        remove(s, "format_issue");
        if review::previously_rejected(s, &summary, &files) {
            s["repeat_count"] = json!(s["repeat_count"].as_u64().unwrap_or_default() + 1);
            s["info"]["review_stop"] = json!("unchanged");
            return Err("The previous answer failed the same check. Resolve the counterexample before resubmitting.".into());
        }
    }
    let verdict = review::audit(base, s, &summary, &files, &inspect::Inspection::default());
    finalize(base, s, Path::new(""), summary, &files, verdict, true)
}

fn finalize(
    base: &Path,
    s: &mut Value,
    job: &Path,
    mut summary: String,
    files: &Files,
    verdict: review::Verdict,
    direct: bool,
) -> Result<()> {
    if matches!(
        verdict,
        review::Verdict::Solo | review::Verdict::Unavailable
    ) && crate::routing::wanted::dropped(s).is_some()
    {
        crate::routing::wanted::restore(s);
        save(base, s)?;
        return Err("파일 형식 변경을 검토할 수 없어 요청한 파일을 다시 확인합니다.".into());
    }
    match verdict {
        review::Verdict::Approved | review::Verdict::Solo => (),
        review::Verdict::Unavailable => {
            if review::previously_rejected(s, &summary, files) {
                return Err(format!(
                    "이전에 검토에서 거부된 결과입니다. {}",
                    strings(&s["info"]["review_fixes"])
                        .collect::<Vec<_>>()
                        .join(" / ")
                ));
            }
            // For chat the status and prior findings are separate metadata.
            // Never append diagnostics to a validated user payload.
            if s["info"]["course"]["layout_open"] == true {
                summary.push_str("\n\n화면 확인에서 나온 문제가 남아 있습니다.\n");
                summary.push_str(
                    &strings(&s["info"]["review_fixes"])
                        .collect::<Vec<_>>()
                        .join("\n"),
                );
            } else if !direct {
                summary.push_str("\n\n독립 검토를 완료하지 못했습니다.");
                let fixes: Vec<_> = strings(&s["info"]["review_fixes"]).collect();
                if !fixes.is_empty() {
                    summary.push_str("\n이전 검토 지적 사항은 재확인되지 않았습니다.\n");
                    summary.push_str(&fixes.join("\n"));
                }
            }
        }
        review::Verdict::Rejected => {
            let regression = crate::production::regressed(s, files.len());
            let retry = review::retry(s, &summary, files);
            if !files.is_empty() && !regression {
                remember(base, s, job, files)?;
            }
            if retry {
                remove(s, "unchanged_retry");
            }
            let message = format!(
                "독립 검토 수정 요청 · {}",
                strings(&s["info"]["review_fixes"])
                    .collect::<Vec<_>>()
                    .join(" / ")
            );
            save(base, s)?;
            return Err(message);
        }
    }
    store(base, s, summary, files, direct, false)
}

fn store(
    base: &Path,
    s: &mut Value,
    mut summary: String,
    files: &Files,
    direct: bool,
    partial: bool,
) -> Result<()> {
    // A recovered draft can be older than the last captured page.
    let pages: Vec<_> = files.iter().filter(|(n, _)| ext(n) == "html").collect();
    let captured = pages
        .iter()
        .any(|(n, b)| s["artifact"]["name"] == **n && s["artifact"]["sha"] == sha(b));
    // Set before the publication is recorded, so that a resumed one keeps the mark.
    if pages.is_empty() || captured {
        remove(s, "screens_stale");
    } else {
        s["screens_stale"] = json!(true);
    }
    let mut next = s.clone();
    next["finished"] = json!(true);
    let display_count = rows(&next["steps"]).len();
    let info = &mut next["info"];
    if info["visual_review"]["state"] == "unavailable" {
        let content = !partial
            && !rows(&info["review_checks"]).is_empty()
            && rows(&info["review_fixes"]).is_empty()
            && info["review_note"].is_null();
        summary.push_str(if content {
            "\n\n다른 AI가 내용을 검토했습니다. 화면 배치는 검토하지 못했습니다."
        } else {
            "\n\n파일 열기는 확인했지만 화면 배치는 검토하지 못했습니다."
        });
        info["independent_review"] = json!(false);
    }
    info["delivery"] = json!(if partial {
        "partial"
    } else if files.is_empty() {
        "answer"
    } else {
        "files"
    });
    let solo = !partial
        && matches!(
            info["review_mode"].as_str(),
            Some("solo" | "direct" | "single" | "peers")
        )
        && info["independent_review"].is_null();
    info["status"] = json!(if info["independent_review"] == true || solo {
        "agent_done"
    } else {
        "review_incomplete"
    });
    info["agent_summary"] = json!(summary);
    info["finished_utc"] = json!(utc());
    if !direct {
        if !failed_verification(info) {
            info["verification"] = json!(format!(
                "실행 기록 {display_count}건 · 결과 파일 {}개",
                files.len()
            ));
        }
        info["changes"] = json!(hashes(files));
    }
    delivery_gate(&mut next, summary.as_str(), files, &Files::new());
    let old_draft = s["checked_draft"]["folder"].as_str().map(str::to_owned);
    remove(&mut next, "checked_draft");
    remove(&mut next, "output_commit");
    if !files.is_empty() {
        next["info"]["mode"] = json!("agent");
        s["output_commit"] = json!({"changes":next["info"]["changes"], "report_sha":sha(clean(&summary,60_000).as_bytes()),
            "status":next["info"]["status"]});
        save(base, s)?;
        publish::commit(base, &mut next, &summary, files, &Files::new())?;
    }
    save(base, &next)?;
    *s = next;
    if let Some(folder) = old_draft {
        forget(base, s, &folder);
    }
    Ok(())
}

fn resume_publication(base: &Path, s: &mut Value) -> Result<bool> {
    if s["output_commit"].is_null() {
        return Ok(false);
    }
    let Some(info) = publish::recover_commit(base, s)? else {
        remove(s, "output_commit");
        return Ok(false);
    };
    let old = s["checked_draft"]["folder"].as_str().map(str::to_owned);
    let mut next = s.clone();
    next["info"] = info;
    next["finished"] = json!(true);
    remove(&mut next, "checked_draft");
    remove(&mut next, "output_commit");
    save(base, &next)?;
    *s = next;
    if let Some(old) = old {
        forget(base, s, &old);
    }
    Ok(true)
}

fn draft_entries(s: &Value) -> Option<Vec<(&str, &str)>> {
    s["checked_draft"]["entries"]
        .as_array()?
        .iter()
        .map(|row| {
            let pair = row.as_array()?;
            if pair.len() != 2 {
                return None;
            }
            Some((pair[0].as_str()?, pair[1].as_str()?))
        })
        .collect()
}

fn remember(base: &Path, s: &mut Value, job: &Path, files: &Files) -> Result<()> {
    let old = s["checked_draft"]["folder"].as_str().map(str::to_owned);
    let stage = fs::Stage::new(job, "candidate-").map_err(|e| format!("검사본 저장: {e}"))?;
    let mut entries = Vec::new();
    for (index, (name, bytes)) in files.iter().enumerate() {
        fs::write(&stage.root, Path::new(&index.to_string()), bytes)
            .map_err(|e| format!("검사본 저장: {e}"))?;
        entries.push(json!([name, sha(bytes)]));
    }
    let folder = stage.retain().map_err(|e| format!("검사본 저장: {e}"))?;
    let mut next = s.clone();
    next["checked_draft"] = json!({"folder":folder,"entries":entries,"summary":s["answer_candidate"],
        "visual_review":s["info"]["visual_review"],"layout":s["info"]["layout"],"fixes":s["info"]["review_fixes"]});
    if let Err(error) = save(base, &next) {
        forget(base, s, &folder);
        return Err(error);
    }
    *s = next;
    if let Some(folder) = old {
        forget(base, s, &folder);
    }
    Ok(())
}

fn forget(base: &Path, s: &Value, folder: &str) {
    if DRAFT.is_match(folder) {
        if let Ok(job) = job(base, s) {
            let _ = std::fs::remove_dir_all(job.join(folder));
        }
    }
}

/// Recover a checked draft, explicitly named outputs, or an evidence-limited answer at shutdown.
pub fn recover(base: &Path, s: &mut Value) -> Result<bool> {
    if pending(s) || s["finished"] == true {
        return Ok(false);
    }
    if resume_publication(base, s)? {
        return Ok(true);
    }
    let job = job(base, s)?;
    if !s["checked_draft"].is_null() {
        let folder = s["checked_draft"]["folder"]
            .as_str()
            .filter(|p| DRAFT.is_match(p))
            .ok_or("Invalid checked draft")?;
        let root = fs::dir(&job.join(folder), false).map_err(|_| "검사본 경로 오류")?;
        let entries = draft_entries(s).ok_or("Invalid checked draft entries")?;
        let list = names(
            &json!(entries.iter().map(|(k, _)| k).collect::<Vec<_>>()),
            s,
        )?;
        let mut left = MAX_BYTES;
        let mut files = Files::new();
        for (index, (name, expected)) in entries.iter().enumerate() {
            let bytes = fs::read(&root, Path::new(&index.to_string()), left)
                .map_err(|_| "검사본을 열 수 없습니다.")?;
            if sha(&bytes) != *expected || SECRET.is_match(&bytes) {
                return Err("검사본이 변경됐습니다.".into());
            }
            left -= bytes.len();
            files.insert((*name).into(), bytes);
        }
        if !list.is_empty() {
            validate_tree(&files)?;
            let mut validation = s.clone();
            for key in ["review_media", "repair_pages", "repair_context"] {
                remove(&mut validation, key);
            }
            remove(&mut validation["info"], "visual_review");
            remove(&mut validation["info"], "review_fixes");
            inspect::outputs(&job, &mut validation, &list, &files)?;
            let mut next = s.clone();
            next["info"]["independent_review"] = json!(false);
            for (key, saved) in [
                ("visual_review", "visual_review"),
                ("layout", "layout"),
                ("review_fixes", "fixes"),
            ] {
                next["info"][key] = s["checked_draft"][saved].clone();
            }
            for key in ["review_checks", "review_advisory"] {
                remove(&mut next["info"], key);
            }
            let body = summary(s["checked_draft"]["summary"].as_str().unwrap_or(""))
                .unwrap_or_else(|_| format!("다음 파일을 준비했습니다. {}", list.join(", ")));
            let fixes: Vec<_> = strings(&next["info"]["review_fixes"]).collect();
            let note = if fixes.is_empty() {
                "초안 · 파일 확인을 마쳤지만 최종 검토를 마치지 못했습니다.".into()
            } else {
                format!("**확인할 부분**\n- {}", fixes.join("\n- "))
            };
            store(
                base,
                &mut next,
                format!("{body}\n\n{note}"),
                &files,
                false,
                false,
            )?;
            *s = next;
            return Ok(true);
        }
    } else if !rows(&s["deliverables"]["names"]).is_empty()
        && rows(&s["steps"])
            .iter()
            .any(|step| step["tool"] == "shell" && step["result"]["exit"] == 0)
    {
        let mut next = s.clone();
        for key in [
            "visual_review",
            "layout",
            "review_fixes",
            "review_checks",
            "review_advisory",
            "review_note",
            "review_stop",
            "comparison",
        ] {
            remove(&mut next["info"], key);
        }
        for key in [
            "answer_candidate",
            "repair_pages",
            "repair_context",
            "review_media",
        ] {
            remove(&mut next, key);
        }
        if let Ok(list) = names(&s["deliverables"]["names"], &next) {
            if let Ok(files) =
                read_outputs(&job, &list).and_then(|files| with_results(base, &next, &job, files))
            {
                if inspect::outputs(&job, &mut next, &list, &files).is_ok() {
                    next["info"]["independent_review"] = json!(false);
                    if list.iter().any(|name| inspect::visual(name)) {
                        next["info"]["visual_review"] = review::unavailable_visual(&[]);
                        next["info"]["layout"] = json!("시각 검토 미완료");
                    }
                    let body = format!("다음 파일을 준비했습니다. {}\n\n초안 · 파일 확인을 마쳤지만 최종 검토를 마치지 못했습니다.", list.join(", "));
                    store(base, &mut next, body, &files, false, false)?;
                    *s = next;
                    return Ok(true);
                }
            }
        }
    }
    if let Some((body, complete)) = review::closing(base, s) {
        recover_text(base, s, &body, complete)?;
        return Ok(true);
    }
    Ok(false)
}

/// A closing synthesis may follow tool use. It cannot certify any action or deliver files.
pub(crate) fn recover_text(base: &Path, s: &mut Value, body: &str, complete: bool) -> Result<()> {
    if pending(s)
        || s["finished"] == true
        || s["output_commit"].is_object()
        || s["checked_draft"].is_object()
    {
        return Err("현재 작업 상태에서 결과를 게시할 수 없습니다.".into());
    }
    let body = summary(body)?;
    let partial = !complete
        || !direct(s)
        || !s["mission"].is_null()
        || !rows(&s["info"]["review_fixes"]).is_empty();
    let mut next = s.clone();
    next["info"]["independent_review"] = json!(false);
    for key in ["visual_review", "layout", "error"] {
        remove(&mut next["info"], key);
    }
    store(base, &mut next, body, &Files::new(), true, partial)?;
    *s = next;
    Ok(())
}

/// Publish verified pipeline bytes using the dashboard's result location.
pub fn publish(
    base: &Path,
    s: &mut Value,
    summary: &str,
    changes: &BTreeMap<String, Vec<u8>>,
    artifacts: &BTreeMap<String, Vec<u8>>,
) -> Result<()> {
    let mut next = s.clone();
    delivery_gate(&mut next, summary, changes, artifacts);
    publish::commit(base, &mut next, summary, changes, artifacts)?;
    save(base, &next)?;
    *s = next;
    Ok(())
}

#[cfg(test)]
mod tests;

/// A model verdict cannot substitute for the deliverables in the publication transaction.
fn delivery_gate(s: &mut Value, summary: &str, changes: &Files, artifacts: &Files) {
    let turn = request(s);
    let files: Vec<_> = changes
        .iter()
        .chain(artifacts)
        .filter(|(_, v)| !v.is_empty())
        .collect();
    let mut reasons = Vec::<String>::new();
    if crate::guard::android::requested(turn)
        && !rows(&s["declined"]).contains(&json!("android"))
        && !artifacts
            .get("app-debug.apk")
            .is_some_and(|b| s["info"]["android_sha"] == sha(b) && b.starts_with(b"PK\x03\x04"))
    {
        reasons.push(match s["info"]["apk_issue"].as_str() {
            Some(issue) => format!("APK ({})", issue.trim_end_matches('.')),
            None => "APK".into(),
        });
    }
    let names: Vec<_> = files
        .iter()
        .filter(|(n, _)| s["kind"] != "document" || artifacts.contains_key(*n))
        .map(|(n, _)| {
            if artifacts.contains_key(*n) && n.starts_with("document.") {
                let suffix = ext(n);
                s["info"]["requested_names"][&suffix]
                    .as_str()
                    .map(|stem| format!("{stem}.{suffix}"))
                    .unwrap_or_else(|| (*n).clone())
            } else {
                (*n).clone()
            }
        })
        .collect();
    // "CSV로 저장하는 기능" names what the program does. A file named in any other way is still due.
    let program = s["kind"] == "run"
        && changes
            .iter()
            .any(|(n, v)| !v.is_empty() && is_source(&ext(n)));
    let due = if program {
        deliverables::besides_program(turn)
    } else {
        // Only waive the exact rule set recorded for independent review.
        // A stale or partial snapshot cannot cancel a fresh delivery check.
        requirements(turn).map(|req| {
            if crate::routing::wanted::dropped(s).is_some_and(|w| w["rules"] == req) {
                s["deliverables"].clone()
            } else {
                req
            }
        })
    };
    if due
        .and_then(|req| validate_requirements(&req, &names))
        .is_err()
        || validate_requirements(&s["deliverables"], &names).is_err()
    {
        reasons.push("요청 파일 형식·이름·개수".into());
    }
    if s["kind"] == "run" && files.is_empty() && changes_code(turn) {
        reasons.push("코드 변경".into());
    }
    if files.is_empty()
        && (summary.trim().is_empty()
            || summary == "사람 검토 필요"
            || admits_failure(turn, summary))
    {
        reasons.push("실행 결과".into())
    }
    if failed_verification(&s["info"]) {
        reasons.push("검증".into())
    }
    if reasons.is_empty() {
        return;
    }
    reasons.sort();
    reasons.dedup();
    let message = format!("완료 조건 미충족 · {}", reasons.join(", "));
    s["approved"] = json!(false);
    let i = &mut s["info"];
    i["approved"] = json!(false);
    i["final_action"] = json!("needs_user");
    i["stop_reason"] = json!(message);
    i["delivery"] = json!("partial");
    i["status"] = json!("tests_failed");
    i["check_state"] = json!("failed");
    // Keep what the failed check itself said.
    if !i["verification"]
        .as_str()
        .is_some_and(|v| v.starts_with("failed:") || v.starts_with("blocked:"))
    {
        i["verification"] = json!(format!("failed: {message}"));
    }
}

fn is_source(ext: &str) -> bool {
    word(
        "rs swift py js jsx mjs cjs ts tsx kt kts java go c h cc cpp hpp m mm cs rb php vue svelte html css scss sh sql dart gradle",
        ext,
    )
}

/// The request needs a code change. "버그가 있으면 고쳐줘" can end without one.
fn changes_code(turn: &str) -> bool {
    // The fix must follow the condition directly. "오류가 있으면 알림을 띄우게 수정해줘" is a feature.
    let optional = re(
        r"(?i)(?:(?:버그|문제|오류|에러|결함|취약점|오타|(?:틀린|잘못된)\s*(?:부분|곳|것))(?:이|가|점이)?\s*(?:있으면|있다면|있을\s*경우|보이면|발견되면)|필요(?:하면|하다면|한\s*경우))\s*(?:꼭|바로|모두|다)?\s*(?:수정|고쳐|해결)\s*(?:해)?\s*(?:줘|주세요)|\bfix\s+any\s+(?:bugs?|issues?|problems?|errors?)\b|\bfix\s+(?:it|them)\s+if\s+needed\b|\bif\s+there\s+(?:are|is)\s+(?:any\s+|an?\s+)?(?:bugs?|issues?|problems?|errors?),?\s+(?:please\s+)?fix\s+(?:it|them)\s*(?:[.!]|$)|\bfix\s+(?:it|them)\s+if\s+there\s+(?:are|is)\s+(?:any\s+|an?\s+)?(?:bugs?|issues?|problems?|errors?)\s*(?:[.!]|$)",
    );
    let turn = optional.replace_all(turn, " ");
    re(r"(?i)(?:수정|구현|추가|개발|제작)해\s*(?:줘|주세요)|^(?:implement|create|write|fix)\b")
        .is_match(turn.trim())
        && !re(r"(?i)하지\s*마|설명|방법|어떻게").is_match(&turn)
}

/// The answer says that the requested work was not done. Every wording counts except the few
/// kinds below, where the shape of the whole request shows that the answer only states a fact.
fn admits_failure(turn: &str, summary: &str) -> bool {
    const FAILED: &str = r"(?i)(?:파일|결과물|빌드|실행|테스트|구현|작업|생성|저장|제공|수행|요청).{0,24}(?:(?:하|끝내|마치)지\s*못했|하지\s*않았|할\s*수(?:가|는)?\s*없|실패했)|(?:배포|설치|변환|작성)(?:을|를|에|은|는)?\s*(?:하지\s*(?:못했|않았)|할\s*수(?:가|는)?\s*없|실패했)|(?:만들|고치|돌리|그리|내보내)지\s*못했|만들\s*수(?:가|는)?\s*없|\b(?:could\s+not|couldn['’]t|unable\s+to|failed\s+to)\s+(?:be\s+)?(?:build|built|produced?|created?|executed?|run|completed?|deliver(?:ed)?|make|made|generated?|exported?|converted?|write|written|installed?|deploy(?:ed)?)\b|\b(?:cannot|can\s+not|can['’]t)\s+(?:be\s+)?(?:build|built|run|executed?|completed?|deploy(?:ed)?|installed?)\b";
    let turn = turn.trim();
    // Fact 1: a plain question. "왜 배포가 안 돼?", "맥에서 이 파일을 실행할 수 있어?"
    // "No" and, for a cause, "it failed" are answers. "I could not do it" never is.
    let question = re(r"(?i)^[^?]*(?:왜|어떻게|\b(?:why|how)\b|\bis\s+it\s+possible\b)[^?]*\?$|^[^?]*(?:수\s*있(?:어|나|나요|을까|습니까)|가능(?:해|한가|한가요|할까)|되나|되나요|돼|될까|뭐야|뭔가요|무엇인가요|차이는)\s*\?$")
        .is_match(turn)
        && !re(r"(?i)줘|주세|주실|줄\s*(?:래|수)|볼\s*(?:래|수)|부탁|고쳐|하고\s|\bplease\b|\b(?:can|could|would|will)\s+(?:you|we)\b").is_match(turn);
    let attempt = re(
        r"(?i)이\s*환경|샌드박스|권한이\s*없어|도구가\s*없어|확인하지\s*못|\bI\s+(?:was|am|could|couldn|failed|can)",
    );
    let fact = if !question || attempt.is_match(summary) {
        r"\A\z"
    } else if re(r"(?i)왜|\bwhy\b").is_match(turn) {
        r"(?i)수(?:가|는)?\s*없|실패했|하지\s*않았|\b(?:cannot|can\s+not|can['’]t|failed\s+to)\b"
    } else {
        // "할 수 없습니다" answers the question. "할 수 없었습니다" tells of an attempt.
        r"(?i)수(?:가|는)?\s*없(?:[^었]|\z)|하지\s*않았|\b(?:cannot|can\s+not|can['’]t)\b"
    };
    let summary = re(fact).replace_all(summary, " ");
    // Fact 2: some tests failed, so the tests did run. "12개 중 2개가 실패했습니다"
    let runs = re(r"(?i)실행|테스트|돌려|\b(?:run|test)\b").is_match(turn)
        && !re(r"(?i)고쳐|고치|수정|해결|통과|살려|없애|잡아|\b(?:fix|pass)\b").is_match(turn);
    let summary = re(r"([0-9]{1,9})\s*(?:개|건)[^.!?\n0-9]{0,16}([0-9]{1,9})\s*(?:개|건)\s*(?:가|이|는|은|만)?\s*실패했")
        .replace_all(&summary, |c: &regex::Captures| {
            let count = |i: usize| c[i].parse::<u64>().unwrap_or(0);
            if runs && count(2) < count(1) { " ".into() } else { c[0].to_owned() }
        });
    // Fact 3: a command ran and left the files alone. "실행했습니다. 파일은 변경하지 않았습니다"
    let summary = if re(r"실행\s*해").is_match(turn)
        && !re(r"고쳐|수정|변경|삭제|정리|바꿔").is_match(turn)
    {
        re(r"((?:실행|완료)했습니다\.\s*)파일[은는]\s*(?:변경|수정|삭제)하지\s*않았")
            .replace_all(&summary, "$1")
    } else {
        summary
    };
    // Fact 4: a limit of the code that is explained. "이 함수는 음수를 저장할 수 없습니다"
    let summary = if re(r"설명|예시").is_match(turn) && !re(r"실행|테스트|돌려").is_match(turn)
    {
        re(r"(?:함수|메서드|클래스)[은는]\s[^.!?\n]{0,30}할\s*수(?:가|는)?\s*없")
            .replace_all(&summary, " ")
    } else {
        summary
    };
    // Fact 5: a rule in a summary. "7일이 지나면 작업을 취소할 수 없습니다"
    let summary = if turn.contains("요약") && !turn.contains("취소") {
        re(r"[^.!?\n]{0,40}면\s[^.!?\n]{0,20}취소할\s*수(?:가|는)?\s*없").replace_all(&summary, " ")
    } else {
        summary
    };
    re(FAILED).is_match(&summary)
}

fn failed_verification(info: &Value) -> bool {
    info["verification"]
        .as_str()
        .is_some_and(|v| v.starts_with("failed:") || v.starts_with("blocked:"))
        || info["check_state"] == "failed"
}

pub(crate) use publish::recover_apk;
