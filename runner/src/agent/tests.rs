use super::*;
use std::fs;
use std::sync::atomic::{AtomicU64, Ordering};

const ID: &str = "dev-20261215-120000-123abc";

struct Fixture {
    base: PathBuf,
    job: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("target");
        fs::create_dir_all(&root).unwrap();
        let base = loop {
            let path = root.join(format!(
                "agent-test-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            match fs::create_dir(&path) {
                Ok(()) => break path.canonicalize().unwrap(),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => panic!("{e}"),
            }
        };
        let job = base.join("runs").join(ID);
        fs::create_dir_all(job.join("work")).unwrap();
        fs::create_dir(job.join("refs")).unwrap();
        Self { base, job }
    }

    fn state(&self, task: &str) -> Value {
        json!({"kind":"agent","automatic":true,"task":task,"profile":"balanced","steps":[],"info":{"run_id":ID,"cycle":1,"max_cycles":16,"stages":[]} })
    }

    fn refs(&self, state: &mut Value, manifest: Value) {
        let bytes = manifest.to_string();
        fs::write(self.job.join("refs/manifest.json"), &bytes).unwrap();
        state["refs_digest"] = json!(sha(bytes.as_bytes()));
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.base).unwrap();
    }
}

#[test]
fn deliverable_heuristics_match_reference_fixtures() {
    for (task, expected) in [
        ("이 png로 뭐가 보이는지 설명해줘", json!({})),
        ("csv 파일로 저장된 데이터 분석해줘", json!({})),
        (
            "CSV로 저장된 데이터와 결과.xlsx를 분석해서 표로 작성해",
            json!({}),
        ),
        ("이 문서 검토 후 PDF 파일로 만들지 마세요", json!({})),
        ("Give feedback on the formulas in model.xlsx", json!({})),
        ("Write up errors you find in report.pdf", json!({})),
        ("Write notes comparing a.csv to b.csv", json!({})),
        ("Write a comparison of a.pdf and b.pdf", json!({})),
        ("Give me a summary of report.pdf", json!({})),
        (
            "Review the PDF, PPTX and Markdown files. Make a table in chat.",
            json!({}),
        ),
        (
            "10개 파일을 하나의 pdf로 합쳐줘",
            json!({"formats":["pdf"],"count":1}),
        ),
        (
            "완벽 요약정리 PDF/ 기출 풀이 PDF 이렇게 두개로 만들어줘",
            json!({"formats":["pdf"],"count":2}),
        ),
        ("CSV로 저장해줘", json!({"formats":["csv"],"count":1})),
        (
            "PDF 3개에서 핵심만 뽑아 PDF 하나로 만들어줘",
            json!({"formats":["pdf"],"count":1}),
        ),
        (
            "보고서 PDF 3개 만들어줘",
            json!({"formats":["pdf"],"count":3}),
        ),
        (
            "첨부한 ZIP과 PPTX를 검토하고 PDF와 DOCX로 만들어줘",
            json!({"formats":["pdf","docx"],"count":2}),
        ),
        (
            "Review the code and save the results to results.csv",
            json!({"formats":["csv"],"count":1}),
        ),
        (
            "Check data.xlsx and save the cleaned version as clean.xlsx",
            json!({"formats":["xlsx"],"count":1}),
        ),
        (
            "Review the PDF and write the conclusions to `findings.md`",
            json!({"formats":["md"],"count":1}),
        ),
        (
            "Compare a.csv and b.csv and export the merged dataset to final.json",
            json!({"formats":["json"],"count":1}),
        ),
        (
            "발표.pdf를 확인하고 검토 결과를 결과표.csv에 저장해줘",
            json!({"formats":["csv"],"count":1}),
        ),
        (
            "Review draft.docx and create a new XLSX",
            json!({"formats":["xlsx"],"count":1}),
        ),
        (
            "Compare table.xlsx and export to CSV",
            json!({"formats":["csv"],"count":1}),
        ),
        (
            "PDF 분석해서 report.docx 만들어줘",
            json!({"formats":["docx"],"count":1}),
        ),
        (
            "Review slides.pptx and save as notes.pdf",
            json!({"formats":["pdf"],"count":1}),
        ),
        (
            "이미지 검토 후 PNG로 저장해줘",
            json!({"formats":["png"],"count":1}),
        ),
        (
            "Create an interactive chart",
            json!({"formats":["html"],"count":1,"interactive":true}),
        ),
    ] {
        assert_eq!(routing::requirements(task).unwrap(), expected, "{task}");
    }
    assert!(routing::requirements("PDF 21개로 만들어줘").is_err());
}

#[test]
fn file_contract_requires_distinct_named_results_and_excludes_inputs() {
    let task = "기말 자료를 만들어줘. 한국어 PDF 파일 정확히 2개야.\n1권 파일명: 개념.pdf\n2권 파일명: 기출.pdf\n신규 예상문제 60문제 및 해설";
    let s = json!({"deliverables":routing::requirements(task).unwrap()});
    assert_eq!(quality::plan(&s).len(), 8);
    assert_eq!(s["deliverables"]["solutions"], true);
    assert!(routing::validate_files(&s, &json!(["out/개념.pdf", "기출.pdf"])).is_ok());
    for invalid in [
        json!(["개념.pdf", "개념.pdf"]),
        json!(["개념.pdf", "기출.pdf", "extra.txt"]),
        json!(["개념.pdf", "../기출.pdf"]),
    ] {
        assert!(routing::validate_files(&s, &invalid).is_err());
    }
    let s = json!({"indexed_refs":true});
    for name in [
        "references.json",
        "previous-document.json",
        "R39.txt",
        ".lr-V1.jpg",
        "dir/token.json",
    ] {
        assert!(
            routing::validate_files(&s, &json!([name])).is_err(),
            "{name}"
        );
    }
}

#[test]
fn handoff_retains_evidence_and_applies_the_file_contract() {
    let mut s = json!({"automatic":true,"info":{},"deliverables":{"formats":["pdf"],"count":1},"steps":[{"tool":"web","request":{"url":"https://example.invalid/"},"result":{"exit":0,"output":"Evidence"}}]});
    routing::handoff(&mut s, &json!({"target":"document","formats":["docx"]})).unwrap();
    assert_eq!(s["kind"], "document");
    assert_eq!(s["next"], 0);
    assert_eq!(s["document_formats"], json!(["pdf"]));
    assert_eq!(s["tool_evidence"]["observations"][0]["output"], "Evidence");
    let mut s = json!({"automatic":true,"info":{},"deliverables":{"formats":["csv"],"count":1}});
    assert!(routing::handoff(&mut s, &json!({"target":"document","formats":["pdf"]})).is_err());
    let mut s = json!({"automatic":true,"info":{},"deck_digest":"digest","deck_runs":{"slide":[]}, "deliverables":{}});
    routing::handoff(&mut s, &json!({"target":"edit","formats":["pptx"]})).unwrap();
    assert_eq!(s["slide_source"], "digest");
    assert_eq!(s["slide_runs"]["slide"], json!([]));
}

#[test]
fn resume_holds_pending_and_never_replays_uncertain_actions() {
    let fixture = Fixture::new();
    let mut pending = fixture.state("Hello");
    pending["pending"] = json!({"action":{"tool":"github"}});
    let original = pending.clone();
    resume(&fixture.base, &mut pending).unwrap();
    assert_eq!(pending, original);
    for key in ["inflight", "active_command"] {
        let mut state = fixture.state("Hello");
        state[key] = json!("uncertain");
        resume(&fixture.base, &mut state).unwrap();
        assert_eq!(state["info"]["status"], "needs_user");
        assert_eq!(state["finished"], true);
        assert_eq!(state["steps"], json!([]));
    }
}

#[test]
fn an_interrupted_lookup_can_run_again_but_a_change_cannot() {
    let fixture = Fixture::new();
    for (request, status) in [
        (
            json!({"tool":"github","method":"POST","path":"repos/a/b/issues"}),
            "needs_user",
        ),
        (json!({"tool":"mcp","method":"GET"}), "needs_user"),
        (
            json!({"tool":"web","method":"GET","url":"https://example.org/"}),
            "",
        ),
        // The guard records these two without a method.
        (json!({"tool":"web","url":"https://example.org/"}), ""),
        (
            json!({"tool":"download","url":"https://example.org/a.csv","name":"a.csv","sha256":"","limit":8}),
            "",
        ),
    ] {
        let mut state = fixture.state("Hello");
        state["inflight"] = request;
        state["agent_dispatch"] = json!({"tool":"web","approved":true});
        if status.is_empty() {
            // The worker releases it before it checks for unfinished requests.
            release_lookup(&mut state);
            assert!(state["inflight"].is_null());
        }
        let _ = resume(&fixture.base, &mut state);
        if status.is_empty() {
            assert!(state["inflight"].is_null() && state["agent_dispatch"].is_null());
        } else {
            assert_eq!(state["info"]["status"], status);
            assert!(!state["inflight"].is_null());
        }
    }
}

#[test]
fn reference_extract_is_paginated_and_digest_bound() {
    let fixture = Fixture::new();
    let mut s = fixture.state("Read all");
    s["indexed_refs"] = json!(true);
    let data = "한글 테스트\n".repeat(200) + "last\n";
    fs::write(fixture.job.join("refs/R1"), &data).unwrap();
    fixture.refs(&mut s, json!({"items":[{"id":"R1","name":"Evidence","stored":sha(data.as_bytes()),"text":""}],"images":[]}));
    let read = attachments::read(&s, &fixture.job, &json!({"id":"R1"})).unwrap();
    assert_eq!(read["nextLine"], 161);
    assert!(text(&read["text"]).starts_with("1  한글 테스트"));
    let read = attachments::read(&s, &fixture.job, &json!({"id":"R1","line":201})).unwrap();
    assert_eq!(read["text"], "201  last");
    assert!(attachments::read(&s, &fixture.job, &json!({"id":"../R1"})).is_err());
    fs::write(fixture.job.join("refs/R1"), b"tampered").unwrap();
    assert!(attachments::read(&s, &fixture.job, &json!({"id":"R1"})).is_err());
}

#[test]
fn references_staged_as_copies_and_visual_paths_are_verified() {
    let fixture = Fixture::new();
    let mut s = fixture.state("Read the image");
    s["indexed_refs"] = json!(true);
    let jpg = b"visual test";
    fs::write(fixture.job.join("refs/R1"), b"").unwrap();
    fs::write(fixture.job.join("refs/V1.jpg"), jpg).unwrap();
    fixture.refs(
        &mut s,
        json!({"items":[{"id":"R1","name":"Image","mode":"image","stored":sha(b""),"text":""}],
        "images":[{"id":"V1","source":"R1 page","sha256":sha(jpg)}]}),
    );
    let work = fixture.job.join("work");
    let refs = attachments::Attachments::load(&mut s, &fixture.job, &work).unwrap();
    assert!(!work.join("R1.txt").exists());
    assert_eq!(fs::read(work.join(".lr-V1.jpg")).unwrap(), jpg);
    let mut prompt = String::new();
    let (paths, batch) = refs
        .context(&fixture.base, &mut s, &fixture.job, &work, &mut prompt)
        .unwrap();
    assert_eq!(paths, [fixture.job.join("refs/V1.jpg").to_str().unwrap()]);
    s["answer_provider"] = json!("CODEX");
    attachments::remember(&mut s, &batch, "Observed V1. V12 was not attached.");
    assert_eq!(s["observed_visuals"], json!(["V1"]));
    fs::write(fixture.job.join("refs/V1.jpg"), b"tamper").unwrap();
    assert!(refs
        .context(&fixture.base, &mut s, &fixture.job, &work, &mut prompt)
        .is_err());
}

#[test]
fn coverage_tracks_citations_observations_and_bounded_retry() {
    let mut s = json!({"turn_text":"Review every input","refs_digest":"digest","info":
        {"references":{"ids":["R1","R2","R3"],"visuals":[["V7","R3 p1"],["V8","R3 p2"]]},"stages":[{"inspected":["@R2:L1"]}]},
        "observed_visuals":["V7"]});
    assert_eq!(
        attachments::gaps(&s, "Found @R1:L35").unwrap(),
        json!({"uncited":[],"visuals_without_notes":["V8"]})
    );
    assert_eq!(
        attachments::selected_visuals(&json!(["V81", "../V3", "V7", "V81", "V0"])),
        json!(["V81", "V7"])
    );
    s["coverage_retry"] = json!(true);
    assert!(attachments::gaps(&s, "").is_none());
}

#[test]
fn failure_sample_and_budget_are_bounded() {
    let output = "fatal error\nauthorization: redacted\n/private/tmp/sample/problem.py:21\n";
    let (sample, key) = quality::failure("shell", 2, output);
    assert_eq!(sample, "fatal error");
    assert_eq!(key, quality::failure("shell", 2, "fatal error").1);
    assert!(quality::excerpt(&"한".repeat(300), 128).len() <= 128);
    let mut s = json!({"profile":"balanced","info":{"cycle":16,"max_cycles":16}});
    quality::extend_budget(&mut s, "progress");
    assert_eq!(s["info"]["max_cycles"], 24);
    s["info"]["cycle"] = json!(32);
    quality::extend_budget(&mut s, "finish");
    assert_eq!(s["info"]["max_cycles"], 32);
}

#[test]
fn recovery_checks_candidate_digests_and_filenames() {
    let fixture = Fixture::new();
    let work = fixture.job.join("work");
    let folder = fixture.job.join("candidate-fixture");
    fs::create_dir(&folder).unwrap();
    fs::write(folder.join("0"), b"checked").unwrap();
    let mut s = fixture.state("Write a PDF");
    s["checked_draft"] = json!({"folder":"candidate-fixture","entries":[["good.pdf",sha(b"checked")]],"summary":"first"});
    let action = recovery_action(&mut s, &work).unwrap().unwrap();
    let path = text(&action["files"][0]);
    assert!(path.ends_with("/good.pdf"));
    assert_eq!(fs::read(work.join(path)).unwrap(), b"checked");
    fs::write(folder.join("0"), b"changed").unwrap();
    assert!(recovery_action(&mut s, &work).unwrap().is_none());
}

#[test]
fn solo_second_reader_request_stays_inline() {
    let mut s = json!({"kind":"agent","automatic":true,"model_policy":{"solo":{"provider":"CODEX"}},"task":"Write a function in Python. Only one Python code block. Cross-check it with a second AI."});
    assert!(quality::inline_review(&s));
    assert!(quality::prompt(&s).contains("No second AI"));
    s["source_index"] = json!({"code.py":true});
    assert!(!quality::inline_review(&s));
}

#[test]
fn inline_second_reader_is_not_a_file_task() {
    let mut s = json!({"automatic":true,"task":"Write a function in Python. Only one Python code block. Cross-check it with a second AI.","info":{"run_id":"x","dispatch":{"route":"review","run":"x","kind":"code","request":"hash"}}});
    s["info"]["dispatch"]["request"] = json!(crate::routing::fingerprint(&s));
    assert!(quality::inline_review(&s));
    assert!(quality::prompt(&s).contains("Independent AI review"));
    s["task"] = json!("함수 하나 코드 블록으로만 작성하고 다른 AI로 재확인");
    assert!(!quality::inline_review(&s));
    s["info"]["dispatch"]["request"] = json!(crate::routing::fingerprint(&s));
    assert!(quality::inline_review(&s));
    s["steps"] = json!([{"tool":"steer"}]);
    assert!(!quality::inline_review(&s));
    s["steps"] = json!([]);
    s["task"] = json!("Run the tests and return a code block only.");
    s["info"]["dispatch"]["request"] = json!(crate::routing::fingerprint(&s));
    assert!(!quality::inline_review(&s));
}

#[test]
fn quick_solo_only_and_lossless_repetition() {
    let s = json!({"automatic":true,"task":"안녕","model_policy":{"solo":{"provider":"CODEX"}}});
    assert!(quality::quick(&s));
    let mut full = s.clone();
    full["model_policy"]["solo"] = Value::Null;
    assert!(quality::prompt(&s).len() * 5 < quality::prompt(&full).len());
    for task in [
        "안녕 PDF 만들어줘",
        "최신 정보 검색",
        "/team",
        "실행해",
        "hello, check the project",
    ] {
        let mut other = s.clone();
        other["task"] = json!(task);
        assert!(!quality::quick(&other));
    }
    let mut other = s.clone();
    other["info"]["references"]["ids"] = json!(["R1"]);
    assert!(!quality::quick(&other));
    let step = json!({"tool":"shell","result":{"output":"가".repeat(1500),"exit":0}});
    let mut run = s.clone();
    run["steps"] = json!([step, step]);
    let prompt = quality::prompt(&run);
    assert!(prompt.contains(r#""identical_to_step":1"#));
    assert_eq!(prompt.matches(&"가".repeat(1500)).count(), 1);
    assert_eq!(run["steps"][0], run["steps"][1]);
}

#[test]
fn agent_drafts_track_success_failure_and_deletion() {
    let f = Fixture::new();
    let mut s = f.state("test");
    let work = f.job.join("work");
    let names = vec![
        "a.md".to_string(),
        "token.txt".to_string(),
        "b.pdf".to_string(),
        "nested.txt".to_string(),
    ];
    for name in names.iter().take(3) {
        fs::write(work.join(name), "예시").unwrap();
    }
    std::os::unix::fs::symlink(work.join("a.md"), work.join("nested.txt")).unwrap();
    refresh_artifacts(&f.base, &mut s, &work, &names, true).unwrap();
    assert_eq!(list(&s["draft_files"]).len(), 2);
    assert_eq!(s["draft_files"][0]["body"], "예시");
    assert_eq!(s["draft_files"][1]["body"], "6 B");
    fs::remove_file(work.join("b.pdf")).unwrap();
    refresh_artifacts(&f.base, &mut s, &work, &names[..1], false).unwrap();
    assert!(list(&s["draft_files"]).is_empty());
}

#[test]
fn previous_screens_stay_until_the_page_is_deleted() {
    let f = Fixture::new();
    let mut s = f.state("test");
    let work = f.job.join("work");
    let page = vec!["index.html".to_string()];
    fs::write(work.join("index.html"), "<p>one</p>").unwrap();
    refresh_artifacts(&f.base, &mut s, &work, &page, true).unwrap();
    let rows = json!([["layout-a", "web-390-light.png", "a".repeat(64)]]);
    s["artifact"] = json!({"name":"index.html"});
    s["visual_samples"] = rows.clone();
    // The browser is off in this fixture, so no new capture follows the edit.
    fs::write(work.join("index.html"), "<p>two</p>").unwrap();
    refresh_artifacts(&f.base, &mut s, &work, &page, true).unwrap();
    assert!(
        s["visual_samples"].is_null(),
        "Reviews must not use old screens"
    );
    assert_eq!(s["shown_samples"]["rows"], rows);
    refresh_artifacts(&f.base, &mut s, &work, &[], true).unwrap();
    assert_eq!(s["shown_samples"]["rows"], rows);
    fs::remove_file(work.join("index.html")).unwrap();
    refresh_artifacts(&f.base, &mut s, &work, &page, true).unwrap();
    assert!(s["shown_samples"].is_null());
}

#[test]
fn standalone_preview_matches_exact_run_file_and_revision() {
    let f = Fixture::new();
    let mut s = f.state("html");
    let source = b"<h1>Example</h1>";
    let png = b"\x89PNG\r\n\x1a\nbody";
    let dir = f.job.join("layout-test");
    fs::create_dir(&dir).unwrap();
    fs::write(dir.join("screen.png"), png).unwrap();
    s["visual_samples"] = json!([["layout-test", "screen.png", sha(png)]]);
    s["artifact"] =
        json!({"run":ID,"name":"report.html","sha":sha(source),"images":s["visual_samples"]});
    let matches =
        |s: &Value, name, content| crate::pipeline::artifact_images(&f.job, s, name, content).len();
    assert_eq!(matches(&s, "report.html", source), 1);
    assert_eq!(matches(&s, "report.html", b"changed"), 0);
    assert_eq!(matches(&s, "other.html", source), 0);
    s["artifact"]["run"] = json!("prior");
    assert_eq!(matches(&s, "report.html", source), 0);
    s["artifact"]["run"] = json!(ID);
    fs::write(dir.join("screen.png"), b"changed").unwrap();
    assert_eq!(matches(&s, "report.html", source), 0);
    crate::pipeline::render_artifact(&f.base, &mut s, "other.html", "test", None, false).unwrap();
    assert!(s["render_count"].is_null());
}

#[test]
fn mixed_deliverables_share_terminal_creation_verb() {
    let request="한글 보고서 report.md, 합계 행 포함 data.csv, 결과 버튼을 누르면 정답을 보여주는 인라인 index.html을 만들어 줘.";
    let req = routing::requirements(request).unwrap();
    assert_eq!(req["count"], 3);
    assert_eq!(req["formats"], json!(["md", "csv", "html"]));
    assert_eq!(
        routing::requirements("첨부 자료 a.csv, b.csv를 분석해 보고서 report.md를 만들어 줘")
            .unwrap()["formats"],
        json!(["md"])
    );
    assert_eq!(
        routing::requirements("인터랙티브 HTML을 만들어 줘").unwrap()["interactive"],
        true
    );
}

#[test]
fn bounded_code_stays_inline_without_promising_a_reviewer() {
    let mut s = json!({"kind":"agent","automatic":true,"task":"Write a Python function intersect(a,b) for sorted streams of intervals. Only one Python code block.","model_policy":{"solo":{"provider":"ANTIGRAVITY"}}});
    assert!(quality::inline_review(&s));
    s["model_policy"] = json!({});
    s["info"] = json!({"run_id":"abc","dispatch":{"route":"direct","run":"abc","kind":"code","request":crate::routing::fingerprint(&s)}});
    assert!(quality::inline_review(&s));
    assert!(!quality::prompt(&s).contains("Independent AI review happens"));
}

#[test]
fn structured_chat_and_file_intent_agree_across_entry_points() {
    for infer in [routing::requirements, crate::output::requirements] {
        assert_eq!(
            infer("Return a JSON object with the selected records. Return only JSON.").unwrap(),
            json!({})
        );
        assert_eq!(
            infer("Save a JSON file. Return only JSON.").unwrap()["formats"],
            json!(["json"])
        );
        assert_eq!(
            infer("Create a PDF. Return only JSON.").unwrap()["formats"],
            json!(["pdf"])
        );
    }
}

#[test]
fn a_prompt_only_grows_by_lines_between_steps() {
    let mut s = json!({"task":"매출 PPT를 만들어줘","kind":"agent","profile":"balanced","steps":[],
        "deliverables":{"formats":["pptx"],"count":1},"info":{"cycle":1,"max_cycles":16}});
    let mut old: std::collections::HashSet<String> = Default::default();
    for n in 1..=12 {
        s["info"]["cycle"] = json!(n);
        let text = quality::prompt(&s);
        let new: Vec<_> = text
            .lines()
            .filter(|l| !old.contains(*l) && !l.starts_with(crate::provider::EARLIER))
            .collect();
        if n > 1 {
            assert!(new.len() <= 2, "step {n} resends {new:?}");
            assert!(new[0].starts_with(&format!("Step {}: ", n - 1)));
        } else {
            assert!(text.contains("never by an internal ID such as R1"));
        }
        assert!(text.contains(&format!("This is step {n} of at most 16.")));
        old.extend(text.lines().map(str::to_owned));
        push(
            &mut s["steps"],
            json!({"tool":"shell","command":format!("run {n}"),"result":{"exit":0,"output":format!("line\n{n}")}}),
        );
    }
}

#[test]
fn a_missing_tool_is_told_from_missing_information() {
    for text in [
        "이 요청에 지정된 JSON 실행 인터페이스를 사용할 수 없어 엑셀 파일을 생성할 수 없습니다.",
        "이 실행 환경에서 CSV를 생성하거나 저장할 수 있는 도구가 제공되지 않습니다.",
        "여기서는 파일을 직접 만들 수 없습니다.",
        "I cannot directly create files here.",
        "No execution interface is available.",
    ] {
        assert!(no_means(text), "{text}");
    }
    for text in [
        "어느 분기의 매출인지 알려 주세요.",
        "두 표의 기준 연도가 다릅니다. 어느 쪽을 쓸까요?",
        "Which quarter do you mean?",
    ] {
        assert!(!no_means(text), "{text}");
    }
}

#[test]
fn the_same_refused_step_stops_after_three_times() {
    let step = json!({"tool":"finish","error":"same"});
    let state = |steps: Value| json!({"steps":steps});
    assert!(!stuck(&state(json!([step])), "finish", &step));
    assert!(stuck(&state(json!([step, step])), "finish", &step));
    let worked = json!({"tool":"shell","result":{"exit":0}});
    assert!(!stuck(&state(json!([step, worked, step])), "finish", &step));
    let other = json!({"tool":"finish","error":"other"});
    assert!(!stuck(&state(json!([step, other])), "finish", &step));
    let read = json!({"tool":"read","error":"same"});
    assert!(!stuck(&state(json!([read, read])), "read", &read));
}

#[test]
fn closing_after_web_reuses_the_recorded_candidate_without_a_direct_answer() {
    let f = Fixture::new();
    let mut s = f.state("Research public sources");
    s["steps"] = json!([{"tool":"web","result":{"exit":0}},{"tool":"finish","error":"limit"}]);
    s["answer_candidate"] = json!("Research results");
    s["attempted_answer"] = s["answer_candidate"].clone();
    let steering = steering::Steering::load(&f.base, &s).unwrap();
    assert!(quality::closing(&f.base, &mut s, &steering).unwrap());
    let saved: Value =
        serde_json::from_slice(&fs::read(f.job.join("checkpoint.json")).unwrap()).unwrap();
    assert_eq!(saved["info"]["agent_summary"], "Research results");
    assert_eq!(saved["info"]["delivery"], "partial");
    assert_eq!(saved["finished"], true);
}

#[test]
fn long_reference_line_keeps_its_tail_and_citation() {
    let fixture = Fixture::new();
    let mut s = fixture.state("Read full row");
    let body = "한글😀".repeat(7300) + "LAST";
    fixture.refs(
        &mut s,
        json!({"items":[{"id":"R1","name":"CSV","text":format!("{body}\r\nnext")}]}),
    );
    let mut offset = 0;
    let mut full = String::new();
    for _ in 0..20 {
        let page = attachments::read(
            &s,
            &fixture.job,
            &json!({"id":"R1","line":1,"offset":offset}),
        )
        .unwrap();
        let chunk = text(&page["text"]).strip_prefix("1  ").unwrap();
        full.push_str(chunk.split("\n2  ").next().unwrap());
        if page["nextLine"] != 1 {
            break;
        }
        let next = page["nextOffset"].as_u64().unwrap();
        assert!(next > offset);
        offset = next;
    }
    assert_eq!(full.len(), body.len());
    assert!(full == body);
    assert!(attachments::read(&s, &fixture.job, &json!({"id":"R1","line":1,"offset":1})).is_err());
}

#[test]
fn a_download_reply_is_accepted_and_matches_its_approval() {
    for tool in [
        "read", "answer", "handoff", "delegate", "shell", "browser", "mcp", "web", "download",
        "github", "finish", "blocked",
    ] {
        assert!(stage_label(tool).is_some(), "{tool}");
    }
    assert!(stage_label("erase").is_none());
    let proposal = json!({"tool":"download","url":"https://example.org/a.csv","summary":"why"});
    let approved = json!({"tool":"download","url":"https://example.org/a.csv","name":"a.csv","sha256":"","limit":8388608});
    assert_eq!(request_digest(&proposal), request_digest(&approved));
    let mut other = approved.clone();
    other["url"] = json!("https://example.org/b.csv");
    assert_ne!(request_digest(&proposal), request_digest(&other));
    other = approved.clone();
    other["sha256"] = json!("a".repeat(64));
    assert_ne!(request_digest(&proposal), request_digest(&other));
}
