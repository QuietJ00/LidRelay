use super::*;

pub(super) fn mission_limit(s: &Value) -> Option<&'static str> {
    if crate::meter::reached(s) {
        return Some("작업 토큰 예산 도달");
    }
    let m = &s["mission"];
    if m["deadline"]
        .as_i64()
        .is_some_and(|t| chrono::Utc::now().timestamp() >= t)
    {
        Some("목표 시간 한도 도달")
    } else if m["limit"]
        .as_u64()
        .is_some_and(|n| m["used"].as_u64().unwrap_or(0) >= n)
    {
        Some("모델 호출 한도 도달")
    } else {
        None
    }
}

pub(super) fn mission_verdict(s: &mut Value, answer: &mut Value) {
    let i = &s["info"];
    let verified = yes(&i["independent_review"])
        && str_at(&i["verification"]).starts_with("passed:")
        && list(&i["platform_checks"])
            .iter()
            .all(|r| r["status"] == "passed")
        && list(&i["review_fixes"]).is_empty();
    let mut missing = Vec::new();
    if let Some(goals) = s["mission"].get("items").and_then(Value::as_array) {
        let mut goals = goals.clone();
        for (index, goal) in goals.iter_mut().enumerate() {
            let evidence = str_at(&answer["goalEvidence"][index]);
            let covered = verified
                && (8..=180).contains(&evidence.trim().chars().count())
                && valid_text(evidence)
                && s["files"]
                    .as_object()
                    .is_some_and(|f| f.values().any(|x| str_at(x).contains(evidence)));
            goal["evidence"] = if covered {
                json!(evidence)
            } else {
                Value::Null
            };
            if !covered {
                missing.push(format!(
                    "Verify unmet criterion: {}",
                    clean_note(str_at(&goal["title"]), 180)
                ));
            }
        }
        if !goals.is_empty() {
            s["mission"]["items"] = json!(goals);
        }
    }
    if missing.is_empty() {
        return;
    }
    s["approved"] = json!(false);
    if matches!(str_at(&answer["action"]), "blocked" | "needs_user") {
        return;
    }
    let mut fixes = notes(answer, "fixes");
    // A check that this Mac cannot run needs the user. Known defects do not: repair them first.
    let actionable = !fixes.is_empty()
        || !list(&s["info"]["review_fixes"]).is_empty()
        || str_at(&s["info"]["verification"]).starts_with("failed:");
    let blocked = !actionable
        && list(&s["info"]["platform_checks"])
            .iter()
            .any(|r| matches!(str_at(&r["status"]), "partial" | "skipped"));
    answer["action"] = json!(if blocked { "needs_user" } else { "revise" });
    fixes.extend(missing);
    fixes.truncate(12);
    answer["fixes"] = json!(fixes);
}

fn normalize(text: &str) -> String {
    let replacements = [
        (r"\x1b\[[0-9;?]*[ -/]*[@-~]", ""),
        (
            r"(?im)^(?:set-cookie|cookie|(?:proxy-)?authorization)[ \t]*:[^\r\n]*",
            "[redacted]",
        ),
        (
            r#"(?i)\b(?:password|passwd|api[_-]?key|access[_-]?token|secret|credential)\s*[:=]\s*(?:\"[^\"]*\"|'[^']*'|[^\s,;]+)"#,
            "[redacted]",
        ),
        (
            r"\b[a-z][a-z0-9+.-]*://(?:[^/\s@]+@)?([^/\s:]+)(?::[0-9]+)?[^\s]*",
            "$1",
        ),
        (r"[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}", "<email>"),
        (
            r"(?:/[^/\s:'\x22()\[\]<>,;]+)+/([^/\s:'\x22()\[\]<>,;]+)",
            "$1",
        ),
        (r"\bdev-\d{8}-\d{6}-[a-f0-9]{6}\b", "<run>"),
        (
            r"\b\d{4}-\d\d-\d\d(?:[T ]\d\d:\d\d(?::\d\d)?(?:[.,]\d+)?(?:Z|[+-]\d\d:?\d\d)?)?",
            "<time>",
        ),
        (r"\b\d{1,2}:\d{2}:\d{2}(?:[.,]\d+)?\b", "<time>"),
        (r"(?i)\b(?:--seed[= ]+|pid[ =:#]+)\d+\b", "<id>"),
        (
            r"\b((?:\d{1,3}\.){3}\d{1,3}|localhost):\d{2,5}\b",
            "$1:<port>",
        ),
        (
            r"\b\d+(?:\.\d+)?\s?(?:ms|us|ns|s|secs?|seconds?|mins?|minutes?)\b",
            "<duration>",
        ),
        (r"(?i)\b(?:0x)?[0-9a-f]{12,}\b", "<hex>"),
        (r"(?i)\bcycle\s*#?\d+\b", "cycle <n>"),
        (r"\bweb-\d+-", "web-<n>-"),
    ];
    let mut text = clean_note(text, 20_000);
    for (pattern, replacement) in replacements {
        text = regex::Regex::new(pattern)
            .unwrap()
            .replace_all(&text, replacement)
            .into_owned();
    }
    text.to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn canonical(v: &Value, depth: usize) -> Value {
    if depth >= 32 {
        return json!("<deep>");
    }
    match v {
        Value::Object(m) => Value::Object(m.iter().filter_map(|(k, v)| {
            if matches_regex(r"(?i)\A(?:at|pid|port|seed|time|timestamp|date|started|finished|elapsed|duration|delay_seconds|cycle|attempts?|retry|retries|round|run_id|.+_(?:at|utc|seconds|ms))\z", k) { return None; }
            let v = if matches_regex(r"(?i)api[_-]?key|token|secret|passw(?:or)?d|cookie|authorization|credential|private[_-]?key", k) {
                json!("[redacted]")
            } else { canonical(v, depth + 1) };
            Some((k.clone(), v))
        }).collect()),
        Value::Array(rows) => json!(rows.iter().map(|v| canonical(v, depth + 1)).collect::<Vec<_>>()),
        Value::String(text) => json!(normalize(text)),
        _ => v.clone(),
    }
}

pub(super) fn advance(s: &mut Value, answer: &Value) -> Result<()> {
    let mut action = str_at(&answer["action"]);
    let mut fixes = notes(answer, "fixes");
    let review_fixes = notes(&s["info"], "review_fixes");
    let verification = str_at(&s["info"]["verification"]).to_owned();
    let failed = verification.starts_with("failed:");
    let mut approved = yes(&s["approved"]);
    let mut generic = false;
    if !review_fixes.is_empty() && !matches!(action, "needs_user" | "blocked") {
        action = "revise";
        approved = false;
        let combined = review_fixes.into_iter().chain(fixes);
        fixes = Vec::new();
        for fix in combined {
            if !fixes.contains(&fix) && fixes.len() < 8 {
                fixes.push(fix);
            }
        }
    }
    if !s["web_root"].is_null() && verification.starts_with("blocked:") {
        action = "blocked";
    }
    if failed && !matches!(action, "needs_user" | "blocked") {
        action = "revise";
        approved = false;
        generic = fixes.is_empty();
        if generic {
            fixes.push(format!("Repair failed checks ({verification}). Preserve all test cases, scripts and acceptance criteria."));
        }
    }
    let file_digest = digest_json(&s["files"]);
    let mut issues: Vec<_> = fixes
        .iter()
        .map(|x| {
            x.to_lowercase()
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect();
    issues.sort();
    let issue_key = digest(issues.join("\n").as_bytes());
    let failure_key = failed.then(|| {
        digest_json(&json!([
            "execution-policy-v1",
            normalize(&verification),
            canonical(&s["failure_evidence"], 0)
        ]))
    });
    let reserve = s["mission"].is_null()
        && mission_limit(s).is_none()
        && !failed
        && verification.starts_with("passed:")
        && !list(&s["info"]["review_fixes"]).is_empty()
        && s["info"]["repair_reserve"].is_null();
    let i = &mut s["info"];
    let index = i["cycle"].as_u64().ok_or("Invalid cycle")?;
    let prior = list(&i["cycles"]);
    let reason = if matches!(action, "needs_user" | "blocked") {
        approved = false;
        Some("사용자 결정 또는 환경 확인 필요")
    } else if approved && !failed && action != "revise" {
        Some("최종 판단 통과")
    } else if action != "revise" || fixes.is_empty() || approved {
        approved = false;
        Some("구체적인 자동 수정 지시 없음")
    } else if failure_key.is_some()
        && prior
            .last()
            .is_some_and(|p| p["failure_key"].as_str() == failure_key.as_deref())
    {
        Some("같은 검증 오류 반복")
    } else if prior.iter().any(|p| p["digest"] == file_digest) {
        Some("변경 없음 또는 기존 결과 반복")
    } else if !generic && prior.iter().any(|p| p["issue_key"] == issue_key) {
        // Our own wording is the same for every failure. failure_key compares those.
        Some("동일한 수정 요청 반복")
    } else if index >= i["max_cycles"].as_u64().unwrap_or(0) {
        // Exactly one additional correction for fresh independent findings on a changed result.
        if reserve
            && i["max_cycles"] == index
            && index > 1
            && index <= 5
            && !prior.is_empty()
            && prior.iter().all(|p| {
                list(&p["fixes"])
                    .iter()
                    .all(|v| !list(&i["review_fixes"]).contains(v))
            })
        {
            i["repair_reserve"] = json!(index);
            i["max_cycles"] = json!(index + 1);
            None
        } else {
            Some("프로필별 반복 한도 도달")
        }
    } else {
        None
    };
    push(
        &mut i["cycles"],
        json!({"failure_key": failure_key, "cycle": index, "digest": file_digest,
        "issue_key": issue_key, "verification": verification, "fixes": fixes, "approved": approved,
        "outcome": reason.unwrap_or("자동 재작업")}),
    );
    i["stop_reason"] = json!(reason);
    i["approved"] = json!(approved);
    i["final_action"] = json!(action);
    if reason.is_some() {
        s["approved"] = json!(approved);
        return Ok(());
    }
    i["cycle"] = json!(index + 1);
    remove(i, "visual_review");
    for k in [
        "independent_review",
        "review_digest",
        "review_note",
        "review_fixes",
        "approved",
        "final_action",
        "final_answer",
        "check_state",
    ] {
        remove(i, k);
    }
    i["verification"] = json!("not run: new revision pending");
    s["retry_tasks"] = json!(fixes);
    s["prior_verification"] = json!(verification);
    s["next"] = json!(1);
    s["verified_once"] = json!(false);
    remove(&mut s["info"], "review_mode");
    remove(s, "approved");
    remove(s, "verification_log");
    Ok(())
}

/// A candidate that failed its checks cannot be approved. Send the evidence straight back
/// to the author instead of paying for a review and a verdict first. The last cycle, and
/// a failure that repeats, still get both.
pub(super) fn skip_review(s: &mut Value) -> bool {
    if !str_at(&s["info"]["verification"]).starts_with("failed:")
        || s["info"]["cycle"].as_u64() >= s["info"]["max_cycles"].as_u64()
        || !s["pending"].is_null()
    {
        return false;
    }
    let mut next = s.clone();
    let answer = json!({"action":"revise","fixes":[]});
    if advance(&mut next, &answer).is_err() || !next["info"]["stop_reason"].is_null() {
        return false;
    }
    *s = next;
    true
}

/// Nobody else reviews the work of a single AI. Its formulas may be valid and still count
/// the wrong rows, so it compares the calculated values with the request once.
pub(super) fn check_values(s: &mut Value) -> bool {
    let turn = s["info"]["run_id"].clone();
    if s["calculated"].is_null()
        || s["values_checked"] == turn
        || !str_at(&s["info"]["verification"]).starts_with("passed:")
        || s["info"]["cycle"].as_u64() >= s["info"]["max_cycles"].as_u64()
        || !s["pending"].is_null()
    {
        return false;
    }
    let mut next = s.clone();
    next["values_checked"] = turn;
    // This round reports to the runner. Its note must not replace the reply to the user.
    next["current_reply"] = s["author_answer"].clone();
    let answer = json!({"action":"revise","fixes":["Work out the expected results from user_request yourself, without the formulas, and compare them with calculated_values, which the runner computed from your formulas. Correct every formula that counts a wrong, cancelled or duplicate row. A cell with shown_as_text is never calculated: remove its leading apostrophe unless user_request asks to show the formula itself. Return files:{} if all values are right. In summary return the complete reply to the user: current_reply, corrected where the values or the request need it. Never describe this check there."]});
    if advance(&mut next, &answer).is_err() || !next["info"]["stop_reason"].is_null() {
        return false;
    }
    *s = next;
    true
}

fn snapshot(s: &Value) -> Value {
    let mut result = Map::new();
    let mut info = Map::new();
    for key in [
        "files",
        "rendered",
        "verification_log",
        "walkthrough",
        "platform_images",
        "baseline_images",
        "visual_samples",
        "screen_hashes",
    ] {
        if let Some(v) = s.get(key) {
            result.insert(key.into(), v.clone());
        }
    }
    for key in [
        "cycle",
        "artifacts",
        "verification",
        "independent_review",
        "review_digest",
        "platform_checks",
        "layout",
        "visual_review",
        "review_fixes",
        "final_answer",
    ] {
        if let Some(v) = s["info"].get(key) {
            info.insert(key.into(), v.clone());
        }
    }
    result.insert("info".into(), Value::Object(info));
    Value::Object(result)
}

pub(super) fn remember(s: &mut Value) {
    remove(s, "revision_delta");
    if s["prior_verification"].is_string() {
        if let Some(prev) = ["best_checked", "last_pass"]
            .iter()
            .map(|key| &s[*key]["files"])
            .find(|v| v.is_object())
        {
            s["revision_delta"] = crate::production::revision_delta(prev, &s["files"]);
        }
    }
    let state = str_at(&s["info"]["verification"]).trim_start();
    let state = ["passed", "failed", "blocked"]
        .into_iter()
        .find(|x| {
            state == *x
                || state
                    .strip_prefix(x)
                    .is_some_and(|tail| tail.starts_with(':'))
        })
        .unwrap_or("unverified");
    s["info"]["check_state"] = json!(state);
    if state == "passed"
        && s["info"]["cycle"].as_u64() < s["info"]["max_cycles"].as_u64()
        && s["best_checked"].is_null()
    {
        s["last_pass"] = snapshot(s);
    }
}

use crate::production::rank;
pub(super) fn record(s: &mut Value) {
    if s["info"]["check_state"] != "passed" || !yes(&s["verified_once"]) {
        return;
    }
    let old = &s["best_checked"]["info"];
    if !old.is_null() && rank(old) > rank(&s["info"]) {
        s["info"]["comparison"] = json!(format!(
            "{}차 검사본 보존 · 이번 수정본의 검토 근거가 부족합니다.",
            old["cycle"]
        ));
        return;
    }
    if !old.is_null() && old["cycle"] != s["info"]["cycle"] {
        s["info"]["comparison"] = json!(format!("{}차 검사본 선택", s["info"]["cycle"]));
    }
    s["best_checked"] = snapshot(s);
    remove(s, "last_pass");
}
pub(super) fn selected(s: &mut Value) -> Value {
    crate::production::reset_selection(&mut s["info"]);
    let i = &s["info"];
    let best = &s["best_checked"];
    let use_best = crate::production::prefer_saved(i, best);
    s["info"]["published_best"] = json!(use_best);
    let i = &s["info"];
    let best = &s["best_checked"];
    let source = if use_best {
        best
    } else if i["check_state"] != "passed" {
        &s["last_pass"]
    } else {
        &Value::Null
    };
    let Some(source) = source.as_object().cloned() else {
        return s.clone();
    };
    let cycle = source["info"]["cycle"].clone();
    s["info"]["retained_cycle"] = cycle.clone();
    if use_best {
        s["info"]["comparison"] = json!(format!(
            "{cycle}차 검사본 제공 · 최신 수정본보다 검증 근거가 충분합니다."
        ));
    }
    let mut chosen = s.clone();
    for key in [
        "rendered",
        "verification_log",
        "walkthrough",
        "platform_images",
        "baseline_images",
        "visual_samples",
        "screen_hashes",
    ] {
        remove(&mut chosen, key);
    }
    for (key, v) in source {
        if key == "info" {
            if let Some(info) = v.as_object() {
                chosen["info"].as_object_mut().unwrap().extend(info.clone());
            }
        } else {
            chosen[key] = v;
        }
    }
    chosen
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state() -> Value {
        json!({
            "files": {"main.py":"first"}, "next":4, "approved":true, "verified_once":true,
            "info":{"cycle":1,"max_cycles":3,"cycles":[],"verification":"failed: unittest exit 1",
                "check_state":"failed", "review_digest":"old"}
        })
    }

    #[test]
    fn failed_candidate_is_repaired_before_a_review_is_bought() {
        let mut s = state();
        s["next"] = json!(2);
        assert!(skip_review(&mut s));
        assert_eq!((&s["info"]["cycle"], &s["next"]), (&json!(2), &json!(1)));
        // The last cycle and a passed check still get their review.
        let mut last = state();
        last["info"]["cycle"] = json!(3);
        assert!(!skip_review(&mut last));
        let mut passed = state();
        passed["info"]["verification"] = json!("passed: unittest 3");
        assert!(!skip_review(&mut passed));
    }

    #[test]
    fn known_defects_are_repaired_although_one_check_cannot_run() {
        let mut s = state();
        s["info"]["verification"] = json!("passed: unittest 3");
        s["info"]["platform_checks"] = json!([{"status":"skipped"}]);
        let mut answer = json!({"action":"revise","fixes":["Handle an empty list"]});
        mission_verdict(&mut s, &mut answer);
        assert_eq!(answer["action"], "revise");
    }

    #[test]
    fn failure_revises_once_and_stops_when_the_same_cause_repeats() {
        let mut s = state();
        s["failure_evidence"] = json!([{"exit":1,"time":"2026-01-01T10:00:00Z","diagnostics":"assertion failed in 2ms"}]);
        let answer = json!({"approve":true,"action":"accept"});
        advance(&mut s, &answer).unwrap();
        assert_eq!(s["next"], 1);
        assert_eq!(s["info"]["cycle"], 2);
        assert!(s["info"].get("review_digest").is_none());
        assert_eq!(s["verified_once"], false);
        s["files"]["main.py"] = json!("second");
        s["next"] = json!(4);
        s["info"]["verification"] = json!("failed: unittest exit 1");
        s["failure_evidence"] = json!([{"exit":1,"time":"2026-02-03T11:48:30Z","diagnostics":"assertion failed in 73ms"}]);
        advance(&mut s, &answer).unwrap();
        assert_eq!(s["next"], 4);
        assert_eq!(s["info"]["stop_reason"], "같은 검증 오류 반복");
    }

    #[test]
    fn selected_checkpoint_retains_the_best_checked_candidate() {
        let mut s = state();
        s["info"]["cycle"] = json!(1);
        s["info"]["verification"] = json!("passed: 2 checks");
        s["info"]["check_state"] = json!("passed");
        s["info"]["independent_review"] = json!(true);
        record(&mut s);
        s["info"]["cycle"] = json!(2);
        s["files"]["main.py"] = json!("regression");
        s["info"]["check_state"] = json!("failed");
        s["finished"] = json!(true);
        let result = selected(&mut s);
        assert_eq!(result["files"]["main.py"], "first");
        assert_eq!(s["info"]["retained_cycle"], 1);
        // Republish after recovery, in both directions.
        s["info"]["cycle"] = json!(3);
        s["info"]["approved"] = json!(true);
        s["info"]["check_state"] = json!("passed");
        s["files"]["main.py"] = json!("fixed");
        assert_eq!(selected(&mut s)["files"]["main.py"], "fixed");
        assert!(s["info"]["retained_cycle"].is_null());
        assert!(s["info"]["comparison"].is_null());
        assert_eq!(s["info"]["published_best"], false);
        s["info"]["check_state"] = json!("failed");
        assert_eq!(selected(&mut s)["files"]["main.py"], "first");
    }
}

#[test]
fn token_limit_without_goals_or_after_debate() {
    let mut state = serde_json::json!({"tokenThreshold":25000,"info":{"stages":[{"usage":[{"input":14000,"output":11000}]}]}});
    assert_eq!(mission_limit(&state), Some("작업 토큰 예산 도달"));
    state["mission"] = serde_json::json!({"debate":true,"deadline":0});
    assert_eq!(mission_limit(&state), Some("작업 토큰 예산 도달"));
}

#[test]
fn bounded_last_independent_repair() {
    let mut s = json!({"files":{"f":"new"},"info":{"cycle":2,"max_cycles":2,"cycles":[{"fixes":["old"]}],"review_fixes":["typo"],"verification":"passed: file"}});
    let a = json!({"action":"revise"});
    for key in ["old", "typo"] {
        let mut t = s.clone();
        if key == "old" {
            t["info"]["review_fixes"] = json!([key]);
        } else {
            t["mission"] = json!({"limit":1,"used":1});
        }
        advance(&mut t, &a).unwrap();
        assert_eq!(t["info"]["cycle"], 2);
    }
    advance(&mut s, &a).unwrap();
    assert_eq!(s["info"]["cycle"], 3);
    s["info"]["verification"] = json!("passed: file");
    s["info"]["review_fixes"] = json!(["other"]);
    s["files"]["f"] = json!("later");
    advance(&mut s, &a).unwrap();
    assert_eq!(s["info"]["cycle"], 3);
}
