//! Only CLI metadata is measured. Never take usage from the model's answer.
use serde_json::{json, Value};

pub fn observe(out: &mut Value, provider: &str, event: &Value) {
    let r = &event["result"];
    let (name, u) = match provider {
        "CODEX" if event["method"] == "thread/tokenUsage/updated" => {
            (&Value::Null, &event["params"]["tokenUsage"]["total"])
        }
        "CODEX" if event["id"] == 2 => (&r["model"], &Value::Null),
        "CLAUDE" if event["type"] == "assistant" => (&event["message"]["model"], &Value::Null),
        "CLAUDE" if event["type"] == "result" => (&event["model"], &event["usage"]),
        "ANTIGRAVITY" if event["event"] == "result" => (&r["model"], r.get("usage").unwrap_or(r)),
        _ => return,
    };
    if let Some(id) = name.as_str().filter(|v| {
        v.len() <= 120
            && !v.is_empty()
            && v.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_:./".contains(&b))
    }) {
        out["reported"] = json!(id);
    }
    let field = |a: &str, b: &str| {
        u[a].as_u64()
            .or_else(|| u[b].as_u64())
            .filter(|&v| v <= 1_000_000_000)
    };
    if let (Some(mut input), Some(output)) = (
        field("inputTokens", "input_tokens"),
        field("outputTokens", "output_tokens"),
    ) {
        let cache = field("cachedInputTokens", "cache_read_input_tokens")
            .or_else(|| field("cache_read_tokens", "cacheReadTokens"));
        if provider == "CLAUDE" {
            input += cache.unwrap_or_default()
                + field("cache_creation_input_tokens", "cacheCreationInputTokens")
                    .unwrap_or_default();
        }
        out["input"] = json!(input);
        out["output"] = json!(output);
        out["cached"] = json!(cache.filter(|&v| v <= input));
    }
}

/// A continued conversation reports its running total. Count only this turn.
pub fn since(receipt: &mut Value, before: &Value) {
    for key in ["input", "output", "cached"] {
        if let (Some(now), Some(old)) = (receipt[key].as_u64(), before[key].as_u64()) {
            receipt[key] = json!(now.saturating_sub(old));
        }
    }
    if receipt.is_object() && receipt["reported"].is_null() && before["reported"].is_string() {
        receipt["reported"] = before["reported"].clone();
    }
}

/// Usage of a failed attempt still counts.
pub fn add(receipt: &mut Value, spent: &Value) {
    for key in ["input", "output", "cached"] {
        if let Some(old) = spent[key].as_u64() {
            receipt[key] = json!(receipt[key]
                .as_u64()
                .unwrap_or_default()
                .saturating_add(old));
        }
    }
    if receipt["cause"].is_null() && spent["cause"].is_string() {
        receipt["cause"] = spent["cause"].clone();
    }
}

pub fn record(row: &mut Value, mut receipt: Value) {
    // The reason of a failed attempt belongs to the stage and is not usage.
    if let Some(cause) = receipt.as_object_mut().and_then(|r| r.remove("cause")) {
        row["cause"] = cause;
    }
    if receipt.as_object().is_none_or(|r| r.is_empty()) {
        return;
    }
    if !row["usage"].is_array() {
        row["usage"] = json!([]);
    }
    row["usage"].as_array_mut().unwrap().push(receipt);
}

pub fn helper(s: &mut Value, row: &Value) {
    for r in row["usage"].as_array().into_iter().flatten() {
        record(&mut s["info"]["auxiliary"], r.clone());
    }
}
fn sum(row: &Value) -> u64 {
    row["usage"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|row| [row["input"].as_u64(), row["output"].as_u64()])
        .flatten()
        .fold(0u64, u64::saturating_add)
}
pub fn total(info: &Value) -> u64 {
    info["stages"]
        .as_array()
        .into_iter()
        .flatten()
        .map(sum)
        .fold(sum(&info["auxiliary"]), u64::saturating_add)
}
pub fn reached_with(state: &Value, pending: &Value) -> bool {
    state["tokenThreshold"]
        .as_u64()
        .or_else(|| state["mission"]["tokenThreshold"].as_u64())
        .is_some_and(|limit| total(&state["info"]).saturating_add(sum(pending)) >= limit)
}
pub fn reached(state: &Value) -> bool {
    reached_with(state, &Value::Null)
}

#[test]
fn helpers_and_promotions_count() {
    let mut s = json!({"info":{},"tokenThreshold":25000});
    let row = json!({"usage":[{"input":11000,"output":2000,"cached":8000}]});
    helper(&mut s, &row);
    assert!(!reached(&s));
    assert!(reached_with(&s, &row));
    helper(&mut s, &row);
    assert!(reached(&s));
}
#[test]
fn threshold_uses_reported_totals_once() {
    let mut state =
        json!({"info":{"stages":[{"usage":[{"input":20000,"cached":16000,"output":5000}]}]}});
    assert!(!reached(&state));
    state["mission"] = json!({"tokenThreshold":50000});
    assert!(!reached(&state));
    state["mission"]["tokenThreshold"] = json!(25000);
    assert!(reached(&state));
}

#[test]
fn only_last_cumulative_report_counts() {
    let mut x = Value::Null;
    observe(
        &mut x,
        "CODEX",
        &json!({"method":"item/agentMessage/delta","inputTokens":3}),
    );
    assert!(x.is_null());
    for n in [1, 2] {
        observe(
            &mut x,
            "CODEX",
            &json!({"method":"thread/tokenUsage/updated","params":{"tokenUsage":{"total":{"inputTokens":14679,"cachedInputTokens":11008,"outputTokens":n}}}}),
        );
    }
    assert_eq!(x, json!({"input":14679,"cached":11008,"output":2}));
    let mut y = Value::Null;
    observe(
        &mut y,
        "CLAUDE",
        &json!({"type":"result","usage":{"input_tokens":2,"cache_read_input_tokens":649,"cache_creation_input_tokens":4682,"output_tokens":19}}),
    );
    assert_eq!(y["input"], 5333);
    let mut z = Value::Null;
    observe(
        &mut z,
        "ANTIGRAVITY",
        &json!({"event":"result","result":{"model":"neon-low","usage":{"input_tokens":11471,"output_tokens":198}}}),
    );
    assert_eq!(z["output"], 198);
    assert_eq!(z["reported"], "neon-low");
}

#[test]
fn the_reason_of_a_failure_is_not_usage() {
    let mut row = json!({});
    record(&mut row, json!({"cause":"failed to load"}));
    assert_eq!(row, json!({"cause":"failed to load"}));
    record(&mut row, json!({"cause":"later","input":3,"output":1}));
    assert_eq!(row["usage"], json!([{"input":3,"output":1}]));
    let mut receipt = json!({"input":1});
    add(&mut receipt, &json!({"input":2,"cause":"first"}));
    assert_eq!(receipt, json!({"input":3,"cause":"first"}));
    let home = ["", "Users", "someone", "a.txt"].join("/");
    let private = format!("error in {home}\nerror: token=abc\nfailed to load list");
    assert_eq!(crate::guard::cause(&private), "failed to load list");
    assert_eq!(
        crate::guard::cause("error: endless reply"),
        "error: endless reply"
    );
}
