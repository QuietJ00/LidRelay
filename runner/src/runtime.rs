use crate::{
    agent, check, context, job_path, lock, nonce, output, pipeline, provider, read_json, routing,
    save, settings, valid_id,
};
use chrono::{SecondsFormat, Utc};
use serde_json::{json, Value};
use std::{path::Path, thread, time::Duration};

fn now() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true)
}
#[allow(clippy::too_many_arguments)]
pub fn invoke(
    base: &Path,
    s: &Value,
    provider: &str,
    model: &str,
    effort: &str,
    prompt: &str,
    images: &[String],
    tag: &str,
    timeout: u64,
) -> Result<Value, String> {
    let exe = provider::tool(provider).ok_or("CLI 설치가 필요합니다.")?;
    let job = job_path(base, s)?;
    let timeout = if let Some(t) = s["mission"]["deadline"].as_i64() {
        let left = t - Utc::now().timestamp();
        if left <= 0 {
            return Err("목표 시간 한도 도달".into());
        }
        timeout.min(left as u64)
    } else {
        timeout
    };
    provider::Request {
        base,
        state: s,
        provider,
        model,
        effort,
        prompt,
        images,
        tag,
        timeout,
    }
    .send(&exe, &job)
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
    let i = &mut s["info"];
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
fn auto_wait(base: &Path, s: &mut Value) -> Result<(), String> {
    let eligible = s["quota"]
        .as_object()
        .map(|o| o.keys().cloned().collect::<Vec<_>>())
        .unwrap_or_default();
    let control = json!({"info":{"run_id":s["info"]["run_id"]},"attempt_id":s["attempt_id"]});
    settings::after_quota(
        base,
        s,
        &eligible.iter().map(String::as_str).collect::<Vec<_>>(),
        |state| save(base, state),
        |seconds| {
            let start = std::time::Instant::now();
            while start.elapsed().as_secs() < seconds {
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
    if phase > 4 {
        return Err("단계 오류".into());
    }
    let stream = attached(s, phase, stage);
    if phase <= 1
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
    let instructions = if s["kind"] == "agent" {
        routing::advice(s)
    } else {
        context::instructions(base, s)?
    };
    let mut last = "사용 가능한 모델을 찾지 못했습니다.".to_owned();
    loop {
        let notes = routing::routing_notes(base, s, phase, images, exclude);
        let candidates = routing::candidates(base, s, phase, images, exclude);
        for (key, model, effort) in candidates {
            if exclude.contains(&key)
                || provider::tool(&key).is_none()
                || !s["quota"][&key].is_null()
            {
                continue;
            }
            let skills = settings::capabilities(base, &key, s["task"].as_str().unwrap_or_default());
            let mut request = format!("{prompt}\n{instructions}\n{skills}");
            if stream && stage == "도구 선택" {
                request.push_str("\nFor answer or finish write tool first, then summary, then remaining fields. No wrapper, JSON only.")
            }
            if request.len() > 240000 {
                return Err("요청이 너무 큽니다.".into());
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
            row["routing"] = notes[&key].clone();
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
                        )
                    )
                } else if stage == "최종 답변" {
                    v["summary"].is_string()
                } else {
                    v.is_object()
                }
            };
            let result = routing::invoke_adaptive(
                base, s, &mut row, phase, &key, &request, images, &tag, 600, valid,
            );
            if let Ok(v) = &result {
                if phase == 2 {
                    routing::record_review(base, s, v)
                }
            }
            check(base, s)?;
            row["finished_utc"] = now().into();
            match &result {
                Ok(v) => {
                    row["status"] = "ok".into();
                    row["actual"] = key.clone().into();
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
                                _ => "확인 필요",
                            }
                            .into()
                        }
                    }
                    s["answer_provider"] = key.clone().into();
                }
                Err(err) => {
                    last = err.clone();
                    row["status"] = "failed".into();
                    row["error"] = err.clone().into();
                    if err == "사용량 한도" || err == "quota" {
                        last = "사용량 한도".into();
                        row["status"] = "quota".into();
                        s["quota"][&key] = err.clone().into();
                        if let Ok(cache) = read_json(&base.join("routing.json")) {
                            let q = &cache["quota"][&key];
                            if q[0].as_f64() == Some(0.) && q[1].is_i64() {
                                s["resets"][&key] = q[1].clone()
                            }
                        }
                    }
                }
            }
            routing::record(base, &row, phase);
            s["info"]["stages"][n - 1] = row;
            save(base, s)?;
            if result.is_ok() {
                return result;
            }
        }
        if last != "사용량 한도" && s["quota"].as_object().is_none_or(|o| o.is_empty()) {
            return Err(last);
        }
        auto_wait(base, s)?;
    }
}

fn start_state(s: &mut Value) -> Result<(), String> {
    s["attempt_id"] = nonce()?.into();
    s["worker_pid"] = std::process::id().into();
    s["quota"] = json!({});
    s["resets"] = json!({});
    let i = &mut s["info"];
    i["status"] = "running".into();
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
pub fn resume(base: &Path, args: &[String]) -> Result<(), String> {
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
    if !s["pending"].is_null() || s["finished"] == true {
        return Ok(());
    }
    let db = base.join("projects.json");
    if db.exists() {
        let catalog = read_json(&db)?;
        if let Some(root) = catalog["runs"][id].as_str() {
            if !catalog["threads"][root]["trashed_at"].is_null() {
                return Err("휴지통에서 대화를 복원하세요.".into());
            }
        }
    }
    if args.get(1).map(String::as_str) == Some("--attempt") {
        let token = args.get(2).ok_or("실행 ID 오류")?;
        if s["attempt_id"] != *token
            || !s["authorized"].is_null()
            || !s["inflight"].is_null()
            || !s["active_command"].is_null()
            || !matches!(
                s["info"]["status"].as_str(),
                Some("interrupted" | "failed" | "paused_quota")
            )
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
        s["auto_wait"] = max.into();
    }
    if !s["model_policy"].is_object() {
        s["model_policy"] = settings::profile(base, s["profile"].as_str().unwrap_or("balanced"))?
    }
    let _cli = settings::guard_cli_updates(base)?;
    start_state(&mut s)?;
    save(base, &s)?;
    let result: Result<(), String> = (|| {
        if !s["inflight"].is_null() || !s["active_command"].is_null() {
            return Err("이전 요청의 처리 결과를 확인하세요.".to_string());
        }
        if s["kind"] == "run"
            && (s["authorized"]["tool"] == "homebrew" || !s["installing_items"].is_null())
        {
            crate::guard::install(base, &mut s)?;
            if s["finished"] == true || !s["pending"].is_null() {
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
