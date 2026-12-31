use super::files::*;
use super::*;
use chrono::{DateTime, Local, Utc};
use std::fs;

pub(super) fn run_ids(base: &Path) -> Reply<Vec<String>> {
    let runs = base.join("runs");
    directory(&runs)?;
    let mut ids = Vec::new();
    for entry in fs::read_dir(runs).map_err(io_error)? {
        let name = entry.map_err(io_error)?.file_name();
        if let Ok(id) = name.into_string() {
            if RUN_ID.is_match(&id) {
                ids.push(id);
            }
        }
    }
    ids.sort_unstable();
    Ok(ids)
}

pub(super) fn snapshot(base: &Path, id: &str) -> Reply<Value> {
    read_snapshot(base, id, false)
}
pub(super) fn locked_snapshot(base: &Path, id: &str, _held: &fs::File) -> Reply<Value> {
    read_snapshot(base, id, true)
}
fn read_snapshot(base: &Path, id: &str, held: bool) -> Reply<Value> {
    let dir = job(base, id)?;
    let path = dir.join("checkpoint.json");
    let mut state = read_json(&path)?;
    if state["info"]["run_id"] != id {
        return Err("체크포인트 ID 불일치".into());
    }
    if matches!(
        string(&state["info"]["status"]),
        "running" | "waiting_reset"
    ) {
        if crate::liveness::worker_exited(&state, &path) {
            state["info"]["status"] = json!("interrupted");
        }
    } else if state["info"]["status"] == "queued" && unstarted(&dir, &path, held) {
        state["info"]["status"] = json!("interrupted");
        if state["attempt_id"].is_null() {
            // The job never started, so it has no attempt yet. Resuming needs a stable token.
            state["attempt_id"] = json!(sha(id)[..32]);
        }
    }
    if state["info"]["status"] == "running" && state["installing_items"].is_array() {
        if let Some(p) = state["attempt_id"]
            .as_str()
            .and_then(|id| crate::host::bottles::progress(base, id))
        {
            state["info"]["agent_summary"] = json!(format!(
                "개발 도구 설치 · {} · {}/{}",
                string(&p["package"]),
                p["done"],
                p["total"]
            ));
        }
    }
    Ok(state)
}

/// A worker takes the run lock at once and keeps it. Nobody holding the lock a minute
/// after submission means that the launch was lost, for example by a restart.
fn unstarted(dir: &Path, checkpoint: &Path, held: bool) -> bool {
    let waited = std::fs::metadata(checkpoint)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.elapsed().ok());
    waited.is_some_and(|t| t.as_secs() > 60)
        && (held || lock(&dir.join("run.lock"), true).is_ok_and(|lock| lock.is_some()))
}

pub(super) fn visual_unconfirmed(info: &Value) -> bool {
    !ruby_array(&info["references"]["visuals"]).is_empty()
        && !array(&info["stages"])
            .iter()
            .any(|row| row["status"] == "ok" && !ruby_array(&row["visual_input"]).is_empty())
}

pub(super) fn status(s: &Value) -> &str {
    let i = &s["info"];
    let raw = string(&i["status"]);
    if !matches!(raw, "review_required" | "tests_failed" | "verified") {
        return raw;
    }
    let v = string(&i["verification"]).trim();
    let action = string(&i["final_action"]).trim();
    if raw == "tests_failed" || v.starts_with("failed:") {
        return "tests_failed";
    }
    if v.starts_with("blocked:") || matches!(action, "needs_user" | "blocked") {
        return "needs_user";
    }
    if action == "revise" {
        return "needs_fix";
    }
    let approved = if i["approved"].is_null() {
        &s["approved"]
    } else {
        &i["approved"]
    };
    if raw == "verified" && approved.is_null() {
        return "verified";
    }
    if i["stop_reason"] == "사용자 결정 또는 환경 확인 필요" || visual_unconfirmed(i) {
        return "needs_user";
    }
    if action.is_empty() && approved != true {
        let fixes = array(&i["cycles"]).last().and_then(|row| row.get("fixes"));
        let open = match fixes {
            Some(Value::Null | Value::Bool(false)) => false,
            Some(Value::Array(rows)) => rows.iter().any(|row| !text(row).trim().is_empty()),
            Some(Value::Object(rows)) => !rows.is_empty(),
            Some(row) => !text(row).trim().is_empty(),
            None => !array(&s["retry_tasks"]).is_empty(),
        };
        if open {
            return "needs_fix";
        }
    }
    if approved != true {
        return "needs_user";
    }
    if i["independent_review"] != true {
        return "review_incomplete";
    }
    if v.starts_with("passed") {
        return "verified";
    }
    if v.is_empty() || v.starts_with("not run") {
        return "ai_reviewed";
    }
    "needs_user"
}

pub(super) fn label(status: &str) -> &str {
    match status {
        "agent_done" => "실행 완료",
        "awaiting_action" => "실행 승인 필요",
        "agent_denied" => "실행 거절",
        "verified" => "검증 완료",
        "review_required" => "사람 검토 필요",
        "failed" => "실행 실패",
        "tests_failed" => "검증 실패",
        "paused_quota" => "한도 대기",
        "running" => "실행 중",
        "waiting_reset" => "초기화 대기",
        "queued" => "시작 대기",
        "interrupted" => "중단",
        "ok" => "완료",
        "quota" => "한도 도달",
        "ai_reviewed" => "AI 검토 완료",
        "review_incomplete" => "독립 검토 미완료",
        "needs_fix" => "수정 필요",
        "needs_user" => "사용자 확인 필요",
        other => other,
    }
}

pub(super) fn delivery_label<'a>(s: &Value, status: &'a str) -> &'a str {
    if truth(&s["finished"]) {
        match (status, string(&s["info"]["delivery"])) {
            ("agent_done" | "review_incomplete", "answer") => return "답변 완료",
            ("review_incomplete", "partial") => return "부분 답변",
            ("review_incomplete", "files") => return "파일 생성 완료",
            _ => (),
        }
    }
    label(status)
}

pub(super) const PHASES: [&str; 4] = ["계획", "구현", "독립 검토", "최종 판단"];

pub(super) fn stage_name(stage: &str) -> &str {
    match stage {
        "claude-plan-code" => PHASES[0],
        "codex-implement" => PHASES[1],
        "antigravity-review-refine" => PHASES[2],
        "claude-final-signoff" => PHASES[3],
        "independent-recheck" => "독립 재검토",
        _ => stage,
    }
}

pub(super) fn phase(s: &Value, library: bool) -> Option<&str> {
    if truth(&s["finished"]) {
        return (!library).then_some("종료");
    }
    if s["collaboration"]["run"].is_string()
        && s["collaboration"]["run"] == s["info"]["run_id"]
        && matches!(
            s["collaboration"]["status"].as_str(),
            Some("planning" | "analyzing")
        )
        && s["info"]["status"] == "running"
        && !truth(&s["pending"])
    {
        return Some("작업 분배");
    }
    if s["kind"] == "agent" {
        return Some(if s["pending"]["action"]["tool"] == "homebrew" {
            "설치 승인 대기"
        } else if truth(&s["pending"]) {
            "외부 요청 확인"
        } else {
            s["info"]["phase"].as_str().unwrap_or("작업 준비")
        });
    }
    if truth(&s["pending"]) {
        return Some(match string(&s["pending"]["action"]["tool"]) {
            "homebrew" => "설치 승인 대기",
            "android" => "APK 빌드 승인 대기",
            "shell" => "실행 승인 대기",
            _ => "외부 요청 확인",
        });
    }
    if truth(&s["checking"]) {
        return Some(if library { "검증" } else { "테스트" });
    }
    if truth(&s["audit_pending"]) {
        return Some("독립 재검토");
    }
    s["next"]
        .as_i64()
        .and_then(|n| {
            PHASES.get(if n < 0 {
                (PHASES.len() as i64 + n) as usize
            } else {
                n as usize
            })
        })
        .copied()
        .or((!library).then_some("결과 저장"))
}

pub(super) fn resumable(s: &Value) -> bool {
    ["finished", "pending", "inflight", "active_command"]
        .iter()
        .all(|key| !truth(&s[key]))
        && (!truth(&s["authorized"])
            || (s["info"]["status"] == "interrupted"
                && matches!(string(&s["authorized"]["tool"]), "homebrew" | "android")))
        && matches!(
            string(&s["info"]["status"]),
            "interrupted" | "failed" | "paused_quota"
        )
}

pub(super) fn permission(base: &Path, s: &Value) -> &'static str {
    let grant = &s["permission"];
    let id = string(&grant["run"]);
    let token = string(&grant["id"]);
    if grant["run"] != s["info"]["run_id"] || !hex(token, 24) {
        return "manual";
    }
    let Ok(dir) = job(base, id) else {
        return "manual";
    };
    match fs::symlink_metadata(dir.join(format!("revoked-{token}"))) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => (),
        _ => return "manual",
    }
    match string(&grant["mode"]) {
        "auto" => "auto",
        "turbo" => "turbo",
        _ => "manual",
    }
}

pub(super) fn approval(base: &Path, s: &Value) -> Value {
    // Without its text and its own number a request can be neither read nor answered.
    if !s["pending"]["description"].is_string() || !s["pending"]["nonce"].is_string() {
        return Value::Null;
    }
    let mut data = fields(&s["pending"], &["description", "nonce", "impact"]);
    data.insert("mode".into(), json!(permission(base, s)));
    Value::Object(data)
}

pub(super) fn run_time(value: &Value) -> Reply<DateTime<chrono::FixedOffset>> {
    DateTime::parse_from_rfc3339(string(value)).map_err(|_| "Invalid run timestamp".into())
}

fn elapsed(start: &Value, finish: &Value) -> String {
    let duration = (|| {
        let start = run_time(start)?.with_timezone(&Utc);
        let end = if finish.is_null() {
            Utc::now()
        } else {
            run_time(finish)?.with_timezone(&Utc)
        };
        Ok::<_, String>((end - start).num_seconds().max(0))
    })();
    match duration {
        Ok(n) => format!("{:02}:{:02}:{:02}", n / 3600, (n / 60) % 60, n % 60),
        Err(_) => "-".into(),
    }
}

fn display(value: &Value) -> String {
    clean(value, 260)
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}

fn name(s: &Value) -> String {
    display(either(&s["project"], &s["kind"]))
        .chars()
        .take(60)
        .collect()
}

pub(super) fn live_row(i: &Value) -> &Value {
    array(&i["stages"])
        .iter()
        .rev()
        .find(|r| r["status"] == "running")
        .unwrap_or(&Value::Null)
}

pub(super) fn matches(i: &Value) -> Vec<&Value> {
    let mut rows = complete(&i["matches"], &["id"]);
    rows.retain(|row| row["line"].is_i64());
    rows
}

/// Only a complete choice. The app cannot read a part of one.
pub(super) fn solo(s: &Value) -> &Value {
    let solo = &s["model_policy"]["solo"];
    if ["provider", "model", "effort"]
        .iter()
        .all(|k| solo[k].is_string())
    {
        solo
    } else {
        &Value::Null
    }
}

pub(super) fn jobs(base: &Path) -> Reply<Value> {
    let db = projects::catalog(base)?;
    let mut active = Vec::new();
    let mut past = Vec::new();
    let mut skipped = 0;
    for id in run_ids(base)?.iter().rev() {
        let thread = projects::thread_for(&db, id);
        if truth(&thread["trashed_at"]) {
            continue;
        }
        let row = (|| {
            let s = snapshot(base, id)?;
            let i = &s["info"];
            let m = review::record(base, id)?;
            let st = status(&s);
            let label = if truth(&m["approved_at"]) {
                "사용자 승인 완료"
            } else {
                delivery_label(&s, st)
            };
            let provider = if st == "running" {
                &live_row(i)["provider_attempted"]
            } else {
                &Value::Null
            };
            Ok::<_, String>(
                json!({"id":id,"archived":m["archived"],"parent":s["parent_run"].as_str(),
                "name":thread["title"].as_str().map(str::to_owned).unwrap_or_else(|| name(&s)),
                "status":st,"label":label,"phase":phase(&s,false),"cycle":count(&i["cycle"]),
                "max":count(&i["max_cycles"]),"wake":i["wake_at"].as_f64(),"provider":provider.as_str(),
                "start":run_time(&i["started_utc"])?.timestamp()}),
            )
        })();
        match row {
            Ok(row)
                if matches!(
                    string(&row["status"]),
                    "running" | "waiting_reset" | "queued"
                ) =>
            {
                active.push(row)
            }
            Ok(row) => past.push(row),
            Err(_) => skipped += 1,
        }
    }
    active.extend(past);
    Ok(json!({"jobs":active,"skipped":skipped}))
}

fn mission(s: &Value) -> Value {
    let m = &s["mission"];
    if !truth(m) && !truth(&s["smart_reason"]) {
        return Value::Null;
    }
    let mut data = Object::new();
    for key in ["minutes", "limit", "used"] {
        data.insert(key.into(), json!(m[key].as_u64()));
    }
    let opinions: Vec<_> = s["panel_notes"]
        .as_object()
        .into_iter()
        .flatten()
        .map(|(k, v)| json!({"name":k,"idea":text(v),"reply":m["critiques"][k].as_str()}))
        .collect();
    data.extend([
        ("items".into(), json!(complete(&m["items"], &["title"]))),
        ("note".into(), json!(m["note"].as_str())),
        ("profile".into(), json!(s["profile"].as_str())),
        ("reason".into(), json!(s["smart_reason"].as_str())),
        ("opinions".into(), json!(opinions)),
    ]);
    Value::Object(data)
}

pub(super) fn review_explanation(s: &Value) -> String {
    let i = &s["info"];
    let rows: Vec<_> = array(&i["stages"])
        .iter()
        .filter(|row| row["stage"] == "독립 검토")
        .collect();
    let last = rows.last().copied().unwrap_or(&Value::Null);
    let mut rounds = Vec::new();
    for row in rows {
        if !row["cycle"].is_null() && !rounds.contains(&&row["cycle"]) {
            rounds.push(&row["cycle"]);
        }
    }
    let mut parts = vec![if last["cycle"].is_null() {
        "독립 검토".into()
    } else {
        format!(
            "{}차 독립 검토 · {}단계",
            rounds.len(),
            text(&last["cycle"])
        )
    }];
    let count = ruby_array(&i["review_fixes"]).len();
    if count > 0 {
        parts.push(format!("수정 의견 {count}건"));
    }
    let mut stop = string(&i["review_stop"]);
    if stop.is_empty()
        && count > 0
        && last["status"] == "ok"
        && last["cycle"] == i["cycle"]
        && array(&s["rejected_versions"]).len() >= 2
    {
        stop = "limit";
    }
    let why = match stop {
        "limit" => "자동 수정 2회 한도 도달",
        "unchanged" => "같은 결과가 다시 제출됨",
        "budget" => "실행 단계 한도 도달",
        "unavailable" => "독립 검토 가능한 담당자 없음",
        "no_verdict" => "유효한 검토 응답 없음",
        _ if !last.is_null() && last["status"] != "ok" => {
            let error = string(&last["error"]).to_lowercase();
            if error.contains("timeout") || error.contains("timed out") {
                "응답 시간 초과"
            } else if error.contains("quota") || error.contains("rate limit") {
                "사용량 또는 요청 한도 도달"
            } else {
                "검토 응답 확인 불가"
            }
        }
        _ if i["visual_review"]["state"] == "unavailable" => "화면 표본 확인 불가",
        _ if count == 0 => "검토 결과 기록 없음",
        _ => "",
    };
    if !why.is_empty() {
        parts.push(why.into());
    }
    parts.join(" · ")
}

fn reasons(s: &Value, st: &str) -> String {
    let i = &s["info"];
    let agent = s["kind"] == "agent";
    let mut rows = Vec::new();
    match st {
        "review_incomplete" => rows.push(if agent {
            review_explanation(s)
        } else {
            match string(&i["review_note"]) {
                "No independent provider available to recheck reviewer edits" => {
                    "수정에 참여하지 않은 제공자가 없어 재검토를 마치지 못했습니다."
                }
                "Reviewer also contributed to current files" => {
                    "검토자가 코드 작성에도 참여했습니다."
                }
                "Recheck found unresolved issues" => "재검토에서 미해결 문제가 발견됐습니다.",
                "Reviewer edits pending independent recheck" => {
                    "검토자가 수정한 코드를 다시 확인해야 합니다."
                }
                _ => "독립 검토가 완료되지 않았습니다.",
            }
            .into()
        }),
        "needs_fix" => {
            rows.push("최종 검토에서 수정이 필요한 항목이 남았습니다.".into());
            if truth(&i["stop_reason"]) && i["stop_reason"] != "최종 판단 통과" {
                rows.push(display(&i["stop_reason"]));
            }
        }
        "needs_user" => {
            if string(&i["verification"]).starts_with("blocked:") {
                rows.push("검증 환경을 확인해 주세요.".into());
            }
            if visual_unconfirmed(i) {
                rows.push("첨부 이미지 확인이 필요합니다.".into());
            }
            if i["final_action"] == "needs_user" {
                rows.push("작업을 계속하려면 사용자 결정이 필요합니다.".into());
            }
            if rows.is_empty() {
                rows.push("최종 승인을 받지 못했습니다. 작업 결과를 확인하세요.".into());
            }
        }
        "tests_failed" => rows.push("테스트 실패 항목을 확인해 주세요.".into()),
        "waiting_reset" => rows.push("사용량 초기화를 기다리고 있습니다.".into()),
        "paused_quota" => {
            rows.push("사용량 한도로 멈췄습니다. 한도가 초기화되면 수동 재개하세요.".into())
        }
        "interrupted" => {
            rows.push("작업이 중단됐습니다. 저장된 단계부터 재개할 수 있습니다.".into())
        }
        "failed" => {
            let reason = clean(&i["error"], 400);
            if !reason.trim().is_empty() {
                rows.push(reason);
            }
            let error = string(&i["error"]).to_lowercase();
            rows.push(
                if error.contains("authentication") || error.contains("login") {
                    "제공자 로그인을 확인하세요."
                } else if error.contains("timeout") || error.contains("timed out") {
                    "응답 제한 시간을 초과했습니다."
                } else if error.contains("network") {
                    "네트워크 연결을 확인하세요."
                } else {
                    "실패한 단계와 실행 Mac의 실행 기록을 확인하세요."
                }
                .into(),
            );
        }
        _ => (),
    }
    if agent && st == "review_incomplete" {
        rows.extend(
            ruby_array(&i["review_fixes"])
                .into_iter()
                .map(|v| format!("• {}", clean(v, 400))),
        );
    } else if truth(&i["agent_summary"]) {
        rows.insert(
            0,
            crate::bounded_answer(clean(&i["agent_summary"], crate::ANSWER_LIMIT + 1)),
        );
    }
    rows.join("\n")
}

pub(super) fn detail(base: &Path, id: &str) -> Reply<Value> {
    let s = snapshot(base, id)?;
    let i = &s["info"];
    let st = status(&s);
    let m = review::record(base, id)?;
    let stages: Vec<_> = array(&i["stages"])
        .iter()
        .map(|r| {
            let mut status = string(&r["status"]);
            if status == "running" && st != "running" {
                status = "interrupted";
            }
            let duration = if status == "interrupted" && r["finished_utc"].is_null() {
                "—".into()
            } else {
                elapsed(&r["started_utc"], &r["finished_utc"])
            };
            let name = stage_name(string(&r["stage"]));
            json!({"name":name,"cycle":count(&r["cycle"]),
               "provider":r["actual"].as_str().or(r["provider_attempted"].as_str()).unwrap_or("—"),
               "model":display(super::stage_model(r)),"effort":r["effort"].as_str(),"usage":r["usage"].as_array().map(|u| u.iter().filter(|v| v.is_object()).collect::<Vec<_>>()),"skills":r["skills"],"helpers":r["helpers"],
               "capabilityWarning":r["capability_warning"],
               "status":if status == "retry_exhausted" { "재시도 한도" } else { label(status) },
               "duration":duration,"retries":ruby_array(&r["retries"]).len()})
        })
        .collect();
    let path = result_path(base, id)?;
    let files = available_info(base, id, &s);
    let screen_names: Vec<_> = array(&s["platform_images"])
        .iter()
        .map(|r| text(&r[1]))
        .collect();
    let baselines: Vec<_> = array(&s["baseline_images"])
        .iter()
        .map(|r| !r.is_null())
        .collect();
    let verification = if string(&i["verification"]).starts_with("not run") {
        "미실행".into()
    } else {
        display(&i["verification"])
    };
    let wake = i["wake_at"]
        .as_f64()
        .and_then(|n| DateTime::from_timestamp(n.floor() as i64, 0))
        .map(|t| t.with_timezone(&Local).format("%m/%d %H:%M").to_string());
    Ok(
        json!({"id":id,"requestedTools":strings(&i["requested_tools"]),"attachmentNotes":strings(&i["attachment_notes"]),
        "visualCoverage": array(&i["references"]["visuals"]).iter().take(512).filter_map(|v| {
            let id=v[0].as_str()?;
            Some(json!({"id":id,"source":clean(&v[1],100),"noted":array(&s["observed_visuals"]).contains(&v[0])}))
        }).collect::<Vec<_>>(),
        "mission":mission(&s),"hasRecording":truth(&s["walkthrough"]),"platformChecks":complete(&i["platform_checks"],&["target","status","note"]),
        "baselines":baselines,"screenNames":screen_names,"approval":approval(base,&s),"agent":s["kind"]=="agent",
        "wholeProject":bundle::offered(&s,&files),"files":files,"filesError":missing(base,id,&s),"version":m["version"],"finished":s["finished"]==true,"archived":m["archived"],
        "approvedAt":m["approved_at"],"parent":s["parent_run"].as_str(),"child":m["child"],"originalLabel":label(st),
        "name":name(&s),"label":if truth(&m["approved_at"]) { "사용자 승인 완료" } else { delivery_label(&s,st) },
        "phase":phase(&s,false),"cycle":count(&i["cycle"]),"max":count(&i["max_cycles"]),
        "elapsed":elapsed(&i["started_utc"],&i["finished_utc"]),
        "started":run_time(&i["started_utc"])?.with_timezone(&Local).format("%Y-%m-%d %H:%M").to_string(),
        "reason":reasons(&s,st),"verification":verification,
        "course":{"mode":if i["review_mode"] == "direct" {Value::Null} else if i["review_mode"] == "peers" {json!("peers")} else {json!(i["course"]["mode"].as_str())},"by":i["course"]["by"].as_str(),"reason":i["course"]["reason"].as_str(),"hardest":i["course"]["hardest"].as_str(),"checked":i["course"]["checked"].as_str(),"escalated":i["course"]["escalated"]==true,"split":i["course"]["split"].as_str(),"splitReason":i["course"]["split_reason"].as_str()},
        "review":if i["review_mode"] == "single" {"자동 · 단독 처리"} else if i["review_mode"] == "direct" {"자동 · 단일 응답"} else if i["review_mode"] == "solo" {"단독"} else if i["review_mode"] == "peers" {"자동 · AI 상호 확인"} else if i["review_mode"] == "none" {"생략 · 변경 없음"} else {match i["independent_review"].as_bool(){Some(true)=>"완료",Some(false)=>"미완료",None=>"판정 전"}},
        "tokens":crate::meter::total(i),"matches":matches(i),"stages":stages,"result":validate_dir(&path).unwrap_or(false).then_some(path),"wake":wake}),
    )
}
