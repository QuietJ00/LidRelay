#[cfg(test)]
use super::tests::{check, invoke, save};
use super::{flag, list, model_phase, PROVIDERS};
#[cfg(not(test))]
use crate::{check, runtime::metered, save};

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
fn metered(
    base: &Path,
    s: &Value,
    provider: &str,
    model: &str,
    effort: &str,
    prompt: &str,
    images: &[String],
    tag: &str,
    timeout: u64,
    _schema: Option<&Value>,
    _row: &mut Value,
) -> Result<Value, String> {
    invoke(
        base, s, provider, model, effort, prompt, images, tag, timeout,
    )
}
use serde_json::{json, Value};
use std::path::Path;

const EFFORTS: [&str; 6] = ["minimal", "low", "medium", "high", "xhigh", "max"];

pub(super) fn valid_model(model: &str) -> bool {
    !model.is_empty()
        && model.len() <= 64
        && model.as_bytes()[0].is_ascii_alphanumeric()
        && model
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

fn pair(value: &Value) -> Option<(&str, &str)> {
    let a = value.as_array()?;
    if a.len() != 2 {
        return None;
    }
    let model = a[0].as_str()?;
    let effort = a[1].as_str()?;
    (valid_model(model) && (effort == "default" || EFFORTS.contains(&effort)))
        .then_some((model, effort))
}

fn stage<'a>(policy: &'a Value, provider: &str, phase: usize) -> Option<(&'a str, &'a str)> {
    let specs = policy.get(provider)?;
    (phase < 4).then_some(())?;
    pair(specs).or_else(|| {
        let stages = specs.as_array()?;
        (stages.len() == 4).then_some(())?;
        pair(&stages[phase])
    })
}

pub(super) fn pin(s: &Value, phase: usize) -> Option<&'static str> {
    let pin = s["model_policy"]["providers"][model_phase(phase)].as_str()?;
    PROVIDERS.into_iter().find(|p| *p == pin)
}

pub(super) fn spec<'a>(
    s: &'a Value,
    key: &str,
    phase: usize,
    load: &str,
) -> Option<(&'a str, &'a str)> {
    let phase = model_phase(phase);
    let base = stage(&s["model_policy"], key, phase)?;
    if phase >= 2 {
        return Some(base);
    }
    let index = match load {
        "light" => 0,
        "normal" => 1,
        _ => return Some(base),
    };
    let tier = pair(&s["model_policy"]["tiers"][key][index]);
    tier.filter(|(_, effort)| effort_index(effort) <= effort_index(base.1))
        .or(Some(base))
}

fn effort_index(effort: &str) -> Option<usize> {
    EFFORTS.iter().position(|value| *value == effort)
}

pub(super) fn task(s: &Value) -> &str {
    s["turn_text"].as_str().unwrap_or_else(|| {
        if flag(&s["parent_run"]) {
            ""
        } else {
            s["task"].as_str().unwrap_or_default()
        }
    })
}

pub(super) fn routine(s: &Value) -> bool {
    let text = task(s).trim().to_lowercase();
    let contains = |terms: &[&str]| terms.iter().any(|term| text.contains(term));
    !["parent_run", "mission", "refs_digest", "source_index"]
        .iter()
        .any(|k| flag(&s[k]))
        && ["files", "deliverables"]
            .iter()
            .all(|k| !super::nonempty(&s[k]))
        && text.chars().count() <= 180
        && !contains(&[
            "보안", "결제", "인증", "배포", "삭제", "security", "deploy", "delete", "http:",
            "https:", "/team",
        ])
        && contains(&[
            "맞춤법",
            "오탈자",
            "번역",
            "띄어쓰기",
            "대소문자",
            "typo",
            "spelling",
            "translate",
            "uppercase",
            "lowercase",
        ])
}

pub(super) fn workload(s: &Value, phase: usize, visual: bool) -> &str {
    if model_phase(phase) >= 2
        || visual
        || ["repair", "failure_evidence", "mission"]
            .iter()
            .any(|key| flag(&s[key]))
        || (s["info"]["cycle"].as_u64().unwrap_or(0) > 1 && s["kind"] != "agent")
        || (s["promoted_run"].is_string() && s["promoted_run"] == s["info"]["run_id"])
    {
        return "full";
    }
    if s["kind"] == "agent" {
        if let Some(step) = list(&s["steps"]).last() {
            // The hint predates the result. A failure invalidates a cheap follow-up.
            if step["result"]["exit"].as_i64().is_some_and(|v| v != 0)
                || step["error"].as_str().is_some_and(|e| !e.trim().is_empty())
                || super::nonempty(&s["info"]["review_fixes"])
            {
                return "full";
            }
            return match step["next_load"].as_str() {
                Some("light") => "light",
                Some("normal") => "normal",
                _ => "full",
            };
        }
    }
    let decision = &s["info"]["dispatch"];
    if decision["run"].is_string()
        && decision["run"] == s["info"]["run_id"]
        && decision["route"] == "direct"
        && decision["request"] == super::scope::fingerprint(s)
    {
        return if decision["kind"] == "code" {
            "normal"
        } else {
            "light"
        };
    }
    if routine(s) {
        return "light";
    }
    super::current_team(s)
        .and_then(|t| t["load"].as_str())
        .unwrap_or("full")
}

#[derive(Debug, PartialEq, Eq)]
pub struct Budget {
    pub initial: u64,
    pub maximum: u64,
}

impl From<u64> for Budget {
    fn from(seconds: u64) -> Self {
        Self {
            initial: seconds,
            maximum: seconds,
        }
    }
}
impl Budget {
    pub fn for_call(
        profile: &str,
        phase: usize,
        load: &str,
        model: &str,
        effort: &str,
        bytes: usize,
        images: usize,
    ) -> Self {
        let deep = profile == "deep";
        let mut initial = match (phase, load) {
            (0, _) | (_, "light") => 75,
            (_, "normal") => 120,
            _ => 180,
        };
        initial += if deep { 45 } else { 0 };
        let model = model.to_ascii_lowercase();
        if ["carbon", "opus", "astra"]
            .iter()
            .any(|name| model.contains(name))
            || matches!(effort, "high" | "xhigh" | "max")
        {
            initial += 60;
        }
        if bytes >= 32_000 {
            initial += 45;
        }
        initial += images.min(12) as u64 * 5;
        let maximum = if phase == 0 && images == 0 {
            180
        } else if deep {
            480
        } else {
            360
        };
        Self {
            initial: initial.min(maximum - 60),
            maximum,
        }
    }
}

/// Issue one adaptive request and promote invalid or escalated output once.
/// The caller supplies its phase-specific response validator.
#[allow(clippy::too_many_arguments)]
pub fn invoke_adaptive(
    base: &Path,
    s: &mut Value,
    row: &mut Value,
    phase: usize,
    provider: &str,
    prompt: &str,
    images: &[String],
    tag: &str,
    timeout: u64,
    valid: impl Fn(&Value) -> bool,
) -> Result<Value, String> {
    let promoted_tag = format!("{tag}-promoted");
    if !PROVIDERS.contains(&provider)
        || !super::workspace::safe_tag(tag)
        || !super::workspace::safe_tag(&promoted_tag)
        || images.iter().any(|p| !Path::new(p).is_absolute())
    {
        return Err("잘못된 호출 경로 / Invalid invocation path".into());
    }
    let load = workload(s, phase, !images.is_empty());
    let (model, effort) = spec(s, provider, phase, load).ok_or("Invalid model policy")?;
    let (base_model, base_effort) =
        spec(s, provider, phase, "full").ok_or("Invalid model policy")?;
    let ceiling = (base_model.to_owned(), base_effort.to_owned());
    let adaptive = (model, effort) != (base_model, base_effort);
    let request = if adaptive {
        format!("{prompt}\nIf this needs deeper reasoning, return only {{\"escalate\":true}} instead of guessing.")
    } else {
        prompt.to_owned()
    };
    check(base, s)?;
    // The other stages return tool requests or files, which a strict schema cannot describe.
    let shape = (row["stage"] == "답변 비교").then(|| {
        crate::provider::schema(json!({"winner":{"type":"string","enum":["A","B","tie"]},
            "reason":{"type":"string"},"escalate":{"type":"boolean"}}))
    });
    let shape = shape.as_ref();
    let first = metered(
        base, s, provider, model, effort, &request, images, tag, timeout, shape, row,
    );
    check(base, s)?;
    let escalate = |answer: &Value| {
        answer["escalate"] == true
            || (s["kind"] == "agent"
                && (matches!(
                    answer["tool"].as_str(),
                    Some("blocked" | "shell" | "browser" | "mcp")
                ) || (answer["tool"] == "github"
                    && answer["method"].as_str().unwrap_or("GET") != "GET")))
    };
    let promote = adaptive
        && match &first {
            Ok(answer) => escalate(answer) || !valid(answer),
            Err(error) => error == "invalid_json",
        };
    if !promote {
        return first.and_then(|answer| {
            valid(&answer)
                .then_some(answer)
                .ok_or_else(|| "invalid_json".into())
        });
    }
    if crate::meter::reached_with(s, row) {
        return Err("작업 토큰 예산 도달".into());
    }
    row["promoted_from"] = json!([model, effort]);
    row["model_requested"] = json!(ceiling.0);
    row["effort"] = json!(ceiling.1);
    if let Some(started) = row["started_utc"].as_str() {
        if let Some(stage) = s["info"]["stages"].as_array_mut().and_then(|stages| {
            stages.iter_mut().rev().find(|stage| {
                stage["started_utc"] == started
                    && stage["stage"] == row["stage"]
                    && stage["provider_attempted"] == provider
                    && stage["status"] == "running"
            })
        }) {
            if row["work_tag"] == tag {
                row["work_tag"] = json!(promoted_tag);
                stage["work_tag"] = row["work_tag"].clone();
            }
            if row["stream_tag"] == tag {
                row["stream_tag"] = json!(promoted_tag);
                stage["stream_tag"] = row["stream_tag"].clone();
            }
            for field in ["promoted_from", "model_requested", "effort"] {
                stage[field] = row[field].clone();
            }
        }
    }
    if s["info"]["run_id"].is_string() {
        s["promoted_run"] = s["info"]["run_id"].clone();
    }
    save(base, s)?;
    check(base, s)?;
    if s["mission"].is_object() {
        let used = s["mission"]["used"].as_u64().unwrap_or_default();
        if used >= s["mission"]["limit"].as_u64().unwrap_or_default() {
            return Err("모델 호출 한도 도달".into());
        }
        s["mission"]["used"] = json!(used + 1);
        save(base, s)?;
    }
    let second = metered(
        base,
        s,
        provider,
        &ceiling.0,
        &ceiling.1,
        prompt,
        images,
        &promoted_tag,
        timeout,
        shape,
        row,
    );
    check(base, s)?;
    second.and_then(|answer| {
        valid(&answer)
            .then_some(answer)
            .ok_or_else(|| "invalid_json".into())
    })
}
