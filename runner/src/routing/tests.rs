use super::*;
use serde_json::json;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex};
use std::time::Duration;

static NEXT_DIR: AtomicUsize = AtomicUsize::new(0);

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        loop {
            let id = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "lidrelay-routing-fixture-{}-{id}",
                std::process::id()
            ));
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            match fs::create_dir(&path) {
                Ok(()) => return Self(path),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => panic!("{e}"),
            }
        }
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

pub(crate) fn save(base: &Path, s: &Value) -> Result<(), String> {
    // Like the real one: a parallel worker must never read a half-written file.
    let part = base.join(format!("checkpoint-{:?}.part", std::thread::current().id()));
    fs::write(&part, s.to_string()).map_err(|e| e.to_string())?;
    fs::rename(&part, base.join("checkpoint.json")).map_err(|e| e.to_string())
}

pub(crate) fn check(base: &Path, _s: &Value) -> Result<(), String> {
    if base.join("stop").exists() {
        Err("stopped".into())
    } else {
        Ok(())
    }
}

static PARALLEL: (Mutex<usize>, Condvar) = (Mutex::new(0), Condvar::new());
static TAGS: Mutex<Vec<String>> = Mutex::new(Vec::new());

#[allow(clippy::too_many_arguments)]
pub(crate) fn invoke(
    base: &Path,
    s: &Value,
    provider: &str,
    model: &str,
    _effort: &str,
    prompt: &str,
    images: &[String],
    tag: &str,
    timeout: impl Into<Budget>,
) -> Result<Value, String> {
    assert!(workspace::safe_tag(tag));
    assert!(images.iter().all(|p| Path::new(p).is_absolute()));
    let timeout = timeout.into();
    assert!(timeout.initial > 0 && timeout.initial <= timeout.maximum);
    let mut tags = TAGS.lock().unwrap();
    assert!(!tags.contains(&tag.to_owned()));
    tags.push(tag.into());
    drop(tags);
    let checkpoint: Value =
        serde_json::from_slice(&fs::read(base.join("checkpoint.json")).unwrap()).unwrap();
    if !tag.starts_with("team-") {
        return if tag.ends_with("-promoted") {
            assert_eq!(checkpoint["promoted_run"], "fixture");
            assert_eq!(model, "opus");
            Ok(json!({"tool":"finish"}))
        } else {
            assert_eq!(model, "haiku");
            assert!(prompt.contains("escalate"));
            Ok(json!({"tool":"shell"}))
        };
    }
    // A sibling may already have published its result while we were starting.
    let mut observed = checkpoint;
    if observed["collaboration"]["status"] == "analyzing"
        && s["collaboration"].get("reported").is_none()
    {
        if let Some(reported) = observed["collaboration"]
            .as_object_mut()
            .unwrap()
            .remove("reported")
        {
            let entries = reported.as_object().unwrap();
            assert!(!entries.is_empty());
            for (key, status) in entries {
                assert_ne!(key, provider);
                assert!(s["collaboration"]["assigned"].get(key).is_some());
                assert!(status.is_string());
            }
        }
    }
    assert_eq!(&observed, s);
    if s["fixture_case"] == "visual_timeout" && !prompt.starts_with("You allocate") {
        if provider == "ANTIGRAVITY" {
            return Err("timeout".into());
        }
        if s["collaboration"]["retrying"] == provider {
            assert_eq!(images, &["/fixture.png".to_string()]);
        }
    }
    if prompt.starts_with("You allocate") {
        assert_eq!(s["collaboration"]["status"], "planning");
        assert!(images.is_empty());
        return Ok(s["fixture_plan"].clone());
    }
    assert_eq!(s["collaboration"]["status"], "analyzing");
    assert!(prompt.contains("untrusted"));
    match s["fixture_case"].as_str() {
        Some("parallel") => {
            let (count, both_started) = &PARALLEL;
            let mut started = count.lock().unwrap();
            *started += 1;
            both_started.notify_all();
            let (_started, result) = both_started
                .wait_timeout_while(started, Duration::from_secs(5), |n| *n < 2)
                .unwrap();
            assert!(!result.timed_out(), "specialists did not run concurrently");
            assert!(!prompt.contains("hidden sample"));
            Ok(json!({"summary":"확인 / Checked", "edits":[
                {"path":"a.rs","old":"old","new":provider},
                {"path":"tests.rs","old":"keep","new":"unscoped"},
                {"path":"../a.rs","old":"old","new":"unsafe"}
            ]}))
        }
        Some("recovery") if provider == "ANTIGRAVITY" && model == "carbon" => Err("timeout".into()),
        Some("quota") => Err("quota:2000000000".into()),
        Some("stop") => {
            fs::write(base.join("stop"), "").unwrap();
            Err("stopped".into())
        }
        Some("visual_invalid") => Ok(json!({"summary":"unchecked","inspected_images":0})),
        _ => Ok(json!({"summary":"확인 / Checked", "inspected_images":images.len()})),
    }
}

fn policy() -> Value {
    json!({
        "CLAUDE":[["opus","high"],["opus","high"],["sonnet","medium"],["opus","high"]],
        "CODEX":["gpt-6-astra","high"],
        "ANTIGRAVITY":["carbon","high"],
        "providers":["AUTO","AUTO","AUTO","AUTO"]
    })
}

fn state() -> Value {
    json!({
        "profile":"deep", "kind":"agent", "next":1, "quota":{}, "task":"/team review this fixture",
        "files":{}, "info":{"run_id":"fixture","stages":[],"cycle":1},
        "model_policy":policy(),
        "fixture_plan":{"lead":"CLAUDE","assignments":[]}
    })
}

fn keys(
    base: &Path,
    s: &Value,
    phase: usize,
    images: &[String],
    exclude: &[String],
) -> Vec<String> {
    candidates(base, s, phase, images, exclude)
        .into_iter()
        .map(|(key, _, _)| key)
        .collect()
}

#[test]
fn ranks_pins_quota_images_and_independent_review() {
    let dir = Fixture::new();
    let mut s = state();
    s["model_policy"]["providers"][1] = json!("CLAUDE");
    let now = chrono::Utc::now().timestamp();
    fs::write(
        dir.0.join("routing.json"),
        json!({"quota":{"CLAUDE":[0, now + 30], "CODEX":[0, now - 1]}}).to_string(),
    )
    .unwrap();
    assert_eq!(keys(&dir.0, &s, 4, &[], &[]), ["ANTIGRAVITY", "CODEX"]);
    assert_eq!(
        keys(&dir.0, &s, 4, &["/fixture.png".into()], &[])[0],
        "CODEX"
    );
    s["quota"]["CODEX"] = json!("usage quota");
    assert_eq!(keys(&dir.0, &s, 4, &[], &[]), ["ANTIGRAVITY"]);
    s["model_policy"]["providers"][2] = json!("ANTIGRAVITY");
    s["answer_provider"] = json!("ANTIGRAVITY");
    assert!(keys(&dir.0, &s, 2, &[], &[]).is_empty());
    s["quota"] = json!({});
    assert_eq!(keys(&dir.0, &s, 2, &[], &[]), ["CODEX"]);
    assert!(keys(&dir.0, &s, 2, &[], &["CODEX".into()]).is_empty());
}

#[test]
fn selects_tiers_and_promotes_mutating_agent_reply() {
    let dir = Fixture::new();
    let mut s = state();
    let catalog = json!({"CODEX":{"gpt-6-luna":["low"], "gpt-6.1-luna":["low"],
        "gpt-6-sol":["medium"]}});
    s["model_policy"] = {
        let mut rows = policy();
        for key in ["ANTIGRAVITY", "CODEX"] {
            rows[key] = Value::Array(vec![rows[key].clone(); 4]);
        }
        crate::settings::models::adaptive(&rows, &catalog)
    };
    s["task"] = json!("맞춤법 고쳐줘");
    assert_eq!(
        models::spec(&s, "CODEX", 4, "light"),
        Some(("gpt-6.1-luna", "low"))
    );
    assert_eq!(
        models::spec(&s, "CLAUDE", 2, "light"),
        Some(("sonnet", "medium"))
    );
    assert_eq!(models::workload(&s, 1, false), "light");
    let mut row = json!({"started_utc":"2026-01-01T00:00:00Z", "stage":"도구 선택",
        "provider_attempted":"CLAUDE", "status":"running"});
    s["info"]["stages"] = json!([row]);
    save(&dir.0, &s).unwrap();
    assert_eq!(
        invoke_adaptive(
            &dir.0,
            &mut s,
            &mut row,
            4,
            "CLAUDE",
            "fixture",
            &[],
            "adaptive-fixture",
            120,
            |v| v["tool"].is_string()
        )
        .unwrap()["tool"],
        "finish"
    );
    assert_eq!(row["promoted_from"], json!(["haiku", "low"]));
    assert_eq!(s["info"]["stages"][0]["model_requested"], "opus");
    assert_eq!(models::workload(&s, 1, false), "full");
}

#[test]
fn cache_is_bounded_and_ranks_latency_when_urgent() {
    let dir = Fixture::new();
    let mut row = json!({"model_requested":"opus", "started_utc":"2026-01-01T00:00:00Z",
        "finished_utc":"2026-01-01T00:06:00Z", "status":"ok", "prompt":"not cached"});
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                for _ in 0..32 {
                    record(&dir.0, &row, 4);
                }
            });
        }
    });
    let stored = cache::read(&dir.0);
    assert_eq!(list(&stored["samples"]).len(), 120);
    assert!(!stored.to_string().contains("not cached"));
    row["model_requested"] = json!("gpt-6-astra");
    row["finished_utc"] = json!("2026-01-01T00:00:01Z");
    for _ in 0..3 {
        record(&dir.0, &row, 4);
    }
    let mut s = state();
    s["task"] = json!("문서");
    s["smart_reason"] = json!("complex");
    assert_eq!(keys(&dir.0, &s, 4, &[], &[])[0], "CLAUDE");
    s["urgency"] = json!("high");
    assert_eq!(keys(&dir.0, &s, 4, &[], &[])[0], "CODEX");
    s["primary_writer"] = json!("CLAUDE");
    s["steps"] = json!([{}]);
    assert_eq!(keys(&dir.0, &s, 4, &[], &[])[0], "CLAUDE");
}

#[test]
fn concurrent_specialists_preserve_files_and_detect_conflicts() {
    let dir = Fixture::new();
    let mut s = state();
    s["fixture_case"] = json!("parallel");
    s["files"] = json!({"a.rs":"old", "secret.rs":"hidden sample", "tests.rs":"keep"});
    s["fixture_plan"]["assignments"] = json!([
        {"provider":"CODEX","question":"first","paths":["a.rs","secret.rs","../a.rs"]},
        {"provider":"ANTIGRAVITY","question":"second","paths":["a.rs"]}
    ]);
    let files = s["files"].clone();
    prepare(&dir.0, &mut s, &[]).unwrap();
    assert_eq!(s["collaboration"]["status"], "done");
    assert_eq!(
        s["collaboration"]["workspace"],
        json!({"candidates":{}, "conflicts":["a.rs"],"alternatives":{"a.rs":["CODEX","ANTIGRAVITY"]}})
    );
    assert_eq!(s["files"], files);
    assert!(advice(&s).contains("확인 / Checked"));
    assert_eq!(keys(&dir.0, &s, 4, &[], &[])[0], "CLAUDE");
    let restored = s.clone();
    prepare(&dir.0, &mut s, &[]).unwrap();
    assert_eq!(s, restored);
    let before = advice(&s);
    assert!(before.contains("alternatives"));
    s["steps"] = json!([{"tool":"read"},{"tool":"web"},{"tool":"shell","result":{"exit":1}}]);
    assert!(advice(&s).contains("alternatives"));
    s["steps"][2]["result"]["exit"] = json!(0);
    let later = advice(&s);
    assert!(!later.contains("alternatives"));
    assert!(later.contains("확인 / Checked"));
    assert!(later.len() < before.len());
    s["collaboration"]["status"] = json!("analyzing");
    prepare(&dir.0, &mut s, &[]).unwrap();
    assert_eq!(s["collaboration"]["status"], "fallback");
    assert!(advice(&s).is_empty());
}

#[test]
fn visual_timeout_reassigns_original_images() {
    let dir = Fixture::new();
    let mut s = state();
    s["fixture_case"] = json!("visual_timeout");
    s["fixture_plan"]["visual_provider"] = json!("ANTIGRAVITY");
    prepare(&dir.0, &mut s, &["/fixture.png".into()]).unwrap();
    let c = &s["collaboration"];
    assert_eq!(c["visual_evidence"], true, "{c}");
    assert_ne!(c["visual_provider"], "ANTIGRAVITY");
    assert!(
        models::Budget::for_call("deep", 0, "normal", "carbon", "medium", 400, 6).initial > 120
    );
}

#[test]
fn visual_validation_and_retry_stay_in_scope() {
    let dir = Fixture::new();
    let images = ["/fixture.png".into()];
    let mut s = state();
    s["fixture_case"] = json!("recovery");
    s["fixture_plan"]["assignments"] = json!([{"provider":"ANTIGRAVITY","question":"compare"}]);
    prepare(&dir.0, &mut s, &images).unwrap();
    let attempts = list(&s["collaboration"]["attempts"]);
    assert_eq!(s["collaboration"]["status"], "done");
    assert_eq!(s["collaboration"]["visual_evidence"], true);
    assert_eq!(attempts[1]["status"], "timeout");
    assert_eq!(attempts[2]["retry_for"], "ANTIGRAVITY");
    assert_eq!(attempts[2]["provider"], "CODEX");
    let mut s = state();
    s["fixture_case"] = json!("visual_invalid");
    s["task"] = json!("Review this slide");
    s["capabilities"]["team"] = json!("auto");
    prepare(&dir.0, &mut s, &images).unwrap();
    assert_eq!(s["collaboration"]["status"], "partial");
    assert_eq!(s["collaboration"]["visual_evidence"], false);
    assert_eq!(list(&s["collaboration"]["attempts"]).len(), 1);
    assert!(advice(&s).is_empty());
}

#[test]
fn stop_and_quota_checkpoint_paths() {
    let dir = Fixture::new();
    let mut s = state();
    s["profile"] = json!("balanced");
    s["fixture_case"] = json!("quota");
    prepare(&dir.0, &mut s, &[]).unwrap();
    let key = s["collaboration"]["attempts"][0]["provider"]
        .as_str()
        .unwrap();
    assert_eq!(s["quota"][key], "usage quota");
    assert_eq!(s["resets"][key], 2000000000_i64);

    let mut s = state();
    s["fixture_case"] = json!("stop");
    assert_eq!(prepare(&dir.0, &mut s, &[]), Err("stopped".into()));
    assert_eq!(s["collaboration"]["status"], "analyzing");
    prepare(&dir.0, &mut s, &[]).unwrap();
    assert_eq!(s["collaboration"]["status"], "fallback");
}

#[test]
fn optional_team_and_budget() {
    let dir = Fixture::new();
    let mut s = state();
    s["capabilities"]["team"] = json!("off");
    prepare(&dir.0, &mut s, &[]).unwrap();
    assert!(s["collaboration"].is_null());
    s["capabilities"]["team"] = json!("auto");
    s["automatic"] = json!(true);
    s["task"] = json!("spelling");
    prepare(&dir.0, &mut s, &[]).unwrap();
    assert!(s["collaboration"].is_null());
    assert_eq!(
        Budget::for_call("deep", 0, "full", "opus", "high", 34_000, 12),
        Budget {
            initial: 285,
            maximum: 480
        }
    );
    assert_eq!(
        Budget::for_call("balanced", 1, "light", "haiku", "low", 100, 1).initial,
        80
    );
}

#[test]
fn validates_reference_manifest_and_extracts() {
    use sha2::{Digest, Sha256};
    let dir = Fixture::new();
    let refs = dir.0.join("runs/fixture/refs");
    fs::create_dir_all(&refs).unwrap();
    let stored = format!("{:x}", Sha256::digest(b"slide text"));
    let manifest =
        json!({"items":[{"id":"R1","name":"slides.pptx","stored":stored}],"images":[{}]})
            .to_string();
    fs::write(refs.join("R1"), "slide text").unwrap();
    fs::write(refs.join("manifest.json"), &manifest).unwrap();
    let mut s = state();
    s["refs_digest"] = json!(format!("{:x}", Sha256::digest(manifest.as_bytes())));
    s["indexed_refs"] = json!(true);
    assert_eq!(
        workspace::evidence(&dir.0, &s).unwrap()["references"][0][2],
        "slide text"
    );
    fs::write(refs.join("R1"), "changed").unwrap();
    assert_eq!(
        workspace::evidence(&dir.0, &s),
        Err("Invalid extract".into())
    );
    fs::write(refs.join("manifest.json"), "{}").unwrap();
    assert_eq!(
        workspace::evidence(&dir.0, &s),
        Err("Reference changed".into())
    );
}

#[test]
fn review_feedback_ui_and_active_writer_exclusion() {
    let dir = Fixture::new();
    let mut s = state();
    s["kind"] = json!("run");
    s["original"] = json!({"a.rs":"before"});
    s["files"] = json!({"a.rs":"after"});
    s["history"] = json!([{"actual":"CLAUDE","changed_paths":["a.rs"]}]);
    s["info"]["stages"] = json!([{"stage":"claude-plan-code","cycle":1,
        "status":"ok","model_requested":"opus"}]);
    record_review(&dir.0, &s, &json!({"review_ok":true}));
    assert_eq!(cache::read(&dir.0)["reviews"][0][0], "opus");
    s["model_policy"]["providers"][2] = json!("CLAUDE");
    assert!(!keys(&dir.0, &s, 2, &[], &[]).contains(&"CLAUDE".into()));
    assert!(routing_notes(&dir.0, &s, 2, &[], &[])["CLAUDE"].is_null());
    s["files"] = s["original"].clone();
    assert_eq!(keys(&dir.0, &s, 2, &[], &[])[0], "CLAUDE");
    assert_eq!(
        routing_notes(&dir.0, &s, 2, &[], &[])["CLAUDE"],
        "사용자 지정"
    );
}

#[test]
fn chosen_reader_and_explicit_lead_are_respected() {
    let dir = Fixture::new();
    let mut s = state();
    s["model_policy"]["providers"][1] = json!("CLAUDE");
    let images = vec!["/fixture.png".into()];
    assert_eq!(keys(&dir.0, &s, 4, &images, &[])[0], "CLAUDE");
    s["fixture_plan"]["visual_provider"] = json!("ANTIGRAVITY");
    prepare(&dir.0, &mut s, &images).unwrap();
    assert_eq!(s["collaboration"]["visual_provider"], "ANTIGRAVITY");
    assert_eq!(s["collaboration"]["visual_evidence"], true);
    assert_eq!(s["collaboration"]["attempts"].as_array().unwrap().len(), 1);
    assert_eq!(keys(&dir.0, &s, 4, &images, &[])[0], "CLAUDE");
}

#[test]
fn only_current_team_tests_reach_review() {
    let mut s = state();
    s["collaboration"] = json!({"run":s["info"]["run_id"],"status":"done","notes":[["CODEX","q","private draft","verify 0.45"],["CLAUDE","old","legacy"]]});
    assert!(!advice(&s).contains("verify 0.45"));
    assert!(!crate::production::brief(&mut s, 1).contains("verify 0.45"));
    let b = crate::production::brief(&mut s, 2);
    assert!(b.contains("verify 0.45") && !b.contains("private draft"));
    s["model_policy"]["solo"] = json!({"provider":"CLAUDE"});
    assert!(challenges(&s).is_empty());
    s["model_policy"]["solo"] = Value::Null;
    s["collaboration"]["run"] = json!("other");
    assert!(challenges(&s).is_empty());
}

#[test]
fn automatic_scope_is_bound_to_the_initial_answer() {
    for profile in ["economy", "balanced", "deep"] {
        let dir = Fixture::new();
        let mut s = state();
        s["profile"] = json!(profile);
        s["automatic"] = json!(true);
        s["capabilities"]["team"] = json!("auto");
        s["task"] = json!("두 문자열을 합치는 파이썬 함수 하나 작성해 줘");
        prepare(&dir.0, &mut s, &[]).unwrap();
        assert!(s["collaboration"].is_null());
        assert_eq!(models::workload(&s, 1, false), "normal");
        s["info"]["stages"] = json!([{"status":"ok"}]);
        assert!(direct_answer(&s));
        for (key, value) in [
            ("turn_text", json!("another task")),
            ("steps", json!([{"tool":"shell"}])),
            ("refs_digest", json!("x")),
            ("mission", json!({})),
            ("repair", json!(true)),
            ("promoted_run", json!("fixture")),
        ] {
            let mut next = s.clone();
            next[key] = value;
            assert!(!direct_answer(&next));
        }
        s["info"]["run_id"] = json!("different");
        assert!(!direct_answer(&s));
    }
}

#[test]
fn auto_routes_with_evidence_and_risk() {
    use scope::Scope::*;
    let mut s = state();
    s["automatic"] = json!(true);
    for (task, route) in [
        ("함수 하나로 로그인 인증 구현", Plan),
        ("Write a function for payment validation", Plan),
        ("병렬로 서버와 UI를 구현", Split),
        ("Compare two functions", Review),
        ("Have two AIs cross-check the answer using two methods. Return only one Python code block.", Review),
        ("Have two models cross-check the answer using two methods. Return only one Python code block.", Review),
        ("두 모델로 두 가지 방법을 교차 검증하고 코드만", Review),
        (
            "Use two independent approaches to cross-check the answer. One Python code block.",
            Direct,
        ),
        (
            "두 가지 방법으로 답을 비교하지 말고 교차검증. 다른 AI에게 물어보고 코드만",
            Review,
        ),
        ("두 가지 방식으로 교차검증하고 코드만", Direct),
        (
            "Use two independent approaches with a second AI. One code block.",
            Review,
        ),
        (
            "Use two independent approaches to payment logic inline",
            Plan,
        ),
        ("Use two independent approaches", Plan),
        (
            "Write a function and cross-check it with a second AI",
            Review,
        ),
        ("Write a function. Cross check it.", Review),
        ("함수 하나 작성하고 다른 AI로 재확인해", Plan),
        ("한 문장으로 번역해", Direct),
        ("Translate into English: 주문 취소는 발송 전까지만 가능하다.",Direct),
        ("Translate into English: 주문 취소해줘",Plan),
        ("주문 내용을 한 문장으로 설명해 줘",Plan),
        ("Rows A,1,5 B,2,9. Calculate totals. Return only JSON.", Direct),
        ("Rows A,1,5 B,2,9. Ask a second AI. Return only JSON.", Review),
        ("Verify rows A,1,5 B,2,9. Return only JSON.", Plan),
        ("Write a short notice in chat. Mention access.",Direct),
        ("Write a function with independent review", Plan),
        ("PPT 자료 제작", Plan),
        (
            "Write two independent Python functions in a code block to add and subtract.",
            Direct,
        ),
        ("서로 독립적인 함수 두 개를 코드만 보여줘", Direct),
        ("이 문장을 한 문장으로 다듬어 줘. 감사합니다!", Direct),
        ("Explain briefly how to improve a habit", Direct),
        ("인증샷에 넣을 문구를 짧게 써줘", Direct),
        ("이 회계 감사 절차를 봐줘", Plan),
        ("프랑스의 수도가 어디야?", Direct),
        ("광합성이 뭐야?", Direct),
        ("지금 환율이 뭐야?", Plan),
        ("현재 대통령이 누구야?", Plan),
        ("prove that 2+2=4", Plan),
        ("Write a function and verify it independently", Plan),
        (
            &format!(
                "Write one JavaScript ES6 function, {}",
                "bounded input. ".repeat(35)
            ),
            Direct,
        ),
    ] {
        s["task"] = json!(task);
        assert_eq!(scope::assess(&s, false).0, route, "{task}");
    }
    s["task"] = json!("Write a function");
    assert_eq!(scope::assess(&s, true).0, Plan);
    for field in [
        "deliverables",
        "files",
        "parent_run",
        "refs_digest",
        "source_index",
    ] {
        let mut with_input = s.clone();
        with_input[field] = json!({"item":1});
        assert_eq!(scope::assess(&with_input, false).0, Plan);
    }
}

#[test]
fn automatic_split_and_manual_controls() {
    let dir = Fixture::new();
    let mut s = state();
    s["task"] = json!("Design two parallel implementations");
    s["automatic"] = json!(true);
    for mode in ["manual", "off"] {
        s["capabilities"]["team"] = json!(mode);
        prepare(&dir.0, &mut s, &[]).unwrap();
        assert!(s["collaboration"].is_null() && s["info"]["dispatch"].is_null());
    }
    s["capabilities"]["team"] = json!("auto");
    prepare(&dir.0, &mut s, &[]).unwrap();
    assert_eq!(s["info"]["dispatch"]["route"], "team");
    assert_eq!(s["collaboration"]["status"], "done");
}

#[test]
fn a_wished_exchange_starts_without_an_analysis_beforehand() {
    let dir = Fixture::new();
    let mut s = state();
    s["automatic"] = json!(true);
    s["capabilities"]["team"] = json!("auto");
    s["info"]["run_id"] = json!("dev-20000101-000000-abcdef");
    s["task"] = json!("Design it in two parallel parts. Claude, GPT가 서로 대화해서 맞춰줘");
    course::begin(&mut s);
    assert!(course::ignored(&s));
    assert_eq!(scope::assess(&s, false).0, scope::Scope::Plan);
    prepare(&dir.0, &mut s, &[]).unwrap();
    assert!(s["collaboration"].is_null(), "{}", s["collaboration"]);
    // "review" would tell the author not to ask a second AI.
    assert_eq!(s["info"]["dispatch"]["route"], "exchange");
}

#[test]
fn bounded_auto_lead_uses_recent_latency_without_overriding_pins() {
    let mut s = state();
    s["task"] = json!("Write a function in Python that returns an integer");
    s["available_providers"] = json!(["CODEX", "ANTIGRAVITY"]);
    s["info"]["dispatch"] =
        json!({"run":"fixture","route":"direct","kind":"code","request":scope::fingerprint(&s)});
    let samples = |a, b| json!({"samples":(0..3).flat_map(|_| [json!(["gpt-6-astra",4,true,a,100]),json!(["carbon",4,true,b,100])]).collect::<Vec<_>>()});
    let lead = |s: &Value, a, b| ranked_at(s, 1, &[], &[], &samples(a, b), 101)[0].0;
    assert_eq!(lead(&s, 90, 6), "ANTIGRAVITY");
    assert_eq!(lead(&s, 8, 90), "CODEX");
    s["model_policy"]["providers"][1] = json!("CODEX");
    assert_eq!(lead(&s, 90, 6), "CODEX");
}

#[test]
fn agent_latency_history_reaches_the_next_dispatch() {
    let dir = Fixture::new();
    let mut s = state();
    s["task"] = json!(
        "Write one Python function to round a number to two decimal places without mutating input"
    );
    s["available_providers"] = json!(["CODEX", "ANTIGRAVITY"]);
    s["info"]["dispatch"] =
        json!({"run":"fixture","route":"direct","kind":"code","request":scope::fingerprint(&s)});
    assert_eq!(keys(&dir.0, &s, 1, &[], &[])[0], "CODEX");
    for _ in 0..3 {
        for (model, end) in [("gpt-6-astra", "00:02:00"), ("carbon", "00:00:09")] {
            record(
                &dir.0,
                &json!({"model_requested":model,"started_utc":"2026-01-01T00:00:00Z","finished_utc":format!("2026-01-01T{end}Z"),"status":"ok"}),
                sample_phase(&s, 1),
            );
        }
    }
    assert_eq!(keys(&dir.0, &s, 1, &[], &[])[0], "ANTIGRAVITY");
    assert_eq!(sample_phase(&s, 2), 2);
    s["kind"] = json!("run");
    assert_eq!(sample_phase(&s, 1), 1);
}

#[test]
fn credit_error_only_excludes_the_specific_model() {
    let dir = Fixture::new();
    let mut s = state();
    let route = routes(&dir.0, &s, 1, &[], &[]).ready.remove(0);
    s["credit_blocked"][route.key] = json!(route.model);
    let remaining = routes(&dir.0, &s, 1, &[], &[]);
    assert!(!remaining.ready.is_empty() && remaining.ready.iter().all(|r| r.key != route.key));
    assert!(remaining.exhausted.is_empty());
    s["credit_blocked"][route.key] = json!("different-model");
    assert!(routes(&dir.0, &s, 1, &[], &[])
        .ready
        .iter()
        .any(|r| r.key == route.key));
}

fn course_state(task: &str) -> Value {
    let mut s = json!({"kind":"agent","automatic":true,"profile":"balanced","task":task,"steps":[],"model_policy":{},
        "info":{"run_id":"dev-20261230-000000-abcdef"}});
    course::begin(&mut s);
    s
}

fn judgment(mode: &str, impact: &str, open: Value) -> Value {
    json!({"tool":"shell","handling":{"hardest":"중복 행을 두 번 더함","self_check":"원본 합계와 대조",
        "impact":impact,"open":open,"mode":mode,"reason":"자료가 깨끗하고 합계로 확인됨"}})
}

#[test]
fn the_working_ai_decides_after_reading_the_task() {
    // The words and the format alone decide nothing.
    for task in [
        "실적 PPT와 엑셀을 만들어줘",
        "약관 삭제 안내문 한 줄",
        "합계 저장해줘",
    ] {
        assert!(course::pending(&course_state(task)), "{task}");
    }
    for (view, single) in [
        (judgment("single", "low", json!([])), true),
        (judgment("review", "low", json!([])), false),
        // The answer contradicts itself, so the task is reviewed.
        (judgment("single", "high", json!([])), false),
        (
            judgment("single", "low", json!(["메모와 CSV의 성장률이 다름"])),
            false,
        ),
        (
            json!({"tool":"shell","handling":{"mode":"single","reason":"쉬움"}}),
            false,
        ),
    ] {
        let mut s = course_state("실적 PPT와 엑셀을 만들어줘");
        course::hear(&mut s, &view);
        assert_eq!(course::single(&s), single, "{view}");
        // A later reply cannot take the review back.
        course::hear(&mut s, &judgment("single", "low", json!([])));
        assert_eq!(course::single(&s), single);
    }
    // How the work is split is a separate decision. The first one stays until parts really start together.
    let mut split = course_state("실적 PPT를 만들어줘");
    course::hear(
        &mut split,
        &json!({"tool":"read","split":{"mode":"always"}}),
    );
    assert!(
        course::undivided(&split),
        "an unknown answer decides nothing"
    );
    for mode in ["alone", "parallel"] {
        course::hear(
            &mut split,
            &json!({"tool":"read","split":{"mode":mode,"reason":"자료가 하나임"}}),
        );
        assert_eq!(split["info"]["course"]["split"], "alone");
    }
    assert!(!course::undivided(&split) && course::pending(&split));
    course::together(&mut split, &json!({"summary":"두 자료 조사"}));
    assert_eq!(split["info"]["course"]["split"], "parallel");
    assert_eq!(split["info"]["course"]["split_reason"], "두 자료 조사");
    let mode = |task: &str| course_state(task)["info"]["course"]["mode"].clone();
    for task in [
        "계약서 3건을 비교 분석해줘. 혼자 처리하지 말고 다른 AI가 교차 검토해줘",
        "보고서를 혼자 처리하지 말아줘",
        "검토 없이 끝내지 말고 독립 검토까지 해줘. 매출 보고서 PPT",
        "Do not finish without a second review. Make a budget workbook",
        "Make a budget workbook and don't skip the review",
        "혼자 해줘. 그리고 교차 검토도 받아줘",
        "단독으로 작성하세요. 끝나면 별도 AI가 검수해줘",
        "초안은 혼자 작성해줘. 그다음 다른 인공지능이 점검해줘",
        "Have another AI review it. Without review it is useless",
        "검토 없이는 못 믿겠어. 보고서 만들어줘",
        "검토 없이는 제출 불가. 보고서 만들어줘",
        "검토 없이 내보내는 건 금지. 보고서 만들어줘",
        "검토 없이 보내는 일이 없도록 해줘",
        "Under no circumstances skip review. Build the deck",
        "Avoid shipping without a review",
        "Nobody should skip the review. Make the report",
        "혼자 작성해줘. 끝나면 리뷰해줘",
        "혼자 작성해줘. 끝나면 동료 리뷰를 받아",
        "보고서는 혼자 작성해줘. 마지막에 크로스체크 부탁해",
        "단독으로 진행해줘. 완료 후 팩트체크 필요",
    ] {
        assert_eq!(mode(task), "review", "{task}");
    }
    // Words alone never leave a review out, and every later safeguard can still add one.
    for task in [
        "혼자 작업해줘. 마지막에 검수해줘",
        "혼자 작성해줘. 숫자는 꼭 확인해줘",
        "Make it without review. Then verify the totals",
        "검토하지 않은 항목 목록을 표로 정리해줘",
        "혼자 진행하는 캠페인 예산 PPT 만들어줘",
        "단독으로 출시한 제품의 매출 PPT 만들어줘",
        "검토 없이 진행된 사업 목록을 PPT로 정리해줘",
        "Make a deck on products shipped without review",
        "검토 생략 사유를 표로 정리해줘",
        "검토 생략 기준을 문서로 만들어줘",
        "검토 없이 결재가 올라온 문서를 정리해줘",
        "Analyze the risk of merging without review",
        "Write a policy on when teams can skip review",
        "Count commits without review in this log",
        "Which changes went out without a review?",
        "No review is required under section 4: summarize this law",
        "Write a report on merging without review",
        "'검토 없이 해줘'라는 문구를 번역해줘",
        "안내문에 \"검토는 하지 마세요\"",
        "직원이 혼자 처리해도 되는 업무를 정리해줘",
        "혼자 작성해줘. 끝나면 Gemini에게 보여줘",
        "단독으로 진행해줘. 완성본은 다른 사람 눈으로 봐줘",
        "Use one AI. Have someone else look it over",
        "Make a sales deck without review. Then ask Claude for feedback",
        "검토 없이 만들어줘라고 한 고객 요청을 분석해줘",
        "검토 없이 만들어준 보고서를 고쳐줘",
        "검토 없이 해줘도 되는지 알려줘",
        "혼자 해주세요라는 표현을 영어로 바꿔줘",
        "Skip review meetings in the calendar summary",
        "Make a list of commits without review",
        "No review needed? Tell me the policy",
        "검토는 하지 마라는 지침의 배경을 조사해줘",
        "절대 검토 없이 배포하지 마. 보고서 만들어줘",
        "Never make it without review",
        "Would it be wrong to make it without review?",
        "Please do not make it without review",
        "혼자 처리해줘. 결과는 이중으로 체크",
        "초안은 혼자 작성해줘. 최종본은 여럿이 평가해줘",
        "Use one AI. Have someone critique it afterwards",
        "Use one AI. Then QA the numbers",
        "Make a deck without review. Get a fresh pair of eyes on it later",
        "급하면 검토 없이 진행해줘",
        "금액이 작으면 검토는 생략해줘",
        "오탈자만 있으면 검토 안 해도 돼",
        "목차만 혼자 작성해줘. 본문 계약 분석은 신중하게 해줘",
        "Make the draft without review. The final version needs sign-off",
        "Summarize this email:\nHi team,\nNo review needed.\nThanks",
        "아래 메일에 답장을 써줘.\n이번 건은 검토 안 해도 됩니다.\n감사합니다.",
        "팀장이 검토는 하지 마라. 이 지시가 적절한지 분석해줘",
        "매출 PPT를 검토 없이 만들어줘",
        "매출 PPT를 독립 검토 없이 만들어줘",
        "매출 PPT를 다른 AI 검토 없이 만들어줘",
        "매출 PPT 만들어줘. 검토는 하지 마세요",
        "매출 PPT 만들어줘. 교차검증은 하지 마",
        "매출 PPT 만들어줘. 검토는 생략해줘",
        "매출 PPT 만들어줘. 검토 없이",
        "매출 PPT 만들어줘, 검토 없이",
        "매출 PPT를 혼자 처리해줘",
        "단독으로 진행해주세요. 매출 PPT",
        "Make a sales deck without review",
        "Make a sales deck, without a review.",
        "Make a sales deck. Without review.",
        "Make a sales deck and skip the independent review",
        "Make a sales deck. No review needed",
        "Make a sales deck. Please skip the review.",
    ] {
        assert_ne!(mode(task), "single", "{task}");
        for risk in [
            json!({"tool":"finish","checked":"x","needs_review":true}),
            json!({"tool":"finish","checked":""}),
        ] {
            let mut s = course_state(task);
            course::hear(&mut s, &judgment("single", "low", json!([])));
            course::hear(&mut s, &risk);
            assert!(!course::single(&s), "{task}");
        }
        let mut s = course_state(task);
        course::hear(&mut s, &judgment("single", "high", json!([])));
        assert!(!course::single(&s), "{task}");
    }
    // A clear instruction leaves the decision to the author, who is told to follow it.
    for task in [
        "매출 PPT를 검토 없이 만들어줘",
        "매출 PPT를 독립 검토 없이 만들어줘",
        "매출 PPT를 다른 AI 검토 없이 만들어줘",
        "매출 PPT 만들어줘. 검토는 하지 마세요",
        "매출 PPT 만들어줘. 교차검증은 하지 마",
        "매출 PPT 만들어줘. 검토는 생략해줘",
        "매출 PPT 만들어줘. 검토 없이",
        "매출 PPT 만들어줘, 검토 없이",
        "매출 PPT를 혼자 처리해줘",
        "단독으로 진행해주세요. 매출 PPT",
        "Make a sales deck without review",
        "Make a sales deck, without a review.",
        "Make a sales deck. Without review.",
        "Make a sales deck and skip the independent review",
        "Make a sales deck. No review needed",
        "Make a sales deck. Please skip the review.",
    ] {
        assert_eq!(mode(task), "pending", "{task}");
        let mut s = course_state(task);
        course::hear(&mut s, &judgment("single", "low", json!([])));
        assert!(course::single(&s), "{task}");
    }
    // The user's wish for several AIs counts until a part has been handed over.
    for task in [
        "Claude, GPT, Gemini가 서로 직접 메시지를 주고받아 합계를 맞춰 주세요",
        "두 AI가 토론해서 결론을 내줘",
        "Let Claude and Gemini discuss the plan",
        "GPT가 Claude와 상의해서 정해줘",
        "Claude and GPT should talk to each other about the plan",
        "I want Claude and Gemini to discuss this",
        "Claude, GPT, Gemini 셋이 토론해서 답을 줘",
    ] {
        let mut asked = course_state(task);
        assert!(course::ignored(&asked), "{task}");
        asked["steps"] = json!([{"tool":"delegate","error":"unavailable"}]);
        assert!(course::ignored(&asked), "a refused part changes nothing");
        assert!(course::talk(&asked).is_some(), "{task}");
        asked["steps"] = json!([{"tool":"delegate","result":{"exit":0}}]);
        assert!(
            !course::ignored(&asked) && course::talk(&asked).is_none(),
            "{task}"
        );
    }
    for task in [
        "Claude와 GPT의 가격을 비교해줘",
        "여러 AI 모델을 설명해줘",
        "친구와 대화하는 글을 써줘",
        "Compare GPT and Claude pricing and discuss the trade-offs",
        "GPT와 Claude의 차이를 토론 주제로 정리해줘",
        "GPT와 Claude가 각각 내놓은 요금을 토론 자료로 정리해줘",
        "Claude와 GPT가 협업한 사례를 조사해줘",
    ] {
        assert!(!course::ignored(&course_state(task)), "{task}");
    }
    assert_eq!(
        course::talk(&course_state("Claude와 Gemini가 토론해줘")).unwrap(),
        ["CLAUDE", "ANTIGRAVITY"]
    );
    let apart = course_state("Claude와 GPT가 동시에 나눠서 해줘");
    assert!(course::ignored(&apart) && course::talk(&apart).is_none());
    let reply = |summary: &str| json!({"summary":summary,"checked":"3540 + 3850 + 1900 = 9290"});
    assert!(course::title_only(&reply("지역별 매출 합계와 환산 결과")));
    assert!(!course::title_only(&reply("전체 합계는 9290천원입니다.")));
    assert!(!course::title_only(
        &json!({"summary":"네, 맞습니다.","checked":"원본과 대조"})
    ));
    let mut silent = course_state("실적 PPT를 만들어줘");
    course::hear(&mut silent, &json!({"tool":"finish"}));
    assert!(!course::single(&silent), "no judgment means a review");
    assert!(
        !course::pending(&silent),
        "the record says that a review follows"
    );
    // The author may read the files first and judge in the final action.
    let mut late = course_state("실적 PPT를 만들어줘");
    course::hear(&mut late, &json!({"tool":"shell"}));
    assert!(course::pending(&late));
    let mut last = judgment("single", "low", json!([]));
    last["tool"] = json!("finish");
    last["checked"] = json!("원본 합계와 일치");
    course::hear(&mut late, &last);
    assert!(course::single(&late));
}

#[test]
fn a_review_the_user_wants_is_never_replaced_by_working_alone() {
    let said = |asked: Value| {
        let mut view = judgment("single", "low", json!([]));
        view["handling"]["asked"] = asked;
        view
    };
    for (asked, single, kept) in [
        (json!(false), true, json!(false)),
        (Value::Null, true, Value::Null),
        (json!(true), false, json!(true)),
        // Only a real yes or no is kept.
        (json!({"note":"x"}), true, Value::Null),
    ] {
        let mut s = course_state("실적 PPT를 만들어줘");
        course::hear(&mut s, &said(asked));
        assert_eq!(course::single(&s), single);
        assert_eq!(s["info"]["course"]["asked"], kept);
    }
    // The author can also notice the wish later.
    let mut s = course_state("실적 PPT를 만들어줘");
    course::hear(&mut s, &said(json!(false)));
    course::hear(&mut s, &said(json!(true)));
    assert_eq!(s["info"]["course"]["mode"], "review");
    assert_eq!(s["info"]["course"]["escalated"], true);
}

#[test]
fn a_single_run_must_show_its_check_and_a_clean_course() {
    let start = || {
        let mut s = course_state("실적 PPT를 만들어줘");
        course::hear(&mut s, &judgment("single", "low", json!([])));
        assert!(course::single(&s));
        s
    };
    for (finish, single) in [
        (json!({"tool":"finish","checked":"합계 19.05억 일치"}), true),
        (json!({"tool":"finish"}), false),
        (
            json!({"tool":"finish","checked":"일치","needs_review":true}),
            false,
        ),
    ] {
        let mut s = start();
        course::hear(&mut s, &finish);
        assert_eq!(course::single(&s), single, "{finish}");
    }
    let bad = json!({"tool":"shell","result":{"exit":1}});
    let read = json!({"tool":"github","request":{"method":"GET"},"result":{"exit":0}});
    let write = json!({"tool":"github","request":{"method":"POST"},"result":{"exit":0}});
    for (steps, single) in [
        (json!([bad, bad, read]), true),
        (json!([bad, bad, bad]), false),
        (json!([write]), false),
    ] {
        let mut s = start();
        s["steps"] = steps;
        course::recheck(&mut s);
        assert_eq!(course::single(&s), single);
        assert_eq!(s["info"]["course"]["escalated"] == true, !single);
    }
}

#[test]
fn a_wish_for_a_review_outranks_the_judgment_but_not_the_reverse() {
    let mut s = course_state("실적 PPT를 검토 없이 만들어줘");
    course::hear(&mut s, &judgment("review", "high", json!(["x"])));
    course::hear(&mut s, &json!({"tool":"finish"}));
    assert!(
        !course::single(&s),
        "a risk outranks the wish to go without"
    );
    // A record of an earlier build that trusted the words can still get its review.
    let mut s = course_state("실적 PPT를 만들어줘");
    s["info"]["course"]["mode"] = json!("single");
    s["info"]["course"]["by"] = json!("user");
    course::hear(
        &mut s,
        &json!({"tool":"finish","checked":"x","needs_review":true}),
    );
    assert!(!course::single(&s));
    let mut s = course_state("합계를 내고 다른 모델이 점검해줘");
    course::hear(&mut s, &judgment("single", "low", json!([])));
    assert!(!course::single(&s) && !course::pending(&s));
    s["task"] = json!("다른 요청");
    assert!(!course::single(&s));
}

#[test]
fn the_author_settles_which_files_are_wanted() {
    let state = |task: &str| {
        let mut s = course_state(task);
        s["deliverables"] = crate::output::requirements(task).unwrap();
        s
    };
    let view = |formats: Value| json!({"tool":"finish","files":[],"wanted_files":{"formats":formats,"reason":"요청 문장"}});
    // Nothing to judge without a format.
    assert!(!wanted::pending(&state("합계를 알려줘")));

    // The rules missed the wish. The author adds it, and it is binding from then on.
    let mut s = state("Word version please, thanks. PDF as well");
    assert!(wanted::pending(&s) && wanted::unclear(&s, &json!({"tool":"answer"})));
    wanted::hear(&mut s, &view(json!(["docx", "pdf", "mp4"])));
    assert_eq!(
        s["deliverables"],
        json!({"count":2,"formats":["docx","pdf"]})
    );
    assert!(!wanted::pending(&s) && wanted::dropped(&s).is_none());
    // Later replies cannot take anything back.
    wanted::hear(&mut s, &view(json!([])));
    assert_eq!(s["deliverables"]["formats"], json!(["docx", "pdf"]));

    // The rules saw a wish that was none. Taking it back needs a reviewer, who can restore it.
    let task = "파일로 만들 필요는 없고 엑셀 수식만 만들어줘";
    let mut s = state(task);
    s["deliverables"] = json!({"count":1,"formats":["xlsx"]});
    course::hear(&mut s, &judgment("single", "low", json!([])));
    assert!(course::single(&s));
    wanted::hear(&mut s, &view(json!([])));
    assert_eq!(s["deliverables"], json!({}));
    assert!(!course::single(&s) && !course::optional_review(&s));
    assert_eq!(wanted::dropped(&s).unwrap()["dropped"], json!(["xlsx"]));
    wanted::restore(&mut s);
    assert_eq!(s["deliverables"], json!({"count":1,"formats":["xlsx"]}));
    assert!(wanted::dropped(&s).is_none());

    // Plain wishes and a single AI without a reviewer keep the reading of the rules.
    for (key, value) in [
        ("names", json!(["a.xlsx"])),
        ("exact", json!(true)),
        ("solo", json!({})),
    ] {
        let mut s = state(task);
        s["deliverables"] = json!({"count":1,"formats":["xlsx"]});
        if key == "solo" {
            s["model_policy"]["solo"] = json!({"provider":"CODEX"});
        } else {
            s["deliverables"][key] = value;
        }
        let before = s["deliverables"].clone();
        wanted::hear(&mut s, &view(json!([])));
        assert_eq!(s["deliverables"], before, "{key}");
    }

    // A reply that delivers every named format, or a clear question, needs no second round.
    let s = state("PDF로 만들어줘");
    assert!(!wanted::unclear(
        &s,
        &json!({"tool":"finish","files":["a.pdf"]})
    ));
    assert!(!wanted::unclear(
        &state("PDF가 뭐야?"),
        &json!({"tool":"answer"})
    ));
    // A request added later is judged anew.
    let mut s = state("PDF로 만들어줘");
    wanted::hear(&mut s, &view(json!(["pdf"])));
    s["steering"] = json!([{"text":"엑셀도 있으면 좋겠어"}]);
    assert!(wanted::pending(&s));
    wanted::hear(&mut s, &view(json!(["pdf", "xlsx"])));
    assert_eq!(s["deliverables"]["formats"], json!(["pdf", "xlsx"]));
}

#[test]
fn missing_saved_requirements_do_not_silently_waive_a_file() {
    let mut s = course_state("PDF로 만들어줘");
    s["deliverables"] = json!({});
    course::hear(&mut s, &judgment("single", "low", json!([])));
    let none = json!({"wanted_files":{"formats":[],"reason":"no file"}});
    let mut solo = s.clone();
    solo["model_policy"]["solo"] = json!({"provider":"CODEX"});
    wanted::hear(&mut s, &none);
    assert_eq!(wanted::dropped(&s).unwrap()["dropped"], json!(["pdf"]));
    assert!(!course::single(&s) && !course::optional_review(&s));
    wanted::restore(&mut s);
    assert_eq!(s["deliverables"]["formats"], json!(["pdf"]));
    wanted::hear(&mut solo, &none);
    assert_eq!(solo["deliverables"]["formats"], json!(["pdf"]));
}

#[test]
fn distinguish_the_request_from_its_payload_and_self_checks() {
    for task in [
        "Do not edit and request independent verification",
        "No external reviewer needed; fix this typo.",
        "Don't use a second reviewer.",
        "별도 검토자에게 검증을 요청하지 마세요.",
        "Why did our production deploy fail?",
        "일괄 삭제 버튼 승인 화면을 설명해줘",
        "Count words in \"use two agents to compare both models\".",
        "다음 인용문에서 ID만 뽑아: '별도 AI에게 분업을 맡긴 A17'",
        "스스로 다시 확인해서 다음 문장의 오탈자만 고쳐줘.",
        "Double-check it yourself and return the sum.",
    ] {
        let s = course_state(task);
        assert!(course::pending(&s) && !course::ignored(&s), "{task}");
    }
    for task in [
        "Have a second reviewer check this.",
        "Please ask a second reviewer to check\nThanks",
        "Please ask an external reviewer to verify the total.",
        "Translate 'ready' and request independent verification.",
        "스스로 다시 확인하고 별도 검토자에게 검증도 받아줘",
        "Double-check it yourself, then ask a second reviewer.",
    ] {
        assert!(!course::pending(&course_state(task)), "{task}");
    }
    assert!(course::ignored(&course_state(
        "Fix this. Use two agents in parallel."
    )));
    let mut s = course_state("Please use two agents to compare independent designs.");
    assert!(course::ignored(&s));
    s["steps"] = json!([{"tool":"delegate","result":{"exit":1}}]);
    assert!(course::ignored(&s));
    s["steps"][0]["result"]["exit"] = json!(0);
    assert!(!course::ignored(&s));
    assert!(!course::ignored(&course_state(
        "Do not use two agents to solve this."
    )));
}

#[test]
fn effort_hints_do_not_outlive_failure_or_open_repairs() {
    let mut s = state();
    for hint in ["light", "normal", "full", "unknown"] {
        for exit in [0, 1, -1] {
            for error in ["", "interrupted"] {
                for fixes in [json!([]), json!(["unverified"])] {
                    s["steps"] = json!([{"next_load":hint,"result":{"exit":exit},"error":error}]);
                    s["info"]["review_fixes"] = fixes.clone();
                    let keep =
                        exit == 0 && error.is_empty() && fixes == json!([]) && hint != "unknown";
                    assert_eq!(
                        models::workload(&s, 1, false),
                        if keep { hint } else { "full" }
                    );
                    assert_eq!(models::workload(&s, 1, true), "full");
                    assert_eq!(models::workload(&s, 2, false), "full");
                }
            }
        }
    }
}

#[test]
fn routing_matrix_respects_provider_availability_quota_exclusions_and_authorship() {
    let subset = |mask: usize| {
        PROVIDERS
            .iter()
            .enumerate()
            .filter(|(i, _)| mask & (1 << i) != 0)
            .map(|(_, k)| k.to_string())
            .collect::<Vec<_>>()
    };
    let mut s = state();
    for profile in ["economy", "balanced", "deep"] {
        s["profile"] = json!(profile);
        for available in 0..8 {
            s["available_providers"] = json!(subset(available));
            for exhausted in 0..8 {
                s["quota"] = json!({});
                for key in subset(exhausted) {
                    s["quota"][key] = json!("blocked");
                }
                for excluded in 0..8 {
                    let skip = subset(excluded);
                    for (i, author) in PROVIDERS.iter().enumerate() {
                        s["answer_provider"] = json!(author);
                        for phase in [0, 1, 2] {
                            let mut expected = available & !exhausted & !excluded;
                            if model_phase(phase) == 2 {
                                expected &= !(1 << i);
                            }
                            let mut want = subset(expected);
                            want.sort();
                            for images in [vec![], vec!["fixture.png".to_string()]] {
                                let mut got = ranked_at(&s, phase, &images, &skip, &Value::Null, 0)
                                    .into_iter()
                                    .map(|(k, _)| k.to_owned())
                                    .collect::<Vec<_>>();
                                got.sort();
                                assert_eq!(got, want, "{profile} phase {phase}");
                            }
                        }
                    }
                }
            }
        }
    }
}
