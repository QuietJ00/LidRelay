use serde_json::Value;
use std::path::Path;

mod cache;
pub(crate) mod course;
mod models;
pub(crate) mod scope;
pub(crate) use scope::{direct_answer, fingerprint};
mod team;
pub(crate) mod wanted;
mod workspace;

#[cfg(test)]
pub(crate) mod tests;

pub use cache::{rate, ratings, record, record_review};
pub use models::invoke_adaptive;
pub use models::Budget;
pub use team::{advice, prepare};

const PROVIDERS: [&str; 3] = ["CLAUDE", "CODEX", "ANTIGRAVITY"];
const WEEK: i64 = 7 * 24 * 60 * 60;

pub struct Route {
    pub key: &'static str,
    pub model: String,
    pub effort: String,
    pub note: String,
}

pub struct Routes {
    pub ready: Vec<Route>,
    pub exhausted: Vec<(&'static str, Option<i64>)>,
}

pub fn routes(
    base: &Path,
    s: &Value,
    phase: usize,
    images: &[String],
    exclude: &[String],
) -> Routes {
    let data = cache::read(base);
    let now = chrono::Utc::now().timestamp();
    let load = models::workload(s, phase, !images.is_empty());
    let ready = ranked_at(s, phase, images, exclude, &data, now)
        .into_iter()
        .filter_map(|(key, note)| {
            let (model, effort) = models::spec(s, key, phase, load)?;
            if s["credit_blocked"][key] == model {
                return None;
            }
            Some(Route {
                key,
                model: model.into(),
                effort: effort.into(),
                note,
            })
        })
        .collect();
    let exhausted = PROVIDERS
        .into_iter()
        .filter(|key| eligible(s, phase, exclude, key))
        .filter(|key| models::spec(s, key, phase, load).is_some())
        .filter_map(|key| {
            let cached = cache::quota(&data, key, now) == Some(0.);
            (cached || !s["quota"][key].is_null()).then(|| {
                (
                    key,
                    cached.then(|| reset_from_cache(&data, key, now)).flatten(),
                )
            })
        })
        .collect();
    Routes { ready, exhausted }
}

fn reset_from_cache(data: &Value, key: &str, now: i64) -> Option<i64> {
    let row = &data["quota"][key];
    // Older entries used the cache expiry as the next time to check.
    row.get(2)
        .unwrap_or(&row[1])
        .as_i64()
        .filter(|&reset| reset > now)
}

pub fn cached_reset(base: &Path, key: &str) -> Option<i64> {
    let data = cache::read(base);
    let now = chrono::Utc::now().timestamp();
    (cache::quota(&data, key, now) == Some(0.))
        .then(|| reset_from_cache(&data, key, now))
        .flatten()
}

fn eligible(s: &Value, phase: usize, exclude: &[String], key: &str) -> bool {
    (s["model_policy"]["solo"].is_null() || s["model_policy"]["solo"]["provider"] == key)
        && !exclude.iter().any(|p| p == key)
        && s["available_providers"]
            .as_array()
            .is_none_or(|a| a.iter().any(|p| p == key))
        && models::spec(s, key, phase, "full").is_some()
        && (model_phase(phase) != 2 || independent(s, key))
}

fn ranked(
    s: &Value,
    phase: usize,
    images: &[String],
    exclude: &[String],
    data: &Value,
) -> Vec<(&'static str, String)> {
    ranked_at(
        s,
        phase,
        images,
        exclude,
        data,
        chrono::Utc::now().timestamp(),
    )
}

fn ranked_at(
    s: &Value,
    phase: usize,
    images: &[String],
    exclude: &[String],
    data: &Value,
    now: i64,
) -> Vec<(&'static str, String)> {
    let phase_index = model_phase(phase);
    let agent_turn = agent_turn(s, phase);
    let pin = models::pin(s, phase);
    let preferred = pin.unwrap_or(match phase_index {
        1 => "CODEX",
        2 if s["kind"] != "agent" => "ANTIGRAVITY",
        _ => "CLAUDE",
    });
    let mut ordered = PROVIDERS;
    ordered.sort_by_key(|key| *key != preferred);
    let dispatch = &s["info"]["dispatch"];
    let bounded = agent_turn
        && phase == 1
        && pin.is_none()
        && images.is_empty()
        && s["model_policy"]["solo"].is_null()
        && list(&s["steps"]).is_empty()
        && dispatch["run"].is_string()
        && dispatch["run"] == s["info"]["run_id"]
        && matches!(dispatch["route"].as_str(), Some("direct" | "review"))
        && dispatch["request"] == scope::fingerprint(s);
    let load = if bounded {
        models::workload(s, phase, false)
    } else {
        "full"
    };
    let stage = sample_phase(s, phase);
    let allowed: Vec<_> = ordered
        .into_iter()
        .filter(|key| {
            eligible(s, phase, exclude, key)
                && s["quota"][key].is_null()
                && cache::quota(data, key, now) != Some(0.0)
        })
        .collect();
    let Some(&first) = allowed.first() else {
        return Vec::new();
    };

    // A follow-up carries the earlier conversation in "task". Choose by the new request.
    let task = s["turn_text"]
        .as_str()
        .or_else(|| s["task"].as_str())
        .unwrap_or_default();
    let length = task.chars().count();
    let lower = task.to_lowercase();
    let contains = |terms: &[&str]| terms.iter().any(|term| lower.contains(term));
    let visual = !images.is_empty() || !list(&s["visual_samples"]).is_empty();
    let carry = list(&s["history"])
        .iter()
        .rev()
        .find(|row| row["stage"] == "codex-implement")
        .and_then(|row| row["actual"].as_str());
    let repair = flag(&s["repair"]) || flag(&s["failure_evidence"]);
    let cycle = s["info"]["cycle"].as_u64().unwrap_or(0);
    let (target, reason) = match stage {
        0 => (first, "설계"),
        1 if cycle > 1 => (carry.unwrap_or("CODEX"), "수정 연속성"),
        2 if visual => ("CODEX", "렌더링 이미지 검토"),
        2 => (first, "독립 검토"),
        3 => (first, "최종 판단"),
        _ if s["kind"] == "document"
            || contains(&["문서", "보고서", "교정", "번역", "요약", "pptx", "docx"]) =>
        {
            ("CLAUDE", "문서 작성")
        }
        _ if contains(&["이미지", "디자인", "스크린샷", "레이아웃"]) => {
            ("CODEX", "시각 자료")
        }
        4 if length < 75
            && !contains(&["개발", "구현", "코드", "github", "테스트", "실행", "수정"]) =>
        {
            ("ANTIGRAVITY", "짧은 요청")
        }
        _ => ("CODEX", "코드·도구"),
    };
    let demanding = length > 500
        || list(&s["info"]["references"]["ids"]).len() > 4
        || s["smart_reason"] == "complex";
    let urgent = s["urgent"] == true || matches!(s["urgency"].as_str(), Some("high" | "urgent"));
    let team = current_team(s).filter(|t| matches!(t["status"].as_str(), Some("done" | "partial")));
    let lead = team.and_then(|t| t["lead"].as_str());
    let writer = (!list(&s["steps"]).is_empty())
        .then(|| s["primary_writer"].as_str())
        .flatten();
    let visual_first = pin.is_none_or(|p| !allowed.contains(&p))
        && lead.is_none_or(|p| !allowed.contains(&p))
        && agent_turn
        && !images.is_empty()
        && !team.is_some_and(|t| t["visual_evidence"] == true);
    let mut result: Vec<_> = allowed
        .into_iter()
        .enumerate()
        .filter_map(|(index, key)| {
            let (model, effort) = models::spec(s, key, phase, load)?;
            let mut score = if key == target && bounded {
                0.8
            } else if key == target {
                3.0
            } else {
                0.0
            } - index as f64 * 0.25;
            let mut notes = vec![reason.to_owned()];
            if matches!(stage, 0 | 1 | 4) && pin.is_none() && s["model_policy"]["solo"].is_null() {
                score += cache::preference(data, s, key, now);
            }
            let reviews = cache::reviews(data, s, model, now);
            if matches!(stage, 0 | 1 | 4) && reviews.len() >= 2 {
                let fraction =
                    reviews.iter().filter(|&&ok| ok).count() as f64 / reviews.len() as f64;
                score += (fraction - 0.5)
                    * (reviews.len() as f64 / (reviews.len() + 3) as f64)
                    * if demanding { 8.0 } else { 4.0 };
                notes.push(format!(
                    "검토 통과 {:.0}% ({}건)",
                    fraction * 100.0,
                    reviews.len()
                ));
            }
            if demanding && effort == "low" {
                score -= 2.0;
            }
            let samples = cache::samples(data, model, Some(stage), now);
            if samples.len() >= 3 {
                let rate =
                    samples.iter().filter(|(ok, _)| *ok).count() as f64 / samples.len() as f64;
                let mut seconds: Vec<_> = samples.iter().map(|(_, secs)| *secs).collect();
                seconds.sort_unstable();
                let median = seconds[seconds.len() / 2];
                let latency = if bounded {
                    (median as f64 / 24.0).min(4.0)
                } else {
                    (median as f64 / 60.0).min(if demanding && !urgent { 0.5 } else { 4.0 })
                };
                score -= (1.0 - rate) * 7.0 + latency * if urgent { 2.0 } else { 1.0 };
                notes.push(format!(
                    "최근 {}회 성공 {:.0}% · 중앙값 {median}초",
                    samples.len(),
                    rate * 100.0
                ));
            }
            if let Some(left) = cache::quota(data, key, now) {
                if left < 8.0 {
                    score -= 5.0;
                }
                notes.push(format!("잔여 {:.1}%", left));
            }
            if agent_turn
                && repair
                && s["info"]["review_stop"] == "unchanged"
                && s["answer_provider"] == key
                && pin.is_none()
            {
                score -= 16.0;
                notes.push("동일 답변 재제출".into());
            }
            let priority = if visual_first && key == "CODEX" {
                notes[0] = "이미지 입력".into();
                4
            } else if Some(key) == pin {
                notes[0] = "사용자 지정".into();
                3
            } else if agent_turn && Some(key) == writer && images.is_empty() && !repair {
                notes[0] = "수정 연속성".into();
                2
            } else if phase_index < 2
                && s["info"]["review_stop"] != "unchanged"
                && Some(key) == lead
                && !(repair && Some(key) == writer)
            {
                notes[0] = "협업 담당".into();
                1
            } else if agent_turn && repair && lead.is_some() && Some(key) == writer {
                -1
            } else {
                0
            };
            Some((key, notes.join(" · "), priority, score))
        })
        .collect();
    result.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| b.3.total_cmp(&a.3)));
    result
        .into_iter()
        .map(|(key, note, _, _)| (key, note))
        .collect()
}

// Keep the routing test projections over the same plan the worker uses.
#[cfg(test)]
fn candidates(
    base: &Path,
    s: &Value,
    phase: usize,
    images: &[String],
    exclude: &[String],
) -> Vec<(String, String, String)> {
    routes(base, s, phase, images, exclude)
        .ready
        .into_iter()
        .map(|route| (route.key.into(), route.model, route.effort))
        .collect()
}

#[cfg(test)]
pub fn routing_notes(
    base: &Path,
    s: &Value,
    phase: usize,
    images: &[String],
    exclude: &[String],
) -> Value {
    Value::Object(
        routes(base, s, phase, images, exclude)
            .ready
            .into_iter()
            .map(|route| (route.key.to_owned(), Value::String(route.note)))
            .collect(),
    )
}

pub(crate) fn may_delegate(s: &Value, key: &str) -> bool {
    PROVIDERS.contains(&key) && eligible(s, 1, &[], key) && s["quota"][key].is_null()
}

pub(crate) fn delegate_spec(s: &Value, key: &str) -> Option<(String, String)> {
    models::spec(s, key, 1, "normal").map(|(model, effort)| (model.into(), effort.into()))
}

/// Whether an AI remains that has not worked on this result.
pub(crate) fn reviewer_left(s: &Value) -> bool {
    !course::single(s)
        && PROVIDERS.into_iter().any(|key| {
            may_delegate(s, key) && crate::provider::tool(key).is_some() && independent(s, key)
        })
}

fn independent(s: &Value, key: &str) -> bool {
    if s["kind"] == "agent" {
        return s["answer_provider"] != key
            && !list(&s["delegated"]).iter().any(|p| p == key)
            && !list(&s["comparison_authors"]).iter().any(|p| p == key)
            && s["output_authors"]
                .as_object()
                .is_none_or(|authors| !authors.values().any(|p| p == key))
            && !(flag(&s["unknown_authorship"]) && nonempty(&s["files"]));
    }
    !list(&s["history"]).iter().any(|row| {
        row["actual"] == key
            && list(&row["changed_paths"])
                .iter()
                .filter_map(Value::as_str)
                .any(|path| s["files"].get(path) != s["original"].get(path))
    })
}

pub(crate) fn answer_recovery(s: &Value) -> bool {
    let dispatch = &s["info"]["dispatch"];
    let eligible = s["model_policy"]["solo"].is_object()
        || (dispatch["run"].is_string()
            && dispatch["run"] == s["info"]["run_id"]
            && dispatch["request"] == scope::fingerprint(s)
            && matches!(dispatch["route"].as_str(), Some("direct" | "review")));
    eligible
        && matches!(
            scope::assess(s, false).0,
            scope::Scope::Direct | scope::Scope::Review
        )
}

pub(crate) fn solo_code_review(s: &Value) -> bool {
    s["model_policy"]["solo"].is_object()
        && matches!(
            scope::assess(s, false),
            (scope::Scope::Review | scope::Scope::Direct, "code")
        )
}

fn model_phase(phase: usize) -> usize {
    if phase == 4 {
        1
    } else {
        phase
    }
}

// Agent answers and code implementation both invoke phase 1, but have
// different latency profiles. Read and write the same cache bucket.
pub(crate) fn sample_phase(s: &Value, phase: usize) -> usize {
    if agent_turn(s, phase) {
        4
    } else {
        phase
    }
}

fn agent_turn(s: &Value, phase: usize) -> bool {
    phase == 4 || (phase == 1 && s["kind"] == "agent")
}

fn list(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}

fn flag(value: &Value) -> bool {
    !value.is_null() && value != false
}

fn nonempty(value: &Value) -> bool {
    value.as_object().is_some_and(|v| !v.is_empty())
        || value.as_array().is_some_and(|v| !v.is_empty())
}

pub(crate) fn challenges(s: &Value) -> Vec<String> {
    current_team(s)
        .filter(|t| {
            matches!(t["status"].as_str(), Some("done" | "partial"))
                && s["model_policy"]["solo"].is_null()
                && s["mission"].is_null()
        })
        .into_iter()
        .flat_map(|t| list(&t["notes"]))
        .filter_map(|r| r[3].as_str())
        .take(2)
        .map(|v| v.chars().take(360).collect())
        .collect()
}
fn current_team(s: &Value) -> Option<&Value> {
    let run = s["info"]["run_id"].as_str()?;
    s.get("collaboration").filter(|t| t["run"] == run)
}
