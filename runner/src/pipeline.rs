use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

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
mod phase;
mod platform;
pub(crate) use platform::{artifact_images, browser, proof, render_artifact};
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
        if let Err(error) = phase::run(base, &job, s, index as usize, stage) {
            crate::check(base, s)?;
            let mission = cycle::mission_limit(s).filter(|reason| *reason == error);
            let exhausted =
                matches_regex(r"(?i)retry.exhausted|transient errors exhausted", &error)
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
    s["pipeline_publication"] = json!({"error": s["info"]["error"]});
    crate::save(base, s)?;
    finish_publication(base, &job, s)
}

fn finish_publication(base: &Path, job: &Path, s: &mut Value) -> Result<()> {
    crate::check(base, s)?;
    let mut next = s.clone();
    let verification = str_at(&next["info"]["verification"]);
    let visual_delivered = list(&next["info"]["references"]["visuals"]).is_empty()
        || list(&next["info"]["stages"])
            .iter()
            .any(|row| row["status"] == "ok" && !list(&row["visual_input"]).is_empty());
    let passed = verification.starts_with("passed:");
    let status = if verification.starts_with("failed:") || (next["kind"] == "pilot" && !passed) {
        "tests_failed"
    } else if passed
        && (next["kind"] != "run" || !next["web_root"].is_null())
        && yes(&next["approved"])
        && yes(&next["info"]["independent_review"])
        && visual_delivered
    {
        "verified"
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
    publish(base, job, &mut next)?;
    *s = next;
    Ok(())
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

fn publish(base: &Path, job: &Path, s: &mut Value) -> Result<()> {
    let selected = cycle::selected(s);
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
    let artifacts = document::outputs(job, &selected)?;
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

static SENSITIVE: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(r"(?i)secret|credential|password|private[_-]?key|token|\A(?:google-services\.json|vendor|node_modules|dist|build|coverage|fixtures_private)\z").unwrap()
});
static SOURCE: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(r"(?i)\.(?:rb|py|js|jsx|ts|tsx|mjs|cjs|go|rs|swift|java|kt|kts|c|cc|cpp|h|hpp|cs|html|css|scss|vue|svelte|sh|sql|md|txt|json|ya?ml|toml|xml|proto|dart|gradle|pbxproj|xcscheme|storyboard|xib|csproj|sln|php|r|m|mm|graphql|prisma|cmake|csv|tsv|geojson|sha256|command)\z").unwrap()
});
static SECRET: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(r"-----BEGIN [A-Z ]*PRIVATE KEY-----|(?:sk-(?:proj-|ant-)?[A-Za-z0-9_-]{20,}|github_pat_[A-Za-z0-9_]{20,}|gh[pousr]_[A-Za-z0-9]{25,}|AIza[A-Za-z0-9_-]{30,})").unwrap()
});

fn safe_scope(path: &str) -> bool {
    !path.is_empty()
        && path.split('/').all(|part| {
            part.chars()
                .next()
                .is_some_and(|c| c.is_alphanumeric() || c == '_')
                && part
                    .chars()
                    .all(|c| c.is_alphanumeric() || " ._@+-".contains(c))
                && !SENSITIVE.is_match(part)
        })
}
fn safe_path(path: &str) -> bool {
    let name = leaf(path);
    path.len() <= 180
        && safe_scope(path)
        && !matches!(name, "package-lock.json" | "pnpm-lock.yaml" | "yarn.lock")
        && (SOURCE.is_match(path)
            || matches!(
                name,
                "Makefile" | "Dockerfile" | "Gemfile" | "Info.plist" | "go.mod" | "go.sum"
            ))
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
fn digest_json(v: &Value) -> String {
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
