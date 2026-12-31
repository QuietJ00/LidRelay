use super::files::{atomic_json, lock, random, sha};
use super::*;
use std::fs;
use std::os::unix::fs::{symlink, PermissionsExt};

const ID: &str = "dev-20000101-000000-abcdef";
const SECOND: &str = "dev-20000102-000000-abcdef";
const THIRD: &str = "dev-20000103-000000-abcdef";

pub(super) struct Fixture {
    home: PathBuf,
    pub(super) base: PathBuf,
}

impl Fixture {
    pub(super) fn new() -> Self {
        let workspace = Path::new(env!("CARGO_MANIFEST_DIR"))
            .canonicalize()
            .unwrap();
        let home = workspace
            .join("target")
            .join(format!("dashboard-fixture-{}", random(8).unwrap()));
        let base = home.join(".local/share/lidrelay");
        fs::create_dir_all(base.join("runs")).unwrap();
        fs::create_dir(home.join("LidRelay-Results")).unwrap();
        Self { home, base }
    }

    pub(super) fn job(&self, id: &str, status: &str, finished: bool) -> Value {
        let dir = self.dir(id);
        fs::create_dir_all(&dir).unwrap();
        let s = json!({"version":1,"kind":"agent","profile":"balanced","finished":finished,"automatic":true,
            "task":"Original request","turn_text":"한국어 요청 fixture","info":{"run_id":id,"status":status,
            "mode":"agent","started_utc":"2000-01-01T00:00:00Z","finished_utc":"2000-01-01T01:00:00Z","stages":[]}});
        self.put(id, &s);
        s
    }

    fn put(&self, id: &str, state: &Value) {
        atomic_json(&self.dir(id).join("checkpoint.json"), state).unwrap();
    }

    fn dir(&self, id: &str) -> PathBuf {
        self.base.join("runs").join(id)
    }

    fn reply(&self, mode: &[&str], input: Value) -> Value {
        serde_json::from_slice(&self.raw(mode, input).unwrap()).unwrap()
    }

    fn raw(&self, mode: &[&str], input: Value) -> Reply<Vec<u8>> {
        let mut out = Vec::new();
        dispatch(
            &self.base,
            &mode.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
            &mut input.to_string().as_bytes(),
            &mut out,
        )?;
        Ok(out)
    }

    pub(super) fn project(&self, input: Value) -> Value {
        self.reply(&["projects"], input)
    }

    pub(super) fn binary(&self, body: &str) {
        let binary = self.base.join("lidrelay-runner");
        fs::write(&binary, format!("#!/bin/sh\n{body}\n")).unwrap();
        fs::set_permissions(binary, fs::Permissions::from_mode(0o700)).unwrap();
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.home).unwrap();
    }
}

#[test]
fn jobs_group_active_and_detail_preserves_review_contract() {
    let f = Fixture::new();
    let mut s = f.job(ID, "running", false);
    s["info"]["stages"] = json!([{"stage":"도구 선택","provider_attempted":"CLAUDE","status":"running","started_utc":"2000-01-01T00:00:00Z"}]);
    s["pending"] = json!({"nonce":"abc","description":"승인","impact":"read","action":{"tool":"github"},"digest":"private"});
    s["permission"] = json!({"id":"a".repeat(24),"run":ID,"mode":"auto"});
    f.put(ID, &s);
    let mut s = f.job(SECOND, "review_required", true);
    s["kind"] = json!("run");
    s["info"]["verification"] = json!("not run: fixture");
    s["info"]["approved"] = json!(true);
    s["info"]["independent_review"] = json!(true);
    f.put(SECOND, &s);
    fs::create_dir(f.dir(THIRD)).unwrap();

    let jobs = f.reply(&["jobs"], Value::Null);
    assert_eq!(jobs["skipped"], 1);
    assert_eq!(jobs["jobs"][0]["id"], ID);
    assert_eq!(jobs["jobs"][0]["provider"], "CLAUDE");
    assert_eq!(jobs["jobs"][1]["status"], "ai_reviewed");
    let detail = f.reply(&["detail", SECOND], Value::Null);
    assert_eq!(detail["verification"], "미실행");
    assert_eq!(detail["label"], "AI 검토 완료");
    assert_eq!(detail["elapsed"], "01:00:00");
    let approval = &f.reply(&["detail", ID], Value::Null)["approval"];
    assert_eq!(
        *approval,
        json!({"description":"승인","nonce":"abc","impact":"read","mode":"auto"})
    );
    assert_eq!(
        f.project(json!({"action":"revoke","thread":ID}))["ok"],
        true
    );
    assert_eq!(
        f.reply(&["detail", ID], Value::Null)["approval"]["mode"],
        "manual"
    );
}

#[test]
fn manifest_order_controls_download_and_unsafe_entries_are_excluded() {
    let f = Fixture::new();
    f.job(ID, "agent_done", true);
    let result = result_path(&f.base, ID).unwrap();
    fs::create_dir_all(result.join("changes")).unwrap();
    fs::write(result.join("changes/z.txt"), b"first").unwrap();
    fs::write(result.join("changes/a.txt"), b"second").unwrap();
    fs::write(result.join("changes/private_token.txt"), b"hidden").unwrap();
    symlink(
        result.join("changes/a.txt"),
        result.join("changes/symlink.txt"),
    )
    .unwrap();
    let first = sha("first");
    let second = sha("second");
    fs::write(result.join("run.json"),format!(
        r#"{{"run_id":"{ID}","mode":"agent","changes":{{"z.txt":"{first}","a.txt":"{second}","../a.txt":"{second}","symlink.txt":"{second}","private_token.txt":"{first}"}}}}"#)).unwrap();
    let detail = f.reply(&["detail", ID], Value::Null);
    let entries = array(&detail["files"]);
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0]["key"], "z.txt");
    assert!(entries[0].get("path").is_none());
    assert_eq!(
        f.raw(&["download"], json!({"id":ID,"index":0,"sha":first}))
            .unwrap(),
        b"first"
    );
    assert!(f
        .raw(&["download"], json!({"id":ID,"index":0,"sha":second}))
        .is_err());
    assert!(f
        .raw(&["download"], json!({"id":ID,"index":-1,"sha":first}))
        .is_err());
    assert!(result_path(&f.base, &format!("{ID}/../../")).is_err());
}

#[test]
fn recording_screen_baseline_and_upgrade_validate_binary_files() {
    let f = Fixture::new();
    let mut s = f.job(ID, "agent_done", true);
    let layout = f.dir(ID).join("layout-fixture");
    fs::create_dir(&layout).unwrap();
    let video = b"\x1a\x45\xdf\xa3fixture";
    fs::write(layout.join("walkthrough.webm"), video).unwrap();
    fs::write(layout.join("screen.png"), b"image").unwrap();
    s["walkthrough"] = json!(["layout-fixture", sha(video)]);
    s["platform_images"] = json!([["layout-fixture", "screen.png", sha("image")]]);
    s["baseline_images"] = json!([null, ["layout-fixture", "screen.png", sha("image")]]);
    f.put(ID, &s);
    assert_eq!(f.raw(&["recording", ID], Value::Null).unwrap(), video);
    assert_eq!(f.raw(&["screen", ID, "0"], Value::Null).unwrap(), b"image");
    assert_eq!(
        f.raw(&["baseline", ID, "1"], Value::Null).unwrap(),
        b"image"
    );
    assert!(f.raw(&["baseline", ID, "0"], Value::Null).is_err());
    assert!(f.raw(&["screen", ID, "00"], Value::Null).is_err());
    fs::write(layout.join("screen.png"), b"changed").unwrap();
    assert!(f.raw(&["screen", ID, "0"], Value::Null).is_err());

    assert!(f.raw(&["upgrade", "zip"], Value::Null).unwrap().is_empty());
    let updates = f.base.join("updates");
    fs::create_dir(&updates).unwrap();
    fs::write(updates.join("app.json"), b"{}").unwrap();
    assert_eq!(f.raw(&["upgrade", "json"], Value::Null).unwrap(), b"{}");
    fs::write(updates.join("app.json"), vec![0; 4097]).unwrap();
    assert!(f.raw(&["upgrade", "json"], Value::Null).is_err());
    symlink(updates.join("app.json"), updates.join("app.zip")).unwrap();
    assert!(f.raw(&["upgrade", "zip"], Value::Null).is_err());
}

#[test]
fn sync_tracks_safe_stream_file_without_reissuing_the_catalog() {
    let f = Fixture::new();
    let mut s = f.job(ID, "running", false);
    s["info"]["stages"] = json!([{"stage":"도구 선택","status":"running","stream_tag":"agent-1-promoted-retry2.out"}]);
    f.put(ID, &s);
    let output = f.dir(ID).join("agent-1-promoted-retry2.out");
    fs::write(&output, b"first").unwrap();
    let before = f.project(json!({"action":"sync","thread":ID}));
    assert_eq!(before["jobs"][0]["thread"], ID);
    assert_eq!(before["turns"][0]["request"], "한국어 요청 fixture");
    let unchanged = f.project(
        json!({"action":"sync","thread":ID,"revision":before["revision"],"stamp":before["stamp"]}),
    );
    assert!(unchanged.get("jobs").is_none());
    assert!(unchanged.get("turns").is_none());
    assert_eq!(unchanged["queue"], json!([]));
    fs::write(&output, b"first and second").unwrap();
    let next = f.project(
        json!({"action":"sync","thread":ID,"revision":before["revision"],"stamp":before["stamp"]}),
    );
    assert_eq!(before["revision"], next["revision"]);
    assert_ne!(before["stamp"], next["stamp"]);
    assert!(next.get("turns").is_some());

    s["info"]["stages"][0]["stream_tag"] = json!("../private");
    assert!(projects::stream_stamp(&f.base, &s).is_null());
    s["info"]["stages"][0]["stream_tag"] = json!("closing-1");
    symlink(&output, f.dir(ID).join("closing-1.out")).unwrap();
    assert!(projects::stream_stamp(&f.base, &s).is_null());
    s["info"]["stages"][0]["stream_tag"] = json!("agent-1-promoted-retry2");
    assert!(!projects::stream_stamp(&f.base, &s).is_null());
}

#[test]
fn project_move_trash_and_purge_use_catalogue_and_safe_paths() {
    let f = Fixture::new();
    f.job(ID, "agent_done", true);
    assert_eq!(f.project(json!({"action":"list"}))["jobs"][0]["thread"], ID);
    let default = result_path(&f.base, ID).unwrap();
    fs::create_dir_all(&default).unwrap();
    fs::write(default.join("report.md"), b"result").unwrap();

    let created = f.project(json!({"action":"create","name":"Cafe\u{301} 한"}));
    assert_eq!(created["ok"], true);
    let key = &created["folder"];
    assert!(f
        .project(json!({"action":"create","name":"CAFÉ 한"}))
        .get("error")
        .is_some());
    assert!(f
        .project(json!({"action":"create","name":"../outside"}))
        .get("error")
        .is_some());
    assert_eq!(
        f.project(json!({"action":"move","thread":ID,"folder":key}))["ok"],
        true
    );
    let moved = result_path(&f.base, ID).unwrap();
    assert!(moved.to_str().unwrap().contains("Café 한"));
    assert_eq!(fs::read(moved.join("report.md")).unwrap(), b"result");
    assert!(!default.exists());

    let locked = lock(&f.dir(ID).join("run.lock"), true).unwrap().unwrap();
    assert_eq!(
        f.project(json!({"action":"trash","thread":ID,"head":ID}))["error"],
        "작업이 실행 중입니다."
    );
    drop(locked);
    assert!(f
        .project(json!({"action":"trash","thread":ID,"head":SECOND}))
        .get("error")
        .is_some());
    assert_eq!(
        f.project(json!({"action":"trash","thread":ID,"head":ID}))["ok"],
        true
    );
    assert_eq!(f.reply(&["jobs"], Value::Null)["jobs"], json!([]));
    assert_eq!(
        f.project(json!({"action":"timeline","thread":ID}))["error"],
        "Not found"
    );
    assert_eq!(
        f.project(json!({"action":"untrash","thread":ID}))["ok"],
        true
    );
    assert_eq!(
        f.project(json!({"action":"trash","thread":ID,"head":ID}))["ok"],
        true
    );
    let list = f.project(json!({"action":"list"}));
    assert_eq!(list["trash"][0]["id"], ID);
    let stamp = &list["trashStamp"];
    assert!(f
        .project(json!({"action":"emptyTrash","stamp":"stale"}))
        .get("error")
        .is_some());
    let extra = moved.parent().unwrap().join("extra.txt");
    fs::write(&extra, b"keep").unwrap();
    assert!(f
        .project(json!({"action":"emptyTrash","stamp":stamp}))
        .get("error")
        .is_some());
    assert!(f.dir(ID).exists());
    fs::remove_file(extra).unwrap();
    assert_eq!(
        f.project(json!({"action":"emptyTrash","stamp":stamp}))["ok"],
        true
    );
    assert!(!f.dir(ID).exists());
    assert!(!moved.exists());
}

#[test]
fn extract_checks_digests_and_paginates_and_timeline_renders_citations() {
    let f = Fixture::new();
    let mut s = f.job(ID, "review_incomplete", true);
    let refs = f.dir(ID).join("refs");
    fs::create_dir(&refs).unwrap();
    let sample = format!(
        "first\n둘째\n{}{}끝",
        "line\n".repeat(161),
        "가".repeat(8000)
    );
    let manifest = json!({"items":[{"id":"R1","name":"sample","text":"","stored":sha(&sample)}]});
    let raw = manifest.to_string();
    fs::write(refs.join("R1"), &sample).unwrap();
    fs::write(refs.join("manifest.json"), &raw).unwrap();
    s["refs_digest"] = json!(sha(raw));
    s["info"]["references"] = json!({"ids":["R1"]});
    s["info"]["delivery"] = json!("answer");
    s["info"]["review_fixes"] = json!(["검토 의견"]);
    s["info"]["final_answer"] = json!("결과 @R1:L2 @R1:L2 @R2:L3\n\n**확인할 부분**\n- 검토 의견");
    f.put(ID, &s);
    f.project(json!({"action":"list"}));
    let timeline = f.project(json!({"action":"timeline","thread":ID}));
    assert_eq!(timeline["turns"][0]["citations"], json!(["R1:L2"]));
    assert_eq!(timeline["turns"][0]["answer"], "결과 @R1:L2 @R1:L2 @R2:L3");
    let extract =
        |line: &str| f.project(json!({"action":"extract","thread":ID,"id":"R1","line":line}));
    let page = extract("2");
    assert!(string(&page["extract"]["text"]).starts_with("2  둘째\n"));
    assert_eq!(page["extract"]["nextLine"], 162);
    let long = extract("164");
    assert_eq!(long["extract"]["nextOffset"], 24000);
    assert!(long["extract"]["nextLine"].is_null());
    let more = |offset: &str| {
        f.project(json!({"action":"extract","thread":ID,"id":"R1","line":"164","offset":offset}))
    };
    assert_eq!(more("24000")["extract"]["text"], "164  끝");
    assert!(more("1").get("error").is_some());
    fs::write(refs.join("R1"), "changed").unwrap();
    assert_eq!(extract("2")["error"], "자료가 변경됐습니다.");
    assert!(f
        .project(json!({"action":"extract","thread":ID,"id":"../R1","line":"2"}))
        .get("error")
        .is_some());
}

#[test]
fn queue_deduplicates_after_cancel_and_worker_submits_with_receipt() {
    let f = Fixture::new();
    f.job(ID, "agent_done", true);
    f.project(json!({"action":"list"}));
    let worker = lock(&f.dir(ID).join("inbox.json.worker"), true)
        .unwrap()
        .unwrap();
    let request = "a".repeat(32);
    let packet = json!({"action":"enqueue","thread":ID,"parent":ID,"text":"한국어 답변 작성","mode":"after","profile":"balanced","request":request});
    assert_eq!(f.project(packet.clone()), json!({"ok":true}));
    let mut duplicate = packet.clone();
    duplicate["parent"] = json!(SECOND);
    assert_eq!(
        f.project(duplicate.clone()),
        json!({"ok":true,"duplicate":true})
    );
    let queue = f.project(json!({"action":"sync","thread":ID}));
    let item = &queue["queue"][0]["id"];
    assert_eq!(
        f.project(json!({"action":"cancel","thread":ID,"item":item})),
        json!({"ok":true})
    );
    assert_eq!(f.project(duplicate), json!({"ok":true,"duplicate":true}));

    let mut next = packet;
    next["request"] = json!("b".repeat(32));
    assert_eq!(f.project(next.clone()), json!({"ok":true}));
    drop(worker);
    f.binary(&format!(
        r#"
[ "$1" = receive ] || exit 3
[ "$LIDRELAY_PERMISSION" = manual ] || exit 4
[ "$LIDRELAY_PARENT" = {ID} ] || exit 5
IFS= read -r checksum
[ "${{#checksum}}" = 64 ] || exit 6
/bin/cat > submitted.json
printf 'RUN_ID {SECOND}\n'
"#
    ));
    f.raw(&["projects", "--queue-worker", ID], Value::Null)
        .unwrap();
    assert_eq!(
        f.project(json!({"action":"sync","thread":ID}))["queue"],
        json!([])
    );
    assert_eq!(f.project(next), json!({"ok":true,"duplicate":true}));
    let submitted: Value =
        serde_json::from_slice(&fs::read(f.base.join("submitted.json")).unwrap()).unwrap();
    assert_eq!(submitted["request"], "한국어 답변 작성");
    assert_eq!(submitted["items"], json!([]));
    let receipt = files::read_json(&f.base.join("receipts").join("b".repeat(32))).unwrap();
    assert_eq!(receipt["id"], SECOND);
}

#[test]
fn review_revision_and_run_controls_preserve_versions_and_runner_arguments() {
    let f = Fixture::new();
    let nonce = "a".repeat(16);
    let token = "b".repeat(32);
    f.binary(r#"printf '%s\n' "$*" >> commands"#);
    let mut s = f.job(ID, "running", false);
    s["attempt_id"] = json!(token);
    f.put(ID, &s);
    assert_eq!(
        f.project(json!({"action":"stopRun","thread":ID,"name":token})),
        json!({})
    );
    assert!(f.dir(ID).join(format!("stop-{token}")).exists());
    assert_eq!(
        f.reply(
            &["action"],
            json!({"action":"allow","id":ID,"text":nonce,"permission":"auto"})
        )["ok"],
        true
    );
    assert_eq!(
        f.reply(&["action"], json!({"action":"deny","id":ID,"text":nonce}))["ok"],
        true
    );
    s["info"]["status"] = json!("interrupted");
    f.put(ID, &s);
    assert_eq!(
        f.project(json!({"action":"resumeRun","thread":ID,"name":token})),
        json!({})
    );
    s["finished"] = json!(true);
    s["info"]["status"] = json!("agent_done");
    f.put(ID, &s);
    f.project(json!({"action":"list"}));
    assert_eq!(
        f.reply(&["action"], json!({"action":"approve","id":ID,"version":0}))["ok"],
        true
    );
    assert!(f
        .reply(&["action"], json!({"action":"restore","id":ID,"version":0}))
        .get("error")
        .is_some());
    // Images and media of the project belong to the next version too.
    s["source_assets"] = json!({"logo.png":{"id":0,"size":4,"sha":"0".repeat(64)}});
    f.put(ID, &s);
    fs::create_dir(f.dir(ID).join("assets")).unwrap();
    fs::write(f.dir(ID).join("assets/0"), b"logo").unwrap();
    let revised = f.reply(
        &["action"],
        json!({"action":"revise","id":ID,"version":1,"text":"Generate a CSV"}),
    );
    assert_eq!(revised["ok"], true);
    let child = string(&revised["child"]);
    let checkpoint = state::snapshot(&f.base, child).unwrap();
    assert_eq!(checkpoint["parent_run"], ID);
    assert_eq!(checkpoint["source_assets"], s["source_assets"]);
    assert_eq!(fs::read(f.dir(child).join("assets/0")).unwrap(), b"logo");
    assert_eq!(checkpoint["deliverables"]["formats"], json!(["csv"]));
    assert_eq!(
        f.project(json!({"action":"timeline","thread":ID}))["turns"][1]["id"],
        child
    );

    // The commands run detached. A busy hosted Mac once needed more than two seconds.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    loop {
        let commands = fs::read_to_string(f.base.join("commands")).unwrap();
        assert!(commands
            .lines()
            .any(|line| line == format!("allow {ID} {nonce} auto")));
        assert!(commands
            .lines()
            .any(|line| line == format!("deny {ID} {nonce}")));
        if commands
            .lines()
            .any(|line| line == format!("resume {ID} --attempt {token}"))
            && commands
                .lines()
                .any(|line| line == format!("resume {child}"))
        {
            break;
        }
        assert!(std::time::Instant::now() < deadline, "{commands}");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

#[test]
fn search_and_suggestions_respect_thread_visibility_and_project_scope() {
    let f = Fixture::new();
    let folder = f.project(json!({"action":"create","name":"검증"}))["folder"].clone();
    let mut first = f.job(ID, "agent_done", true);
    first["folder_id"] = folder.clone();
    first["turn_text"] = json!("Always prefer concise responses.");
    first["history"] =
        json!([{"decisions":["Use a weekly summary"],"remaining":"Check the project header"}]);
    f.put(ID, &first);
    let mut second = f.job(SECOND, "agent_done", true);
    second["folder_id"] = folder.clone();
    second["steering"] = json!([{"text":"Always prefer concise responses."}]);
    f.put(SECOND, &second);
    f.project(json!({"action":"list"}));
    let search = f.project(json!({"action":"search","query":"concise"}));
    // Instructions added while a job runs are part of the visible conversation.
    assert_eq!(search["hits"].as_array().unwrap().len(), 2);
    assert_eq!(search["hits"][0]["id"], SECOND);
    assert_eq!(search["hits"][0]["kind"], "추가 요청");
    assert_eq!(search["hits"][1]["id"], ID);
    let suggestions = f.project(json!({"action":"suggest","folder":folder}));
    assert_eq!(
        suggestions["suggestions"][0]["sources"],
        json!([SECOND, ID])
    );
    assert_eq!(suggestions["suggestions"][1]["category"], "설계");
    // A damaged record of another conversation hides nothing of these two.
    let third = "dev-20250103-000000-abcdef";
    let mut broken = f.job(third, "agent_done", true);
    broken["folder_id"] = folder.clone();
    f.put(third, &broken);
    f.project(json!({"action":"list"}));
    let record = f.base.join("runs").join(third).join("checkpoint.json");
    fs::write(&record, "{").unwrap();
    assert_eq!(
        f.project(json!({"action":"suggest","folder":folder})),
        suggestions
    );
    f.put(third, &broken);
    f.project(json!({"action":"trash","thread":ID,"head":ID}));
    let search = f.project(json!({"action":"search","query":"concise"}));
    assert_eq!(search["hits"].as_array().unwrap().len(), 1);
    assert_eq!(search["hits"][0]["id"], SECOND);
    assert_eq!(
        f.project(json!({"action":"suggest","folder":folder}))["suggestions"],
        json!([])
    );
}

#[test]
fn research_timeline_uses_actual_get_receipts() {
    let f = Fixture::new();
    let mut s = f.job(ID, "agent_done", true);
    s["turn_text"] = json!("/research compare");
    s["info"]["delivery"] = json!("answer");
    s["info"]["final_answer"] = json!("Result @W1");
    s["steps"] = json!([
        {"tool":"web","request":{"tool":"web","url":"https://example.org/failed"},"result":{"exit":1,"output":"error"}},
        {"tool":"web","request":{"tool":"web","url":"https://www.python.org/"},"result":{"exit":0,"output":"Python"}}
    ]);
    f.put(ID, &s);
    f.project(json!({"action":"list"}));
    let timeline = f.project(json!({"action":"timeline","thread":ID}));
    assert_eq!(
        timeline["turns"][0]["webSources"],
        json!([{"id":"W1","url":"https://www.python.org/","cited":true}])
    );
}

#[test]
fn unfinished_document_can_be_downloaded_before_and_after_stop_without_resuming() {
    let f = Fixture::new();
    let mut s = f.job(ID, "running", false);
    let folder = "render-1234567890abcdef";
    let root = f.dir(ID).join(folder);
    fs::create_dir(&root).unwrap();
    let path = root.join("document.pptx");
    fs::write(&path, b"snapshot").unwrap();
    let h = sha("snapshot");
    let req = json!({"id":ID,"index":0,"sha":h});
    s["kind"] = json!("document");
    s["document_formats"] = json!(["pptx"]);
    s["info"]["mode"] = json!("document");
    s["info"]["check_state"] = json!("passed");
    s["info"]["verification"] = json!("passed: renderer");
    s["files"] = json!({"document.json":"{}"});
    s["rendered"] = json!({"dir":folder,"digest":sha("{}")});
    s["info"]["artifacts"] = json!({"document.pptx":h,"../a":h});
    s["verified_once"] = json!(true);
    for st in ["running", "interrupted", "failed", "paused_quota"] {
        s["info"]["status"] = json!(st);
        f.put(ID, &s);
        let detail = f.reply(&["detail", ID], Value::Null);
        assert_eq!(detail["files"][0]["working"], true);
        assert_eq!(detail["finished"], false);
        f.project(json!({"action":"list"}));
        let timeline = f.project(json!({"action":"timeline","thread":ID}));
        assert_eq!(timeline["turns"][0]["files"], detail["files"]);
        assert_eq!(f.raw(&["download"], req.clone()).unwrap(), b"snapshot");
        assert_eq!(state::snapshot(&f.base, ID).unwrap(), s);
    }
    assert!(f
        .raw(&["download"], json!({"id":ID,"index":0,"sha":sha("other")}))
        .is_err());
    fs::write(&path, b"tampered").unwrap();
    assert!(f.raw(&["download"], req.clone()).is_err());
    fs::remove_file(&path).unwrap();
    symlink(f.dir(ID).join("checkpoint.json"), &path).unwrap();
    assert!(f.raw(&["download"], req.clone()).is_err());
    fs::remove_file(&path).unwrap();
    fs::write(&path, b"snapshot").unwrap();
    s["last_pass"] = json!({"files":s["files"],"rendered":s["rendered"],"info":s["info"]});
    s["verified_once"] = json!(false);
    s["files"]["document.json"] = json!("new revision");
    f.put(ID, &s);
    assert_eq!(f.raw(&["download"], req.clone()).unwrap(), b"snapshot");
    s["last_pass"]["rendered"]["dir"] = json!("../refs");
    f.put(ID, &s);
    assert!(f.raw(&["download"], req.clone()).is_err());
    s["finished"] = json!(true);
    f.put(ID, &s);
    assert!(f.raw(&["download"], req).is_err());
}

fn projects(f: &Fixture, input: Value) -> Reply<Value> {
    super::projects::dispatch(&f.base, &input)
}

#[test]
fn dead_worker_changes_the_revision_without_a_file_change() {
    let f = Fixture::new();
    let mut s = f.job(ID, "running", false);
    let mut child = std::process::Command::new("/bin/sleep")
        .arg("60")
        .spawn()
        .unwrap();
    s["worker_pid"] = json!(child.id());
    s["attempt_id"] = json!("a".repeat(32));
    f.put(ID, &s);
    let first = projects(&f, json!({"action":"sync","thread":ID})).unwrap();
    assert_eq!(first["jobs"][0]["status"], "running");
    let ask =
        json!({"action":"sync","thread":ID,"revision":first["revision"],"stamp":first["stamp"]});
    assert!(projects(&f, ask.clone()).unwrap()["jobs"].is_null());
    child.kill().unwrap();
    child.wait().unwrap();
    let next = projects(&f, ask).unwrap();
    assert_eq!(next["jobs"][0]["status"], "interrupted");
    assert_eq!(next["jobs"][0]["resumable"], true);
    assert!(next["turns"].is_array());
}

#[test]
fn job_that_never_started_can_be_resumed() {
    let f = Fixture::new();
    f.job(ID, "queued", false);
    let row = |f: &Fixture| projects(f, json!({"action":"list"})).unwrap()["jobs"][0].clone();
    assert_eq!(row(&f)["status"], "queued");
    fs::File::options()
        .write(true)
        .open(f.dir(ID).join("checkpoint.json"))
        .unwrap()
        .set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(120))
        .unwrap();
    let held = lock(&f.dir(ID).join("run.lock"), true).unwrap();
    assert_eq!(row(&f)["status"], "queued");
    drop(held);
    let row = row(&f);
    assert_eq!(row["status"], "interrupted");
    assert_eq!(row["resumable"], true);
    assert_eq!(row["attemptID"].as_str().unwrap().len(), 32);
    f.job(SECOND, "agent_done", true);
    f.project(json!({"action":"list"}));
    for id in [ID, SECOND] {
        assert_eq!(
            f.project(json!({"action":"trash","thread":id,"head":id}))["ok"],
            true
        );
    }
    let list = f.project(json!({"action":"list"}));
    assert_eq!(
        f.project(json!({"action":"emptyTrash","stamp":list["trashStamp"]}))["ok"],
        true
    );
    assert!(!f.dir(ID).exists() && !f.dir(SECOND).exists());
}

#[test]
fn damaged_records_do_not_hide_other_conversations() {
    let f = Fixture::new();
    f.job(ID, "review_required", true);
    projects(&f, json!({"action":"list"})).unwrap();
    // The project of the second job no longer exists.
    let mut lost = f.job(SECOND, "review_required", true);
    lost["folder_id"] = json!("0123456789abcdef");
    f.put(SECOND, &lost);
    let list = projects(&f, json!({"action":"list"})).unwrap();
    assert_eq!(list["jobs"].as_array().unwrap().len(), 2);
    // A truncated catalogue falls back to the last good copy, and is kept for inspection.
    let path = f.base.join("projects.json");
    fs::write(&path, "{\"folders\":").unwrap();
    let list = projects(&f, json!({"action":"list"})).unwrap();
    assert_eq!(list["jobs"].as_array().unwrap().len(), 2);
    assert!(fs::read_dir(&f.base).unwrap().flatten().any(|e| e
        .file_name()
        .to_string_lossy()
        .starts_with("projects.json.damaged-")));
    assert!(serde_json::from_slice::<Value>(&fs::read(&path).unwrap()).is_ok());
    // One unreadable turn leaves the others visible.
    let mut child = f.job(THIRD, "review_required", true);
    child["parent_run"] = json!(ID);
    f.put(THIRD, &child);
    projects(&f, json!({"action":"list"})).unwrap();
    fs::write(f.dir(THIRD).join("checkpoint.json"), "{").unwrap();
    let turns = projects(&f, json!({"action":"timeline","thread":ID})).unwrap();
    assert_eq!(turns["turns"].as_array().unwrap().len(), 2);
    assert_eq!(turns["turns"][0]["request"], "한국어 요청 fixture");
    assert!(turns["turns"][1]["issue"].is_string());
}

#[test]
fn interrupted_empty_trash_is_undone_or_finished() {
    let f = Fixture::new();
    f.job(ID, "review_required", true);
    f.job(SECOND, "review_required", true);
    projects(&f, json!({"action":"list"})).unwrap();
    // Crash after the folder moved and before the catalogue was saved.
    let staging = f.base.join("empty-trash-0123456789abcdef");
    fs::create_dir(&staging).unwrap();
    atomic_json(&staging.join("journal.json"), &json!([f.dir(ID)])).unwrap();
    fs::rename(f.dir(ID), staging.join("0")).unwrap();
    drop(super::projects::catalog_lock(&f.base).unwrap());
    assert!(f.dir(ID).join("checkpoint.json").is_file() && !staging.exists());
    // Crash after the catalogue was saved: the job stays deleted.
    let gone = "dev-20000104-000000-abcdef";
    fs::create_dir_all(staging.join("0")).unwrap();
    atomic_json(&staging.join("journal.json"), &json!([f.dir(gone)])).unwrap();
    drop(super::projects::catalog_lock(&f.base).unwrap());
    assert!(!staging.exists() && !f.dir(gone).exists());
}

#[test]
fn search_reads_the_visible_answer_and_decomposed_names() {
    let f = Fixture::new();
    let mut s = f.job(ID, "review_required", true);
    s["info"]["agent_summary"] = json!("요약");
    s["info"]["final_answer"] = json!("표시된 답변의 특이단어");
    s["steering"] = json!([{"text":"추가지시문장"}]);
    s["turn_files"] = json!(["\u{1107}\u{1169}\u{1100}\u{1169}.pdf"]);
    f.put(ID, &s);
    projects(&f, json!({"action":"list"})).unwrap();
    for word in ["특이단어", "추가지시", "보고.pdf"] {
        let hits = projects(&f, json!({"action":"search","query":word})).unwrap();
        assert_eq!(hits["hits"].as_array().unwrap().len(), 1, "{word}");
    }
}

#[test]
fn lost_result_files_are_reported() {
    let f = Fixture::new();
    let mut s = f.job(ID, "agent_done", true);
    assert!(f.reply(&["detail", ID], Value::Null)["filesError"].is_null());
    s["info"]["changes"] = json!({"a.txt": "0".repeat(64)});
    f.put(ID, &s);
    let error = f.reply(&["detail", ID], Value::Null)["filesError"].clone();
    assert!(error.as_str().unwrap().contains("결과 폴더"));
    let result = result_path(&f.base, ID).unwrap();
    fs::create_dir_all(result.join("changes")).unwrap();
    let digest = sha(b"one");
    fs::write(
        result.join("run.json"),
        json!({"run_id":ID,"mode":"agent","changes":{"a.txt":digest,"b.txt":digest}}).to_string(),
    )
    .unwrap();
    fs::write(result.join("changes/a.txt"), b"one").unwrap();
    let detail = f.reply(&["detail", ID], Value::Null);
    assert_eq!(detail["files"].as_array().unwrap().len(), 1);
    assert!(detail["filesError"].as_str().unwrap().contains("1개"));
    fs::write(result.join("changes/b.txt"), b"one").unwrap();
    assert!(f.reply(&["detail", ID], Value::Null)["filesError"].is_null());
}

#[test]
fn model_history_adds_reported_usage_only() {
    let f = Fixture::new();
    let mut s = f.job(ID, "agent_done", true);
    let now = "2026-01-10T00:00:00Z"
        .parse::<chrono::DateTime<chrono::Utc>>()
        .unwrap();
    s["info"]["started_utc"] = json!("2026-01-09T00:00:00Z");
    s["info"]["stages"] = json!([
        {"actual":"CODEX","model_requested":"m","status":"ok","started_utc":"2026-01-09T00:00:00Z",
         "finished_utc":"2026-01-09T00:00:30Z","usage":[{"input":100,"cached":40,"output":5},{"input":10,"output":1}]},
        {"provider_attempted":"CODEX","model_requested":"m","status":"error"},
        {"actual":"CODEX","model_requested":"m","status":"running"},
        {"actual":"unknown","model_requested":"m","status":"ok"}]);
    f.put(ID, &s);
    // Outside the period, and unreadable.
    f.job(SECOND, "agent_done", true);
    fs::create_dir_all(f.dir(THIRD)).unwrap();
    fs::write(f.dir(THIRD).join("checkpoint.json"), b"{").unwrap();
    let history = history::report(&f.base, now).unwrap()["history"].clone();
    assert_eq!(history["runs"], 1);
    assert_eq!(history["skipped"], 1);
    assert_eq!(
        history["models"],
        json!([{"provider":"CODEX","model":"m","stages":2,"failed":1,"measured":1,
            "input":110,"cached":40,"output":6,"seconds":30}])
    );
    assert!(f.project(json!({"action":"history"}))["history"]["models"]
        .as_array()
        .unwrap()
        .is_empty());
}

#[test]
fn whole_project_archive_merges_changes_and_assets() {
    let f = Fixture::new();
    let mut s = f.job(ID, "review_required", true);
    s["kind"] = json!("run");
    s["project"] = json!("소스 폴더");
    s["original"] = json!({"index.html":"old","자료/측정 결과.csv":"a,b","css/site.css":"body{}"});
    let image = [0u8, 1, 2, 255];
    s["source_assets"] = json!({"img/로고 1.png":{"id":0,"size":4,"sha":sha(image)}});
    s["info"]["mode"] = json!("run");
    s["info"]["changes"] = json!({"index.html":sha(b"new"),"js/app.js":sha(b"1")});
    f.put(ID, &s);
    fs::create_dir_all(f.dir(ID).join("assets")).unwrap();
    fs::write(f.dir(ID).join("assets/0"), image).unwrap();
    let result = result_path(&f.base, ID).unwrap();
    fs::create_dir_all(result.join("changes/js")).unwrap();
    fs::write(result.join("changes/index.html"), b"new").unwrap();
    fs::write(result.join("changes/js/app.js"), b"1").unwrap();
    fs::write(
        result.join("run.json"),
        json!({"run_id":ID,"mode":"run","changes":s["info"]["changes"]}).to_string(),
    )
    .unwrap();
    assert_eq!(f.reply(&["detail", ID], Value::Null)["wholeProject"], true);
    let request = json!({"id":ID,"project":true});
    let zip = f.raw(&["download"], request.clone()).unwrap();
    let file = f.home.join("project.zip");
    fs::write(&file, &zip).unwrap();
    // Python reads the archive independently and checks every CRC.
    let script = "import json,sys,zipfile\nz=zipfile.ZipFile(sys.argv[1])\nassert z.testzip() is None\nprint(json.dumps({n:list(z.read(n)) for n in z.namelist()}))";
    let out = std::process::Command::new("python3")
        .args(["-I", "-c", script])
        .arg(&file)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        serde_json::from_slice::<Value>(&out.stdout).unwrap(),
        json!({"index.html":b"new","js/app.js":b"1","css/site.css":b"body{}",
            "자료/측정 결과.csv":b"a,b","img/로고 1.png":image})
    );
    // An altered result or asset stops the download before any byte is sent.
    fs::write(result.join("changes/index.html"), b"bad").unwrap();
    assert!(f.raw(&["download"], request.clone()).is_err());
    fs::write(result.join("changes/index.html"), b"new").unwrap();
    fs::write(f.dir(ID).join("assets/0"), [0, 1, 2, 3]).unwrap();
    assert!(f.raw(&["download"], request.clone()).is_err());
    s["project"] = json!("other");
    f.put(ID, &s);
    assert!(f.raw(&["download"], request).is_err());
}

#[test]
fn damaged_catalogue_is_repaired_for_every_reader() {
    let f = Fixture::new();
    f.job(ID, "agent_done", true);
    f.project(json!({"action":"list"}));
    f.project(json!({"action":"create","name":"One"}));
    let path = f.base.join("projects.json");
    let good = fs::read(f.base.join("projects.json.bak")).unwrap();
    fs::write(&path, b"{broken").unwrap();
    catalogue(&f.base).unwrap();
    assert_eq!(
        serde_json::from_slice::<Value>(&fs::read(&path).unwrap()).unwrap(),
        serde_json::from_slice::<Value>(&good).unwrap()
    );
    assert!(fs::read_dir(&f.base).unwrap().flatten().any(|e| e
        .file_name()
        .to_string_lossy()
        .starts_with("projects.json.damaged-")));
}

#[test]
fn optional_review_notes_reach_the_user() {
    let f = Fixture::new();
    let mut s = f.job(ID, "verified", true);
    s["info"]["visual_review"] =
        json!({"state":"checked","fixes":[],"suggestions":["Shorten the last line"]});
    f.put(ID, &s);
    f.project(json!({"action":"list"}));
    let timeline = f
        .project(json!({"action":"timeline","thread":ID}))
        .to_string();
    assert!(timeline.contains("검토 참고 의견") && timeline.contains("Shorten the last line"));
}

#[test]
fn result_approval_preserves_verification_and_does_not_start_a_worker() {
    for action in ["blocked", "needs_user"] {
        let f = Fixture::new();
        let mut s = f.job(ID, "review_required", true);
        s["info"]["final_action"] = json!(action);
        s["info"]["stop_reason"] = json!("사용자 결정 또는 환경 확인 필요");
        s["info"]["verification"] = json!("passed: syntax only");
        f.put(ID, &s);
        f.project(json!({"action":"list"}));
        let d = f.reply(&["detail", ID], Value::Null);
        assert_eq!(d["archived"], false);
        assert_eq!(
            string(&d["reason"]).ends_with("작업을 계속하려면 사용자 결정이 필요합니다."),
            action == "needs_user"
        );
        let approve = json!({"action":"approve","id":ID,"version":d["version"]});
        assert_eq!(f.reply(&["action"], approve.clone())["ok"], true);
        assert!(f.reply(&["action"], approve).get("error").is_some());
        let after = f.reply(&["detail", ID], Value::Null);
        assert!(after["approvedAt"].is_string() && after["child"].is_null());
        assert_eq!(after["archived"], true);
        assert_eq!(d["verification"], after["verification"]);
        assert_eq!(fs::read_dir(f.base.join("runs")).unwrap().count(), 1);
    }
}

#[test]
fn a_long_run_keeps_every_ai_in_the_events() {
    let f = Fixture::new();
    let mut s = f.job(ID, "running", false);
    let call = |who: &str| json!({"stage":"명령 실행","provider_attempted":who,"status":"ok","cycle":1,"started_utc":"2026-12-30T00:00:00Z"});
    let mut stages = vec![call("CLAUDE"), call("CLAUDE")];
    stages.extend((0..20).map(|_| call("CODEX")));
    s["info"]["stages"] = json!(stages);
    let rows = timeline::events_for_test(&s);
    let count = |who: &str| {
        rows.iter()
            .filter(|r| r["detail"].as_str().unwrap().contains(who))
            .count()
    };
    assert_eq!((count("CLAUDE"), count("CODEX")), (1, 16));
}

#[test]
fn long_answer_survives_timeline() {
    let f = Fixture::new();
    let mut s = f.job(ID, "agent_done", true);
    let body = "한글😀".repeat(18000) + "END";
    s["info"]["delivery"] = json!("answer");
    s["info"]["agent_summary"] = json!(body);
    f.put(ID, &s);
    f.project(json!({"action":"list"}));
    let timeline = f.project(json!({"action":"timeline","thread":ID}));
    let shown = timeline["turns"][0]["answer"].as_str().unwrap();
    assert_eq!(shown.chars().count(), body.chars().count());
    assert!(shown == body);
}

#[test]
fn interrupted_android_grant_can_be_retried_but_inflight_work_cannot() {
    let mut s = json!({"info":{"status":"interrupted"},"authorized":{"tool":"android"}});
    assert!(state::resumable(&s));
    s["inflight"] = json!({"request":1});
    assert!(!state::resumable(&s));
}

#[test]
fn a_project_without_images_can_be_revised() {
    let f = Fixture::new();
    let mut s = f.job(ID, "ai_reviewed", true);
    s["source_assets"] = json!({});
    f.put(ID, &s);
    f.binary("exit 0");
    f.project(json!({"action":"list"}));
    let done = f.reply(
        &["action"],
        json!({"action":"revise","id":ID,"version":0,"text":"Make it shorter"}),
    );
    assert!(done["error"].is_null(), "{done}");
}

#[test]
fn a_failed_job_and_a_refused_action_say_why() {
    let f = Fixture::new();
    let mut s = f.job(ID, "failed", false);
    s["info"]["error"] = json!("결과 폴더를 만들 수 없습니다.");
    f.put(ID, &s);
    let detail = f.reply(&["detail", ID], json!({}));
    assert!(
        string(&detail["reason"]).starts_with("결과 폴더를 만들 수 없습니다.\n"),
        "{detail}"
    );
    f.binary("exit 1");
    let nonce = "a".repeat(16);
    let refused = f.reply(&["action"], json!({"action":"allow","id":ID,"text":nonce}));
    assert!(
        string(&refused["error"]).starts_with("요청을 처리하지 못했습니다."),
        "{refused}"
    );
    // Internal texts stay out of the app.
    let invalid = f.reply(&["action"], json!({"action":"allow","id":ID,"text":"x"}));
    assert_eq!(invalid["error"], ACTION_ERROR);
}

#[test]
fn a_wrong_value_in_one_record_keeps_the_types_the_app_reads() {
    let f = Fixture::new();
    f.job(ID, "review_required", true);
    let mut odd = f.job(SECOND, "review_required", true);
    for (key, value) in [
        ("profile", json!(5)),
        ("attempt_id", json!({"x":1})),
        ("parent_run", json!([1])),
        ("steering", json!([{"text":7},{"text":"보임"}])),
        (
            "mission",
            json!({"items":[{"title":5},{"title":"목표"}],"limit":"x"}),
        ),
        ("model_policy", json!({"solo":{"provider":"CODEX"}})),
        ("pending", json!({"nonce":1})),
    ] {
        odd[key] = value;
    }
    for (key, value) in [
        ("cycle", json!("x")),
        ("max_cycles", json!([])),
        ("wake_at", json!({})),
        ("attachment_notes", json!(3)),
        ("platform_checks", json!([{"target":"Web"}])),
    ] {
        odd["info"][key] = value;
    }
    f.put(SECOND, &odd);
    let list = projects(&f, json!({"action":"list"})).unwrap();
    let rows = list["jobs"].as_array().unwrap();
    let row = rows.iter().find(|r| r["id"] == SECOND).unwrap();
    assert_eq!((rows.len(), &row["profile"]), (2, &json!("balanced")));
    assert!(row["attemptID"].is_null() && row["solo"].is_null());
    let jobs = f.reply(&["jobs"], json!({}));
    for row in jobs["jobs"].as_array().unwrap() {
        assert!(row["cycle"].is_u64() && row["max"].is_u64());
        assert!(row["wake"].is_null() && row["parent"].is_null());
    }
    let detail = f.reply(&["detail", SECOND], json!({}));
    assert!(detail["approval"].is_null());
    assert_eq!(detail["attachmentNotes"], json!([]));
    assert_eq!(detail["platformChecks"], json!([]));
    assert_eq!(detail["mission"]["items"], json!([{"title":"목표"}]));
    let turns = projects(&f, json!({"action":"timeline","thread":SECOND})).unwrap();
    assert_eq!(turns["turns"][0]["steering"], json!(["보임"]));
}

#[test]
fn a_damaged_waiting_list_is_shown_and_can_be_started_again() {
    let f = Fixture::new();
    f.job(ID, "review_required", true);
    projects(&f, json!({"action":"list"})).unwrap();
    let inbox = f.dir(ID).join("inbox.json");
    fs::write(&inbox, "[{").unwrap();
    let sync = projects(&f, json!({"action":"sync","thread":ID})).unwrap();
    assert_eq!(sync["jobs"].as_array().unwrap().len(), 1);
    assert_eq!(sync["queue"][0]["state"], "error");
    projects(&f, json!({"action":"cancel","thread":ID,"item":"damaged"})).unwrap();
    let sync = projects(&f, json!({"action":"sync","thread":ID})).unwrap();
    assert_eq!(sync["queue"], json!([]));
    let kept = |dir: &Path| {
        let files = fs::read_dir(dir).unwrap().flatten();
        files
            .filter(|e| e.file_name().to_string_lossy().contains(".damaged-"))
            .count()
    };
    assert_eq!(kept(&f.dir(ID)), 1);
}

#[test]
fn a_moved_result_folder_is_found_at_once() {
    let f = Fixture::new();
    f.job(ID, "review_required", true);
    projects(&f, json!({"action":"list"})).unwrap();
    let before = super::result_path(&f.base, ID).unwrap();
    assert_eq!(super::result_path(&f.base, ID).unwrap(), before);
    let folder = projects(&f, json!({"action":"create","name":"새 자리"})).unwrap();
    projects(
        &f,
        json!({"action":"move","thread":ID,"folder":folder["folder"]}),
    )
    .unwrap();
    let after = super::result_path(&f.base, ID).unwrap();
    assert!(after != before && after.to_string_lossy().contains("새 자리"));
}
