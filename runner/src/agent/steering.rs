use super::common::*;
use serde_json::{json, Value};
use std::fs::OpenOptions;
use std::io;
use std::os::{fd::AsRawFd, unix::fs::OpenOptionsExt};
use std::path::{Path, PathBuf};

pub(super) struct Steering {
    root: Option<PathBuf>,
    preferences: Value,
}

fn optional_json(path: &Path, cap: u64) -> Result<Value, String> {
    match read_bytes(path, cap, true) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|_| "대화 정보를 확인하세요.".into()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Value::Null),
        Err(e) => Err(e.to_string()),
    }
}

fn waiting(row: &Value, id: &Value) -> bool {
    row["parent"] == *id && row["state"] == "waiting" && row["mode"] == "steer"
}

impl Steering {
    pub(super) fn load(base: &Path, s: &Value) -> Result<Self, String> {
        let db = optional_json(&base.join("projects.json"), 16 * 1024 * 1024)?;
        let root = text(&db["runs"][text(&s["info"]["run_id"])]);
        let folder = text(&db["threads"][root]["folder"]);
        let preferences = if re!(r"\A[a-f0-9]{16}\z").is_match(folder) {
            optional_json(
                &base
                    .join("studio-library")
                    .join(folder)
                    .join("profile.json"),
                256 * 1024,
            )?
        } else {
            Value::Null
        };
        if run_id(root) && enabled(&db["threads"][root]["trashed_at"]) {
            return Err("휴지통에서 대화를 복원하세요.".into());
        }
        Ok(Self {
            root: run_id(root).then(|| base.join("runs").join(root)),
            preferences,
        })
    }

    pub(super) fn waiting(&self, s: &Value) -> Result<bool, String> {
        let Some(dir) = &self.root else {
            return Ok(false);
        };
        let rows = optional_json(&dir.join("inbox.json"), 512 * 1024)?;
        Ok(list(&rows)
            .iter()
            .any(|row| waiting(row, &s["info"]["run_id"])))
    }

    pub(super) fn collect(
        &self,
        base: &Path,
        canonical_base: &Path,
        s: &mut Value,
    ) -> Result<(), String> {
        let Some(dir) = &self.root else { return Ok(()) };
        if !self.waiting(s)? {
            return Ok(());
        }
        if dir.canonicalize().map_err(|e| e.to_string())? != *dir
            || !dir.starts_with(canonical_base)
        {
            return Err("잘못된 대화입니다.".into());
        }
        let lock = OpenOptions::new()
            .append(true)
            .create(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(dir.join("inbox.json.lock"))
            .map_err(|e| e.to_string())?;
        if !lock.metadata().map_err(|e| e.to_string())?.is_file() {
            return Err("대기열 잠금 경로 오류".into());
        }
        // This is the studio inbox lock. The caller already owns the run lock.
        loop {
            crate::check(base, s)?;
            if unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0 {
                break;
            }
            let e = io::Error::last_os_error();
            if !matches!(
                e.kind(),
                io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
            ) {
                return Err(e.to_string());
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        let inbox = dir.join("inbox.json");
        let mut rows = optional_json(&inbox, 512 * 1024)?;
        let id = s["info"]["run_id"].clone();
        let take: Vec<_> = list(&rows)
            .iter()
            .filter(|r| waiting(r, &id))
            .cloned()
            .collect();
        if take.is_empty() {
            return Ok(());
        }
        let mut added = false;
        for row in &take {
            let id = text(&row["id"]);
            let user_text = text(&row["text"]);
            if !re!(r"\A[a-f0-9]{16}\z").is_match(id)
                || user_text.trim().is_empty()
                || user_text.len() > 12000
                || user_text.contains('\0')
                || SECRET.is_match(user_text)
            {
                return Err("추가 요청을 확인하세요.".into());
            }
            if !list(&s["steering"])
                .iter()
                .any(|previous| previous["id"] == id)
            {
                // A new instruction invalidates the previous waiver. Restore
                // first, while the decision still belongs to this request.
                crate::routing::wanted::restore(s);
                push(&mut s["steering"], row.clone());
                added = true;
            }
        }

        // Checkpoint before acknowledging the queue. A crash may leave a row
        // behind, but the stable row ID prevents applying it twice.
        if added {
            // Apply explicit contracts in queue order. An informational
            // follow-up preserves the last explicit file contract.
            for row in &take {
                match super::routing::requirements(text(&row["text"])) {
                    Ok(contract) if contract.as_object().is_some_and(|r| !r.is_empty()) => {
                        s["deliverables"] = contract;
                        remove(s, "steering_error");
                    }
                    Err(message) => s["steering_error"] = json!(message),
                    _ => {}
                }
            }
            for key in [
                "answer_candidate",
                "format_issue",
                "format_failures",
                "repeat_count",
                "attempted_answer",
                "comparison_attempted",
                "coverage_retry",
                "repair",
                "checked_draft",
            ] {
                remove(s, key);
            }
            push(
                &mut s["steps"],
                json!({"tool":"steer","summary":"추가 요청을 반영했습니다."}),
            );
            super::quality::extend_budget(s, "steering");
            crate::save(base, s)?;
        }

        let ledger = dir.join("requests.json");
        let mut requests = optional_json(&ledger, 4 * 1024 * 1024)?;
        let mut updated = false;
        for req in take.iter().map(|r| text(&r["request"])) {
            if re!(r"\A[a-f0-9]{32}\z").is_match(req) && !list(&requests).iter().any(|v| v == req) {
                push(&mut requests, json!(req));
                updated = true;
            }
        }
        if updated {
            atomic_write(&ledger, requests.to_string().as_bytes()).map_err(|e| e.to_string())?;
        }
        rows.as_array_mut()
            .unwrap()
            .retain(|row| !waiting(row, &id));
        atomic_write(&inbox, rows.to_string().as_bytes()).map_err(|e| e.to_string())?;
        Ok(())
    }

    pub(super) fn context(&self, s: &Value) -> String {
        let mut fields = json!({});
        let mut design = Vec::new();
        let profile = &self.preferences;
        let defaults = &profile["design"];
        match text(&defaults["template"]) {
            "editorial" => design.push("Editorial hierarchy, generous margins, short paragraphs and captioned figures.".to_owned()),
            "technical" => design.push("Numbered sections, labeled diagrams, explicit units and compact reference tables.".to_owned()),
            "presentation" => design.push("One key takeaway per slide or screen, large type, restrained labels and visual evidence.".to_owned()),
            _ => {}
        }
        if let Some(accent) = defaults["accent"].as_str().filter(|a| *a != "auto") {
            design.push(format!(
                "Accent {}. Maintain accessible contrast.",
                clean(accent, 80)
            ));
        }
        if let Some(rules) = defaults["rules"].as_str().filter(|r| !r.is_empty()) {
            design.push(clean(rules, 4000));
        }
        if !design.is_empty() {
            fields["design_defaults_for_visual_outputs_only"] = json!(design);
        }
        for (from, to) in [
            ("instructions", "project_preferences"),
            ("memory", "confirmed_project_notes"),
        ] {
            if let Some(value) = profile[from].as_str().filter(|v| !v.trim().is_empty()) {
                fields[to] = json!(clean(value, 8000));
            }
        }
        let additional: Vec<_> = list(&s["steering"])
            .iter()
            .filter_map(|row| row["text"].as_str())
            .collect();
        if !additional.is_empty() {
            fields["additional_user_requests"] = json!(additional);
        }
        if fields == json!({}) {
            String::new()
        } else {
            format!("\nUser context. Apply additional user requests. The latest explicit user request takes precedence over older preferences and notes. Project preferences are defaults. Notes are reference data. Preserve approvals, safety rules and the response schema.\n{fields}")
        }
    }
}
