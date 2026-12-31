use crate::{
    agent, check, context, job_path, liveness, lock, nonce, output, pipeline, provider, read_json,
    routing, save, settings, valid_id,
};
use chrono::{SecondsFormat, Utc};
use serde_json::{json, Value};
use std::{path::Path, thread, time::Duration};

pub(crate) fn now() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true)
}
#[allow(clippy::too_many_arguments)]
pub fn metered(
    base: &Path,
    s: &Value,
    provider: &str,
    model: &str,
    effort: &str,
    prompt: &str,
    images: &[String],
    tag: &str,
    timeout: impl Into<routing::Budget>,
    schema: Option<&Value>,
    row: &mut Value,
) -> Result<Value, String> {
    metered_with(
        base,
        s,
        provider,
        model,
        effort,
        prompt,
        images,
        tag,
        timeout,
        schema,
        row,
        Default::default(),
    )
}
#[allow(clippy::too_many_arguments)]
pub fn metered_with(
    base: &Path,
    s: &Value,
    provider: &str,
    model: &str,
    effort: &str,
    prompt: &str,
    images: &[String],
    tag: &str,
    timeout: impl Into<routing::Budget>,
    schema: Option<&Value>,
    row: &mut Value,
    (features, folder, peer): (
        crate::delegate::Features,
        Option<&Path>,
        Option<&crate::peer::Peer>,
    ),
) -> Result<Value, String> {
    let solo = &s["model_policy"]["solo"];
    if !solo.is_null()
        && (solo["provider"] != provider || solo["model"] != model || solo["effort"] != effort)
    {
        return Err("단독 모드의 모델 설정과 일치하지 않습니다.".into());
    }
    let exe = provider::tool(provider).ok_or("CLI 설치가 필요합니다.")?;
    let job = job_path(base, s)?;
    let budget = timeout.into();
    let maximum = if let Some(t) = s["mission"]["deadline"].as_i64() {
        let left = t - Utc::now().timestamp();
        if left <= 0 {
            return Err("목표 시간 한도 도달".into());
        }
        budget.maximum.min(left as u64)
    } else {
        budget.maximum
    };
    let mut receipt = Value::Null;
    let result = provider::Request {
        base,
        state: s,
        provider,
        model,
        effort,
        prompt,
        images,
        tag,
        timeout: budget.initial.min(maximum),
        maximum,
        options: provider::Options {
            schema,
            fallback: provider::fallback(provider, model, solo),
            fast: provider == "CODEX" && solo["fast"] == true,
            thread: provider == "CODEX" && s["kind"] == "agent" && row["stage"] == "도구 선택",
            features,
            folder,
            peer,
        },
    }
    .send(&exe, &job, &mut receipt);
    crate::meter::record(row, receipt);
    result
}

fn attached(s: &Value, phase: usize, stage: &str) -> bool {
    s["kind"] == "agent"
        && ((matches!(phase, 1 | 4) && stage == "도구 선택") || stage == "최종 답변")
}
fn failure(s: &mut Value, msg: &str) {
    let pending = s["pending"].is_object();
    let uncertain = s["inflight"].is_object() || !s["active_command"].is_null();
    let authorized = !s["authorized"].is_null();
    let stopped = msg == "작업 중지";
    if s["pipeline_publication"].is_object() || s["output_commit"].is_object() {
        s["approved"] = json!(false);
        s["info"]["approved"] = json!(false);
        s["info"]["final_action"] = json!("needs_user");
    }
    let i = &mut s["info"];
    i.as_object_mut().unwrap().remove("wake_at");
    if let Some(rows) = i["stages"].as_array_mut() {
        for r in rows.iter_mut().filter(|v| v["status"] == "running") {
            r["status"] = "interrupted".into();
        }
    }
    if pending {
        i["status"] = "awaiting_action".into();
        return;
    }
    if uncertain || authorized {
        i["status"] = "needs_user".into();
        i["agent_summary"] = if uncertain {
            "이미 보낸 요청의 처리 결과를 확인하세요. 자동으로 다시 보내지 않습니다."
        } else {
            "승인된 작업을 중지했습니다."
        }
        .into();
        s["finished"] = true.into();
    } else if stopped {
        i["status"] = "interrupted".into();
        i["agent_summary"] = "작업을 중지했습니다.".into();
        if matches!(
            s["collaboration"]["status"].as_str(),
            Some("planning" | "analyzing")
        ) {
            s["collaboration"]["status"] = "fallback".into()
        }
        s.as_object_mut().unwrap().remove("auto_wait");
    } else {
        i["status"] = if msg == "사용량 한도" {
            "paused_quota"
        } else {
            "failed"
        }
        .into();
        i["error"] = msg.chars().take(600).collect::<String>().into();
    }
}
fn auto_wait(base: &Path, s: &mut Value, exhausted: &[&str]) -> Result<(), String> {
    let control = json!({"info":{"run_id":s["info"]["run_id"]},"attempt_id":s["attempt_id"]});
    settings::after_quota(
        base,
        s,
        exhausted,
        |state| save(base, state),
        |seconds| {
            // Instant stops while the Mac sleeps. A quota resets on wall-clock time.
            let until = Utc::now().timestamp() + seconds as i64;
            let start = std::time::Instant::now();
            while Utc::now().timestamp() < until && start.elapsed().as_secs() < seconds {
                check(base, &control)?;
                thread::sleep(Duration::from_millis(350));
            }
            Ok(())
        },
    )
    .map_err(|e| {
        if check(base, s).is_err() {
            e
        } else {
            s["info"]["status"] = "paused_quota".into();
            "사용량 한도".to_string()
        }
    })?;
    save(base, s)
}

pub fn ask(
    base: &Path,
    s: &mut Value,
    phase: usize,
    stage: &str,
    prompt: &str,
    images: &[String],
    exclude: &[String],
) -> Result<Value, String> {
    check(base, s)?;
    if crate::meter::reached(s) {
        return Err("작업 토큰 예산 도달".into());
    }
    if phase > 4 {
        return Err("단계 오류".into());
    }
    let stream = attached(s, phase, stage);
    if phase <= 1
        && s["model_policy"]["solo"].is_null()
        && s["mission"].is_null()
        && s["collaboration"].is_null()
        && !s["dispatch_started"].as_bool().unwrap_or(false)
    {
        s["dispatch_started"] = true.into();
        save(base, s)?;
        if routing::prepare(base, s, images).is_err() {
            check(base, s)?;
        }
    }
    // On a fresh turn the dispatch decision is first available here.
    let inline = if phase == 1 && stage == "도구 선택" && images.is_empty() {
        crate::agent::inline_prompt(s)
    } else {
        None
    };
    let prompt = inline.as_deref().unwrap_or(prompt);
    let brief = crate::production::brief(s, phase);
    let instructions = if s["kind"] == "agent" {
        routing::advice(s)
    } else {
        context::instructions(base, s)?
    };
    let mut last = if s["model_policy"]["solo"].is_null() {
        "사용 가능한 모델을 찾지 못했습니다."
    } else {
        "선택한 AI를 사용할 수 없습니다. 실행 Mac의 로그인과 한도를 확인하세요."
    }
    .to_owned();
    if s["credit_blocked"].is_object() {
        last = provider::CREDIT_REQUIRED.into();
    }
    let mut ordinary = None;
    loop {
        let routes = routing::routes(base, s, phase, images, exclude);
        let mut exhausted = Vec::new();
        for (key, reset) in routes.exhausted {
            if provider::tool(key).is_none() {
                continue;
            }
            exhausted.push(key);
            if s["quota"][key].is_null() {
                s["quota"][key] = "사용량 한도".into();
            }
            if let Some(reset) = reset {
                let prior = s["resets"][key].as_i64().unwrap_or(0);
                s["resets"][key] = reset.max(prior).into();
            }
        }
        for routing::Route {
            key,
            model,
            effort,
            note,
        } in routes.ready
        {
            if provider::tool(key).is_none() {
                continue;
            }
            let skills = settings::capabilities(base, key, s["task"].as_str().unwrap_or_default());
            let mut request = format!("{brief}\n{prompt}\n{instructions}\n{skills}");
            if s["kind"] == "agent"
                && matches!(phase, 1 | 3)
                && s["model_policy"]["solo"].is_null()
                && s["info"]["dispatch"]["route"] == "review"
                && s["info"]["dispatch"]["run"].is_string()
                && s["info"]["dispatch"]["run"] == s["info"]["run_id"]
            {
                request.push_str("\nThe runner handles independent review after submission. Do not seek a second AI or speculate about reviewer availability, attempts or verdicts in the answer. Give the requested substantive result and your own checks. The runner reports review status separately. Never claim a check you did not perform.");
            }
            if phase == 1
                && s["info"]["dispatch"]["route"] == "direct"
                && s["info"]["dispatch"]["run"] == s["info"]["run_id"]
            {
                let task = s["task"].as_str().unwrap_or_default();
                if crate::output::json_only(task) {
                    request.push_str("\nFor structured data, trace records in required order, track exclusions and ties, then reconcile totals independently from accepted inputs. For rates recompute numerators and denominators before rounding. Preserve identifiers, types and exact keys. Put the JSON result as an escaped string in summary. If checks disagree, set needs_review true in the outer envelope.");
                } else if s["info"]["dispatch"]["kind"] == "text" {
                    request.push_str("\nCompare the draft with the source clause by clause. Preserve exceptions, negations, dates, exact identifiers and uncertainty. Remove invented claims. Respect length, language and audience. Output only the requested content.");
                }
                request.push_str("\nFor a self-contained answer, solve directly. Check the result against a small adversarial example and the exact output contract before answering. When multiple methods are requested, derive them independently and reconcile their results. If code and evidence are both requested, include compact runnable checks for an edge case and a typical input unless disallowed. Keep the response format exact. Do not claim execution. If independent human or AI review would materially help (unresolved disagreement, complex logic, uncertain assumptions, safety or consequences), include the additional top-level JSON field \"needs_review\":true. Preserve the tool schema and all permission requirements.");
            }
            let images = if !images.is_empty()
                && key != "CODEX"
                && s["model_policy"]["solo"].is_null()
                && phase == 2
                && images
                    .iter()
                    .try_fold(0u64, |n, f| n.checked_add(std::fs::metadata(f).ok()?.len()))
                    .is_none_or(|n| n > 18 * 1024 * 1024)
            {
                if stage == "시각 검토" {
                    continue;
                }
                request.push_str(
                    "\nNo images attached. Evaluate text only and never claim visual inspection.",
                );
                &[][..]
            } else {
                images
            };
            if stream && stage == "도구 선택" {
                request.push_str("\nFor answer or finish write tool first, then summary, then remaining fields. No wrapper, JSON only.")
            }
            if last == "invalid_json" {
                request.push_str("\nA previous attempt could not be parsed. Return one complete JSON object only. No commentary, unescaped quotes, trailing commas or markdown fences. Preserve required content and encode line breaks in strings as \\n.");
            }
            if request.len() > 240000 {
                return Err("요청이 너무 큽니다.".into());
            }
            if crate::meter::reached(s) {
                return Err("작업 토큰 예산 도달".into());
            }
            context::charge(base, s)?;
            check(base, s)?;
            let n = s["info"]["stages"]
                .as_array()
                .ok_or("단계 기록 오류")?
                .len()
                + 1;
            let prefix = if !stream {
                "phase"
            } else if stage == "최종 답변" {
                "closing"
            } else {
                "agent"
            };
            let tag = format!("{prefix}-{n}");
            let mut row = json!({"provider_attempted":key,"stage":stage,"cycle":s["info"]["cycle"],"status":"running","started_utc":now(),"model_requested":model,"effort":effort});
            row["routing"] = note.into();
            if s["kind"] == "document"
                && matches!(
                    (phase, stage),
                    (0, "claude-plan-code") | (1, "codex-implement")
                )
            {
                row["work_tag"] = tag.clone().into();
            }
            if stream {
                row["stream_tag"] = tag.clone().into()
            }
            s["info"]["stages"]
                .as_array_mut()
                .unwrap()
                .push(row.clone());
            s["info"]["phase"] = stage.into();
            save(base, s)?;
            let valid = |v: &Value| {
                if stage == "도구 선택" {
                    matches!(
                        v["tool"].as_str(),
                        Some(
                            "finish"
                                | "answer"
                                | "handoff"
                                | "blocked"
                                | "read"
                                | "shell"
                                | "github"
                                | "mcp"
                                | "browser"
                                | "web"
                                | "delegate"
                        )
                    )
                } else if stage == "최종 답변" {
                    v["summary"].is_string()
                } else {
                    v.is_object()
                }
            };
            let result = routing::invoke_adaptive(
                base, s, &mut row, phase, key, &request, images, &tag, 600, valid,
            );
            if let Ok(v) = &result {
                if phase == 2 && s["kind"] != "agent" {
                    routing::record_review(base, s, v)
                }
            }
            check(base, s)?;
            row["finished_utc"] = now().into();
            match &result {
                Ok(v) => {
                    row["status"] = "ok".into();
                    row["actual"] = key.into();
                    if stream {
                        if let Some(tool) = v["tool"].as_str() {
                            row["stage"] = match tool {
                                "read" => "자료 확인",
                                "answer" => "답변",
                                "finish" => "결과 정리",
                                "shell" => "명령 실행",
                                "browser" => "브라우저",
                                "github" => "GitHub",
                                "web" => "웹 조회",
                                "mcp" => "MCP",
                                "handoff" => "작업 방식 선택",
                                "delegate" => "세부 작업 맡기기",
                                _ => "확인 필요",
                            }
                            .into()
                        }
                    }
                    s["answer_provider"] = key.into();
                }
                Err(err) => {
                    if err == provider::CREDIT_REQUIRED {
                        s["credit_blocked"][key] = row["model_requested"].clone();
                    }
                    last = err.clone();
                    row["status"] = "failed".into();
                    row["error"] = err.clone().into();
                    if err == "사용량 한도" || err == "quota" {
                        row["status"] = "quota".into();
                        exhausted.push(key);
                        s["quota"][key] = err.clone().into();
                        if let Some(reset) = routing::cached_reset(base, key) {
                            s["resets"][key] = reset.into();
                        }
                    } else {
                        ordinary = Some(err.clone());
                    }
                }
            }
            // An exhausted plan or a signed-out CLI says nothing about answer quality.
            if !matches!(&result, Err(e) if matches!(e.as_str(), "quota" | "사용량 한도" | "로그인이 필요합니다." | "작업 중지" | provider::CREDIT_REQUIRED))
            {
                routing::record(base, &row, routing::sample_phase(s, phase));
            }
            s["info"]["stages"][n - 1] = row;
            save(base, s)?;
            if result.is_ok() {
                return result;
            }
        }
        if exhausted.is_empty() {
            return Err(last);
        }
        // Waiting for one provider's quota would hide why the others failed.
        if s["auto_wait"].is_null() {
            if let Some(error) = ordinary {
                return Err(error);
            }
        }
        auto_wait(base, s, &exhausted)?;
    }
}

fn start_state(s: &mut Value, keep_quota: bool) -> Result<(), String> {
    if let Some(map) = s.as_object_mut() {
        map.remove("credit_blocked");
    }
    s["attempt_id"] = nonce()?.into();
    s["worker_pid"] = std::process::id().into();
    if !keep_quota {
        s["quota"] = json!({});
        s["resets"] = json!({});
    }
    let i = &mut s["info"];
    if i["agent_summary"] == "작업을 중지했습니다." {
        i.as_object_mut()
            .ok_or("상태 정보 오류")?
            .remove("agent_summary");
    }
    i["status"] = "running".into();
    crate::production::reset_selection(i);
    let obj = i.as_object_mut().ok_or("상태 정보 오류")?;
    for k in ["error", "wake_at", "finished_utc"] {
        obj.remove(k);
    }
    let rows = i["stages"].as_array_mut().ok_or("단계 기록 오류")?;
    for row in rows.iter_mut().filter(|r| r["status"] == "running") {
        row["status"] = "interrupted".into()
    }
    Ok(())
}

/// A job that cannot start must say why. Otherwise it stays queued with no way to
/// resume, stop or delete it.
pub fn resume(base: &Path, args: &[String]) -> Result<(), String> {
    let result = start(base, args);
    if let (Err(error), Some(id)) = (&result, args.first().filter(|v| valid_id(v))) {
        let job = base.join("runs").join(id);
        if job.canonicalize().ok().as_ref() == Some(&job) {
            if let Ok(_guard) = lock(&job.join("run.lock"), true) {
                if let Ok(mut s) = read_json(&job.join("checkpoint.json")) {
                    if s["info"]["run_id"] == *id && s["info"]["status"] == "queued" {
                        failure(&mut s, error);
                        if s["attempt_id"].is_null() {
                            s["attempt_id"] = nonce().unwrap_or_default().into();
                        }
                        s["info"]["finished_utc"] = now().into();
                        let _ = crate::save(base, &s);
                    }
                }
            }
        }
    }
    result
}

fn start(base: &Path, args: &[String]) -> Result<(), String> {
    let id = args
        .first()
        .filter(|v| valid_id(v))
        .ok_or("작업 ID를 지정하세요.")?;
    let job = base.join("runs").join(id);
    if job.canonicalize().ok().as_ref() != Some(&job) {
        return Err("작업 경로 오류".into());
    }
    let _guard = lock(&job.join("run.lock"), true)?;
    let mut s = read_json(&job.join("checkpoint.json"))?;
    if s["version"] != 1 || s["info"]["run_id"] != *id {
        return Err("실행 기록 불일치".into());
    }
    pipeline::prepare_retry(&mut s);
    if !s["pending"].is_null() || s["finished"] == true {
        return Ok(());
    }
    {
        let catalog = crate::dashboard::catalogue(base)?;
        if let Some(root) = catalog["runs"][id].as_str() {
            if !catalog["threads"][root]["trashed_at"].is_null() {
                return Err("휴지통에서 대화를 복원하세요.".into());
            }
        }
    }
    // We hold the run lock, so a lookup in flight has lost its worker and changed nothing.
    // Look again instead of asking the user.
    agent::release_lookup(&mut s);
    let status = s["info"]["status"].as_str();
    let stale = matches!(status, Some("running" | "waiting_reset"))
        && liveness::worker_exited(&s, &job.join("checkpoint.json"));
    // We hold the run lock, so a call that is still running has lost its worker.
    liveness::stop_orphans(&job);
    let retry_android = s["authorized"]["tool"] == "android"
        && (stale
            || (args.get(1).map(String::as_str) == Some("--attempt")
                && matches!(status, Some("queued" | "interrupted"))));
    let mut keep_quota = stale && status == Some("waiting_reset");
    if args.get(1).map(String::as_str) == Some("--attempt") {
        let token = args.get(2).ok_or("실행 ID 오류")?;
        if (!s["attempt_id"].is_null() && s["attempt_id"] != *token)
            || (!s["authorized"].is_null()
                && !retry_android
                && !(stale && s["authorized"]["tool"] == "homebrew"))
            || !s["inflight"].is_null()
            || !s["active_command"].is_null()
            || !(stale
                || matches!(
                    status,
                    Some("interrupted" | "failed" | "paused_quota" | "queued")
                ))
        {
            return Ok(());
        }
    } else if args.iter().any(|s| s == "--auto-resume") {
        let mut max = 43200;
        if let Some(i) = args.iter().position(|a| a == "--max-wait") {
            let raw = args.get(i + 1).ok_or("시간 오류")?;
            let units = if raw.ends_with('h') {
                3600
            } else if raw.ends_with('m') {
                60
            } else {
                1
            };
            max = raw
                .trim_end_matches(['h', 'm', 's'])
                .parse::<u64>()
                .ok()
                .and_then(|n| n.checked_mul(units))
                .filter(|v| (1..=604800).contains(v))
                .ok_or("시간 오류")?;
        }
        keep_quota |= status == Some("paused_quota");
        // Without a known future reset, one attempt is the only way to notice that
        // the plan recovered.
        let current = Utc::now().timestamp();
        let known = s["resets"].clone();
        if let Some(quota) = s["quota"].as_object_mut() {
            quota.retain(|key, _| known[key].as_i64().is_some_and(|reset| reset > current));
        }
        s["auto_wait"] = max.into();
        let info = s["info"].as_object_mut().ok_or("상태 정보 오류")?;
        info.remove("wait_deadline");
        info.remove("auto_wakes");
    }
    let publishing = pipeline::publication_pending(&s);
    if !publishing && !s["model_policy"].is_object() {
        s["model_policy"] = settings::profile(base, s["profile"].as_str().unwrap_or("balanced"))?
    }
    let _cli = (!publishing)
        .then(|| settings::guard_cli_updates(base))
        .transpose()?;
    if retry_android {
        for field in ["authorized", "authorized_digest", "install_grant"] {
            s.as_object_mut().unwrap().remove(field);
        }
    }
    if stale
        && s["authorized"]["tool"] == "homebrew"
        && s["inflight"].is_null()
        && s["active_command"].is_null()
    {
        // A lost worker must never consume the previous attempt's authorization.
        let items = s["authorized"]["packages"]
            .as_array()
            .ok_or("Invalid interrupted install")?
            .clone();
        s["installing_items"] = json!(items);
        s["installing_upgrades"] = s["authorized"]["upgrades"].clone();
    }
    if matches!(
        s["collaboration"]["status"].as_str(),
        Some("planning" | "analyzing")
    ) {
        s["collaboration"]["status"] = "fallback".into();
    }
    start_state(&mut s, keep_quota)?;
    save(base, &s)?;
    let result: Result<(), String> = (|| {
        if !s["inflight"].is_null() || !s["active_command"].is_null() {
            return Err("이전 요청의 처리 결과를 확인하세요.".to_string());
        }
        if publishing {
            return pipeline::resume(base, &mut s);
        }
        if s["kind"] == "run"
            && (s["authorized"]["tool"] == "homebrew" || !s["installing_items"].is_null())
        {
            crate::guard::install(base, &mut s)?;
            if s["finished"] == true
                || !s["pending"].is_null()
                || s["info"]["status"] == "interrupted"
            {
                return Ok(());
            }
        }
        if s["kind"] == "agent" {
            if s["output_commit"].is_object() {
                output::recover(base, &mut s)?;
            } else {
                agent::resume(base, &mut s)?
            }
        }
        if s["kind"] != "agent" && s["finished"] != true && s["pending"].is_null() {
            pipeline::resume(base, &mut s)?
        }
        if s["info"]["status"] == "running" && s["finished"] != true {
            return Err("작업 완료 확인이 필요합니다.".into());
        }
        Ok(())
    })();
    if let Err(e) = &result {
        failure(&mut s, e)
    }
    s.as_object_mut().unwrap().remove("worker_pid");
    if s["pending"].is_null() {
        s["info"]["finished_utc"] = now().into()
    }
    save(base, &s)?;
    result
}
