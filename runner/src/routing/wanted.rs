//! Which files the user asks for, judged by the AI that does the work.
//! Local rules read the request first. They cannot know every wording, so the author states its
//! own reading in one of its normal replies. That costs no extra call. It can add only formats
//! that the request names. It can take back a reading of the rules only when another AI reviews
//! the result, and that reviewer can bring the file back.
use super::course;
use super::{flag, list};
use serde_json::{json, Value};

/// Sent until the author has said which files it understood.
pub(crate) const ASK: &str = r#"
The request names file formats. Local rules may misread unusual wording, so read it yourself. Add this top-level field to your next action, at the latest to the final one: "wanted_files":{"formats":["pdf"],"reason":"one short sentence in the user's language"}. List every format in which the user wants to receive a result file, in whatever words, including a wish such as "PDF면 돼" or "Word version please". Do not list the format of supplied material, a format that the user only asks about or refuses, or one that a program is to handle. Use [] when no file is wanted. Then deliver exactly these files."#;

/// Returned once when the reply leaves open whether a named format was wanted.
pub(crate) const OPEN: &str = r#"The request names a file format that this reply does not deliver. State your reading in "wanted_files":{"formats":[...],"reason":"..."} and return the action again. Create the file first if the user wants one."#;

fn current(s: &Value) -> bool {
    let wanted = &s["info"]["wanted"];
    wanted["run"].is_string()
        && wanted["run"] == s["info"]["run_id"]
        && wanted["request"] == super::fingerprint(s)
        && wanted["steering"] == list(&s["steering"]).len()
}

/// The request and what the user added while the task was running.
fn named(s: &Value) -> Vec<(String, bool)> {
    let mut found = crate::output::mentioned(crate::output::request(s));
    for row in list(&s["steering"]) {
        found.extend(crate::output::mentioned(
            row["text"].as_str().unwrap_or_default(),
        ));
    }
    found
}

/// The author has not yet said how it reads the formats in the request.
pub(crate) fn pending(s: &Value) -> bool {
    s["kind"] == "agent" && s["info"]["run_id"].is_string() && !current(s) && !named(s).is_empty()
}

/// A final reply without the judgment leaves a format open that could have been wanted.
pub(crate) fn unclear(s: &Value, action: &Value) -> bool {
    let chosen = if action["tool"] == "handoff" {
        &action["formats"]
    } else {
        &action["files"]
    };
    pending(s)
        && named(s).iter().any(|(format, open)| {
            *open
                && !list(chosen).iter().filter_map(Value::as_str).any(|name| {
                    let end = name.rsplit('.').next().unwrap_or(name).to_ascii_lowercase();
                    end == *format || (end == "jpeg" && format == "jpg")
                })
        })
}

/// The formats that the rules had read and the author took back.
pub(crate) fn dropped(s: &Value) -> Option<&Value> {
    let wanted = &s["info"]["wanted"];
    (current(s) && flag(&wanted["dropped"])).then_some(wanted)
}

/// Take the author's reading from its reply.
pub(crate) fn hear(s: &mut Value, proposal: &Value) {
    let Some(formats) = proposal["wanted_files"]["formats"].as_array() else {
        return;
    };
    let named = named(s);
    if s["kind"] != "agent" || !s["info"]["run_id"].is_string() || named.is_empty() {
        return;
    }
    let mut wanted = Vec::new();
    for format in formats.iter().filter_map(Value::as_str) {
        let format = format.trim().trim_start_matches('.').to_ascii_lowercase();
        let format = match format.as_str() {
            "ppt" => "pptx",
            "doc" | "word" => "docx",
            "xls" | "excel" => "xlsx",
            "markdown" => "md",
            other => other,
        }
        .to_owned();
        // A format that the user never named cannot become a condition.
        if named.iter().any(|(name, _)| *name == format) && !wanted.contains(&format) {
            wanted.push(format);
        }
    }
    // A resumed or older job can have no stored requirements even though the
    // delivery gate reads a clear request. Recover it before recording a waiver.
    if !current(s) && (s["deliverables"].is_null() || s["deliverables"] == json!({})) {
        if let Ok(due) = crate::output::requirements(crate::output::request(s)) {
            if !list(&due["formats"]).is_empty() {
                s["deliverables"] = due;
            }
        }
    }
    let mut request = s["deliverables"].clone();
    let had: Vec<String> = list(&request["formats"])
        .iter()
        .filter_map(|v| v.as_str().map(str::to_owned))
        .collect();
    let first = !current(s);
    // Exact names and numbers are plain wishes. Without a second AI nobody could confirm that the
    // rules were wrong, so their reading stays.
    let fixed = !first
        || request["exact"] == true
        || flag(&request["names"])
        || s["model_policy"]["solo"].is_object();
    let mut formats: Vec<String> = had
        .iter()
        .filter(|f| fixed || wanted.contains(f) || !named.iter().any(|(name, _)| name == *f))
        .cloned()
        .collect();
    let dropped: Vec<String> = had
        .iter()
        .filter(|f| !formats.contains(f))
        .cloned()
        .collect();
    let added: Vec<String> = wanted
        .into_iter()
        .filter(|f| !formats.contains(f))
        .collect();
    formats.extend(added.iter().cloned());
    if first {
        let reason = proposal["wanted_files"]["reason"].as_str().unwrap_or("");
        s["info"]["wanted"] = json!({"run":s["info"]["run_id"],"request":super::fingerprint(s),
            "steering":list(&s["steering"]).len(),"reason":crate::output::plain(reason, 240)});
    }
    if added.is_empty() && dropped.is_empty() {
        return;
    }
    if formats.is_empty() {
        s["info"]["wanted"]["rules"] = request;
        s["deliverables"] = json!({});
    } else {
        if !dropped.is_empty() {
            s["info"]["wanted"]["rules"] = request.clone();
        }
        if !request.is_object() {
            request = json!({});
        }
        // Two PDFs and a workbook are three files. Without a stated number each format is one.
        let extra = request["count"]
            .as_u64()
            .unwrap_or(0)
            .saturating_sub(had.len() as u64);
        request["count"] = json!((formats.len() as u64 + extra).min(20));
        if let Some(map) = request.as_object_mut() {
            if !formats.iter().any(|f| f == "pdf") {
                map.remove("questions");
                map.remove("solutions");
            }
            if !formats.iter().any(|f| f == "html") {
                map.remove("interactive");
            }
        }
        request["formats"] = json!(formats);
        s["deliverables"] = request;
    }
    if !dropped.is_empty() {
        s["info"]["wanted"]["dropped"] = json!(dropped);
        course::escalate(s, "요청한 파일 형식 확인");
    }
}

/// The reviewer reads the request differently, so the reading of the rules counts again.
pub(crate) fn restore(s: &mut Value) {
    let mut rules = s["info"]["wanted"]["rules"].clone();
    if dropped(s).is_some() && rules.is_object() {
        // Keep additions even when a reviewer brings back a different format.
        for format in list(&s["deliverables"]["formats"]) {
            if let Some(formats) = rules["formats"].as_array_mut() {
                if format.is_string() && !formats.contains(format) {
                    formats.push(format.clone());
                    rules["count"] = json!(rules["count"].as_u64().unwrap_or(0).saturating_add(1));
                }
            }
        }
        s["deliverables"] = rules;
        if let Some(wanted) = s["info"]["wanted"].as_object_mut() {
            wanted.remove("dropped");
            wanted.remove("rules");
        }
    }
}
