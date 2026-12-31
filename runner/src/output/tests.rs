use super::*;

struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        let root = std::env::current_dir().unwrap().join("target");
        std::fs::create_dir_all(&root).unwrap();
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let path = root.canonicalize().unwrap().join(format!(
            "output-test-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        std::fs::create_dir(&path).unwrap();
        std::fs::create_dir(path.join("LidRelay-Results")).unwrap();
        let path = path.join(".local/share/lidrelay");
        std::fs::create_dir_all(path.join("runs/dev-20000101-000000-abcdef/work")).unwrap();
        Self(path)
    }
    fn work(&self, name: &str) -> PathBuf {
        self.0
            .join("runs/dev-20000101-000000-abcdef/work")
            .join(name)
    }
    fn results(&self, name: &str) -> PathBuf {
        self.0
            .ancestors()
            .nth(3)
            .unwrap()
            .join("LidRelay-Results/dev-20000101-000000-abcdef")
            .join(name)
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        std::fs::remove_dir_all(self.0.ancestors().nth(3).unwrap()).unwrap();
    }
}

fn state() -> Value {
    json!({"kind":"agent","profile":"balanced","answer_provider":"CLAUDE","info":{"run_id":"dev-20000101-000000-abcdef","mode":"agent","cycle":1,"max_cycles":16},
        "steps":[{"tool":"shell","result":{"exit":0,"output":"wrote files"}}]})
}
fn reply(provider: &str, value: Value) {
    review::TEST_REPLIES.with(|q| q.borrow_mut().push_back((provider.into(), value)));
}

#[test]
fn only_explicit_safe_regular_files_are_accepted() {
    let f = Fixture::new();
    std::fs::write(f.work("data.csv"), b"x,y\n1,2\n").unwrap();
    std::os::unix::fs::symlink(f.work("data.csv"), f.work("link.csv")).unwrap();
    std::fs::hard_link(f.work("data.csv"), f.work("hard.csv")).unwrap();
    for items in [
        json!(["../work/data.csv"]),
        json!(["link.csv"]),
        json!(["hard.csv"]),
        json!(["references.json"]),
        json!([1]),
        json!(["data.csv", "data.csv"]),
    ] {
        assert!(finish(&f.0, &mut state(), &json!({"summary":"done","files":items})).is_err());
    }
    assert!(!f.results("run.json").exists());
}

#[test]
fn verifies_requirements_and_publishes_client_manifest() {
    let f = Fixture::new();
    std::fs::write(f.work("결과.csv"), b"x,y\n1,2\n").unwrap();
    let mut s = state();
    s["deliverables"] = json!({"formats":["csv"],"count":1,"exact":true,"names":["결과.csv"]});
    assert!(finish(&f.0, &mut s, &json!({"summary":"done","files":[]})).is_err());
    std::fs::write(f.work("결과.csv"), b"\"bad").unwrap();
    assert!(finish(
        &f.0,
        &mut s,
        &json!({"summary":"done","files":["결과.csv"]})
    )
    .unwrap_err()
    .contains("따옴표"));
    std::fs::write(f.work("결과.csv"), b"x,y\n1,2\n").unwrap();
    reply(
        "CODEX",
        json!({"review_ok":true,"checks":["CSV rows match the request"],"remaining":[]}),
    );
    finish(
        &f.0,
        &mut s,
        &json!({"summary":"완료","files":["결과.csv"]}),
    )
    .unwrap();
    let manifest: Value =
        serde_json::from_slice(&std::fs::read(f.results("run.json")).unwrap()).unwrap();
    assert_eq!(manifest["changes"]["결과.csv"], sha(b"x,y\n1,2\n"));
    assert_eq!(manifest["delivery"], "files");
    assert_eq!(manifest["status"], "agent_done");
    assert_eq!(s["answer_provider"], "CLAUDE");
    assert!(s["mission"].is_null());
    assert_eq!(
        std::fs::read(f.results("changes/결과.csv")).unwrap(),
        b"x,y\n1,2\n"
    );
    assert_eq!(
        std::fs::read_to_string(f.results("report.md")).unwrap(),
        "완료"
    );
}

#[test]
fn rejection_preserves_only_digest_bound_draft() {
    let f = Fixture::new();
    std::fs::write(f.work("result.txt"), b"candidate").unwrap();
    let mut s = state();
    let action = json!({"summary":"Candidate","files":["result.txt"]});
    reply(
        "CODEX",
        json!({"review_ok":false,"remaining":["Add the requested explanation"]}),
    );
    assert!(finish(&f.0, &mut s, &action)
        .unwrap_err()
        .contains("Add the requested explanation"));
    assert!(!f.results("run.json").exists());
    assert!(!s["finished"].as_bool().unwrap_or(false));
    assert!(finish(&f.0, &mut s, &action)
        .unwrap_err()
        .contains("변경되지"));
    std::fs::write(f.work("result.txt"), b"not the checked bytes").unwrap();
    assert!(recover(&f.0, &mut s).unwrap());
    assert_eq!(s["info"]["status"], "review_incomplete");
    assert_eq!(
        std::fs::read(f.results("changes/result.txt")).unwrap(),
        b"candidate"
    );
    assert!(s["checked_draft"].is_null());
}

#[test]
fn a_recovered_page_does_not_pass_newer_screens_off_as_its_own() {
    let f = Fixture::new();
    let (first, second) = ("<p>first page</p>", "<p>second page</p>");
    std::fs::write(f.work("index.html"), first).unwrap();
    let mut s = state();
    let action = json!({"summary":"Page","files":["index.html"]});
    reply(
        "CODEX",
        json!({"review_ok":false,"remaining":["Add a title"]}),
    );
    assert!(finish(&f.0, &mut s, &action).is_err());
    // The second version was captured, then the budget ran out.
    std::fs::write(f.work("index.html"), second).unwrap();
    s["artifact"] = json!({"name":"index.html","sha":sha(second.as_bytes())});
    let mut same = s.clone();
    assert!(recover(&f.0, &mut s).unwrap());
    let page = f.results("changes/index.html");
    assert_eq!(std::fs::read(page).unwrap(), first.as_bytes());
    assert_eq!(s["screens_stale"], true);
    // A publication that stops halfway keeps the mark for the resumed run.
    let mut halfway = same.clone();
    let files = Files::from([("index.html".into(), first.into())]);
    assert!(store(&f.0, &mut halfway, "Page".into(), &files, false, true).is_err());
    assert_eq!(halfway["screens_stale"], true);
    same["artifact"]["sha"] = json!(sha(first.as_bytes()));
    let _ = store(&f.0, &mut same, "Page".into(), &files, false, true);
    assert!(same["screens_stale"].is_null());
}

#[test]
fn direct_answer_review_and_unavailable_paths() {
    let f = Fixture::new();
    let mut s = state();
    s["steps"] = json!([]);
    s["automatic"] = json!(true);
    reply(
        "CODEX",
        json!({"review_ok":true,"remaining":[],"checks":[]}),
    );
    answer(&f.0, &mut s, "Answer").unwrap();
    assert_eq!(s["info"]["status"], "review_incomplete");
    assert_eq!(s["info"]["delivery"], "answer");
    assert!(!f.results("run.json").exists());
}

#[test]
fn pipeline_publish_is_atomic_and_repeatable() {
    let f = Fixture::new();
    let mut s = state();
    s["kind"] = json!("document");
    s["info"]["mode"] = json!("document");
    s["info"]["status"] = json!("verified");
    s["verification_log"] = json!("checks passed\n");
    s["original"]["document.json"] = json!("old");
    let sources = Files::from([("document.json".into(), b"{}".to_vec())]);
    let mut docs = Files::from([("document.md".into(), b"# Result\n".to_vec())]);
    publish(&f.0, &mut s, "Summary", &sources, &docs).unwrap();
    publish(&f.0, &mut s, "Summary", &sources, &docs).unwrap();
    assert_eq!(s["info"]["base_digests"]["document.json"], sha(b"old"));
    assert_eq!(s["info"]["artifacts"]["document.md"], sha(b"# Result\n"));
    assert_eq!(
        std::fs::read_to_string(f.results("tests.txt")).unwrap(),
        "checks passed\n"
    );
    assert!(f
        .0
        .ancestors()
        .nth(3)
        .unwrap()
        .join("LidRelay-Results/LATEST-lidrelay.txt")
        .exists());
    docs.insert("document.md".into(), b"other".to_vec());
    assert!(publish(&f.0, &mut s, "New report", &sources, &docs).is_err());
    assert_eq!(
        std::fs::read(f.results("document.md")).unwrap(),
        b"# Result\n"
    );
}

#[test]
fn request_fixtures_cover_formats_counts_and_input_only_mentions() {
    for (turn, expected) in [
        ("이 png로 뭐가 보이는지 설명해줘", json!({})),
        ("csv 파일로 저장된 데이터 분석해줘", json!({})),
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
            "Create an interactive simulation",
            json!({"formats":["html"],"count":1,"interactive":true}),
        ),
        (
            "인터랙티브 그래프를 PDF로 만들어줘",
            json!({"formats":["pdf"],"count":1}),
        ),
        (
            "Generate exactly 2 separate PDFs",
            json!({"formats":["pdf"],"count":2,"exact":true}),
        ),
        (
            "실적 PPT를 4장으로 만들어줘. 계산 근거는 엑셀 파일로도 만들어줘.",
            json!({"formats":["pptx","xlsx"],"count":2}),
        ),
        (
            "발표 자료를 PPT 5장짜리로 만들어줘",
            json!({"formats":["pptx"],"count":1}),
        ),
        ("PPT 4장으로 요약된 내용을 설명해줘", json!({})),
    ] {
        assert_eq!(requirements(turn).unwrap(), expected, "{turn}");
    }
    assert!(requirements("PDF 21개로 만들어줘").is_err());
}

#[test]
fn interactive_output_checks_inert_markup() {
    let f = Fixture::new();
    let job = f
        .work("ignored")
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_owned();
    let list = vec!["app.html".into()];
    let mut s = state();
    s["deliverables"] = json!({"formats":["html"],"count":1,"interactive":true});
    let good = "<button onclick=\"this.textContent=1\">Start</button>";
    for (html, ok) in [
        (good, true),
        ("<button>Static</button>", false),
        (
            "<script src='remote.js'></script><details>Open</details>",
            false,
        ),
        ("<!-- <button onclick='x()'> -->", false),
        ("<details><summary>Open</summary>Content</details>", true),
        ("<iframe></iframe><details>Open</details>", false),
    ] {
        let files = Files::from([("app.html".into(), html.as_bytes().to_vec())]);
        assert_eq!(
            inspect::outputs(&job, &mut s, &list, &files).is_ok(),
            ok,
            "{html}"
        );
    }
}

fn zip_fixture(entries: &[(&str, &[u8])]) -> Vec<u8> {
    fn n16(out: &mut Vec<u8>, n: u16) {
        out.extend_from_slice(&n.to_le_bytes());
    }
    fn n32(out: &mut Vec<u8>, n: u32) {
        out.extend_from_slice(&n.to_le_bytes());
    }
    let mut out = Vec::new();
    let mut central = Vec::new();
    for &(name, data) in entries {
        let length = u16::try_from(data.len()).unwrap();
        let packed = u32::from(length) + 5;
        let crc = archive::crc(data);
        let offset = out.len() as u32;
        out.extend_from_slice(b"PK\x03\x04");
        for n in [20, 0, 8, 0, 0] {
            n16(&mut out, n);
        }
        for n in [crc, packed, u32::from(length)] {
            n32(&mut out, n);
        }
        n16(&mut out, name.len() as u16);
        n16(&mut out, 0);
        out.extend_from_slice(name.as_bytes());
        // One final DEFLATE block with no compression.
        out.push(1);
        n16(&mut out, length);
        n16(&mut out, !length);
        out.extend_from_slice(data);
        central.extend_from_slice(b"PK\x01\x02");
        for n in [20, 20, 0, 8, 0, 0] {
            n16(&mut central, n);
        }
        for n in [crc, packed, u32::from(length)] {
            n32(&mut central, n);
        }
        for n in [name.len() as u16, 0, 0, 0, 0] {
            n16(&mut central, n);
        }
        n32(&mut central, 0);
        n32(&mut central, offset);
        central.extend_from_slice(name.as_bytes());
    }
    let start = out.len() as u32;
    out.extend_from_slice(&central);
    out.extend_from_slice(b"PK\x05\x06");
    let count = entries.len() as u16;
    for n in [0, 0, count, count] {
        n16(&mut out, n);
    }
    n32(&mut out, central.len() as u32);
    n32(&mut out, start);
    n16(&mut out, 0);
    out
}

#[test]
fn archive_checks_integrity_and_rejects_traversal() {
    let mut bytes = zip_fixture(&[("a.txt", b"hello")]);
    assert!(archive::validate(&bytes, "zip", false)
        .unwrap()
        .contains("a.txt"));
    assert!(archive::validate(&bytes, "docx", false).is_err());
    bytes[40] ^= 1;
    assert!(archive::validate(&bytes, "zip", false).is_err());
    assert!(archive::validate(&zip_fixture(&[("../a.txt", b"hello")]), "zip", false).is_err());
}

fn pptx_fixture(title_x: i64) -> Files {
    let slide = format!(
        r#"<p:sld xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main"
                  xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main">
            <p:cSld><p:spTree>
              <p:pic><p:spPr><a:xfrm>
                <a:off x="-50000" y="0"/><a:ext cx="1000000" cy="500000"/>
              </a:xfrm></p:spPr></p:pic>
              <p:sp><p:spPr><a:xfrm>
                <a:off x="{title_x}" y="0"/><a:ext cx="500000" cy="200000"/>
              </a:xfrm></p:spPr>
              <p:txBody><a:p><a:r><a:t>Corrected title</a:t></a:r></a:p></p:txBody></p:sp>
            </p:spTree></p:cSld>
          </p:sld>"#
    );
    let bytes = zip_fixture(&[
        ("[Content_Types].xml", b"<Types/>"),
        ("_rels/.rels", b"<Relationships/>"),
        (
            "ppt/presentation.xml",
            br#"<presentation xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
              <sldIdLst><sldId r:id="rId1"/></sldIdLst><sldSz cx="1000000" cy="1000000"/>
            </presentation>"#,
        ),
        (
            "ppt/_rels/presentation.xml.rels",
            br#"<Relationships><Relationship Id="rId1" Target="slides/slide1.xml"/></Relationships>"#,
        ),
        ("ppt/slides/slide1.xml", slide.as_bytes()),
    ]);
    Files::from([("document.pptx".into(), bytes)])
}

fn pptx_state() -> Value {
    let mut s = state();
    s["kind"] = json!("document");
    s["info"]["mode"] = json!("document");
    s["info"]["status"] = json!("verified");
    s["finished"] = json!(true);
    s["document_formats"] = json!(["pptx"]);
    s
}

#[test]
fn publish_allows_picture_bleed_only_in_preserved_layouts() {
    let f = Fixture::new();
    let mut s = pptx_state();
    assert_eq!(artifact_limit(&s), 128 << 20);
    let docs = pptx_fixture(0);
    let changes = Files::new();
    let error = publish(&f.0, &mut s, "Summary", &changes, &docs).unwrap_err();
    assert!(error.contains("shape 1 is outside the slide"), "{error}");
    assert!(!f.results("document.pptx").exists());

    s["slide_source"] = json!(sha(b"original deck"));
    assert_eq!(artifact_limit(&s), 512 << 20);
    publish(&f.0, &mut s, "Summary", &changes, &docs).unwrap();
    assert_eq!(
        std::fs::read(f.results("document.pptx")).unwrap(),
        docs["document.pptx"]
    );
}

#[test]
fn publish_still_checks_text_bounds_in_preserved_layouts() {
    let f = Fixture::new();
    let mut s = pptx_state();
    s["slide_source"] = json!(sha(b"original deck"));
    let docs = pptx_fixture(-50_000);
    let error = publish(&f.0, &mut s, "Summary", &Files::new(), &docs).unwrap_err();
    assert!(error.contains("shape 2 is outside the slide"), "{error}");
    assert!(!f.results("document.pptx").exists());
}

#[cfg(target_os = "macos")]
fn pdf_fixture() -> Vec<u8> {
    use std::fmt::Write as _;
    let stream = "BT /F1 20 Tf 10 80 Td (Visible fixture) Tj ET\n";
    let contents = format!("<< /Length {} >>\nstream\n{stream}endstream", stream.len());
    let mut pdf = "%PDF-1.4\n".to_owned();
    let mut offsets = Vec::new();
    for object in [
        "<< /Type /Catalog /Pages 2 0 R >>",
        "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Resources << /Font << /F1 6 0 R >> >> /Contents 5 0 R >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Resources << /Font << /F1 6 0 R >> >> /Contents 5 0 R >>",
        &contents,
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
    ] {
        offsets.push(pdf.len());
        let _=writeln!(pdf,"{} 0 obj\n{object}\nendobj",offsets.len());
    }
    let at = pdf.len();
    pdf.push_str("xref\n0 7\n0000000000 65535 f \n");
    for offset in offsets {
        let _ = writeln!(pdf, "{offset:010} 00000 n ");
    }
    let _ = write!(
        pdf,
        "trailer\n<< /Size 7 /Root 1 0 R >>\nstartxref\n{at}\n%%EOF\n"
    );
    pdf.into_bytes()
}

#[cfg(target_os = "macos")]
#[test]
fn pdf_rendering_and_visual_findings_are_bound_to_candidate() {
    let f = Fixture::new();
    let path = f.work("report.pdf");
    let job = path.parent().unwrap().parent().unwrap();
    let files = Files::from([("report.pdf".into(), pdf_fixture())]);
    let list = vec!["report.pdf".into()];
    let mut s = state();
    let inspected = inspect::outputs(job, &mut s, &list, &files).unwrap();
    assert_eq!(inspected.paths().len(), 2);
    assert!(
        inspected.evidence.contains("Visible fixture"),
        "{}",
        inspected.evidence
    );
    for path in inspected.paths() {
        assert!(std::fs::read(path)
            .unwrap()
            .starts_with(b"\x89PNG\r\n\x1a\n"));
    }
    let page1 = json!({"id":"file0.pdf.p1","observation":"Title is readable.","fix":""});
    let page2 = json!({"id":"file0.pdf.p2","observation":"Text overflows at the edge.","fix":"Move the caption"});
    assert!(review::visual_verdict(&json!({"pages":[page2,page1]}), &inspected).is_none());
    let mut wording = page2.clone();
    wording["impact"] = json!("wording");
    let verdict = review::visual_verdict(&json!({"pages":[page1,wording]}), &inspected).unwrap();
    assert_eq!(verdict["state"], "checked");
    assert_eq!(verdict["fixes"], json!([]));
    assert_eq!(verdict["suggestions"], json!(["Move the caption"]));
    reply("CODEX", json!({"pages":[page1,page2]}));
    reply(
        "CODEX",
        json!({"review_ok":true,"remaining":[],"checks":["File has two pages"]}),
    );
    std::fs::write(path, &files["report.pdf"]).unwrap();
    assert!(
        finish(&f.0, &mut s, &json!({"summary":"Draft","files":list}))
            .unwrap_err()
            .contains("report.pdf 2쪽 · Move the caption")
    );
    assert!(!f.results("run.json").exists());
    assert_eq!(s["info"]["visual_review"]["state"], "revise");
}

#[test]
fn one_reviewer_judges_office_previews_and_content_in_one_call() {
    let f = Fixture::new();
    let path = f.work("deck.pptx");
    let job = path.parent().unwrap().parent().unwrap();
    let files = pptx_fixture(0);
    let run = |answer: Option<Value>, prior: Value| {
        let mut s = state();
        s["info"]["review_fixes"] = prior;
        let mut seen = inspect::Inspection::default();
        let id = "file0.pptx.slides1".to_owned();
        seen.add_sample(job, id, "document.pptx", None, b"\x89PNG\r\n\x1a\nx")
            .unwrap();
        if let Some(answer) = answer {
            reply("CODEX", answer);
        }
        let verdict = review::audit(&f.0, &mut s, "done", &files, &seen);
        review::TEST_REPLIES.with(|q| assert!(q.borrow().is_empty(), "a second call was made"));
        (verdict, s["info"].clone())
    };
    let page = |fix: &str, impact: &str| json!([{"id":"file0.pptx.slides1","observation":"One readable title","fix":fix,"impact":impact,"suggestion":""}]);
    let ok = |pages: Value| json!({"review_ok":true,"remaining":[],"checks":["Totals match"],"pages":pages});

    let (verdict, info) = run(Some(ok(page("", ""))), Value::Null);
    assert_eq!(verdict, review::Verdict::Approved);
    assert_eq!(info["independent_review"], true);
    assert_eq!(info["visual_review"]["state"], "checked");

    // A layout defect rejects even when the content is approved.
    let (verdict, info) = run(Some(ok(page("Title is cut off", "clipped"))), Value::Null);
    assert_eq!(verdict, review::Verdict::Rejected);
    assert_eq!(
        info["review_fixes"],
        json!(["document.pptx · Title is cut off"])
    );

    // Without a statement about the picture, the screen is not reported as checked.
    let (verdict, info) = run(Some(ok(Value::Null)), Value::Null);
    assert_eq!(verdict, review::Verdict::Approved);
    assert_eq!(info["independent_review"], false);
    assert_eq!(info["visual_review"]["state"], "unavailable");

    let (verdict, _) = run(None, json!(["old finding"]));
    assert_eq!(verdict, review::Verdict::Unavailable);
}

#[test]
fn a_reviewer_corrects_its_form_once_before_another_one_starts() {
    let f = Fixture::new();
    let seen = inspect::Inspection::default();
    let files = pptx_fixture(0);
    let bad = json!({"review_ok":true,"remaining":["one left"],"checks":["Totals match"]});
    let good = json!({"review_ok":true,"remaining":[],"checks":["Totals match"]});
    let run = |answers: &[(&str, &Value)]| {
        for (provider, answer) in answers {
            reply(provider, (*answer).clone());
        }
        let mut s = state();
        let verdict = review::audit(&f.0, &mut s, "done", &files, &seen);
        review::TEST_REPLIES.with(|q| assert!(q.borrow().is_empty()));
        verdict
    };
    assert_eq!(
        run(&[("CODEX", &bad), ("CODEX", &good)]),
        review::Verdict::Approved
    );
    assert_eq!(
        run(&[("CODEX", &bad), ("CODEX", &bad), ("ANTIGRAVITY", &good)]),
        review::Verdict::Approved
    );
}

#[test]
fn a_single_run_gets_one_look_at_the_layout_and_one_correction() {
    let f = Fixture::new();
    let path = f.work("deck.pptx");
    let job = path.parent().unwrap().parent().unwrap();
    let mut s = state();
    s["task"] = json!("PPT를 검토 없이 만들어줘");
    crate::routing::course::begin(&mut s);
    crate::routing::course::hear(
        &mut s,
        &json!({"tool":"shell","handling":{"mode":"single","impact":"low","open":[],
            "hardest":"합계 누락","self_check":"원본과 대조","reason":"값이 분명함"}}),
    );
    assert!(crate::routing::course::single(&s));
    let page = |fix: &str| json!({"pages":[{"id":"file0.pptx.slides1","observation":"One readable title","fix":fix,"impact":if fix.is_empty() {""} else {"clipped"},"suggestion":""}]});
    let look = |s: &mut Value, fix: &str| {
        let mut seen = inspect::Inspection::default();
        let id = "file0.pptx.slides1".to_owned();
        seen.add_sample(job, id, "document.pptx", None, b"\x89PNG\r\n\x1a\nx")
            .unwrap();
        reply("CODEX", page(fix));
        let verdict = review::audit(&f.0, s, "done", &pptx_fixture(0), &seen);
        review::TEST_REPLIES.with(|q| assert!(q.borrow().is_empty()));
        verdict
    };
    assert_eq!(look(&mut s, "Title is cut off"), review::Verdict::Rejected);
    let mut open = s.clone();
    assert_eq!(look(&mut s, ""), review::Verdict::Solo);
    assert_eq!(s["info"]["review_mode"], "single");
    assert!(s["info"]["independent_review"].is_null());
    assert_eq!(s["info"]["review_fixes"], json!([]));
    // A defect that remains is reported and never shown as a finished check.
    assert_eq!(
        look(&mut open, "Title is cut off"),
        review::Verdict::Unavailable
    );
    assert_eq!(open["info"]["independent_review"], false);
    assert_eq!(open["info"]["course"]["layout_open"], true);
}

#[test]
fn an_exchange_of_every_ai_ends_without_claiming_a_review() {
    let f = Fixture::new();
    let all = json!(["CLAUDE", "CODEX", "ANTIGRAVITY"]);
    let talked = |by: &str| {
        let mut s = state();
        s["steps"] = json!([{"tool":"delegate","result":{"output":"parts"}}]);
        s["task"] = json!("세 AI가 서로 대화해서 답을 맞춰줘");
        s["delegated"] = all.clone();
        let (run, request) = (
            s["info"]["run_id"].clone(),
            crate::routing::scope::fingerprint(&s),
        );
        s["exchanged"] = json!({"run":run,"request":request,"by":all});
        s["info"]["course"] =
            json!({"run":run,"request":request,"mode":"review","by":by,"asked":false});
        s
    };
    let audit = |s: &mut Value, files: &Files| {
        review::audit(&f.0, s, "42", files, &inspect::Inspection::default())
    };
    let none = Files::new();
    let mut s = talked("ai");
    assert_eq!(audit(&mut s, &none), review::Verdict::Solo);
    assert_eq!(s["info"]["review_mode"], "peers");
    assert!(s["info"]["independent_review"].is_null());

    // Everything else still says that the review is missing, and names the reason.
    let mut cases = vec![talked("user"), talked("rule")];
    cases.extend((0..10).map(|_| talked("ai")));
    cases[2]["exchanged"]["by"] = json!(["CLAUDE", "CODEX"]);
    cases[3]["exchanged"]["run"] = json!("dev-20000101-000000-000000");
    cases[4]["exchanged"]["request"] = json!("before the user added something");
    // The user asked in words that only the author understood, or the author did not say.
    cases[5]["info"]["course"]["asked"] = json!(true);
    cases[6]["info"]["course"]["asked"] = Value::Null;
    // What happened after the exchange, although the author had already chosen a review.
    let mut later = |i: usize, step: Value| {
        cases[i]["steps"].as_array_mut().unwrap().push(step);
    };
    later(7, json!({"tool":"mcp","result":{"output":"sent"}}));
    later(
        8,
        json!({"tool":"github","request":{"method":"POST"},"result":{"exit":0}}),
    );
    for _ in 0..3 {
        later(9, json!({"tool":"shell","result":{"exit":1}}));
    }
    cases[10]["repair"] = json!(true);
    crate::routing::course::hear(
        &mut cases[11],
        &json!({"tool":"finish","needs_review":true}),
    );
    for mut s in cases {
        assert_eq!(audit(&mut s, &none), review::Verdict::Unavailable);
        assert_eq!(s["info"]["review_stop"], "unavailable");
        assert_eq!(s["info"]["independent_review"], false);
    }
    let files = Files::from([("a.txt".into(), b"42".to_vec())]);
    assert_eq!(
        audit(&mut talked("ai"), &files),
        review::Verdict::Unavailable
    );
}

#[test]
fn word_tables_are_measured_in_the_file() {
    let docx = |table: &str| {
        let body = format!(
            r#"<w:document xmlns:w="w"><w:body>{table}<w:sectPr><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:left="1304" w:right="1304"/></w:sectPr></w:body></w:document>"#
        );
        zip_fixture(&[
            ("[Content_Types].xml", b"<Types/>"),
            ("_rels/.rels", b"<Relationships/>"),
            ("word/document.xml", body.as_bytes()),
        ])
    };
    let table = |width: &str| {
        format!(
            r#"<w:tbl><w:tblPr>{width}</w:tblPr><w:tblGrid><w:gridCol w:w="2000"/><w:gridCol w:w="6000"/></w:tblGrid><w:tr><w:tc><w:p><w:r><w:t>a</w:t></w:r></w:p></w:tc></w:tr></w:tbl>"#
        )
    };
    let note = |table: &str| archive::validate(&docx(table), "docx", false).unwrap();
    for (width, percent) in [
        (r#"<w:tblW w:w="9298" w:type="dxa"/>"#, 100),
        (r#"<w:tblW w:w="2500" w:type="pct"/>"#, 50),
        (r#"<w:tblW w:w="0" w:type="auto"/>"#, 86),
        ("", 86),
    ] {
        let found = note(&table(width));
        let line = format!(
            "{}: table 1 is {percent}% of the text area, columns 25/75%",
            archive::TABLES
        );
        assert!(found.contains(&line), "{found}");
    }
    assert!(!note("<w:p/>").contains(archive::TABLES));

    let full = r#"<w:tblW w:w="5000" w:type="pct"/>"#;
    let whole = "table 1 is 100% of the text area";
    // The width from before a tracked change does not count.
    let old =
        r#"<w:tblPrChange><w:tblPr><w:tblW w:w="1000" w:type="dxa"/></w:tblPr></w:tblPrChange>"#;
    assert!(note(&table(&format!("{full}{old}"))).contains(whole));
    assert!(note(&table(r#"<w:tblW w:w="50%" w:type="pct"/>"#)).contains("table 1 is 50%"));
    // A table in a cell neither replaces the outer one nor is compared with the page.
    let nested = table(full).replace(
        "<w:p>",
        &format!("{}<w:p>", table(r#"<w:tblW w:w="900" w:type="dxa"/>"#)),
    );
    let found = note(&format!(
        "{nested}{}",
        table(r#"<w:tblW w:w="2500" w:type="pct"/>"#)
    ));
    assert!(
        found.contains(whole) && found.contains("table 2 is 50%") && !found.contains("table 3"),
        "{found}"
    );
    // Sections with another width leave open which one applies.
    let wide = r#"<w:p><w:pPr><w:sectPr><w:pgSz w:w="16838" w:h="11906"/><w:pgMar w:left="1304" w:right="1304"/></w:sectPr></w:pPr></w:p>"#;
    assert!(!note(&format!("{wide}{}", table(full))).contains(archive::TABLES));
    // In several text columns a table has less room than the page.
    let columns = r#"<w:p><w:pPr><w:sectPr><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:left="1304" w:right="1304"/><w:cols w:num="NUM"/></w:sectPr></w:pPr></w:p>"#;
    for (num, measured) in [("1", true), ("2", false)] {
        let found = note(&format!("{}{}", columns.replace("NUM", num), table(full)));
        assert_eq!(found.contains(whole), measured, "{num}: {found}");
    }
    // Absurd numbers must not overflow.
    let huge = table(r#"<w:tblW w:w="9223372036854775807" w:type="dxa"/>"#)
        .replace("6000", "9223372036854775807");
    assert!(note(&huge).contains(archive::TABLES));
}

#[test]
fn recovers_an_already_committed_result_from_its_checkpoint_intent() {
    let f = Fixture::new();
    let mut finished = state();
    std::fs::write(f.work("report.txt"), b"result").unwrap();
    finish(
        &f.0,
        &mut finished,
        &json!({"summary":"Answer","files":["report.txt"]}),
    )
    .unwrap();
    let mut pending = state();
    pending["output_commit"] = json!({"changes":finished["info"]["changes"],"status":finished["info"]["status"],
        "report_sha":sha(finished["info"]["agent_summary"].as_str().unwrap().as_bytes())});
    assert!(recover(&f.0, &mut pending).unwrap());
    assert_eq!(pending["info"], finished["info"]);
    assert_eq!(pending["finished"], true);
}

#[test]
fn partial_pipeline_report_does_not_occupy_final_result_path() {
    let f = Fixture::new();
    let mut s = state();
    s["kind"] = json!("run");
    s["info"]["mode"] = json!("run");
    s["info"]["status"] = json!("paused_quota");
    s["finished"] = json!(false);
    let sources = Files::from([("sample.md".into(), b"# Candidate\n".to_vec())]);
    publish(&f.0, &mut s, "Waiting", &sources, &Files::new()).unwrap();
    assert!(!f.results("run.json").exists());
    let root = f.0.ancestors().nth(3).unwrap().join("LidRelay-Results");
    let published = std::fs::read_dir(&root)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    assert!(published
        .file_name()
        .unwrap()
        .to_str()
        .unwrap()
        .contains("-paused_quota-"));
    assert!(!published.join("changes").exists());
    assert!(std::fs::read_to_string(published.join("report.md"))
        .unwrap()
        .contains("resume"));
    s["finished"] = json!(true);
    s["info"]["status"] = json!("review_required");
    publish(&f.0, &mut s, "Complete", &sources, &Files::new()).unwrap();
    assert!(f.results("changes/sample.md").exists());
}

#[test]
fn missing_page_and_file_requests_cannot_bypass_review() {
    let mut s = json!({"automatic":true,"info":{"references":{"ids":["R1"],"visuals":[["V1","R1"],["V2","R1"]]}},"observed_visuals":["V1"]});
    assert!(!can_answer(&s, true));
    s["observed_visuals"] = json!(["V1", "V2"]);
    assert!(!direct(&s));
    assert!(can_answer(&s, true));
    s["deliverables"] = json!({"formats":["pdf"]});
    assert!(!can_answer(&s, true));
}

#[test]
fn unavailable_review_keeps_machine_readable_answers_intact() {
    for (task, body) in [
        ("Ask a second AI. Return only JSON.", r#"{"id":1}"#),
        ("Only one Python code block.", "```python\nx=1\n```"),
    ] {
        let f = Fixture::new();
        let mut s = state();
        s["steps"] = json!([]);
        s["automatic"] = json!(true);
        s["task"] = json!(task);
        reply(
            "CODEX",
            json!({"review_ok":true,"remaining":[],"checks":[]}),
        );
        answer(&f.0, &mut s, body).unwrap();
        assert_eq!(s["info"]["status"], "review_incomplete");
        assert_eq!(s["info"]["agent_summary"], body);
    }
}

#[test]
fn negated_and_unrelated_counts_do_not_create_deliverables() {
    for (task, expected) in [
        ("PDF로 변환하지 말고 요약만 해줘", json!({})),
        (
            "보고서를 PDF로 만들어줘. 의견은 두 개로 정리해줘",
            json!({"formats":["pdf"],"count":1}),
        ),
        (
            "보고서를 PDF 두 개로 만들어줘",
            json!({"formats":["pdf"],"count":2}),
        ),
    ] {
        assert_eq!(requirements(task).unwrap(), expected, "{task}");
    }
}

#[test]
fn closing_after_tools_preserves_text_without_certifying_review_or_files() {
    let f = Fixture::new();
    let mut s = state();
    s["automatic"] = json!(true);
    s["info"]["review_fixes"] = json!(["missing citation"]);
    s["info"]["review_stop"] = json!("limit");
    s["info"]["error"] = json!("old error");
    s["steps"] = json!([{"tool":"web","result":{"exit":0}},{"tool":"shell","result":{"exit":0}},{"tool":"finish","error":"review"}]);
    let body = "조사".repeat(17309);
    assert!(answer(&f.0, &mut s, &body).is_err());
    recover_text(&f.0, &mut s, &body, true).unwrap();
    assert_eq!(s["info"]["agent_summary"], body);
    assert_eq!(s["info"]["status"], "review_incomplete");
    assert_eq!(s["info"]["delivery"], "partial");
    assert_eq!(s["info"]["independent_review"], false);
    assert_eq!(s["info"]["review_fixes"][0], "missing citation");
    assert!(s["info"]["error"].is_null());
    assert_eq!(s["finished"], true);
    assert!(recover_text(&f.0, &mut s, "replacement", false).is_err());
}

#[test]
fn closing_does_not_supersede_pending_actions_or_files() {
    let f = Fixture::new();
    for key in [
        "pending",
        "inflight",
        "active_command",
        "checked_draft",
        "output_commit",
    ] {
        let mut s = state();
        s[key] = json!({"id":"open"});
        assert!(recover_text(&f.0, &mut s, "ignored", false).is_err());
        assert!(s["finished"].is_null());
    }
}

#[test]
fn long_answer_survives_recovery() {
    let f = Fixture::new();
    let mut s = state();
    s["automatic"] = json!(true);
    let body = "검토".repeat(26000) + "END";
    recover_text(&f.0, &mut s, &body, true).unwrap();
    assert_eq!(
        s["info"]["agent_summary"].as_str().unwrap().chars().count(),
        body.chars().count()
    );
}

#[test]
fn answer_limit_marks_only_real_truncation() {
    let exact = "한".repeat(crate::ANSWER_LIMIT);
    assert!(summary(&exact).unwrap() == exact);
    let over = summary(&(exact + "😀")).unwrap();
    assert_eq!(over.chars().count(), crate::ANSWER_LIMIT);
    assert!(over.ends_with("앞부분만 포함됩니다.]"));
    assert!(summary(&over).unwrap() == over);
}

#[test]
fn completion_requires_actual_delivery() {
    for turn in [
        "apk 빌드 진행해줘",
        "Create two separate PDF files",
        "PDF로 만들어줘",
        "Build the APK",
    ] {
        let mut s = json!({"turn_text":turn,"approved":true,"info":{"final_action":"accept"}});
        let mut changes = Files::new();
        changes.insert("app-debug.apk".into(), b"not an apk".to_vec());
        delivery_gate(&mut s, "done", &changes, &Files::new());
        assert_eq!(s["info"]["status"], "tests_failed", "{turn}");
        assert_eq!(s["approved"], false);
    }
    for turn in [
        "APK 빌드 실패 이유 설명",
        "How do I build an APK?",
        "What is a PDF?",
    ] {
        let mut s = json!({"turn_text":turn,"info":{"status":"agent_done"}});
        delivery_gate(&mut s, "Explanation", &Files::new(), &Files::new());
        assert_eq!(s["info"]["status"], "agent_done");
    }
    let mut s = json!({"turn_text":"test","info":{"verification":"failed: tests"}});
    delivery_gate(&mut s, "done", &Files::new(), &Files::new());
    assert_eq!(s["info"]["final_action"], "needs_user");
}

#[test]
fn multiple_files_and_build_plus_explanation() {
    for (turn, name) in [
        ("Create two separate DOCX files", "one.docx"),
        ("Create 2 separate XLSX files", "one.xlsx"),
        ("Build the APK and explain how to install it", "app.kt"),
    ] {
        let mut s = json!({"turn_text":turn,"info":{"final_action":"accept"}});
        let files = Files::from([(name.to_owned(), vec![1])]);
        delivery_gate(&mut s, "done", &files, &Files::new());
        assert_eq!(s["info"]["status"], "tests_failed", "{turn}");
    }
}

#[test]
fn published_apk_is_recovered_only_when_unchanged() {
    let f = Fixture::new();
    let bytes = b"PK\x03\x04fixture";
    let mut s = json!({"finished":true,"approved":true,"kind":"run","info":{"run_id":"dev-20000101-000000-abcdef","approved":true,"status":"agent_done","mode":"run","android_sha":sha(bytes)}});
    let artifacts = Files::from([("app-debug.apk".to_string(), bytes.to_vec())]);
    publish::commit(&f.0, &mut s, "done", &Files::new(), &artifacts).unwrap();
    let mut interrupted: Value = serde_json::from_slice(
        &std::fs::read(f.work("").parent().unwrap().join("checkpoint.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(interrupted["info"]["status"], "running");
    assert_eq!(interrupted["info"]["approved"], false);
    assert_eq!(interrupted["approved"], false);
    assert!(interrupted["info"]["artifacts"].is_null());
    let mut restored = interrupted.clone();
    assert!(recover_apk(&f.0, &mut restored).unwrap());
    assert_eq!(restored["finished"], true);
    assert_eq!(restored["info"]["status"], "agent_done");
    std::fs::write(f.results("app-debug.apk"), "changed").unwrap();
    assert!(recover_apk(&f.0, &mut interrupted).is_err());
}

#[test]
fn document_delivery_uses_download_stem_and_excludes_internal_files() {
    let mut s = json!({"kind":"document","turn_text":"엑셀 sales.xlsx로 만들어줘","info":{"requested_names":{"xlsx":"sales"},"status":"review_required"},"deliverables":{"formats":["xlsx"],"count":1,"exact":true,"names":["sales.xlsx"]}});
    let changes = Files::from([("document.json".to_owned(), vec![1])]);
    let artifacts = Files::from([("document.xlsx".to_owned(), vec![2])]);
    delivery_gate(&mut s, "done", &changes, &artifacts);
    assert_eq!(s["info"]["status"], "review_required");
    delivery_gate(&mut s, "done", &changes, &Files::new());
    assert_eq!(s["info"]["status"], "tests_failed");
}

#[test]
fn ordinary_answers_and_code_about_files_are_not_failures() {
    let judge = |kind: &str, turn: &str, body: &str, files: &Files| {
        let mut s = json!({"kind":kind,"turn_text":turn,"info":{"status":"agent_done"}});
        delivery_gate(&mut s, body, files, &Files::new());
        s["info"]["status"] == "agent_done"
    };
    let none = Files::new();
    for (turn, body) in [
        (
            "맥에서 이 파일을 바로 실행할 수 있어?",
            "윈도우용 파일은 맥에서 바로 실행할 수 없습니다.",
        ),
        (
            "왜 저장이 안 될까?",
            "디스크가 가득 차면 파일을 저장할 수 없습니다.",
        ),
        (
            "Why does my deploy fail?",
            "The server failed to build because Node is missing.",
        ),
        (
            "환불 규정 요약해줘",
            "7일이 지나면 작업을 취소할 수 없습니다.",
        ),
        (
            "예외 처리 예시를 만들어줘",
            "이 함수는 음수를 저장할 수 없습니다.",
        ),
    ] {
        assert!(judge("agent", turn, body, &none), "{turn}");
    }
    for (turn, body) in [
        (
            "이 보고서 만들어줘",
            "자료가 없어 보고서를 생성하지 못했습니다. 파일 생성에 실패했습니다.",
        ),
        (
            "테스트를 실행해줘",
            "권한이 없어 테스트를 실행하지 못했습니다.",
        ),
        ("Build the project", "I was unable to build the project."),
        ("앱을 빌드해줘", "요청하신 빌드는 할 수 없습니다."),
        ("요약해줘", " "),
    ] {
        assert!(!judge("agent", turn, body, &none), "{turn}");
    }
    let code = Files::from([("app/export.py".to_owned(), vec![1])]);
    for turn in [
        "사용자 목록을 CSV로 저장하는 기능을 추가해줘",
        "설정을 JSON으로 저장하도록 수정해줘",
        "PNG로 내보내는 버튼 만들어줘",
        "write a parser that converts to json",
    ] {
        assert!(judge("run", turn, "추가했습니다.", &code), "{turn}");
    }
    let notes = Files::from([("notes.txt".to_owned(), vec![1])]);
    assert!(!judge(
        "run",
        "결과를 CSV로 저장해줘",
        "저장했습니다.",
        &notes
    ));
    assert!(judge(
        "run",
        "버그가 있으면 수정해줘",
        "문제가 없어 바꾸지 않았습니다.",
        &none
    ));
    assert!(!judge(
        "run",
        "로그인 버그를 수정해줘",
        "수정했습니다.",
        &none
    ));
}

#[test]
fn work_that_was_not_done_is_never_called_done() {
    let judge = |kind: &str, turn: &str, body: &str, file: &str| {
        let files = Files::from([(file.to_owned(), vec![1])]);
        let files = if file.is_empty() { Files::new() } else { files };
        let mut s = json!({"kind":kind,"turn_text":turn,"info":{"status":"agent_done"}});
        delivery_gate(&mut s, body, &files, &Files::new());
        s["info"]["status"] == "agent_done"
    };
    for (turn, body) in [
        ("앱을 빌드해줘", "이 환경에서는 앱을 빌드할 수 없습니다."),
        (
            "테스트를 실행해줘",
            "권한이 없어 테스트를 실행할 수 없습니다.",
        ),
        (
            "보고서를 PDF로 만들어줘",
            "도구가 없어 파일을 생성할 수 없습니다.",
        ),
        (
            "이 보고서 만들어줘",
            "자료가 없어 보고서를 만들 수 없습니다.",
        ),
        (
            "이 스크립트 실행해줘",
            "샌드박스 제한 때문에 실행할 수 없어 결과가 없습니다.",
        ),
        ("서버를 배포해줘", "인증 정보가 없어 배포하지 못했습니다."),
        ("테스트 돌려줘", "테스트를 실행하지 못했습니다."),
        ("빌드하고 결과 알려줘", "빌드에 실패했습니다."),
        ("이 코드 실행하고 결과 알려줘", "실행하지 못했습니다."),
        ("테스트 실행 부탁해", "테스트를 실행하지 못했습니다."),
        ("보고서 작성해줘", "파일 생성에 실패했습니다."),
        (
            "보고서 써줘",
            "보고서 작업을 완료하지 못했습니다. 파일을 생성하지 못했습니다.",
        ),
        ("이미지 그려줘", "이미지를 생성하지 못했습니다."),
        ("표로 정리해줘", "요청하신 작업을 수행하지 못했습니다."),
        ("Run the tests", "The tests could not be run."),
        ("Can you run the tests?", "I could not run the tests."),
        (
            "Build the app",
            "Unable to build the app because Node is missing.",
        ),
        ("Build the app", "Failed to build the app."),
        (
            "Please run the script",
            "The script cannot be executed here.",
        ),
        ("Write a report", "I was unable to create the report."),
        ("Build the app", "I couldn’t build the app."),
        ("첨부한 PDF 요약해줘", "파일 열기에 실패했습니다."),
        (
            "이 문서 요약해줘",
            "첨부 파일이 손상되어 작업을 완료하지 못했습니다.",
        ),
        (
            "이 문서를 영어로 번역해줘",
            "파일을 열 수 없어 번역 작업을 진행하지 못했습니다.",
        ),
        ("이 문서를 영어로 번역해줘", "작업을 완료할 수 없습니다."),
        ("이 코드 설명해줘", "파일 읽기에 실패했습니다."),
        (
            "Summarize this file",
            "I was unable to complete the summary.",
        ),
        (
            "Translate this document",
            "Failed to complete the translation.",
        ),
        (
            "이 데이터 분석해줘",
            "파일을 읽을 수 없어 분석 작업을 완료하지 못했습니다.",
        ),
        (
            "빌드 실패 원인을 찾아서 해결해줘",
            "빌드에 실패했습니다. 원인을 찾지 못했습니다.",
        ),
        ("서버 상태 확인해줘", "명령 실행에 실패했습니다."),
        ("깃허브에 푸시해줘", "작업을 수행할 수 없습니다."),
        (
            "의존성을 업데이트해줘",
            "네트워크가 없어 설치할 수 없습니다.",
        ),
        (
            "의존성을 업데이트해줘",
            "네트워크가 없어 작업을 완료할 수 없습니다.",
        ),
        ("벤치마크 측정해줘", "벤치마크를 실행할 수 없습니다."),
        ("성능 측정해줘", "이 환경에서는 실행할 수 없었습니다."),
        ("슬라이드 디자인해줘", "파일을 생성할 수 없습니다."),
        ("로고 디자인해줘", "이미지 파일을 제공할 수 없습니다."),
        ("앱 실행해서 스크린샷 찍어줘", "앱을 실행할 수 없습니다."),
        (
            "데이터베이스 마이그레이션 해줘",
            "마이그레이션을 실행할 수 없습니다.",
        ),
        ("테스트해줘", "테스트는 실행하지 않았습니다."),
        ("빌드해줘", "빌드는 아직 하지 않았습니다."),
        ("빌드해", "빌드할 수 없습니다."),
        ("빌드 가능해? 되면 해줘", "빌드할 수 없습니다."),
        ("회의록 정리해서 파일로 줘", "파일을 만들지 못했습니다."),
        ("테스트 전부 돌려", "테스트를 실행할 수 없습니다."),
        ("프로젝트를 컴파일해줘", "빌드할 수 없습니다."),
        ("코드 리팩토링해줘", "작업을 수행할 수 없습니다."),
        ("압축 파일 풀어줘", "파일을 생성할 수 없습니다."),
        (
            "Check the server status",
            "I was unable to execute the command.",
        ),
        (
            "Can you deploy it?",
            "I was unable to complete the deployment.",
        ),
        ("Could you please run this?", "I failed to execute it."),
        (
            "Explain the bug and fix it",
            "I was unable to complete the fix.",
        ),
        (
            "Why does the build fail? Fix it.",
            "I was unable to build the project.",
        ),
        (
            "왜 안 되는지 보고 고쳐줘",
            "수정 작업을 완료하지 못했습니다.",
        ),
        ("원인 찾아서 해결해줘", "작업을 완료하지 못했습니다."),
        ("방법을 찾아서 적용해줘", "파일 저장에 실패했습니다."),
        (
            "이 코드 실행해줘",
            "이 코드는 이 환경에서 실행할 수 없습니다.",
        ),
        (
            "이 코드 테스트해줘",
            "코드는 의존성이 없어 테스트를 실행할 수 없습니다.",
        ),
        (
            "엑셀 형식으로 저장해줘",
            "요청 형식은 이 환경에서 저장할 수 없습니다.",
        ),
        ("실행 중인 작업 취소해줘", "작업을 취소할 수 없습니다."),
        (
            "주문 취소하고 환불 요청해줘",
            "작업 권한이 없어 환불할 수 없습니다.",
        ),
        (
            "Find out why the tests fail",
            "I was unable to execute the tests.",
        ),
        (
            "Figure out how to speed it up and apply it",
            "I was unable to complete the change.",
        ),
        (
            "Investigate why the deploy breaks",
            "The tool could not execute the command.",
        ),
        (
            "Debug why it crashes and patch it",
            "I was unable to complete the patch.",
        ),
        (
            "Show me what changed in the repo",
            "I was unable to execute git.",
        ),
        (
            "Tell me what the script prints",
            "I could not execute the script.",
        ),
        (
            "왜 안 되는지 알아봐",
            "명령을 실행할 수 없어 확인하지 못했습니다.",
        ),
        ("원인 찾아봐", "테스트 실행에 실패했습니다."),
        ("버그 원인 찾고 고쳐", "작업을 완료하지 못했습니다."),
        ("오류 원인 분석해", "파일 읽기에 실패했습니다."),
        ("원인을 파악하고 수정하세요", "작업을 완료하지 못했습니다."),
        ("왜 느린지 측정해봐", "벤치마크를 실행할 수 없습니다."),
        (
            "리팩토링해줘",
            "시간이 부족했습니다. 파일은 수정하지 않았습니다.",
        ),
        (
            "코드 정리해줘",
            "권한 문제가 있었습니다. 파일은 변경하지 않았습니다.",
        ),
        (
            "오타 잡아줘",
            "문서를 열었습니다. 파일은 수정하지 않았습니다.",
        ),
        (
            "최신 버전으로 업데이트해줘",
            "네트워크가 끊겼습니다. 파일은 변경하지 않았습니다.",
        ),
        (
            "임시 파일 정리해줘",
            "권한이 없습니다. 파일은 삭제하지 않았습니다.",
        ),
        ("테스트 한번 해볼래?", "테스트를 실행할 수 없습니다."),
        ("이거 실행해볼래?", "샌드박스라 실행할 수 없습니다."),
        (
            "빌드 좀 해볼 수 있나?",
            "빌드 도구가 없어 실행할 수 없습니다.",
        ),
        ("파일 10개 변환해줘", "파일 10개 중 10개가 실패했습니다."),
        ("Can we run the tests?", "Unable to execute the tests."),
        ("이 PDF 요약해줘", "파일을 저장하지 않았습니다."),
        ("왜 앱이 이렇게 느려?", "작업을 완료하지 못했습니다."),
        (
            "왜 로그인이 안 돼?",
            "로그 파일을 읽지 못해 작업을 진행하지 못했습니다.",
        ),
        ("왜 테스트가 깨져?", "테스트를 실행하지 못했습니다."),
        (
            "왜 빌드가 안 돼?",
            "네트워크가 막혀 빌드를 실행하지 못했습니다.",
        ),
        (
            "이 저장소 어떻게 돌아가?",
            "저장소 파일을 열지 못해 작업을 수행하지 못했습니다.",
        ),
        ("이 버그 고칠 수 있어?", "파일을 수정하지 못했습니다."),
        ("이 버그 고칠 수 있어?", "작업을 완료하지 못했습니다."),
        (
            "이 파일 요약 가능해?",
            "파일을 읽지 못해 작업을 완료하지 못했습니다.",
        ),
        ("엑셀로 변환 가능해?", "파일 변환에 실패했습니다."),
        ("PDF로 저장할 수 있어?", "파일 저장에 실패했습니다."),
        (
            "이 영상 자막 뽑을 수 있어?",
            "파일을 열지 못해 작업을 수행하지 못했습니다.",
        ),
        ("테스트 돌릴 수 있어?", "테스트 실행에 실패했습니다."),
        ("이 코드 실행 가능한가요?", "의존성 설치에 실패했습니다."),
        ("서버에 배포할 수 있어?", "배포에 실패했습니다."),
        ("이거 자동화할 수 있을까?", "작업을 완료하지 못했습니다."),
        (
            "Why do the tests fail?",
            "The tests could not be executed because npm is missing.",
        ),
        (
            "How does this repo work?",
            "I'm unable to complete this request.",
        ),
        ("Why is the build red?", "We were unable to run the build."),
        (
            "How do I speed this up?",
            "Unable to complete the analysis.",
        ),
        (
            "테스트 전부 통과하게 만들어줘",
            "테스트 20개 중 3개가 실패했습니다.",
        ),
        ("깨진 테스트 고쳐줘", "테스트 20개 중 3개가 실패했습니다."),
        (
            "스크립트 실행해서 오래된 로그 삭제해줘",
            "스크립트를 실행했습니다. 파일은 삭제하지 않았습니다.",
        ),
        (
            "포맷터 실행해서 코드 수정해줘",
            "실행했습니다. 파일은 수정하지 않았습니다.",
        ),
        (
            "이 함수 설명하고 실행해줘",
            "이 함수는 이 환경에서 실행할 수 없습니다.",
        ),
        (
            "예시 함수 실행해줘",
            "이 함수는 이 환경에서 실행할 수 없습니다.",
        ),
        (
            "회의록 요약해줘",
            "파일을 읽지 못해 작업을 완료하지 못했습니다.",
        ),
        ("서버 상태 확인해줘", "명령을 실행할 수 없습니다."),
        ("번역해줘", "파일을 저장하지 못했습니다."),
        (
            "의존성 업데이트 가능하면 해줘",
            "설치하지 못했습니다. 작업을 완료하지 못했습니다.",
        ),
        ("Can you fix it?", "I was unable to complete the fix."),
        ("Check the deploy", "It failed to complete."),
        ("Summarize this file", "I could not create the summary."),
        (
            "Run the migration",
            "The migration could not be executed. We were unable to execute it.",
        ),
        ("이 파일 요약 가능해?", "작업을 완료하지 못했습니다."),
        (
            "테스트 스크립트 수정해줘",
            "테스트 20개 중 3개가 실패했습니다.",
        ),
        ("보고서 만들어줘", "파일 20개 중 3개 생성에 실패했습니다."),
        (
            "보고서 만들어줘",
            "스크립트를 실행했습니다. 파일은 변경하지 않았습니다.",
        ),
        ("코드 만들어줘", "이 함수는 이 환경에서 실행할 수 없습니다."),
        (
            "번역해줘",
            "문제가 생기면 작업을 취소할 수 없습니다. 작업을 완료하지 못했습니다.",
        ),
        (
            "예약 규정 요약하고 취소해줘",
            "7일이 지나면 작업을 취소할 수 없습니다.",
        ),
        (
            "결제 작업 처리해줘",
            "7일이 지나면 작업을 취소할 수 없습니다.",
        ),
    ] {
        assert!(!judge("agent", turn, body, ""), "{turn} / {body}");
    }
    for (turn, body, file) in [
        (
            "매출을 계산해서 결과를 result.csv로 저장해줘",
            "저장했습니다.",
            "calc.py",
        ),
        (
            "매출 분석해서 결과를 엑셀 파일로 만들어줘",
            "만들었습니다.",
            "calc.py",
        ),
        ("이 자료로 PPT 3개 만들어줘", "만들었습니다.", "calc.py"),
        ("소개 자료를 PDF로 만들어줘", "만들었습니다.", "index.html"),
        (
            "report.md 와 result.csv 만들어줘",
            "만들었습니다.",
            "notes.md",
        ),
        (
            "utils.py와 README.md를 만들어줘",
            "만들었습니다.",
            "calc.py",
        ),
        ("export the results to results.json", "done", "calc.py"),
        ("필요한 부분에 로그인 기능을 구현해줘", "구현했습니다.", ""),
        (
            "로그인을 구현해줘. 토큰이 있으면 재사용하게 해줘",
            "구현했습니다.",
            "",
        ),
        ("Fix the crash if there is no network", "Fixed.", ""),
        (
            "CSV로 저장하는 기능을 추가하고 결과를 report.xlsx로 저장해줘",
            "완료",
            "calc.py",
        ),
        (
            "Write a script and export the results to results.json",
            "done",
            "calc.py",
        ),
        (
            "로그인을 구현해줘. 버그가 있으면 고쳐줘",
            "구현했습니다.",
            "",
        ),
        ("Create report.pdf plus a script", "done", "calc.py"),
        ("Create results.csv with a script", "done", "calc.py"),
        (
            "Write a script, run it, save results.csv",
            "done",
            "calc.py",
        ),
        (
            "Create a PDF report using the export script",
            "done",
            "calc.py",
        ),
        (
            "에러가 있으면 알림을 띄우도록 수정해줘",
            "완료했습니다.",
            "",
        ),
        ("오류가 나오면 다시 시도하게 수정해줘", "완료했습니다.", ""),
        ("문제가 있으면 로그를 남기게 수정해줘", "완료했습니다.", ""),
        ("필요하면 로그인하도록 수정해줘", "완료했습니다.", ""),
        (
            "로그인 오류를 수정해줘. 문제가 있으면 알려줘",
            "완료했습니다.",
            "",
        ),
        (
            "Fix the crash. If there are errors, tell me",
            "완료했습니다.",
            "",
        ),
        (
            "Fix the login if there is an error in it",
            "완료했습니다.",
            "",
        ),
        ("필요한 경우만 저장하게 수정해줘", "완료했습니다.", ""),
        (
            "오류가 있으면 빨간색으로 보이게 고쳐줘. 버튼도 추가해줘",
            "완료했습니다.",
            "",
        ),
        (
            "Run the script to create results.csv",
            "완료했습니다.",
            "calc.py",
        ),
        (
            "Use the script to generate report.pdf",
            "완료했습니다.",
            "calc.py",
        ),
        (
            "그래프를 PNG로 저장 후 스크립트 정리해줘",
            "완료했습니다.",
            "calc.py",
        ),
        (
            "Run the export command for May and give me a PDF",
            "완료했습니다.",
            "calc.py",
        ),
        (
            "Write a script to create report.pdf and run it",
            "done",
            "calc.py",
        ),
        (
            "Clean the script for March and save results.csv",
            "done",
            "calc.py",
        ),
    ] {
        assert!(!judge("run", turn, body, file), "{turn} / {file}");
    }
    for (turn, body) in [
        (
            "테스트를 실행해줘",
            "테스트 12개를 실행했고 2개가 실패했습니다.",
        ),
        (
            "명령을 실행해줘",
            "실행했습니다. 파일은 변경하지 않았습니다.",
        ),
        (
            "Run the health check",
            "All services are healthy. I cannot create alerts, but none are needed.",
        ),
        ("왜 빌드가 실패했어?", "의존성이 없어 빌드에 실패했습니다."),
        (
            "왜 저장이 안 돼?",
            "권한이 없으면 파일을 저장할 수 없습니다.",
        ),
        (
            "맥에서 exe 실행돼?",
            "맥에서는 exe 파일을 바로 실행할 수 없습니다.",
        ),
        (
            "윈도우 프로그램을 맥에서 쓸 수 있나요?",
            "바로 실행할 수 없습니다.",
        ),
        ("왜 CI가 깨졌어?", "Node가 없어 빌드에 실패했습니다."),
        (
            "환불 규정 요약해줘",
            "7일이 지나면 작업을 취소할 수 없습니다.",
        ),
        ("이 함수 설명해줘", "이 함수는 음수를 저장할 수 없습니다."),
        ("테스트 돌려줘", "20개 중 1개가 실패했습니다."),
        (
            "Why does my build fail?",
            "npm failed to build because Node is missing.",
        ),
        (
            "Is it possible to run this offline?",
            "It cannot be run offline.",
        ),
        (
            "맥에서 이 파일을 실행할 수 있어?",
            "실행할 수 없습니다. 윈도우 전용 파일입니다.",
        ),
        ("왜 못 여는 거야?", "형식이 달라 파일을 실행할 수 없습니다."),
        (
            "아이폰에서 APK 설치돼?",
            "아이폰에서는 APK 파일을 설치할 수 없습니다.",
        ),
        (
            "엑셀 없이 xlsx 만들 수 있어?",
            "엑셀 없이도 파일을 만들 수 있습니다. 매크로는 실행할 수 없습니다.",
        ),
        (
            "Why does Docker fail?",
            "The daemon failed to create a socket.",
        ),
        (
            "How does git revert work?",
            "It cannot run on a dirty tree.",
        ),
        (
            "어떻게 하면 용량을 줄여?",
            "원본 파일은 압축하지 않았을 때 큽니다. 무손실로 저장할 수 없는 형식도 있습니다.",
        ),
        ("테스트 실행해줘", "50개 중 2개가 실패했습니다."),
        (
            "이 클래스 설명해줘",
            "이 클래스는 파일을 저장할 수 없습니다.",
        ),
        (
            "린트 실행해줘",
            "린트를 실행했습니다. 파일은 수정하지 않았습니다.",
        ),
        (
            "구독 약관 요약해줘",
            "결제 후 7일이 지나면 작업을 취소할 수 없습니다.",
        ),
        (
            "파이썬 GIL이 뭐야?",
            "한 번에 여러 스레드를 실행할 수 없게 하는 잠금입니다.",
        ),
        (
            "리눅스와 맥 차이는?",
            "맥에서는 ELF 파일을 실행할 수 없습니다.",
        ),
        ("상태 알려줘", "배포 3건이 실패했습니다."),
    ] {
        assert!(judge("agent", turn, body, ""), "{turn}");
    }
    for (turn, body, file) in [
        (
            "사용자 목록에 CSV 다운로드 버튼을 추가해줘",
            "추가했습니다.",
            "app.tsx",
        ),
        (
            "config.json을 읽는 함수를 만들어줘",
            "만들었습니다.",
            "config.py",
        ),
        ("인터랙티브 차트를 추가해줘", "추가했습니다.", "chart.tsx"),
        ("If there are any bugs, fix them", "No bugs found.", ""),
        ("오류가 있으면 고쳐주세요", "오류가 없습니다.", ""),
        ("버그가 있으면 수정해줘", "문제가 없습니다.", ""),
        ("필요하면 고쳐줘", "문제가 없습니다.", ""),
        ("Fix any bugs", "문제가 없습니다.", ""),
        ("문제 있으면 해결해줘", "문제가 없습니다.", ""),
        (
            "코드 보고 틀린 부분 있으면 수정해줘",
            "문제가 없습니다.",
            "",
        ),
        (
            "사용자 목록을 CSV로 저장하는 기능을 추가해줘",
            "완료했습니다.",
            "a.py",
        ),
        (
            "설정을 JSON으로 저장하도록 수정해줘",
            "완료했습니다.",
            "a.py",
        ),
        ("PNG로 내보내는 버튼 만들어줘", "완료했습니다.", "a.py"),
        ("엑셀 업로드 기능을 추가해줘", "완료했습니다.", "a.py"),
        (
            "CSV와 JSON으로 저장하는 기능을 추가해줘",
            "완료했습니다.",
            "a.py",
        ),
        ("이미지 업로드 버튼을 추가해줘", "완료했습니다.", "a.tsx"),
        ("Add CSV export", "완료했습니다.", "a.py"),
        ("Fix the PDF parser", "완료했습니다.", "a.py"),
        ("package.json 읽는 코드 수정해줘", "완료했습니다.", "a.js"),
        (
            "write a parser that converts to json",
            "완료했습니다.",
            "a.py",
        ),
        ("CSV 파싱 오류를 수정해줘", "완료했습니다.", "a.py"),
        (
            "Add a function that saves the list as CSV",
            "완료했습니다.",
            "a.py",
        ),
        ("Add a button to download a PDF", "완료했습니다.", "a.tsx"),
        ("PDF 뷰어 화면을 구현해줘", "완료했습니다.", "A.swift"),
    ] {
        assert!(judge("run", turn, body, file), "{turn}");
    }
}

#[test]
fn nothing_that_17_5_0_caught_is_missed() {
    // The rule of 17.5.0. New exemptions need a sentence of their own above, not a hole here.
    let old = re(
        r"(?i)(?:파일|결과물|빌드|실행|테스트|구현|작업|생성|저장|제공|생성하|수행).{0,24}(?:하지 못했|할 수 없었|하지 않았|할 수 없|실패했)|\b(?:could not|unable to|failed to) (?:build|produce|create|execute|complete|deliver)\b",
    );
    let turns = [
        "앱을 빌드해줘",
        "이 문서 요약해줘",
        "로그 분석해줘",
        "환경 세팅해줘",
        "이거 고쳐",
        "코드 리뷰 부탁",
        "서버 켜줘",
        "표 정리",
        "데이터 옮겨줘",
        "이 코드 설명해줘",
        "영어로 번역해줘",
        "왜 안 되는지 찾아서 고쳐줘",
        "백업 만들어줘",
        "크롤링해서 정리해줘",
        "도커 이미지 올려줘",
        "깃 충돌 해결해줘",
        "Clean up the repo",
        "Set up the environment",
        "Refactor this",
        "Look into the logs",
        "Could you check it?",
        "Migrate the database",
        "빌드 되는지 확인해줘",
        "실행해 볼 수 있어? 해줘",
        "이 코드 실행해줘",
        "이 함수 테스트해줘",
        "원인 찾아봐",
        "왜 느린지 알아봐",
        "이거 실행해볼래?",
        "코드 정리해줘",
        "파일 10개 변환해줘",
        "Find out why it fails",
        "Show me how it works",
        "예시 코드 실행해줘",
        "왜 이렇게 느려?",
        "이 버그 고칠 수 있어?",
        "이 파일 요약 가능해?",
        "How does this work?",
        "깨진 테스트 고쳐줘",
    ];
    let bodies = [
        "빌드를 완료하지 못했습니다.",
        "파일을 찾지 못해 작업을 진행하지 못했습니다.",
        "권한이 없어 명령을 실행할 수 없습니다.",
        "테스트 실행에 실패했습니다.",
        "파일을 읽지 못해 결과물을 제공할 수 없습니다.",
        "작업을 수행할 수 없었습니다.",
        "네트워크 오류로 파일 다운로드에 실패했습니다.",
        "구현하지 못했습니다.",
        "아직 작업을 시작하지 않았습니다.",
        "파일을 저장할 수 없습니다.",
        "The tool could not execute the command.",
        "I was unable to complete this.",
        "It failed to build.",
        "We failed to produce a result.",
        "디스크가 가득 차 결과를 저장할 수 없습니다.",
        "파일을 수정하지 않았습니다.",
        "시간이 부족해 테스트를 하지 않았습니다.",
        "이 코드는 이 환경에서 실행할 수 없습니다.",
        "권한 문제가 있었습니다. 파일은 변경하지 않았습니다.",
        "파일 10개 중 10개가 실패했습니다.",
        "도구가 없어 파일을 저장할 수 없습니다.",
        "I was unable to execute the tests.",
    ];
    for t in turns {
        for b in bodies {
            let answer = t.ends_with('?')
                && re("(?i)수 없|하지 않았|실패했|failed to|could not").is_match(b)
                && !re("못했|unable|환경").is_match(b);
            assert!(
                !old.is_match(b) || answer || admits_failure(t, b),
                "{t} || {b}"
            );
        }
    }
    let names = vec!["a.py".to_owned()];
    for a in [
        "",
        "코드를 고치고 ",
        "스크립트를 만들어서 ",
        "함수 정리하고 ",
        "분석 프로그램을 작성한 뒤 ",
        "버튼 색을 바꾸고, ",
    ] {
        for o in [
            "결과를 CSV로",
            "매출을 엑셀 파일로",
            "보고서를 PDF로",
            "README.md를",
            "result.json 파일을",
            "표를 xlsx로",
            "그래프를 png로",
            "발표 자료를 PPT로",
        ] {
            for v in [
                "저장해줘",
                "만들어줘",
                "작성해줘",
                "출력해주세요",
                "만들어서 줘",
                "저장하고 코드도 정리해줘",
                "만들어 주고 함수 설명도 달아줘",
            ] {
                let t = format!("{a}{o} {v}");
                let fails =
                    |r: Result<Value>| r.and_then(|q| validate_requirements(&q, &names)).is_err();
                assert!(
                    !fails(requirements(&t)) || fails(deliverables::besides_program(&t)),
                    "{t}"
                );
            }
        }
    }
    for a in [
        "",
        "Fix the parser and ",
        "Write a script and ",
        "Write a script, then ",
        "Update the export function. ",
        "Using the script, ",
    ] {
        for v in ["save", "create", "export", "generate", "write"] {
            for o in [
                "results.csv",
                "a PDF report",
                "the data to out.json",
                "report.pdf with charts",
                "a CSV and a script",
                "an Excel file from the parser output",
                "results.csv using the export script",
            ] {
                let t = format!("{a}{v} {o}");
                let fails =
                    |r: Result<Value>| r.and_then(|q| validate_requirements(&q, &names)).is_err();
                assert!(
                    !fails(requirements(&t)) || fails(deliverables::besides_program(&t)),
                    "{t}"
                );
            }
        }
    }
}

#[test]
fn a_condition_inside_a_feature_does_not_excuse_missing_code() {
    for cause in [
        "버그가 있으면",
        "오류가 있으면",
        "문제가 있다면",
        "필요하면",
        "필요한 경우",
    ] {
        for feature in [
            "알림을 띄우도록",
            "다시 시도하게",
            "로그를 남기는 기능을",
            "사용자에게 물어보게",
            "메시지를",
        ] {
            for verb in ["수정해줘", "추가해줘", "구현해주세요", "개발해줘"] {
                assert!(
                    changes_code(&format!("{cause} {feature} {verb}")),
                    "{cause} {feature} {verb}"
                );
            }
        }
        assert!(!changes_code(&format!("{cause} 수정해줘")), "{cause}");
        assert!(
            changes_code(&format!("로그인을 구현해줘. {cause} 수정해줘")),
            "{cause}"
        );
    }
}

#[test]
fn the_gate_keeps_the_reason_of_a_failed_check() {
    let mut s = json!({"kind":"run","turn_text":"수정해줘","info":{"verification":"failed: unittest exit 1"}});
    let code = Files::from([("a.py".to_owned(), vec![1])]);
    delivery_gate(&mut s, "done", &code, &Files::new());
    assert_eq!(s["info"]["status"], "tests_failed");
    assert_eq!(s["info"]["verification"], "failed: unittest exit 1");
}

#[test]
fn a_format_asked_for_without_a_making_word_is_required() {
    for (turn, formats) in [
        ("회의록을 분석해서 PDF로 줘", json!(["pdf"])),
        ("PDF로 주지 말고 워드로 줘", json!(["docx"])),
        ("회의록을 워드로 정리해줘", json!(["docx"])),
        ("보고서를 PDF로 해줘", json!(["pdf"])),
        ("회의록을 워드로 써줘", json!(["docx"])),
        ("매출 표를 분석해서 엑셀로 받고 싶어", json!(["xlsx"])),
        ("회의록 요약해서 PDF 파일 하나 줘", json!(["pdf"])),
        ("이 데이터를 엑셀로 옮겨줘", json!(["xlsx"])),
        ("설문 응답을 엑셀로 정리해줘", json!(["xlsx"])),
        ("자료를 엑셀로 정리해 주세요", json!(["xlsx"])),
        ("이 내용을 CSV 파일로 보내줘", json!(["csv"])),
        ("PDF로 요리하는 법 만들어줘", json!(["pdf"])),
        ("보고서를 PDF로 번역해줘", json!(["pdf"])),
        ("결과는 PDF와 DOCX로 부탁해", json!(["pdf", "docx"])),
    ] {
        assert_eq!(requirements(turn).unwrap()["formats"], formats, "{turn}");
    }
    for turn in [
        "이 PDF로 정리해줘",
        "PDF로 해석해줘",
        "이 PDF 파일 좀 봐줘",
        "합치려면 PDF 파일 필요해?",
        "합치려면 PDF 파일 필요해요?",
        "PDF로 하면 용량이 얼마나 줄 수 있어?",
        "PDF로 저장하는 법",
        "PDF로 주신 자료를 설명해줘",
        "첨부한 엑셀로 정리해줘",
        "보고서 PDF로 요약해줘",
        "PDF로 된 자료를 검토해줘",
        "CSV로 준 데이터를 분석해줘",
    ] {
        assert_eq!(requirements(turn).unwrap(), json!({}), "{turn}");
    }
}

#[test]
fn an_attempt_that_failed_is_not_an_answer() {
    for (turn, summary) in [
        ("테스트 돌릴 수 있어?", "테스트를 실행할 수 없었습니다."),
        (
            "왜 안 되는지 보고 고쳐줄 수 있어?",
            "작업을 완료할 수 없습니다.",
        ),
        (
            "테스트 실행하고 실패한 것 살려줘",
            "테스트 12개 중 2개가 실패했습니다.",
        ),
        ("요약해줘", "테스트 12개 중 2개가 실패했습니다."),
        ("앱 고쳐줘", "작업을 끝내지 못했습니다."),
    ] {
        assert!(admits_failure(turn, summary), "{turn} || {summary}");
    }
    for (turn, summary) in [
        (
            "맥에서 이 파일을 실행할 수 있어?",
            "맥에서는 이 파일을 실행할 수 없습니다.",
        ),
        ("테스트 실행해줘", "테스트 12개 중 2개가 실패했습니다."),
    ] {
        assert!(!admits_failure(turn, summary), "{turn} || {summary}");
    }
    assert_eq!(
        deliverables::besides_program("Add support for export to CSV and write the tests").unwrap(),
        json!({})
    );
}

#[test]
fn everyday_and_unusual_wishes_for_a_file_are_read() {
    for (request, formats) in [
        ("PDF가 필요해", vec!["pdf"]),
        ("결과는 PDF면 돼", vec!["pdf"]),
        ("PDF로 떨궈줘", vec!["pdf"]),
        ("회의록 정리해서 PDF로", vec!["pdf"]),
        ("이번 분기 실적 PDF 한 부 부탁", vec!["pdf"]),
        ("엑셀로 볼 수 있게 해줘", vec!["xlsx"]),
        ("이 데이터 엑셀에 넣어줘", vec!["xlsx"]),
        ("피피티 5장짜리 필요해", vec!["pptx"]),
        ("PPT 만들고 PDF로도 줘", vec!["pptx", "pdf"]),
        ("PDF랑 엑셀 둘 다 줘", vec!["pdf", "xlsx"]),
        ("워드파일로 주시면 됩니다", vec!["docx"]),
        ("왜 매출이 줄었는지 PDF로 정리해줘", vec!["pdf"]),
        ("운동하는 방법을 PDF로 정리해줘", vec!["pdf"]),
        ("PDF로 저장한 뒤 보내줘", vec!["pdf"]),
        ("I need this as a PDF", vec!["pdf"]),
        ("Can I get a PDF of the summary?", vec!["pdf"]),
        ("Give me this in PDF format", vec!["pdf"]),
        ("Write a guide on how to bake bread as a PDF", vec!["pdf"]),
        ("PDF가 뭐야?", vec![]),
        ("PDF로 저장이 안 되는데 왜 그래?", vec![]),
        ("엑셀로 저장하는 법 설명해줘", vec![]),
        ("어제 PDF로 저장한 보고서 내용 요약해줘", vec![]),
        ("엑셀 말고 표로 답해줘", vec![]),
        ("PDF 필요 없어", vec![]),
        ("PDF로 만들지 말고 그냥 말해줘", vec![]),
        ("CSV와 JSON 중 뭐가 나아?", vec![]),
        ("이 PDF에서 핵심만 뽑아줘", vec![]),
        ("How do I create a PDF in Word?", vec![]),
        ("Explain how to export a CSV from Excel", vec![]),
        ("Is it better to save as PNG or JPG?", vec![]),
        ("No PDF please, just tell me here", vec![]),
        ("Summarize the attached PDF", vec![]),
    ] {
        let found = requirements(request).unwrap();
        let found: Vec<_> = rows(&found["formats"])
            .iter()
            .filter_map(Value::as_str)
            .collect();
        assert_eq!(found, formats, "{request}");
    }
}

#[test]
fn partial_waiver_keeps_other_formats_and_needs_a_reviewer() {
    use crate::routing::wanted;
    let f = Fixture::new();
    let mut s = state();
    s["task"] = json!("PDF와 엑셀로 만들어줘. Word version please.");
    s["deliverables"] = json!({"formats":["pdf","xlsx"],"count":2});
    wanted::hear(&mut s, &json!({"wanted_files":{"formats":["pdf","docx"]}}));
    assert_eq!(wanted::dropped(&s).unwrap()["dropped"], json!(["xlsx"]));
    assert_eq!(s["deliverables"]["formats"], json!(["pdf", "docx"]));
    let mut partial = s.clone();
    delivery_gate(
        &mut partial,
        "done",
        &Files::from([("a.docx".into(), vec![1])]),
        &Files::new(),
    );
    assert_eq!(partial["info"]["final_action"], "needs_user");
    for verdict in [review::Verdict::Unavailable, review::Verdict::Solo] {
        let mut run = s.clone();
        let err = finalize(
            &f.0,
            &mut run,
            Path::new(""),
            "done".into(),
            &Files::new(),
            verdict,
            true,
        )
        .unwrap_err();
        assert!(err.contains("파일 형식"), "{err}");
        assert_eq!(
            run["deliverables"],
            json!({"formats":["pdf","xlsx","docx"],"count":3})
        );
    }
    wanted::restore(&mut s);
    s["steering"] = json!([{"text":"표지 색상은 파란색"}]);
    assert!(wanted::pending(&s));
    assert_eq!(s["deliverables"]["formats"], json!(["pdf", "xlsx", "docx"]));
}
