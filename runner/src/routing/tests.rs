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
            let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!(
                "target/routing-fixture-{}-{id}",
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
    fs::write(base.join("checkpoint.json"), s.to_string()).map_err(|e| e.to_string())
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
