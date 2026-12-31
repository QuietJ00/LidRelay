use super::files::*;
use super::*;
use regex::Regex;
use std::sync::LazyLock;

pub(super) fn retained(s: &Value) -> Value {
    let i = &s["info"];
    let best = &s["best_checked"];
    if !truth(&s["finished"]) {
        return s.clone();
    }
    let prefer = crate::production::prefer_saved(i, best);
    let retained = if prefer {
        best
    } else if i["check_state"] != "passed" {
        &s["last_pass"]
    } else {
        &Value::Null
    };
    let mut out = s.clone();
    if let Some(data) = retained.as_object() {
        let mut info = i.as_object().cloned().unwrap_or_default();
        info.insert("retained_cycle".into(), retained["info"]["cycle"].clone());
        if prefer {
            info.insert(
                "comparison".into(),
                json!(format!(
                    "{}차 검사본 제공 · 최신 수정본보다 검증 근거가 충분합니다.",
                    text(&retained["info"]["cycle"])
                )),
            );
        }
        if let Some(other) = retained["info"].as_object() {
            info.extend(other.clone());
        }
        if let Some(state) = out.as_object_mut() {
            state.extend(data.clone());
        }
        out["info"] = Value::Object(info);
        out["last_pass"] = Value::Null;
    }
    out
}

fn answer_without_warning(s: &Value, answer: &str) -> String {
    let fixes: Vec<_> = ruby_array(&s["info"]["review_fixes"])
        .into_iter()
        .map(text)
        .collect();
    let mut unique = Vec::new();
    for fix in &fixes {
        if !unique.contains(&fix) {
            unique.push(fix);
        }
    }
    let bullets = unique
        .iter()
        .map(|fix| format!("- {fix}"))
        .collect::<Vec<_>>()
        .join("\n");
    let mut unreviewed = "독립 검토를 완료하지 못했습니다.".to_owned();
    if !fixes.is_empty() {
        unreviewed.push_str("\n이전 검토 지적 사항은 재확인되지 않았습니다.\n");
        unreviewed.push_str(&fixes.join("\n"));
    }
    for suffix in [
        format!("**확인할 부분**\n{bullets}"),
        format!("수정 필요 · 독립 검토에서 확인할 항목이 남았습니다.\n{bullets}"),
        unreviewed.trim().into(),
        "초안 · 파일 확인을 마쳤지만 최종 검토를 마치지 못했습니다.".into(),
    ] {
        if let Some(body) = answer
            .strip_suffix(&format!("\n\n{suffix}"))
            .filter(|body| !body.trim().is_empty())
        {
            return body.into();
        }
    }
    answer.into()
}

fn outcome(s: &Value) -> Object {
    static VERIFY: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\A\s*(passed|failed|blocked)(?::|\s*\z)").unwrap());
    let mut rows = Object::new();
    if !truth(&s["finished"]) {
        return rows;
    }
    let i = &s["info"];
    let v = string(&i["verification"]);
    let kind = VERIFY
        .captures(v)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str());
    let check = match kind {
        Some("passed") => Some(v.strip_prefix("passed:").map(str::trim_start).unwrap_or(v)),
        Some("failed") => Some("검증 실패"),
        Some("blocked") => Some("검증 환경 확인 필요"),
        _ if s["kind"] != "agent" => Some("자동 테스트 미실행"),
        _ if i["review_mode"] == "peers" => {
            Some("작업에 참여하지 않은 AI가 남지 않아 독립 검토는 하지 않았습니다.")
        }
        _ => None,
    };
    if let Some(check) = check {
        rows.insert("check".into(), json!(clean_str(check, 200)));
    }
    if truth(&i["retained_cycle"]) {
        rows.insert(
            "issue".into(),
            json!(format!(
                "{}차 통과본을 보존했습니다. 해당 회차의 파일을 제공합니다.",
                text(&i["retained_cycle"])
            )),
        );
    } else if truth(&i["stop_reason"]) && i["stop_reason"] != "최종 판단 통과" {
        rows.insert("issue".into(), i["stop_reason"].clone());
    } else if i["independent_review"] == false && s["kind"] != "agent" {
        rows.insert("issue".into(), json!("독립 검토 미완료"));
    }
    rows
}

pub(super) fn turns(base: &Path, db: &Value, root: &str) -> Reply<Value> {
    if !RUN_ID.is_match(root)
        || db["threads"].get(root).is_none()
        || truth(&db["threads"][root]["trashed_at"])
    {
        return Err("Not found".into());
    }
    let mut rows = Vec::new();
    let ratings = crate::routing::ratings(base);
    for id in projects::members(db, root) {
        let Ok(s) = state::snapshot(base, id) else {
            // Show the readable turns. One damaged record must not hide the conversation.
            rows.push(
                json!({"id":id,"request":"","answer":"","status":"failed","label":"기록 손상",
                "issue":"이 작업의 기록을 읽을 수 없습니다. 다른 작업에는 영향이 없습니다.",
                "attachments":[],"files":[],"events":[],"steering":[],"permission":"manual"}),
            );
            continue;
        };
        let i = &s["info"];
        let prompt = s["turn_text"].as_str().unwrap_or_else(|| {
            string(&s["task"])
                .rsplit("User revision request (apply to the supplied previous result):")
                .find(|part| !part.is_empty())
                .unwrap_or("")
        });
        let candidate = truth(&i["retained_cycle"]).then(|| retained(&s));
        let selected = candidate.as_ref().unwrap_or(&s);
        let mut answer = text(either(
            &selected["info"]["final_answer"],
            either(
                &i["agent_summary"],
                either(
                    array(&s["history"])
                        .last()
                        .map(|v| &v["summary"])
                        .unwrap_or(&Value::Null),
                    &i["error"],
                ),
            ),
        ));
        if s["kind"] == "agent"
            && truth(&s["finished"])
            && i["status"] == "review_incomplete"
            && matches!(string(&i["delivery"]), "files" | "answer")
        {
            answer = answer_without_warning(&s, &answer);
        }
        if i["status"] == "failed" && !truth(&s["finished"]) {
            answer = [&i["final_answer"], &i["error"]]
                .into_iter()
                .filter(|v| !v.is_null())
                .map(text)
                .collect::<Vec<_>>()
                .join("\n\n");
        }
        if s["kind"] == "document" && truth(&s["finished"]) && !truth(&s["slide_source"]) {
            if let Ok(doc) =
                serde_json::from_str::<Value>(string(&selected["files"]["document.json"]))
            {
                let parts = array(&doc["sections"]);
                if !parts.is_empty() {
                    answer = doc["title"]
                        .as_str()
                        .into_iter()
                        .map(str::to_owned)
                        .chain(parts.iter().take(12).map(|part| {
                            std::iter::once(&part["heading"])
                                .chain(ruby_array(&part["paragraphs"]))
                                .chain(ruby_array(&part["bullets"]))
                                .filter(|v| !v.is_null())
                                .map(text)
                                .collect::<Vec<_>>()
                                .join("\n")
                        }))
                        .collect::<Vec<_>>()
                        .join("\n\n");
                }
            }
        }
        let mut row = outcome(&s);
        let steering: Vec<_> = array(&s["steering"])
            .iter()
            .filter_map(|r| r["text"].as_str())
            .collect();
        let rating = array(&ratings)
            .iter()
            .rev()
            .find(|r| r[0] == id)
            .and_then(|r| r[3].as_i64());
        let files = available_info(base, id, &s);
        let data = json!({"wholeProject":bundle::offered(&s,&files),"rating":rating,"matches":state::matches(i),"tokens":crate::meter::total(i),"webSources":crate::research::ledger(&s,&answer),"citations":evidence::citations(&s,&answer),"streamText":crate::stream::current(base,&s),
            "approval":state::approval(base,&s),"requestedTools":strings(&i["requested_tools"]),
            "permission":if s["kind"]=="agent" { state::permission(base,&s) } else { "manual" },
            "parent":s["parent_run"].as_str(),"events":events(&s),"agents":crate::stream::agents(&base.join("runs").join(id)),"talk":crate::peer::talk(&base.join("runs").join(id)),"steering":steering,"id":id,"request":clean_str(prompt,30_000),
            "answer":crate::bounded_answer(clean_str(&answer,crate::ANSWER_LIMIT + 1)),"attachments":strings(&s["turn_files"]),
            "files":files});
        if let Value::Object(data) = data {
            row.extend(data);
        }
        rows.push(Value::Object(row));
    }
    Ok(json!(rows))
}

fn event(title: &str, detail: impl Into<Value>, status: &str, time: &str) -> Value {
    json!({"title":title,"detail":detail.into(),"state":status,"time":time})
}

fn provider(key: &str) -> &str {
    match key {
        "CLAUDE" => "Claude",
        "CODEX" => "Codex",
        "ANTIGRAVITY" => "Antigravity",
        _ => key,
    }
}

fn joined(values: impl IntoIterator<Item = String>) -> String {
    values
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" · ")
}

fn events(s: &Value) -> Vec<Value> {
    static HINT: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\A[a-zA-Z0-9_.-]{1,24}\z").unwrap());
    let i = &s["info"];
    let steps = array(&s["steps"]);
    let stages = array(&i["stages"]);
    // Keep the last call of every AI, so that a long run does not lose one from the picture.
    let recent = stages.len().saturating_sub(16);
    let mut rows: Vec<_> = stages
        .iter()
        .enumerate()
        .filter(|(at, r)| {
            let who = &r["provider_attempted"];
            *at >= recent
                || (truth(who)
                    && !stages[at + 1..]
                        .iter()
                        .any(|x| &x["provider_attempted"] == who))
        })
        .map(|(_, r)| r)
        .map(|r| {
            let stage = match string(&r["stage"]) {
                "independent-recheck" => "재검토",
                other => state::stage_name(other),
            };
            let summary = if stage == "명령 실행" {
                r["cycle"]
                    .as_u64()
                    .and_then(|n| n.checked_sub(1))
                    .and_then(|n| steps.get(n as usize))
                    .filter(|step| step["tool"] == "shell")
                    .map(|step| clean(&step["summary"], 180))
                    .unwrap_or_default()
            } else {
                String::new()
            };
            let model = [super::stage_model(r), &r["effort"]]
                .into_iter()
                .filter(|v| !v.is_null())
                .map(text)
                .collect::<Vec<_>>()
                .join(" ");
            let model = if truth(&r["promoted_from"]) {
                format!(
                    "{} → {model}",
                    array(&r["promoted_from"])
                        .iter()
                        .map(text)
                        .collect::<Vec<_>>()
                        .join(" ")
                )
            } else {
                model
            };
            let retries = ruby_array(&r["retries"]).len();
            let reads = if truth(&r["reads"]) {
                format!("조회 {}회", text(&r["reads"]))
            } else {
                String::new()
            };
            let detail = joined([
                summary,
                text(&r["provider_attempted"]),
                model,
                text(&r["routing"]),
                reads,
                if retries > 0 {
                    format!("재시도 {retries}회")
                } else {
                    String::new()
                },
            ]);
            let mut row = event(
                stage,
                detail,
                string(&r["status"]),
                string(&r["started_utc"]),
            );
            // The replay of a finished run needs both ends of every call.
            if r["finished_utc"].is_string() {
                row["ended"] = r["finished_utc"].clone();
            }
            row
        })
        .collect();
    let team = &s["collaboration"];
    if truth(team) && team["run"] == i["run_id"] {
        let status = string(&team["status"]);
        let label = match status {
            "planning" => "분배 중",
            "analyzing" => "분석 중",
            "fallback" if truth(&team["planner_timeout"]) => "시간 초과 · 기본 경로",
            "fallback" => "기본 경로",
            "partial" if array(&team["notes"]).is_empty() => "기본 경로",
            "partial" => "일부 분석 완료",
            "done" => "완료",
            _ => "",
        };
        let planner = provider(string(&team["planner"]));
        let lead = provider(string(&team["lead"]));
        let route = match (planner, lead) {
            ("", _) => lead.into(),
            (_, "") => planner.into(),
            (a, b) if a == b => a.into(),
            _ => format!("{planner} → {lead}"),
        };
        let active = matches!(status, "planning" | "analyzing") && !truth(&s["finished"]);
        rows.insert(
            0,
            event(
                "작업 분배",
                joined([route, label.into()]),
                if active { "running" } else { "info" },
                "",
            ),
        );
        if truth(&team["workspace"]) {
            let count = |v: &Value| {
                v.as_array()
                    .map(Vec::len)
                    .or_else(|| v.as_object().map(Map::len))
                    .unwrap_or(0)
            };
            rows.push(event(
                "변경 제안",
                format!(
                    "{} · 충돌 {}",
                    count(&team["workspace"]["candidates"]),
                    count(&team["workspace"]["conflicts"])
                ),
                "info",
                "",
            ));
        }
        if active && status == "analyzing" {
            if let Some(retry) = team["retrying"].as_str() {
                rows.push(event(
                    provider(retry),
                    joined([
                        clean(&team["specs"][retry][0], 80),
                        clean(&team["assigned"][retry], 140),
                    ]),
                    "running",
                    "",
                ));
            } else if let Some(assigned) = team["assigned"].as_object() {
                for key in assigned.keys().take(3) {
                    if !matches!(key.as_str(), "CODEX" | "CLAUDE" | "ANTIGRAVITY") {
                        continue;
                    }
                    let state = team["reported"][key].as_str().unwrap_or("running");
                    rows.push(event(
                        provider(key),
                        joined([
                            clean(&team["specs"][key][0], 80),
                            clean(&team["assigned"][key], 140),
                        ]),
                        state,
                        "",
                    ));
                }
            }
        }
        let mut notes = array(&team["notes"]).iter();
        if truth(&team["attempts"]) {
            for (index, attempt) in array(&team["attempts"]).iter().enumerate() {
                let key = string(&attempt["provider"]);
                let status = string(&attempt["status"]);
                let retry_for = string(&attempt["retry_for"]);
                let retry = if retry_for.is_empty() {
                    String::new()
                } else if retry_for == key {
                    "모델 변경".into()
                } else {
                    format!("{} → {}", provider(retry_for), provider(key))
                };
                let summary = match status {
                    "ok" => notes.next().map(|n| clean(&n[1], 180)).unwrap_or_default(),
                    "timeout" => "시간 초과".into(),
                    "quota" => "한도 도달".into(),
                    "invalid" => "응답 형식 오류".into(),
                    "failed" => "호출 실패".into(),
                    _ => String::new(),
                };
                rows.insert(
                    index + 1,
                    event(
                        provider(key),
                        joined([text(&attempt["model"]), retry, summary]),
                        if status == "ok" { "ok" } else { "info" },
                        "",
                    ),
                );
            }
        } else {
            for row in notes.rev() {
                let key = string(&row[0]);
                let detail = joined(
                    array(&team["specs"][key])
                        .iter()
                        .map(text)
                        .chain(std::iter::once(clean(&row[1], 180))),
                );
                rows.insert(1, event(provider(key), detail, "ok", ""));
            }
        }
    }
    for step in &steps[steps.len().saturating_sub(12)..] {
        let title = match string(&step["tool"]) {
            "github" => "GitHub",
            "web" => "웹 조회",
            "browser" | "mcp" => "작업",
            _ => continue,
        };
        let hint = string(&step["command"])
            .lines()
            .next()
            .and_then(|s| s.split_whitespace().next())
            .filter(|hint| HINT.is_match(hint))
            .unwrap_or("");
        let permission = match string(&step["permission"]) {
            "manual" => "직접 허용",
            "auto" => "Auto · 자동 허용",
            "turbo" => "Turbo · 자동 허용",
            _ => "",
        };
        let request = &step["request"];
        let target = if truth(request) {
            let method = request
                .get("method")
                .map(text)
                .unwrap_or_else(|| "GET".into());
            let path = request["path"]
                .as_str()
                .unwrap_or_else(|| string(&request["url"]).split('?').next().unwrap_or(""));
            clean_str(&format!("{method} {path}"), 360)
        } else {
            String::new()
        };
        let code = &step["result"]["exit"];
        let failed = truth(&step["error"]) || (truth(code) && code != 0);
        let detail = joined([
            permission.into(),
            target,
            hint.into(),
            if truth(code) {
                format!("exit {}", text(code))
            } else {
                String::new()
            },
            clean(&step["summary"], 180),
        ]);
        rows.push(event(
            title,
            detail,
            if failed { "failed" } else { "ok" },
            "",
        ));
    }
    let unique = |values: Vec<&Value>| {
        let mut names = Vec::new();
        for v in values {
            let name = text(v);
            if !names.contains(&name) {
                names.push(name);
            }
        }
        names
    };
    let inspected = unique(
        stages
            .iter()
            .flat_map(|r| ruby_array(&r["inspected"]))
            .collect(),
    );
    if !inspected.is_empty() {
        rows.push(event(
            "조회한 자료",
            clean_str(&inspected[..inspected.len().min(12)].join(", "), 360),
            "ok",
            "",
        ));
    }
    let count = array(&i["references"]["visuals"]).len();
    if s["kind"] == "agent" && count > 0 {
        rows.push(event(
            "이미지별 메모",
            format!("{}/{count}", array(&s["observed_visuals"]).len()),
            "info",
            "",
        ));
    }
    let paths = unique(
        array(&s["history"])
            .iter()
            .flat_map(|r| ruby_array(&r["changed_paths"]))
            .collect(),
    );
    if !paths.is_empty() {
        rows.push(event(
            &format!("파일 변경 {}개", paths.len()),
            clean_str(&paths[..paths.len().min(8)].join(", "), 360),
            "info",
            "",
        ));
    }
    if truth(&i["environment"]) {
        rows.push(event("격리 환경", i["environment"].clone(), "info", ""));
    }
    if truth(&i["layout"])
        && !(s["kind"] == "agent"
            && matches!(string(&i["visual_review"]["state"]), "checked" | "revise"))
    {
        rows.push(event("화면 검사", i["layout"].clone(), "info", ""));
    }
    for idea in array(&i["visual_review"]["suggestions"]).iter().take(4) {
        rows.push(event("검토 참고 의견", clean(idea, 360), "info", ""));
    }
    if truth(&i["comparison"]) {
        rows.push(event("결과 비교", clean(&i["comparison"], 300), "info", ""));
    }
    if s["kind"] == "agent" && i["status"] == "review_incomplete" && truth(&s["finished"]) {
        if let Some(audit) = rows
            .iter_mut()
            .rev()
            .find(|e| e["title"] == "독립 검토")
            .filter(|e| e["state"] == "ok")
        {
            audit["detail"] = json!(joined([
                text(&audit["detail"]),
                state::review_explanation(s)
            ]));
            audit["state"] = json!("info");
        } else {
            rows.push(event("검토 기록", state::review_explanation(s), "info", ""));
        }
    }
    let verification = string(&i["verification"]);
    if !(verification.is_empty()
        || verification == "not run"
        || (s["kind"] == "agent" && verification.starts_with("실행 기록 ")))
    {
        rows.push(event(
            "검증",
            clean_str(verification, 360),
            verification.split(':').next().unwrap_or(""),
            "",
        ));
    }
    rows
}

#[cfg(test)]
pub(super) fn events_for_test(s: &Value) -> Vec<Value> {
    events(s)
}
