use super::{
    fsutil, packet,
    project::{self, Context},
    route,
    state::{self, Flags, Job},
};
use serde_json::{json, Value};
use std::{
    fs,
    path::{Path, PathBuf},
};

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .canonicalize()
            .unwrap();
        let path = root.join(format!(".intake-test-{}", fsutil::random(8).unwrap()));
        fsutil::create_dir(&path).unwrap();
        Self(path)
    }

    fn context(&self, variables: &[(&str, &str)]) -> Result<Context, String> {
        Context::load(&self.0, |key| {
            variables
                .iter()
                .find(|(name, _)| *name == key)
                .map(|(_, val)| (*val).into())
        })
    }

    fn receive(&self, packet: Value, context: &Context) -> Result<String, String> {
        let raw = packet.to_string();
        let frame = format!("{}\n{raw}", fsutil::sha(raw.as_bytes()));
        self::packet::receive(&self.0, frame.as_bytes(), context)
    }

    fn checkpoint(&self, id: &str) -> (PathBuf, Value) {
        let job = self.0.join("runs").join(id);
        let state = fsutil::json_file(&job.join("checkpoint.json")).unwrap();
        (job, state)
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

fn agent_packet() -> Value {
    json!({"version":1, "project":"Agent", "request":"자료를 요약해서 PDF로 만들어줘", "agent":true, "automatic":true,
        "new":false, "scopes":[], "profile":"deep", "max_wait":"3h", "auto_resume":true, "verify_web":false,
        "items":[], "images":[], "omitted":0, "attachment_notes":["첨부 형식 제외"]})
}

fn item() -> Value {
    json!({"id":"R1", "text":"", "mode":"text", "name":"참고.txt", "sha256":fsutil::sha(b"original"),
        "stored":fsutil::sha("안녕".as_bytes()), "size":"안녕".len()})
}

fn image(data: &str, bytes: &[u8]) -> Value {
    json!({"id":"V1","source":"R1 image","data":data,"sha256":fsutil::sha(bytes)})
}

#[test]
fn bilingual_routing_and_delivery_contracts() {
    assert_eq!(route::explicit("PDF, docx, pdf").unwrap(), ["pdf", "docx"]);
    assert!(route::explicit("code,txt").is_err());
    assert!(route::explicit("pdf,").is_err());
    assert_eq!(
        route::infer("PDF 논문을 분석해서 PPT 10장 만들어줘"),
        ["pptx"]
    );
    assert_eq!(route::infer("PDF 변환 앱 만들어줘"), ["code"]);
    assert_eq!(route::infer("발표 스크립트 작성해"), ["md"]);
    assert_eq!(route::infer("Write an app development plan"), ["md"]);
    for request in [
        "검토하세요. slides/A.pptx와 B.pptx의 본문, A.md와 B.md를 읽고 세 PDF와 data를 대조하세요. 한국어로 작성하세요.",
        "CSV로 저장된 데이터와 결과.xlsx를 분석해서 표로 작성해",
        "이 문서 검토 후 PDF 파일로 만들지 마세요",
        "Give feedback on the formulas in model.xlsx",
        "Write up errors you find in report.pdf",
        "Write notes comparing a.csv to b.csv",
        "Write a comparison of a.pdf and b.pdf",
        "Give me a summary of report.pdf",
        "Check the errors in PDF and give feedback",
        "Compare draft.docx and notes.txt and give feedback",
        "Review the PDF, PPTX and Markdown files. Make a table in chat.",
        "이 이미지와 JSON을 검토하고 답변을 작성해",
        "csv 파일로 저장된 데이터 분석해줘",
    ] {
        assert_eq!(route::requirements(request).unwrap(), json!({}), "{request}");
    }
    for (request, formats) in [
        (
            "첨부한 ZIP과 PPTX를 검토하고 PDF와 DOCX로 만들어줘",
            json!(["pdf", "docx"]),
        ),
        (
            "Review the code and save the results to results.csv",
            json!(["csv"]),
        ),
        (
            "Check data.xlsx and save the cleaned version as clean.xlsx",
            json!(["xlsx"]),
        ),
        (
            "Review the PDF and write the conclusions to `findings.md`",
            json!(["md"]),
        ),
        (
            "Compare a.csv and b.csv and export the merged dataset to final.json",
            json!(["json"]),
        ),
        (
            "발표.pdf를 확인하고 검토 결과를 결과표.csv에 저장해줘",
            json!(["csv"]),
        ),
        ("Summarize and give me a PDF", json!(["pdf"])),
        ("Review draft.docx and create a new XLSX", json!(["xlsx"])),
        ("Compare table.xlsx and export to CSV", json!(["csv"])),
        ("PDF 분석해서 report.docx 만들어줘", json!(["docx"])),
        ("Review slides.pptx and save as notes.pdf", json!(["pdf"])),
        ("이미지 검토 후 PNG로 저장해줘", json!(["png"])),
        ("10개 파일을 하나의 pdf로 합쳐줘", json!(["pdf"])),
        ("Create an interactive simulation", json!(["html"])),
    ] {
        assert_eq!(
            route::requirements(request).unwrap()["formats"],
            formats,
            "{request}"
        );
    }
    assert_eq!(
        route::requirements("PDF 두 개 분석하고 요약 PDF/문제 PDF 이렇게 두개로 만들어줘").unwrap()
            ["count"],
        2
    );
    assert!(route::requirements("PDF 21개로 만들어줘").is_err());
}

#[test]
fn receive_registers_private_state_and_receipt() {
    let fixture = Fixture::new();
    fs::write(
        fixture.0.join("projects.json"),
        json!({"runs":{},"threads":{},"folders":{"folder1":{"name":"디자인"}}}).to_string(),
    )
    .unwrap();
    let token = "00000000-0000-0000-0000-000000000001";
    let context = fixture.context(&[
        ("LIDRELAY_FOLDER","folder1"),("LIDRELAY_PERMISSION","auto"),("LIDRELAY_RECEIPT",token),
        ("LR_WORK_OPTIONS",r#"{"goals":["원본 확인"],"debate":true,"minutes":15,"calls":8,"reason":"complex"}"#)
    ]).unwrap();
    let spool = fixture.0.join("extract-fixture");
    fsutil::create_dir(&spool).unwrap();
    fsutil::write(&spool.join("R1"), "안녕".as_bytes()).unwrap();
    let mut request = agent_packet();
    request["spool"] = json!("extract-fixture");
    request["items"] = json!([item()]);
    request["images"] = json!([image("/9g=", &[255, 216])]);
    request["request"] = json!("Read https://github.com/Org/Demo.git, then create a PDF");
    let id = fixture.receive(request.clone(), &context).unwrap();
    let (job, state) = fixture.checkpoint(&id);
    assert!(state::valid_id(&id));
    assert_eq!(state["info"]["status"], "queued");
    assert_eq!(state["info"]["attachment_notes"], json!(["첨부 형식 제외"]));
    assert_eq!(state["auto_wait"], 10800);
    assert_eq!(state["permission"]["repos"], json!(["org/demo"]));
    assert_eq!(state["permission"]["run"], id);
    assert_eq!(state["turn_files"], json!(["참고.txt"]));
    assert_eq!(state["mission"]["items"][0]["title"], "원본 확인");
    assert_eq!(state["smart_reason"], "complex");
    assert_eq!(state["deliverables"]["formats"], json!(["pdf"]));
    assert_eq!(state["intent"]["version"], state["refs_digest"]);
    let refs = job.join("refs");
    let manifest = fs::read(refs.join("manifest.json")).unwrap();
    assert_eq!(state["refs_digest"], fsutil::sha(&manifest));
    assert!(
        serde_json::from_slice::<Value>(&manifest).unwrap()["images"][0]
            .get("data")
            .is_none()
    );
    fs::write(spool.join("R1"), "changed").unwrap();
    assert_eq!(fs::read_to_string(refs.join("R1")).unwrap(), "안녕");
    assert_eq!(fs::read(refs.join("V1.jpg")).unwrap(), [255, 216]);
    let db = project::catalog(&fixture.0).unwrap();
    assert_eq!(db["runs"][&id], id);
    assert_eq!(db["threads"][&id]["folder"], "folder1");
    assert_eq!(
        fs::read_to_string(fixture.0.join("receipts").join(format!("{token}.run"))).unwrap(),
        id
    );
    fs::write(spool.join("R1"), "안녕").unwrap();
    assert!(fixture.receive(request, &context).is_err());
    assert_eq!(fs::read_dir(fixture.0.join("runs")).unwrap().count(), 1);
}

#[test]
fn rejects_bad_transport_and_extracts_without_a_receipt() {
    let fixture = Fixture::new();
    let token = "00000000-0000-0000-0000-000000000002";
    let context = fixture.context(&[("LIDRELAY_RECEIPT", token)]).unwrap();
    assert!(packet::receive(&fixture.0, b"bad\n{}".as_slice(), &context).is_err());
    let spool = fixture.0.join("extract-staged");
    fsutil::create_dir(&spool).unwrap();
    fsutil::write(&spool.join("other"), "안녕".as_bytes()).unwrap();
    std::os::unix::fs::symlink(spool.join("other"), spool.join("R1")).unwrap();
    let mut request = agent_packet();
    request["spool"] = json!("extract-staged");
    request["items"] = json!([item()]);
    assert!(fixture
        .receive(request, &context)
        .unwrap_err()
        .contains("Invalid extract"));
    let mut request = agent_packet();
    request["images"] = json!([image("/9h=", &[255, 216])]);
    assert!(fixture
        .receive(request, &context)
        .unwrap_err()
        .contains("Invalid image encoding"));
    assert_eq!(fs::read_dir(fixture.0.join("runs")).unwrap().count(), 0);
    assert!(!fixture.0.join("receipts").exists());
}

#[test]
fn continues_retained_checkpoint_and_inherits_verified_layout() {
    let fixture = Fixture::new();
    let parent = "dev-20000101-000000-000001";
    let job = fixture.0.join("runs").join(parent);
    fsutil::ensure_dir(&job.join("layout-old")).unwrap();
    fsutil::ensure_dir(&job.join("refs")).unwrap();
    let image_bytes = b"layout evidence";
    let image_hash = fsutil::sha(image_bytes);
    fsutil::write(&job.join("layout-old/screen.png"), image_bytes).unwrap();
    let raw = json!({"items":[{"id":"R1","name":"old","text":"previous"}],
        "images":[{"id":"V1","source":"R1 image","sha256":fsutil::sha(&[255,216])}],"omitted":2})
    .to_string();
    fsutil::write(&job.join("refs/manifest.json"), raw.as_bytes()).unwrap();
    fsutil::write(&job.join("refs/V1.jpg"), &[255, 216]).unwrap();
    let old = json!({"version":1,"kind":"run","profile":"deep","project":"예제","task":"old","turn_text":"앞으로 간결하게",
        "original":{"main.rs":"old"},"files":{"main.rs":"unused"},"finished":true,"scopes":[],
        "history":[{"summary":"history"}],"refs_digest":fsutil::sha(raw.as_bytes()),
        "last_pass":{"files":{"main.rs":"kept"},"info":{"cycle":1},"platform_images":[["layout-old","screen.png",image_hash]]},
        "info":{"mode":"run","run_id":parent,"cycle":2,"check_state":"failed"}});
    fsutil::write(&job.join("checkpoint.json"), old.to_string().as_bytes()).unwrap();
    let mut db = project::catalog(&fixture.0).unwrap();
    project::register(&mut db, &old, "").unwrap();
    fsutil::write(&fixture.0.join("projects.json"), db.to_string().as_bytes()).unwrap();
    let context = fixture.context(&[("LIDRELAY_PARENT", parent)]).unwrap();
    assert!(fixture.context(&[("LIDRELAY_PARENT", parent)]).is_err());
    let mut request = agent_packet();
    request["request"] = json!("Continue the changes");
    request["items"] =
        json!([{"id":"R1","name":"new","text":"next","sha256":fsutil::sha(b"next")}]);
    request["images"] = json!([image("/9gA", &[255, 216, 0])]);
    let id = fixture.receive(request.clone(), &context).unwrap();
    drop(context);
    let (job, state) = fixture.checkpoint(&id);
    assert_eq!(state["kind"], "run");
    assert_eq!(state["files"]["main.rs"], "kept");
    assert_eq!(state["history"], old["history"]);
    assert_eq!(state["feedback"], json!(["앞으로 간결하게"]));
    assert_eq!(state["parent_run"], parent);
    assert_eq!(
        state["info"]["references"],
        json!({"ids":["R1","R2"],"visuals":[["V2","R2 image"],["V1","R1 image"]],"omitted":2})
    );
    let path = job
        .join(state::text(&state["platform_images"][0][0]))
        .join("screen.png");
    assert_eq!(fs::read(path).unwrap(), image_bytes);
    assert_eq!(project::catalog(&fixture.0).unwrap()["runs"][&id], parent);
    assert!(fixture.context(&[("LIDRELAY_PARENT", parent)]).is_err());
    let context = fixture
        .context(&[
            ("LIDRELAY_PARENT", parent),
            ("LR_WORK_OPTIONS", r#"{"fork":true}"#),
        ])
        .unwrap();
    let fork = fixture.receive(request, &context).unwrap();
    let (_, state) = fixture.checkpoint(&fork);
    assert_eq!(state["forked_from"], parent);
    assert!(state.get("parent_run").is_none());
    assert_eq!(
        project::catalog(&fixture.0).unwrap()["threads"][&fork]["title"],
        "↳ Continue the changes"
    );
}

#[test]
fn pilot_checkpoint_and_wait_validation() {
    let fixture = Fixture::new();
    let flags = Flags::parse(
        &["--profile".into(), "economy".into(), "--auto-resume".into()],
        "pilot",
    )
    .unwrap();
    let initial = state::initial(&fixture.0, None, None, flags, &serde_json::Value::Null).unwrap();
    assert_eq!(initial["info"]["max_cycles"], 2);
    assert_eq!(initial["auto_wait"], 43200);
    assert_eq!(
        initial["original"]["greet.py"],
        "def greet(name):\n    return f\"Hello, {name}!\"\n"
    );
    let task = state::text(&initial["task"]).to_owned();
    let ctx = fixture.context(&[]).unwrap();
    let job = Job::create(&fixture.0, &initial).unwrap();
    let id = packet::finish(&fixture.0, job, initial, &ctx, &task, vec![], &Value::Null).unwrap();
    assert_eq!(fixture.checkpoint(&id).1["intent"]["mode"], "pilot");
    let flags = Flags::parse(&["--max-wait".into(), "2s".into()], "pilot").unwrap();
    assert!(state::initial(&fixture.0, None, None, flags, &serde_json::Value::Null).is_err());
    assert!(Flags::parse(&["--verify-web".into()], "pilot").is_err());
    assert!(Flags::parse(&["--scope".into(), "../../test".into()], "run").is_err());
}

#[test]
fn document_layout_and_source_bundle_checkpoints() {
    let fixture = Fixture::new();
    let original = fixture.0.join("original.pptx");
    let bytes = b"fixture deck bytes";
    fsutil::write(&original, bytes).unwrap();
    let mut request = agent_packet();
    request["agent"] = json!(false);
    request["automatic"] = json!(false);
    request["project"] = json!("Document");
    request["document_formats"] = json!(["pptx"]);
    request["slide_path"] = json!(original);
    request["slide_source"] = json!(fsutil::sha(bytes));
    request["slide_runs"] = json!({"slide1/r1":"본문"});
    let ctx = fixture.context(&[]).unwrap();
    let id = fixture.receive(request.clone(), &ctx).unwrap();
    let (job, state) = fixture.checkpoint(&id);
    assert_eq!(state["kind"], "document");
    assert_eq!(state["project"], "PPTX · 텍스트 편집");
    assert_eq!(state["scopes"], json!(["document.json"]));
    assert_eq!(state["slide_runs"], request["slide_runs"]);
    assert_eq!(fs::read(job.join("refs/original.pptx")).unwrap(), bytes);
    request["slide_source"] = json!(fsutil::sha(b"changed"));
    assert!(fixture
        .receive(request, &ctx)
        .unwrap_err()
        .contains("원본이 변경"));

    let dir = fixture.0.join("input-folder").join("0");
    fsutil::ensure_dir(&dir).unwrap();
    let bundle = dir.join("folder.mp-source.txt");
    let sources = json!({"src/main.rs":"fn main() {}","../안내.md":"ignored fixture"});
    fs::write(&bundle, sources.to_string()).unwrap();
    let ctx = fixture
        .context(&[("LIDRELAY_SOURCE", bundle.to_str().unwrap())])
        .unwrap();
    assert!(fixture.receive(agent_packet(), &ctx).is_err());
    let sources = json!({"src/main.rs":"fn main() {}","README.md":"안내"});
    let raw = sources.to_string();
    fs::write(&bundle, &raw).unwrap();
    let id = fixture.receive(agent_packet(), &ctx).unwrap();
    let (_, state) = fixture.checkpoint(&id);
    assert_eq!(state["kind"], "run");
    assert_eq!(state["original"], sources);
    assert_eq!(state["files"], sources);
    assert_eq!(state["info"]["max_cycles"], 5);
    assert_eq!(state["info"]["base_commit"], fsutil::sha(raw.as_bytes()));
    assert_eq!(state["turn_files"], json!(["소스 폴더 · 2개"]));
}

#[test]
fn followup_prefers_new_deck_and_preserves_parent() {
    let fixture = Fixture::new();
    let mut req = agent_packet();
    let a = fixture.0.join("a.pptx");
    let b = fixture.0.join("b.pptx");
    fsutil::write(&a, b"first").unwrap();
    fsutil::write(&b, b"second").unwrap();
    req["agent"] = json!(false);
    req["automatic"] = json!(false);
    req["project"] = json!("PPTX");
    req["request"] = json!("Fix a typo");
    req["document_formats"] = json!(["pptx"]);
    req["slide_path"] = json!(a);
    req["slide_source"] = json!(fsutil::sha(b"first"));
    req["slide_runs"] = json!({"r1":"old"});
    let id = fixture
        .receive(req, &fixture.context(&[]).unwrap())
        .unwrap();
    let (old, mut parent) = fixture.checkpoint(&id);
    parent["finished"] = json!(true);
    parent["info"]["status"] = json!("done");
    parent["files"] = json!({"document.json":"old changes"});
    fs::write(old.join("checkpoint.json"), parent.to_string()).unwrap();
    let context = fixture.context(&[("LIDRELAY_PARENT", &id)]).unwrap();
    let mut new = agent_packet();
    new["request"] = json!("Fix the attached deck");
    new["items"] = json!([{"id":"R1","name":"b.pptx","text":"new","sha256":fsutil::sha(b"second")},{"id":"R2","name":"notes.txt","text":"notes","sha256":fsutil::sha(b"notes")}]);
    new["slide_path"] = json!(b);
    new["slide_source"] = json!(fsutil::sha(b"second"));
    new["slide_runs"] = json!({"r2":"new"});
    let child = fixture.receive(new, &context).unwrap();
    let (job, s) = fixture.checkpoint(&child);
    assert_eq!(s["slide_source"], fsutil::sha(b"second"));
    assert_eq!(s["slide_runs"], json!({"r2":"new"}));
    assert_eq!(s["slide_ref"], "R1");
    assert_eq!(s["info"]["references"]["ids"], json!(["R1", "R2"]));
    assert_eq!(s["files"], json!({}));
    assert_eq!(fs::read(job.join("refs/original.pptx")).unwrap(), b"second");
    assert_eq!(fs::read(old.join("refs/original.pptx")).unwrap(), b"first");
}

#[test]
fn indexed_deck_after_previous_extracts_uses_right_reference() {
    let fixture = Fixture::new();
    let parent = fixture.0.join("parent");
    let job = fixture.0.join("child");
    for path in [&parent, &job] {
        fsutil::ensure_dir(&path.join("refs")).unwrap();
    }
    let manifest =
        json!({"items":[{"id":"R1","text":"old","name":"A.pptx"}],"images":[],"omitted":0})
            .to_string();
    fs::write(parent.join("refs/manifest.json"), &manifest).unwrap();
    let old =
        json!({"refs_digest":fsutil::sha(manifest.as_bytes()),"slide_source":fsutil::sha(b"old")});
    fs::write(job.join("refs/original.pptx"), b"replacement").unwrap();
    fs::write(
        job.join("refs/manifest.json"),
        json!({"items":[{"id":"R1","text":"new","name":"B.pptx"}],"images":[],"omitted":0})
            .to_string(),
    )
    .unwrap();
    let new = json!({"indexed_refs":true,"deck_digest":fsutil::sha(b"replacement"),"deck_runs":{}});
    let mut next = json!({"kind":"document","document_formats":["pptx"],"info":{}});
    packet::merge_refs(&mut next, &job, &new, &old, &parent).unwrap();
    assert_eq!(next["slide_ref"], "R2");
    assert_eq!(fs::read(job.join("refs/R2")).unwrap(), b"new");
}

#[test]
fn folder_payload_is_lossless_and_rejects_partial_assets() {
    let fixture = Fixture::new();
    let dir = fixture.0.join("input-folder").join("0");
    fsutil::ensure_dir(&dir).unwrap();
    let bundle = dir.join("folder.mp-source.txt");
    let ctx = fixture
        .context(&[("LIDRELAY_SOURCE", bundle.to_str().unwrap())])
        .unwrap();
    let script =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/project_bundle.py");
    assert!(std::process::Command::new("python3")
        .args(["-I", "-B"])
        .arg(script)
        .arg(&bundle)
        .status()
        .unwrap()
        .success());
    let bytes = fs::read(&bundle).unwrap();
    fs::write(&bundle, &bytes[..bytes.len() - 1]).unwrap();
    assert!(fixture.receive(agent_packet(), &ctx).is_err());
    fs::write(&bundle, &bytes).unwrap();
    let id = fixture.receive(agent_packet(), &ctx).unwrap();
    let (job, state) = fixture.checkpoint(&id);
    assert_eq!(state["original"]["자료/측정 결과.csv"], "a,b");
    assert_eq!(
        state["source_assets"]["app/model.tflite"]["sha"],
        fsutil::sha(&[0, 1, 2])
    );
    assert_eq!(fs::read(job.join("assets/1")).unwrap(), [3, 4]);
    assert_eq!(
        state["turn_files"],
        json!(["소스 폴더 · 5개", "제외 1개 · notes.pdf"])
    );
    assert_eq!(
        state["info"]["attachment_notes"],
        json!(["첨부 형식 제외", "프로젝트에서 제외한 파일: notes.pdf"])
    );
    for bad in ["../a.mp4", "secret/a.mp4", "x.pem", "/x.png"] {
        fs::write(
            &bundle,
            format!(
                "LR2\n{}\nabc",
                json!({"sources":{"a.js":"hi"},"assets":[[bad,3]]})
            ),
        )
        .unwrap();
        assert!(fixture.receive(agent_packet(), &ctx).is_err());
    }
}
#[test]
fn restore_missing_assets_without_overwriting_edits() {
    let prior = json!({"kind":"run","project":"소스 폴더","original":{"app.js":"a","STATUS.md":"old"},"files":{"app.js":"edited","STATUS.md":"current"}});
    let mut next = prior.clone();
    let mut input = json!({"kind":"run","original":{"app.js":"a","STATUS.md":"other","측정.csv":"rows"},"source_assets":{"a.mp4":{"id":0}}});
    project::supplement(&mut next, &input).unwrap();
    assert_eq!(next["files"]["app.js"], "edited");
    assert_eq!(next["files"]["STATUS.md"], "current");
    assert_eq!(next["files"]["attached-original/STATUS.md"], "other");
    assert_eq!(next["files"]["측정.csv"], "rows");
    assert!(project::supplement(&mut next, &input).is_err());
    input["original"]["app.js"] = json!("wrong");
    assert!(project::supplement(&mut prior.clone(), &input).is_err());
}

#[test]
fn followup_to_a_long_answer_keeps_the_end_and_the_full_text() {
    for request in ["마지막 결론을 다시 설명해줘".to_owned(), "나".repeat(9000)] {
        let fixture = Fixture::new();
        let mut packet = agent_packet();
        packet["request"] = json!("긴 설명을 해줘");
        let id = fixture
            .receive(packet, &fixture.context(&[]).unwrap())
            .unwrap();
        let (old, mut parent) = fixture.checkpoint(&id);
        let answer = format!(
            "시작 \"인용\"\n{}\n마지막 결론 42",
            "본문입니다. ".repeat(4000)
        );
        parent["finished"] = json!(true);
        parent["info"]["status"] = json!("done");
        parent["info"]["agent_summary"] = json!(answer);
        // Close to the limit that used to be refused.
        parent["task"] = json!("가".repeat(9500));
        fs::write(old.join("checkpoint.json"), parent.to_string()).unwrap();
        let context = fixture.context(&[("LIDRELAY_PARENT", &id)]).unwrap();
        let mut next = agent_packet();
        next["request"] = json!(request);
        let child = fixture.receive(next, &context).unwrap();
        let (job, s) = fixture.checkpoint(&child);
        let task = state::text(&s["task"]);
        assert!(task.len() <= 30_000);
        assert!(task.contains(&request));
        assert!(request.len() > 20_000 || task.contains("마지막 결론 42"));
        let saved = job.join("work/previous/_previous-answer.md");
        assert_eq!(fs::read_to_string(saved).unwrap(), answer);
        // Reading it is optional, so the follow-up keeps the direct answer path.
        assert_eq!(s["previous_outputs"], json!([]));
    }
}

#[test]
fn a_format_asked_for_without_a_making_word_is_required() {
    for (turn, formats) in [
        ("회의록을 분석해서 PDF로 줘", json!(["pdf"])),
        ("회의록을 워드로 정리해줘", json!(["docx"])),
        ("보고서를 PDF로 해줘", json!(["pdf"])),
        ("회의록을 워드로 써줘", json!(["docx"])),
        ("매출 표를 분석해서 엑셀로 받고 싶어", json!(["xlsx"])),
        ("회의록 요약해서 PDF 파일 하나 줘", json!(["pdf"])),
        ("이 데이터를 분석해서 워드 파일 하나 줘", json!(["docx"])),
        ("이 데이터를 엑셀로 옮겨줘", json!(["xlsx"])),
        ("설문 응답을 엑셀로 정리해줘", json!(["xlsx"])),
        ("자료를 엑셀로 정리해 주세요", json!(["xlsx"])),
        ("이 내용을 CSV 파일로 보내줘", json!(["csv"])),
        ("PDF로 요리하는 법 만들어줘", json!(["pdf"])),
        ("보고서를 PDF로 번역해줘", json!(["pdf"])),
        ("결과는 PDF와 DOCX로 부탁해", json!(["pdf", "docx"])),
    ] {
        assert_eq!(
            route::requirements(turn).unwrap()["formats"],
            formats,
            "{turn}"
        );
    }
    for turn in [
        "이 PDF로 정리해줘",
        "PDF로 해석해줘",
        "이 PDF 파일 좀 봐줘",
        "합치려면 PDF 파일 필요해?",
        "합치려면 PDF 파일 필요해요?",
        "PDF로 하면 용량이 얼마나 줄 수 있어?",
        "PDF로 저장하는 법",
        "함수의 반환값을 JSON으로 바꿔줘",
        "엑셀로 준 표를 설명해줘",
        "PDF로 주신 자료를 설명해줘",
        "첨부한 엑셀로 정리해줘",
        "보고서 PDF로 요약해줘",
        "PDF로 된 자료를 검토해줘",
        "CSV로 준 데이터를 분석해줘",
    ] {
        assert_eq!(route::requirements(turn).unwrap(), json!({}), "{turn}");
    }
}

#[test]
fn a_refused_format_and_the_format_of_the_material_are_not_required() {
    for turn in [
        "PDF로 주지 말고 워드로 줘",
        "PDF로 주면 안 되고 워드로 줘",
        "PDF로 만들지 말고 워드로 만들어줘",
        "엑셀로 준 표를 워드로 정리해줘",
        "PDF로 저장된 회의록을 워드로 만들어줘",
    ] {
        assert_eq!(
            route::requirements(turn).unwrap()["formats"],
            json!(["docx"]),
            "{turn}"
        );
    }
    assert_eq!(
        route::requirements("워드로 작성해서 PDF로 저장해줘").unwrap()["formats"],
        json!(["docx", "pdf"])
    );
}
