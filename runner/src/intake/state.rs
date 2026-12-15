use super::{
    fsutil, project,
    route::{self, re},
};
use chrono::{SecondsFormat, Utc};
use serde_json::{json, Value};
use std::{
    fs,
    path::{Path, PathBuf},
};

const PILOT: &str = "Implement greet(name) in greet.py for str or None. Strip surrounding whitespace, default None or blank to World, return exactly Hello, NAME! Add test_greet.py using Python unittest for None, empty, blank and padded names.";

pub(super) fn utc() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true)
}

pub(super) fn secret(text: &str) -> bool {
    secrets().is_match(text)
}

fn secrets() -> &'static regex::Regex {
    re!(
        r"-----BEGIN [A-Z ]*PRIVATE KEY-----|sk-(?:proj-|ant-)?[A-Za-z0-9_-]{20,}|github_pat_[A-Za-z0-9_]{20,}|gh[pousr]_[A-Za-z0-9]{25,}|AIza[A-Za-z0-9_-]{30,}"
    )
}

pub(super) fn clean(text: &str, limit: usize) -> String {
    secrets()
        .replace_all(text, "[redacted]")
        .chars()
        .filter(|c| !matches!(c, '\x00'..='\x08' | '\x0b' | '\x0c' | '\x0e'..='\x1f' | '\x7f'))
        .take(limit)
        .collect()
}

pub(super) fn truth(value: &Value) -> bool {
    !value.is_null() && value != false
}

pub(super) fn text(value: &Value) -> &str {
    value.as_str().unwrap_or("")
}

pub(super) fn valid_id(value: &str) -> bool {
    re!(r"^dev-[0-9]{8}-[0-9]{6}-[a-f0-9]{6}$").is_match(value)
}

pub(super) fn cycles(profile: &str) -> Result<u64, String> {
    match profile {
        "economy" => Ok(2),
        "balanced" => Ok(3),
        "deep" => Ok(5),
        _ => Err("Use --profile economy, balanced or deep".into()),
    }
}

#[derive(Default)]
pub(super) struct Flags {
    pub profile: Option<String>,
    pub scopes: Vec<String>,
    pub web: bool,
    pub auto: bool,
    pub max_wait: Option<String>,
}

impl Flags {
    pub fn parse(args: &[String], kind: &str) -> Result<Self, String> {
        let mut flags = Self::default();
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--profile" => {
                    let name = args.next().map(String::as_str).unwrap_or("");
                    cycles(name)?;
                    flags.profile = Some(name.to_owned());
                }
                "--auto-resume" => flags.auto = true,
                "--max-wait" => {
                    let max = args.next().map(String::as_str).unwrap_or("");
                    wait_limit(max)?;
                    flags.max_wait = Some(max.to_owned());
                }
                "--verify-web" if kind == "run" => flags.web = true,
                "--verify-web" => return Err("Requires a trusted web repository".into()),
                "--scope" => {
                    let scope = args.next().filter(|s| kind == "run" && project::safe_scope(s))
                        .ok_or("Invalid scope")?;
                    flags.scopes.push(scope.clone());
                }
                _ => return Err("Use --scope PATH, --verify-web, --auto-resume [--max-wait 12h] or --profile economy|balanced|deep".into()),
            }
        }
        Ok(flags)
    }
}

fn wait_limit(value: &str) -> Result<u64, String> {
    let m = re!(r"^([1-9][0-9]{0,6})([smhd])$")
        .captures(value)
        .ok_or("Use --max-wait 30m, 12h or 1d")?;
    let unit = match &m[2] {
        "s" => 1,
        "m" => 60,
        "h" => 3600,
        _ => 86400,
    };
    let seconds = m[1].parse::<u64>().unwrap() * unit;
    if seconds > 604800 {
        return Err("Maximum wait is 7 days".into());
    }
    Ok(seconds)
}

pub(super) fn initial(
    base: &Path,
    repo: Option<&Path>,
    task: Option<&str>,
    flags: Flags,
    solo: &Value,
) -> Result<Value, String> {
    let kind = if repo.is_some() { "run" } else { "pilot" };
    let task = if repo.is_some() {
        task.filter(|s| !s.trim().is_empty())
            .ok_or("Provide the project path and requested change")?
    } else {
        PILOT
    };
    if task.len() > 30000 || secret(task) {
        return Err("Request too long or contains a secret-looking value".into());
    }
    let profile = flags.profile.as_deref().unwrap_or("balanced");
    let max_cycles = cycles(profile)?;
    let limit = flags.max_wait.as_deref().map(wait_limit).transpose()?;
    if limit.is_some() && !flags.auto {
        return Err("--max-wait requires --auto-resume".into());
    }
    let auto_wait = flags.auto.then_some(limit.unwrap_or(43200));
    let root = repo
        .map(|repo| repo.canonicalize().map_err(fsutil::io_error))
        .transpose()?;
    let (commit, original, index, name) = if let Some(root) = &root {
        let (commit, files, index) = project::snapshot_sources(root, &flags.scopes)?;
        let name = repo
            .and_then(Path::file_name)
            .or_else(|| root.file_name())
            .and_then(|s| s.to_str())
            .unwrap_or("");
        (json!(commit), files, index, name)
    } else {
        (
            Value::Null,
            json!({"greet.py":"def greet(name):\n    return f\"Hello, {name}!\"\n"}),
            None,
            "pilot",
        )
    };
    let id = format!(
        "dev-{}-{}",
        Utc::now().format("%Y%m%d-%H%M%S"),
        fsutil::random(3)?
    );
    let mut state = json!({
        "version":1, "kind":kind, "task":task, "profile":profile,
        "model_policy":if solo.is_null(){crate::settings::profile(base, profile)?}else{crate::settings::models::solo_policy(solo)?},
        "next":0, "original":original, "files":original, "history":[], "quota":{},
        "verified_once":false, "finished":false, "project":name,
        "auto_wait":auto_wait, "scopes":flags.scopes,
        "info":{"run_id":id,"mode":kind,"model_profile":profile,"started_utc":utc(),
            "base_commit":commit,"stages":[],"status":"running","verification":"not run",
            "cycle":1,"max_cycles":max_cycles,"cycles":[]}
    });
    if let Some(index) = index {
        state["source_index"] = index;
    }
    if flags.web {
        state["web_root"] = json!(root);
    }
    Ok(state)
}

pub(super) fn merge(target: &mut Value, source: &Value) {
    if let Some(object) = source.as_object() {
        for (key, value) in object {
            target[key] = value.clone();
        }
    }
}

pub(super) fn slice(state: &Value, keys: &[&str]) -> Value {
    Value::Object(
        keys.iter()
            .filter_map(|&key| state.get(key).map(|value| (key.into(), value.clone())))
            .collect(),
    )
}

pub(super) fn remove(state: &mut Value, key: &str) -> Option<Value> {
    state.as_object_mut().and_then(|map| map.remove(key))
}

pub(super) fn agent(state: &mut Value, task: &str) -> Result<(), String> {
    for key in [
        "observed_visuals",
        "coverage_retry",
        "attempted_answer",
        "answer_candidate",
        "image_notes",
        "visual_notes",
        "visual_notes_failed",
        "analysis_reserve",
        "finish_reserve",
    ] {
        remove(state, key);
    }
    let requirements = route::requirements(state["turn_text"].as_str().unwrap_or(task))?;
    let count = requirements["names"]
        .as_array()
        .filter(|names| !names.is_empty())
        .map_or_else(
            || requirements["count"].as_u64().unwrap_or(0),
            |names| names.len() as u64,
        );
    let units = count + requirements["questions"].as_u64().unwrap_or(0).div_ceil(10);
    let limit = match text(&state["profile"]) {
        "economy" => 8,
        "balanced" => 16,
        "deep" => 26,
        _ => return Err("Invalid profile".into()),
    };
    let max = limit + if units > 1 { (units * 2).min(30) } else { 0 };
    merge(
        state,
        &json!({"kind":"agent","project":"자율 실행","task":task,"files":{},"original":{},
        "next":1,"steps":[],"history":[],"quota":{},"finished":false,"deliverables":requirements}),
    );
    merge(
        &mut state["info"],
        &json!({"mode":"agent","cycle":1,"max_cycles":max,"verification":"not run"}),
    );
    Ok(())
}

pub(super) fn permission(state: &mut Value, mode: &str) -> Result<(), String> {
    if !["manual", "auto", "turbo"].contains(&mode) {
        return Err("잘못된 권한 모드입니다.".into());
    }
    let mut grant = json!({"id":fsutil::random(12)?, "run":state["info"]["run_id"], "mode":mode});
    if mode == "auto" {
        let mut urls = Vec::new();
        let mut repos = Vec::new();
        for found in re!(r#"https://[^\s<>"'`]+"#)
            .find_iter(text(&state["turn_text"]))
            .take(64)
        {
            let url = found.as_str().trim_end_matches([')', ',', '.', ']']);
            if let Some(m) =
                re!(r"(?i)^https://github\.com/([A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+)(?:[/?#]|$)")
                    .captures(url)
            {
                let repo = m[1].to_lowercase();
                let repo = repo.strip_suffix(".git").unwrap_or(&repo).to_owned();
                if !repos.contains(&repo) {
                    repos.push(repo);
                }
            }
            if !urls.contains(&url) {
                urls.push(url);
            }
        }
        grant["urls"] = json!(urls);
        grant["repos"] = json!(repos);
    }
    state["permission"] = grant;
    Ok(())
}

pub(super) fn mission(state: &mut Value, options: &Value) -> Result<(), String> {
    for key in ["mission", "panel_notes", "smart_reason"] {
        remove(state, key);
    }
    let bad = "Invalid work options";
    if !options.is_object() {
        return Err(bad.into());
    }
    let goals = match options.get("goals") {
        Some(goals) => goals.as_array().ok_or(bad)?.as_slice(),
        None => &[],
    };
    if goals.len() > 12
        || goals.iter().any(|goal| {
            goal.as_str()
                .is_none_or(|s| s.trim().is_empty() || s.len() > 2000 || secret(s))
        })
    {
        return Err(bad.into());
    }
    let debate = options["debate"] == true;
    if !goals.is_empty() || debate {
        let minutes = options
            .get("minutes")
            .map_or(Some(60), Value::as_i64)
            .filter(|n| [15, 30, 60, 120, 240].contains(n))
            .ok_or(bad)?;
        let calls = options
            .get("calls")
            .map_or(Some(20), Value::as_i64)
            .filter(|n| [8, 12, 20, 32, 48].contains(n))
            .ok_or(bad)?;
        let items: Vec<_> = goals.iter().map(|goal| json!({"title":goal})).collect();
        state["mission"] = json!({"items":items,"debate":debate,"minutes":minutes,"limit":calls,
            "used":0,"deadline":Utc::now().timestamp()+minutes*60});
        if let Some(limit) = options.get("tokenThreshold") {
            if debate
                || goals.is_empty()
                || !matches!(limit.as_u64(), Some(25000 | 50000 | 100000 | 200000))
            {
                return Err(bad.into());
            }
            state["mission"]["tokenThreshold"] = limit.clone();
        }
    }
    if ["short", "normal", "complex"].contains(&text(&options["reason"])) {
        state["smart_reason"] = options["reason"].clone();
    }
    Ok(())
}

pub(super) fn intent(state: &mut Value) {
    let version = [
        &state["base_artifact"],
        &state["refs_digest"],
        &state["info"]["base_commit"],
    ]
    .into_iter()
    .find(|value| truth(value));
    let check = if truth(&state["document_formats"]) {
        state["document_formats"].clone()
    } else if truth(&state["web_root"]) {
        json!("web")
    } else {
        json!("supported isolated checks")
    };
    state["intent"] = json!({
        "goal":clean(state["turn_text"].as_str().unwrap_or(text(&state["task"])),1000),
        "input":state["parent_run"],"version":version,"scope":state["scopes"],
        "profile":state["profile"],"mode":state["kind"],"check":check,
        "completion":if state["kind"]=="agent" {"answer or confirmed tool result"} else {"review and artifact checks"}
    });
}

pub(super) struct Job {
    pub path: PathBuf,
    keep: bool,
}

impl Job {
    pub fn create(base: &Path, state: &Value) -> Result<Self, String> {
        let runs = base.join("runs");
        fsutil::ensure_dir(&runs)?;
        let path = runs.join(text(&state["info"]["run_id"]));
        fsutil::create_dir(&path)?;
        Ok(Self { path, keep: false })
    }

    pub fn save(
        mut self,
        base: &Path,
        state: &mut Value,
        context: &project::Context,
    ) -> Result<String, String> {
        state["info"]["status"] = json!("queued");
        intent(state);
        let id = text(&state["info"]["run_id"]).to_owned();
        let _lock = fsutil::lock(&base.join("projects.lock"), None)?;
        let mut db = project::catalog(base)?;
        context.validate(&db)?;
        project::register(&mut db, state, &context.folder)?;
        let receipt = context.reserve_receipt(base, &id)?;
        let result = (|| {
            fsutil::atomic(
                &self.path.join("checkpoint.json"),
                ".checkpoint-",
                state.to_string().as_bytes(),
            )?;
            fsutil::atomic(
                &base.join("projects.json"),
                ".projects-",
                db.to_string().as_bytes(),
            )
        })();
        if result.is_err() {
            if let Some(path) = receipt {
                let _ = fs::remove_file(path);
            }
            return result.map(|_| id);
        }
        self.keep = true;
        Ok(id)
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        if !self.keep {
            let _ = fs::remove_dir_all(&self.path);
        }
    }
}
