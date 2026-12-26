//! What each model did recently, from the receipts already stored with every run.
//! Only numbers reported by the CLIs are added up; a stage without a receipt stays unmeasured.
use super::*;
use chrono::{DateTime, Duration, Utc};
use std::collections::BTreeMap;

const DAYS: i64 = 30;
const RUNS: usize = 2000;

#[derive(Default)]
struct Entry {
    stages: u64,
    failed: u64,
    measured: u64,
    input: u64,
    cached: u64,
    output: u64,
    seconds: u64,
    timed: u64,
}

fn time(value: &Value) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(value.as_str()?)
        .ok()
        .map(|t| t.with_timezone(&Utc))
}

pub(super) fn report(base: &Path, now: DateTime<Utc>) -> Reply<Value> {
    let since = now - Duration::days(DAYS);
    let mut ids = state::run_ids(base).map_err(|_| PROJECT_ERROR)?;
    ids.sort_unstable_by(|a, b| b.cmp(a));
    let truncated = ids.len() > RUNS;
    let mut models: BTreeMap<(String, String), Entry> = BTreeMap::new();
    let (mut runs, mut skipped) = (0u64, 0u64);
    for id in ids.iter().take(RUNS) {
        let Ok(s) = state::snapshot(base, id) else {
            skipped += 1;
            continue;
        };
        let info = &s["info"];
        if time(&info["started_utc"]).is_none_or(|t| t < since) {
            continue;
        }
        runs += 1;
        for row in info["stages"].as_array().into_iter().flatten() {
            let provider = [&row["actual"], &row["provider_attempted"]]
                .into_iter()
                .find_map(|v| v.as_str())
                .unwrap_or_default();
            if !["CLAUDE", "CODEX", "ANTIGRAVITY"].contains(&provider) {
                continue;
            }
            let status = row["status"].as_str().unwrap_or_default();
            if status == "running" {
                continue;
            }
            let model: String = row["model_requested"]
                .as_str()
                .unwrap_or_default()
                .chars()
                .filter(|c| !c.is_control())
                .take(80)
                .collect();
            let entry = models.entry((provider.into(), model)).or_default();
            entry.stages += 1;
            entry.failed += u64::from(status != "ok");
            if let (Some(start), Some(end)) =
                (time(&row["started_utc"]), time(&row["finished_utc"]))
            {
                entry.seconds += (end - start).num_seconds().max(0) as u64;
                entry.timed += 1;
            }
            let receipts = row["usage"].as_array().map_or(&[][..], Vec::as_slice);
            let sum = |key: &str| {
                receipts
                    .iter()
                    .filter_map(|r| r[key].as_u64())
                    .fold(0, u64::saturating_add)
            };
            entry.measured += u64::from(receipts.iter().any(|r| r["input"].is_u64()));
            entry.input = entry.input.saturating_add(sum("input"));
            entry.cached = entry.cached.saturating_add(sum("cached"));
            entry.output = entry.output.saturating_add(sum("output"));
        }
    }
    let mut rows: Vec<_> = models.into_iter().collect();
    rows.sort_by_key(|(_, e)| std::cmp::Reverse((e.input.saturating_add(e.output), e.stages)));
    let rows: Vec<_> = rows
        .into_iter()
        .map(|((provider, model), e)| {
            json!({"provider":provider,"model":model,"stages":e.stages,"failed":e.failed,
                "measured":e.measured,"input":e.input,"cached":e.cached,"output":e.output,
                "seconds":(e.timed > 0).then(|| e.seconds / e.timed)})
        })
        .collect();
    Ok(
        json!({"history":{"days":DAYS,"runs":runs,"skipped":skipped,"truncated":truncated,"models":rows}}),
    )
}
