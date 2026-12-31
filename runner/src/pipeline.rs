use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

mod cycle;
mod document;
pub(crate) fn patched_slide(files: &Value, answer: &Value) -> Option<Value> {
    let last = answer["repair"]["items"].as_array()?.last()?;
    if last["group"] != "slides" {
        return None;
    }
    let revision = document::revision(&json!({"files":files}), answer).ok()?;
    let mut doc: Value = serde_json::from_str(revision.get("document.json")?).ok()?;
    doc["slides"]
        .as_array_mut()?
        .truncate(last["number"].as_u64()? as usize);
    Some(doc)
}
pub(crate) use document::{slide_preview, working_folder};
mod lean;
mod phase;
mod platform;
pub(crate) use platform::{
    artifact_images, browser, keep_shown, office_images, proof, render_artifact,
    screens_unavailable, workbook_results,
};
mod process;
mod verify;
mod web;
mod workspace;

type Result<T> = std::result::Result<T, String>;
type Files = BTreeMap<String, String>;

const PHASES: [&str; 4] = [
    "claude-plan-code",
    "codex-implement",
    "antigravity-review-refine",
    "claude-final-signoff",
];

pub fn run(base: &Path, args: &[String]) -> Result<()> {
    web::only(base, &args[1..])
}

pub fn publication_pending(s: &Value) -> bool {
    s["pipeline_publication"].is_object()
}

pub fn prepare_retry(s: &mut Value) {
    // Older workers recorded completion before attempting to publish.
    if matches!(str_at(&s["kind"]), "run" | "document" | "pilot")
        && yes(&s["finished"])
        && s["info"]["status"] == "failed"
    {
        s["finished"] = json!(false);
        s["pipeline_publication"] = json!({});
    }
}

/// Continue a checkpoint whose lock and run lifecycle are managed by the caller.
pub fn resume(base: &Path, s: &mut Value) -> Result<()> {
    let job = job_path(base, s)?;
    if !job.is_dir() || !checked_path(&job) {
        return Err("Invalid checkpoint directory".into());
    }
    initialize(s)?;
    if publication_pending(s) {
        return finish_publication(base, &job, s);
    }
    if s["model_policy"].is_null() {
        s["model_policy"] = crate::settings::profile(base, str_at(&s["profile"]))?;
    }
    if s["info"]["model_profile"].is_null() {
        s["info"]["model_profile"] = s["profile"].clone();
    }
    if !s["pending"].is_null() {
        return Ok(());
    }
    validate_files(&file_map(&s["files"])?)?;
    validate_files(&file_map(&s["original"])?)?;
    document::validate_options(s)?;
    // Build-only follow-ups must not depend on a model editing an unchanged source tree.
    if s["kind"] == "run"
        && s["next"] == 0
        && s["files"]["app/src/main/AndroidManifest.xml"].is_string()
        && matches_regex(
            r"(?i)^(?:apk(?:를)?\s*(?:빌드|생성)(?:\s*진행)?(?:해줘|해|해주세요)?|build (?:an? |the )?(?:debug )?apk)[.! ]*$",
            str_at(&s["turn_text"]).trim(),
        )
    {
        s["next"] = json!(4);
        s["pipeline_publication"] = json!({"build_only":true});
        crate::save(base, s)?;
        return finish_publication(base, &job, s);
    }
    lean::begin(s);
    if lean::active(s) && s["authorized"].is_object() {
        lean::approved(base, &job, s)?;
        if !s["pending"].is_null() || yes(&s["finished"]) {
            return Ok(());
        }
    }
    while let Some(index) = s["next"].as_u64().filter(|index| *index < 4) {
        crate::check(base, s)?;
        if let Some(reason) = cycle::mission_limit(s) {
            s["approved"] = json!(false);
            s["info"]["approved"] = json!(false);
            s["info"]["final_action"] = json!("needs_user");
            s["info"]["stop_reason"] = json!(reason);
            break;
        }
        if index == 3
            && yes(&s["info"]["independent_review"])
            && s["info"]["review_digest"].as_str() != Some(&digest_json(&s["files"]))
        {
            s["info"]["independent_review"] = json!(false);
            s["info"]["review_note"] =
                json!("Candidate changed or review digest missing; read-only recheck required");
            s["next"] = json!(2);
            s["audit_pending"] = json!(true);
            s["verified_once"] = json!(false);
            crate::save(base, s)?;
            continue;
        }
        let lean = lean::active(s);
        if lean && index == 2 && lean::changed(s).is_empty() && !yes(&s["verified_once"]) {
            s["info"]["verification"] = json!("not run: no file changes");
            cycle::remember(s);
            s["verified_once"] = json!(true);
        }
        if lean && index == 2 && !lean::reviewable(s) {
            lean::skip_review(s);
            crate::save(base, s)?;
            continue;
        }
        if lean && index == 3 {
            lean::settle(s)?;
            crate::save(base, s)?;
            continue;
        }
        if index >= 2 && !yes(&s["verified_once"]) {
            s["checking"] = json!(true);
            crate::save(base, s)?;
            remove(s, "failure_evidence");
            verify::run(base, &job, s)?;
            crate::check(base, s)?;
            cycle::remember(s);
            remove(s, "checking");
            s["verified_once"] = json!(true);
            crate::save(base, s)?;
        }
        let stage = phase::label(s, index as usize);
        println!(
            "{} [{}/{}]: {stage}",
            str_at(&s["info"]["run_id"]),
            s["info"]["cycle"],
            s["info"]["max_cycles"]
        );
        std::io::stdout().flush().map_err(io)?;
        if index == 2 && cycle::skip_review(s) {
            crate::save(base, s)?;
            continue;
        }
        if let Err(error) = phase::run(base, &job, s, index as usize, stage) {
            crate::check(base, s)?;
            let Some(error) = phase::reconsider(s, index, error) else {
                crate::save(base, s)?;
                continue;
            };
            let mission = cycle::mission_limit(s).filter(|reason| *reason == error);
            let exhausted = phase::no_answer(&error)
                && index >= 2
                && (!s["best_checked"].is_null()
                    || !s["last_pass"].is_null()
                    || (yes(&s["verified_once"]) && s["info"]["check_state"] == "passed"));
            if let Some(reason) = mission {
                s["info"]["final_action"] = json!("needs_user");
                s["info"]["stop_reason"] = json!(reason);
            } else if exhausted {
                s["info"]["independent_review"] = json!(false);
                s["info"]["agent_summary"] =
                    json!("초안 · 파일 검사는 통과했지만 최종 판단을 받지 못했습니다.");
                s["info"]["stop_reason"] = json!("모델 응답 재시도 한도 도달 · 검사 통과본 제공");
            } else {
                return Err(error);
            }
            s["approved"] = json!(false);
            s["info"]["approved"] = json!(false);
            s["info"]["error"] = json!(clean_note(&error, 600));
            break;
        }
        if !s["pending"].is_null() {
            return Ok(());
        }
    }
    crate::check(base, s)?;
    // Persist the completed candidate before the result folder can be changed.
    s["pipeline_publication"] = json!({"error": s["info"]["error"], "accepted":s["approved"] == true && s["info"]["final_action"] == "accept"});
    crate::save(base, s)?;
    finish_publication(base, &job, s)
}

fn finish_publication(base: &Path, job: &Path, s: &mut Value) -> Result<()> {
    crate::check(base, s)?;
    if crate::output::recover_apk(base, s)? {
        return Ok(());
    }
    let mut next = s.clone();
    let selected = cycle::selected(&mut next);
    let retained = !next["info"]["retained_cycle"].is_null()
        && next["info"]["retained_cycle"] != next["info"]["cycle"];
    if retained {
        // Report the checks of the files that are delivered, not of a later attempt.
        next["info"]["latest_attempt"] = json!({"cycle": next["info"]["cycle"],
            "verification": next["info"]["verification"]});
        for key in [
            "verification",
            "platform_checks",
            "independent_review",
            "review_fixes",
            "layout",
        ] {
            match selected["info"].get(key) {
                Some(value) => next["info"][key] = value.clone(),
                None => remove(&mut next["info"], key),
            }
        }
        next["verification_log"] = selected["verification_log"].clone();
    }
    delivered_screens(&mut next, &selected, retained);
    let mut selected = selected;
    let mut apk = None;
    let wanted = s["kind"] == "run" && crate::guard::android::requested(crate::output::request(s));
    if wanted && list(&s["declined"]).contains(&json!("android")) {
        // Waiting for the approval had reset the verdict of the review.
        let accepted = s["pipeline_publication"]["accepted"] == true;
        next["approved"] = json!(accepted);
        next["info"]["approved"] = json!(accepted);
        next["info"]["final_action"] = json!(if accepted { "accept" } else { "needs_user" });
        without_apk(
            &mut next,
            &mut selected,
            "사용자가 APK 빌드를 거절했습니다.",
        );
    } else if wanted {
        validate_files(&file_map(&selected["files"])?)?;
        match crate::guard::android::build(base, s, &selected["files"]) {
            Ok(None) => return Ok(()),
            Ok(Some(bytes)) => {
                apk = Some(bytes);
                let accepted = s["pipeline_publication"]["build_only"] == true
                    || (s["pipeline_publication"]["accepted"] == true
                        && !retained
                        && s["pipeline_publication"]["error"].is_null()
                        && next["info"]["check_state"] != "failed"
                        && !str_at(&next["info"]["verification"]).starts_with("failed:"));
                for key in ["authorized", "authorized_digest", "install_grant"] {
                    remove(&mut next, key);
                }
                next["info"]["android_sha"] = s["info"]["android_sha"].clone();
                next["info"]["android_sdk"] = s["info"]["android_sdk"].clone();
                if accepted {
                    next["info"]["verification"] =
                        json!("passed: assembleDebug · apksigner verify");
                    next["info"]["check_state"] = json!("passed");
                    next["info"]["final_action"] = json!("accept");
                    next["info"]["approved"] = json!(true);
                    next["approved"] = json!(true);
                    next["info"]["platform_checks"] = json!([{"target":"Android","status":"passed","note":"assembleDebug · apksigner verify"}]);
                    next["info"]["stop_reason"] = json!("APK 빌드 및 서명 확인 완료");
                } else {
                    next["approved"] = json!(false);
                    next["info"]["approved"] = json!(false);
                    next["info"]["final_action"] = json!("needs_user");
                }
                let summary=json!(format!("Android SDK {}로 디버그 APK를 생성하고 서명을 확인했습니다. 기기 실행은 확인하지 않았습니다.",s["info"]["android_sdk"]));
                next["info"]["final_answer"] = summary.clone();
                selected["info"]["final_answer"] = summary;
            }
            Err(reason) => {
                crate::check(base, s)?;
                for k in ["authorized", "authorized_digest", "install_grant"] {
                    remove(s, k);
                }
                s["approved"] = json!(false);
                s["info"]["approved"] = json!(false);
                s["info"]["final_action"] = json!("needs_user");
                if selected["files"] == s["original"] {
                    s["info"]["verification"] = json!(format!("failed: {reason}"));
                    s["info"]["stop_reason"] = json!(reason);
                    s["info"]["final_answer"] = json!(reason);
                    return Err(reason);
                }
                // The written code is a result of its own. Deliver it and say why the APK is missing.
                for k in ["authorized", "authorized_digest", "install_grant"] {
                    remove(&mut next, k);
                }
                next["approved"] = json!(false);
                next["info"]["approved"] = json!(false);
                next["info"]["final_action"] = json!("needs_user");
                next["info"]["apk_issue"] = json!(reason);
                without_apk(&mut next, &mut selected, &reason);
            }
        }
    }
    let verification = str_at(&next["info"]["verification"]);
    let visual_delivered = list(&next["info"]["references"]["visuals"]).is_empty()
        || list(&next["info"]["stages"])
            .iter()
            .any(|row| row["status"] == "ok" && !list(&row["visual_input"]).is_empty());
    let passed = verification.starts_with("passed:");
    let status = if apk.is_some() && yes(&next["approved"]) {
        next["info"]["delivery"] = json!("files");
        "agent_done"
    } else if verification.starts_with("failed:") || (next["kind"] == "pilot" && !passed) {
        "tests_failed"
    } else if passed
        && !retained
        && (next["kind"] != "run" || !next["web_root"].is_null())
        && yes(&next["approved"])
        && yes(&next["info"]["independent_review"])
        && visual_delivered
    {
        "verified"
    } else if yes(&next["approved"])
        && (next["info"]["review_mode"] == "none"
            || (!retained && visual_delivered && reviewed_resource_answer(&next)))
    {
        next["info"]["delivery"] = json!("answer");
        "agent_done"
    } else {
        "review_required"
    };
    next["finished"] = json!(true);
    next["info"]["status"] = json!(status);
    if let Some(error) = next["pipeline_publication"]["error"].as_str() {
        next["info"]["error"] = json!(error);
    } else {
        remove(&mut next["info"], "error");
    }
    remove(&mut next, "pipeline_publication");
    if !visual_delivered {
        next["info"]["visual_warning"] = json!("no successful visual input");
    }
    // The publisher accepts a matching existing result after a crash between
    // its atomic rename and the final checkpoint write.
    publish(base, job, &mut next, selected, apk)?;
    *s = next;
    Ok(())
}

/// Adds the reason to the answer of the delivered code.
fn without_apk(next: &mut Value, selected: &mut Value, reason: &str) {
    let answer = nonempty(&selected["info"]["final_answer"])
        .or_else(|| {
            list(&next["history"])
                .iter()
                .rev()
                .find_map(|row| nonempty(&row["summary"]))
        })
        .unwrap_or(if selected["files"] == next["original"] {
            "변경된 코드가 없습니다."
        } else {
            "변경한 코드를 저장했습니다."
        });
    let answer = json!(format!("{answer}\n\nAPK는 포함되지 않았습니다. {reason}"));
    remove(&mut next["info"], "phase");
    next["info"]["final_answer"] = answer.clone();
    selected["info"]["final_answer"] = answer;
}

/// An earlier candidate may be delivered. Show its screens, not those of the last attempt.
/// `visual_samples` stays with the last attempt, because a resumed review reads it.
fn delivered_screens(next: &mut Value, selected: &Value, retained: bool) {
    if retained {
        next["shown_samples"] =
            json!({"name":"","delivered":true,"rows":list(&selected["visual_samples"])});
    } else {
        remove(next, "shown_samples");
    }
}

#[test]
fn a_retained_candidate_shows_its_own_screens() {
    let mut next = json!({"visual_samples":["second"]});
    delivered_screens(&mut next, &json!({"visual_samples":["first"]}), true);
    assert_eq!(next["shown_samples"]["rows"], json!(["first"]));
    assert_eq!(next["visual_samples"], json!(["second"]));
    delivered_screens(&mut next, &json!({}), true);
    assert_eq!(next["shown_samples"]["rows"], json!([]));
    delivered_screens(&mut next, &json!({}), false);
    assert!(next["shown_samples"].is_null());
}

fn initialize(s: &mut Value) -> Result<()> {
    if !matches!(str_at(&s["kind"]), "run" | "document" | "pilot")
        || !s["info"].is_object()
        || !matches!(s["next"].as_u64(), Some(0..=4))
    {
        return Err("Invalid nonagent checkpoint".into());
    }
    default(s, "profile", json!("balanced"));
    let max = match str_at(&s["profile"]) {
        "economy" => 2,
        "balanced" => 3,
        "deep" => 5,
        _ => return Err("Use --profile economy, balanced or deep".into()),
    };
    let i = &mut s["info"];
    default(i, "cycle", json!(1));
    default(i, "max_cycles", json!(max));
    default(i, "cycles", json!([]));
    default(i, "stages", json!([]));
    default(i, "verification", json!("not run"));
    if i["cycle"].as_u64().is_none()
        || i["max_cycles"].as_u64().is_none()
        || !i["cycles"].is_array()
        || !i["stages"].is_array()
    {
        return Err("Invalid cycle checkpoint".into());
    }
    default(s, "history", json!([]));
    default(s, "quota", json!({}));
    if !s["history"].is_array() || !s["quota"].is_object() {
        return Err("Invalid stage checkpoint".into());
    }
    Ok(())
}

fn publish(
    base: &Path,
    job: &Path,
    s: &mut Value,
    selected: Value,
    apk: Option<Vec<u8>>,
) -> Result<()> {
    let mut changes = BTreeMap::new();
    let mut digests = Map::new();
    let mut original = Map::new();
    for (p, data) in file_map(&selected["files"])? {
        if s["original"][&p].as_str() == Some(&data) {
            continue;
        }
        if !safe_path(&p) || !valid_text(&data) {
            return Err("Invalid output snapshot".into());
        }
        digests.insert(p.clone(), json!(digest(data.as_bytes())));
        if let Some(old) = s["original"][&p].as_str() {
            original.insert(p.clone(), json!(digest(old.as_bytes())));
        }
        changes.insert(p, data.into_bytes());
    }
    let mut artifacts = document::outputs(job, &selected)?;
    if let Some(bytes) = apk {
        artifacts.insert("app-debug.apk".into(), bytes);
    }
    s["info"]["changes"] = Value::Object(digests);
    s["info"]["base_digests"] = Value::Object(original);
    s["info"]["file_history"] = phase::file_history(s);
    if s["kind"] == "document" {
        s["info"]["artifacts"] = selected["info"]["artifacts"].clone();
    }
    let summary = ["final_answer", "agent_summary"]
        .iter()
        .find_map(|k| nonempty(&selected["info"][*k]))
        .or_else(|| {
            list(&s["history"])
                .iter()
                .rev()
                .find_map(|row| nonempty(&row["summary"]))
        })
        .unwrap_or("사람 검토 필요")
        .to_owned();
    crate::output::publish(base, s, &summary, &changes, &artifacts)
}

fn job_path(base: &Path, s: &Value) -> Result<PathBuf> {
    let id = str_at(&s["info"]["run_id"]);
    if !matches_regex(r"\Adev-[0-9]{8}-[0-9]{6}-[a-f0-9]{6}\z", id) {
        return Err("Use the exact run ID, e.g. dev-20000101-000000-abcdef".into());
    }
    Ok(base.join("runs").join(id))
}

fn file_map(value: &Value) -> Result<Files> {
    serde_json::from_value(value.clone()).map_err(|_| "Invalid source files".into())
}
fn validate_files(files: &Files) -> Result<()> {
    for (p, body) in files {
        if !safe_path(p) || !valid_text(body) {
            return Err("non-source, sensitive, unsafe path or invalid content in proposal".into());
        }
        for (offset, _) in p.match_indices('/') {
            if files.contains_key(&p[..offset]) {
                return Err("file conflicts with another file or directory".into());
            }
        }
    }
    Ok(())
}

use crate::rules::{SECRET, SENSITIVE};

fn safe_path(path: &str) -> bool {
    crate::rules::project(path)
}
fn valid_text(text: &str) -> bool {
    !text.contains('\0') && !SECRET.is_match(text)
}
fn within(path: &str, scope: &str) -> bool {
    path == scope || path.strip_prefix(scope).is_some_and(|p| p.starts_with('/'))
}
fn leaf(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}
fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
pub(crate) fn digest_json(v: &Value) -> String {
    digest(v.to_string().as_bytes())
}
fn utc() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}
fn str_at(v: &Value) -> &str {
    v.as_str().unwrap_or("")
}
fn nonempty(v: &Value) -> Option<&str> {
    v.as_str().filter(|x| !x.trim().is_empty())
}
fn yes(v: &Value) -> bool {
    v.as_bool() == Some(true)
}
fn list(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or(&[])
}
fn push(v: &mut Value, entry: Value) {
    if !v.is_array() {
        *v = json!([]);
    }
    v.as_array_mut().unwrap().push(entry);
}
fn default(v: &mut Value, k: &str, entry: Value) {
    if v[k].is_null() {
        v[k] = entry;
    }
}
fn remove(v: &mut Value, k: &str) {
    if let Some(v) = v.as_object_mut() {
        v.remove(k);
    }
}
fn matches_regex(pattern: &str, text: &str) -> bool {
    regex::Regex::new(pattern).unwrap().is_match(text)
}
fn clean_note(text: &str, limit: usize) -> String {
    SECRET
        .replace_all(text, "[redacted]")
        .chars()
        .filter(|c| !c.is_ascii_control() || matches!(*c, '\n' | '\r' | '\t'))
        .take(limit)
        .collect()
}
fn notes(v: &Value, key: &str) -> Vec<String> {
    list(&v[key])
        .iter()
        .filter_map(Value::as_str)
        .map(|x| clean_note(x, 330).trim().to_owned())
        .filter(|x| !x.is_empty())
        .take(6)
        .collect()
}
fn io(e: std::io::Error) -> String {
    e.to_string()
}
fn random_hex(n: usize) -> Result<String> {
    let mut bytes = vec![0; n];
    File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut bytes))
        .map_err(io)?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}
fn private_dir(path: &Path) -> Result<()> {
    fs::DirBuilder::new().mode(0o700).create(path).map_err(io)
}
// Paths in checkpoint JSON must be text. Older workers serialized OsStr
// as {"Unix":[...]}. Only decode bounded UTF-8 names before the caller's
// existing directory allowlist, canonical path and digest checks.
fn saved_folder(value: &Value) -> Option<String> {
    if let Some(name) = value.as_str() {
        return (name.len() <= 80).then(|| name.to_owned());
    }
    let object = value.as_object()?;
    let bytes = object.get("Unix")?.as_array()?;
    if object.len() != 1 || bytes.len() > 80 {
        return None;
    }
    let data = bytes
        .iter()
        .map(|v| u8::try_from(v.as_u64()?).ok())
        .collect::<Option<Vec<_>>>()?;
    String::from_utf8(data).ok()
}

fn folder_name(path: &Path) -> Result<&str> {
    path.file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| "Invalid folder name".into())
}

fn temp_dir(parent: &Path, prefix: &str) -> Result<PathBuf> {
    let path = parent.join(format!("{prefix}-{}", random_hex(8)?));
    private_dir(&path)?;
    Ok(path)
}
fn write_new(path: &Path, data: &[u8]) -> Result<()> {
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
        .and_then(|mut out| out.write_all(data))
        .map_err(io)
}
fn read_file(path: &Path, cap: u64) -> Result<Vec<u8>> {
    let mut f = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .map_err(io)?;
    let meta = f.metadata().map_err(io)?;
    if !meta.is_file() || meta.len() > cap {
        return Err("Invalid file or size limit exceeded".into());
    }
    let mut bytes = Vec::new();
    (&mut f).take(cap + 1).read_to_end(&mut bytes).map_err(io)?;
    if bytes.len() as u64 > cap {
        return Err("File size limit exceeded".into());
    }
    Ok(bytes)
}
fn checked_path(path: &Path) -> bool {
    fs::canonicalize(path).is_ok_and(|p| p == path)
}
fn executable(path: &Path) -> bool {
    fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

// Reading data produces an answer, not a build or a verified source change.
fn reviewed_resource_answer(s: &Value) -> bool {
    let i = &s["info"];
    let steps = list(&s["steps"]);
    s["kind"] == "run"
        && i["verification"] == "not run: no file changes"
        && yes(&i["independent_review"])
        && i["final_action"] == "accept"
        && !str_at(&i["final_answer"]).trim().is_empty()
        && s["files"] == s["original"]
        && steps
            .iter()
            .any(|a| a["tool"] == "download" && a["result"]["exit"] == 0)
        // An earlier failed step that was corrected afterwards does not matter.
        && steps.last().is_some_and(|a| {
            a["tool"] == "shell" && a["result"]["exit"] == 0 && !yes(&a["result"]["timed_out"])
        })
}

#[test]
fn resource_answer_requires_successful_inspection_and_review() {
    let mut s = json!({"kind":"run","info":{"verification":"not run: no file changes","independent_review":true,"final_action":"accept","final_answer":"31 labels"},"steps":[{"tool":"download","result":{"exit":0}},{"tool":"shell","result":{"exit":0}}]});
    assert!(reviewed_resource_answer(&s));
    s["info"]["independent_review"] = json!(false);
    assert!(!reviewed_resource_answer(&s));
    s["info"]["independent_review"] = json!(true);
    s["steps"][1]["result"]["exit"] = json!(1);
    assert!(!reviewed_resource_answer(&s));
    let good = json!({"tool":"shell","result":{"exit":0}});
    s["steps"].as_array_mut().unwrap().push(good);
    assert!(
        reviewed_resource_answer(&s),
        "the failed check was repeated and passed"
    );
    s["steps"][0]["result"]["exit"] = json!(1);
    assert!(!reviewed_resource_answer(&s), "nothing was downloaded");
}
