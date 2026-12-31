use super::*;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

const ID: &str = "dev-20260101-000000-123456";

pub(super) struct Fixture(files::Scratch);

impl Fixture {
    pub(super) fn new() -> Self {
        // Cargo runs unit tests from runner/. Keep fixtures within the isolated tree.
        let root = fs::canonicalize(env!("CARGO_MANIFEST_DIR")).unwrap();
        let dir = files::Scratch::dir(&root, ".guard-test").unwrap();
        fs::create_dir_all(dir.path().join("runs").join(ID).join("work")).unwrap();
        Self(dir)
    }

    pub(super) fn base(&self) -> &Path {
        self.0.path()
    }

    pub(super) fn job(&self) -> PathBuf {
        self.base().join("runs").join(ID)
    }

    pub(super) fn state(&self) -> Value {
        json!({"version": 1, "kind": "agent", "info": {"run_id": ID, "status": "running", "stages": []}, "steps": []})
    }

    fn script(&self, path: &str, body: &str) {
        let file = self.base().join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, format!("#!/bin/sh\n{body}\n")).unwrap();
        fs::set_permissions(file, fs::Permissions::from_mode(0o700)).unwrap();
    }

    fn approval(&self, state: &mut Value, proposal: &Value) -> Value {
        let reply = execute(self.base(), state, proposal).unwrap();
        assert!(reply["pending"]["description"].is_string());
        snapshot(&self.job()).unwrap().unwrap().0
    }
}

fn no_launch() -> Result<(), String> {
    panic!("deny must never start the runner")
}

#[test]
fn pending_and_approval_are_checkpointed_and_nonce_is_one_use() {
    let f = Fixture::new();
    let request = json!({"tool":"github","method":"POST","path":"repos/user/repo/issues","body":{"title":"fixture"}});
    let state = f.approval(&mut f.state(), &request);
    let nonce = state["pending"]["nonce"].as_str().unwrap();
    assert!(hex(Some(nonce), 16));
    assert!(decision(f.base(), ID, "fake", "allow", None, no_launch).is_err());
    assert!(decision(f.base(), ID, nonce, "allow", Some("unknown"), no_launch).is_err());
    let worker_lock = lock(&f.job().join("run.lock"), "busy").unwrap();
    assert!(decision(f.base(), ID, nonce, "allow", None, no_launch).is_err());
    drop(worker_lock);
    assert!(decision(f.base(), ID, nonce, "allow", Some("auto"), || {
        let (queued, _) = snapshot(&f.job())?.unwrap();
        assert_eq!(queued["info"]["status"], "queued");
        assert_eq!(queued["authorized"], request);
        assert_eq!(queued["authorized_digest"], state["pending"]["digest"]);
        assert!(queued.get("pending").is_none());
        Ok(())
    })
    .is_ok());
    assert!(decision(f.base(), ID, nonce, "allow", None, no_launch).is_err());
}

#[test]
fn validates_legacy_ruby_description_and_rejects_edit() {
    let f = Fixture::new();
    let compact = r#"{"tool":"github","method":"GET","path":"user","body":{}}"#;
    let action: Value = serde_json::from_str(compact).unwrap();
    let description = "{\n  \"tool\": \"github\",\n  \"method\": \"GET\",\n  \"path\": \"user\",\n  \"body\": {\n  }\n}";
    let code = "1234567890abcdef";
    let mut state = f.state();
    state["pending"] = json!({
        "action": action, "digest": sha(compact), "description": description, "nonce": code,
    });
    state["pending"]["action"]["path"] = json!("user/repos");
    checkpoint(&f.job(), &mut state).unwrap();
    assert!(decision(f.base(), ID, code, "allow", None, no_launch).is_err());
    state["pending"]["action"] = action.clone();
    checkpoint(&f.job(), &mut state).unwrap();
    decision(f.base(), ID, code, "allow", None, || Ok(())).unwrap();
    let (stored, _) = snapshot(&f.job()).unwrap().unwrap();
    assert_eq!(stored["decisions"][0]["digest"], sha(compact));
    assert_eq!(stored["authorized_digest"], sha(action.to_string()));
}

#[test]
fn recognizes_already_queued_ruby_authorization() {
    let f = Fixture::new();
    let compact = r#"{"tool":"github","method":"GET","path":"user","body":{}}"#;
    let mut raw = f.state().to_string();
    raw.pop();
    raw.push_str(&format!(
        ",\"authorized\":{compact},\"authorized_digest\":\"{}\"}}",
        sha(compact)
    ));
    fs::write(f.job().join("checkpoint.json"), raw).unwrap();
    let (state, _) = snapshot(&f.job()).unwrap().unwrap();
    assert!(verify_authorized(&f.job(), &state, &state["authorized"]).unwrap());
}

#[test]
fn transactional_mutation_uses_offline_fixture_and_refuses_replay() {
    let f = Fixture::new();
    f.script(
        "doc-runtime/bin/python",
        r#"
        IFS= read -r data < checkpoint.json || [ -n "$data" ] || exit 21
        case "$data" in *'"inflight":{'*) ;; *) exit 22 ;; esac
        case "$data" in *'"authorized_digest"'*) exit 23 ;; esac
        [ -f "$4" ] || exit 24
        printf 'dispatch\n' >> called
        printf 'fixture response'
    "#,
    );
    let proposal = json!({"tool":"github","method":"PATCH","path":"repos/user/repo/issues/1","body":{"title":"fixture"}});
    let state = f.approval(&mut f.state(), &proposal);
    decision(
        f.base(),
        ID,
        state["pending"]["nonce"].as_str().unwrap(),
        "allow",
        None,
        || Ok(()),
    )
    .unwrap();
    let (mut state, _) = snapshot(&f.job()).unwrap().unwrap();
    let mut stale = state.clone();
    let authorized = state["authorized"].clone();
    let result = execute(f.base(), &mut state, &authorized).unwrap();
    assert_eq!(result["exit"], 0);
    assert_eq!(result["output"], "fixture response");
    assert!(!truth(&state["inflight"]));
    assert!(execute(f.base(), &mut state, &proposal).is_err());
    assert!(execute(f.base(), &mut stale, &authorized).is_err());
    assert_eq!(
        fs::read_to_string(f.job().join("called")).unwrap(),
        "dispatch\n"
    );
    assert!(!fs::read_dir(f.job()).unwrap().any(|f| f
        .unwrap()
        .file_name()
        .to_string_lossy()
        .starts_with("external-")));
}

#[test]
fn deny_persists_bilingual_ui_status() {
    let f = Fixture::new();
    let state = f.approval(
        &mut f.state(),
        &json!({"tool":"web","url":"https://example.invalid/"}),
    );
    decision(
        f.base(),
        ID,
        state["pending"]["nonce"].as_str().unwrap(),
        "deny",
        None,
        no_launch,
    )
    .unwrap();
    let (state, _) = snapshot(&f.job()).unwrap().unwrap();
    assert_eq!(state["info"]["status"], "agent_denied");
    assert_eq!(
        state["info"]["agent_summary"],
        "사용자가 외부 요청을 거절했습니다."
    );
    assert_eq!(state["finished"], true);
}

#[test]
fn scope_and_revocation_never_auto_allow_mcp_or_package_installation() {
    let f = Fixture::new();
    let mut s = f.state();
    s["turn_text"] =
        json!("Check https://github.com/Example/Repo.git, plus https://example.invalid/docs.");
    let web = json!({"tool":"web","url":"https://example.invalid/docs"});
    set_mode(&mut s, "auto", &web).unwrap();
    assert_eq!(automatic(f.base(), &s, &web), Some("auto"));
    assert_eq!(
        automatic(
            f.base(),
            &s,
            &json!({"tool":"github","method":"GET","path":"repos/example/repo/contents/a"})
        ),
        Some("auto")
    );
    assert_eq!(
        automatic(
            f.base(),
            &s,
            &json!({"tool":"github","method":"GET","path":"repos/example/repo/issues"})
        ),
        None
    );
    assert_eq!(
        automatic(
            f.base(),
            &s,
            &json!({"tool":"github","method":"POST","path":"repos/example/repo/contents/a"})
        ),
        None
    );
    set_mode(&mut s, "turbo", &web).unwrap();
    assert_eq!(
        automatic(f.base(), &s, &json!({"tool":"mcp","method":"GET"})),
        None
    );
    checkpoint(&f.job(), &mut s).unwrap();
    assert_eq!(
        controls(f.base(), "revoke", &json!({"thread": ID})).unwrap(),
        json!({"ok":true})
    );
    assert_eq!(automatic(f.base(), &s, &web), None);
    assert_eq!(normalized_mode(f.base(), &s), "manual");
}

#[test]
fn external_validation_rejects_target_ambiguity_and_unsafe_input() {
    for value in [
        json!({"tool": "github", "path": "repos/a/b/../c"}),
        json!({"tool": "github", "path": "repos/a/b/issues?x"}),
        json!({"tool": "github", "path": "user", "method": "DELETE"}),
        json!({"tool": "github", "path": "user/repos", "method": "POST", "body": {"private": false}}),
        json!({"tool": "github", "path": "repos/a/b", "body": []}),
        json!({"tool": "web", "url": format!("https://{}@{}", "user","example.invalid/")}),
        json!({"tool": "web", "url": "https://example.invalid:443/"}),
        json!({"tool": "web", "url": "http://example.invalid/"}),
    ] {
        assert!(external_request(&value).is_err(), "{value}");
    }
    assert!(pending(&json!({"url": "https://example.invalid/\u{202e}"}), "", 8).is_err());
    assert!(pending(&json!({"body": "x".repeat(3800)}), "", 8).is_err());
    assert!(validate_shell(&json!({"command": "echo x\0"})).is_err());
}

#[test]
fn changed_browser_file_consumes_grant_without_dispatch() {
    let f = Fixture::new();
    f.script("browser-runtime/bin/python", "printf called > called");
    let mut s = f.state();
    s["capability_run"] = json!(ID);
    s["capabilities"] =
        json!({"enabled":[],"automatic":true,"team":"manual","browser":true,"servers":[]});
    let file = f.job().join("work/case.html");
    fs::write(&file, "first").unwrap();
    assert!(extension_request(
        f.base(),
        &mut s,
        &json!({"tool":"browser","file":"../case.html"}),
        &f.job()
    )
    .is_err());
    assert!(extension_request(
        f.base(),
        &mut s,
        &json!({"tool":"browser","file":"case.html","steps":[{"eval":"1"}]}),
        &f.job()
    )
    .is_err());
    let request = json!({"tool":"browser","file":"case.html","steps":[{"click":"button"}]});
    let state = f.approval(&mut s, &request);
    decision(
        f.base(),
        ID,
        state["pending"]["nonce"].as_str().unwrap(),
        "allow",
        None,
        || Ok(()),
    )
    .unwrap();
    let (mut state, _) = snapshot(&f.job()).unwrap().unwrap();
    fs::write(&file, "changed").unwrap();
    let request = state["authorized"].clone();
    let result = execute(f.base(), &mut state, &request).unwrap();
    assert_eq!(result["not_started"], true);
    assert!(state.get("authorized_digest").is_none());
    assert!(!f.job().join("called").exists());
}

#[test]
fn mcp_configuration_uses_ordered_binding_and_private_file() {
    let f = Fixture::new();
    f.script("fixture", "exit 0");
    let path = f.base().join("mcp-servers.json");
    let config = format!(
        r#"{{"command":{},"args":["☃"],"tools":["read"]}}"#,
        json!(f.base().join("fixture"))
    );
    fs::write(
        &path,
        format!(
            r#"{{"mcpServers":{{"sample":{}}}}}"#,
            config.replace('☃', r"\u2603")
        ),
    )
    .unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    let binding = sha(format!(r#"["sample",{config}]"#));
    let mut state = f.state();
    state["capability_run"] = json!(ID);
    state["capabilities"] =
        json!({"enabled":[],"automatic":true,"team":"manual","browser":false,"servers":[binding]});
    set_mode(&mut state, "turbo", &Value::Null).unwrap();
    let proposal = json!({"tool":"mcp","server":"sample","name":"tools/list","arguments":{}});
    let action = extension_request(f.base(), &mut state, &proposal, &f.job()).unwrap();
    assert_eq!(action["binding"], binding);
    assert_eq!(action["method"], "GET");
    assert!(execute(f.base(), &mut state, &proposal).unwrap()["pending"].is_object());
    fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
    assert!(extension_request(f.base(), &mut state, &proposal, &f.job()).is_err());
}

#[test]
fn steering_discards_unapproved_proposal_and_stop_prevents_dispatch() {
    let f = Fixture::new();
    let mut s = f.state();
    fs::write(
        f.base().join("projects.json"),
        json!({"runs":{ID:ID},"threads":{ID:{}}}).to_string(),
    )
    .unwrap();
    fs::write(
        f.job().join("inbox.json"),
        json!([{"parent":ID,"mode":"steer","state":"waiting"}]).to_string(),
    )
    .unwrap();
    let action = json!({"tool":"shell","command":"printf started > called"});
    assert_eq!(
        execute(f.base(), &mut s, &action).unwrap(),
        json!({"steered":true})
    );
    assert_eq!(s["steps"][0]["tool"], "steer");
    let attempt = "a".repeat(32);
    s["attempt_id"] = json!(attempt);
    checkpoint(&f.job(), &mut s).unwrap();
    assert!(controls(
        f.base(),
        "stopRun",
        &json!({"thread": ID, "name": "b".repeat(32)})
    )
    .is_err());
    assert_eq!(
        controls(f.base(), "stopRun", &json!({"thread": ID, "name": attempt})).unwrap(),
        json!({})
    );
    assert!(execute(f.base(), &mut s, &action).is_err());
    assert_eq!(s["info"]["status"], "interrupted");
    assert!(!f.job().join("work/called").exists());
}

#[test]
fn interrupted_mutation_fails_closed_across_resume() {
    let f = Fixture::new();
    let mut s = f.state();
    s["inflight"] = json!({"tool":"github","method":"POST","path":"repos/a/b/issues","body":{}});
    checkpoint(&f.job(), &mut s).unwrap();
    assert!(execute(f.base(), &mut s, &json!({"tool":"shell","command":"true"})).is_err());
    assert_eq!(s["info"]["status"], "needs_user");
    assert!(!resumable(&s));
}

#[test]
fn process_capture_is_bounded_and_stops_the_group() {
    let f = Fixture::new();
    let job = f.job();
    let mut output = process::Buffer::new(6000, 2400);
    output.append(b"start");
    for _ in 0..100 {
        output.append("가".repeat(1200).as_bytes());
    }
    output.append(b"total=42");
    let output = output.rolling_text();
    assert!(output.len() <= 6000 && output.starts_with("start") && output.ends_with("total=42"));
    assert!(output.contains("[output truncated:"));
    let mut s = f.state();
    let attempt = "1".repeat(32);
    s["attempt_id"] = json!(attempt);
    let path = job.join(format!("stop-{attempt}"));
    let marker = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(120));
        fs::write(path, b"").unwrap();
    });
    let mut cmd = Command::new("/bin/sh");
    cmd.current_dir(&job)
        .args(["-c", "(sleep 2; printf bad > survived) & wait"]);
    let result = process::capture(cmd, Control::new(&job, &s), 5, true);
    marker.join().unwrap();
    assert!(matches!(result, Err(Failure::Stopped)));
    assert!(!job.join("survived").exists());
    let mut cmd = Command::new("/bin/sh");
    cmd.current_dir(&job)
        .args(["-c", "printf 'out'; printf 'err' >&2"]);
    let result = process::capture(cmd, Control::new(&job, &Value::Null), 5, true).unwrap();
    assert_eq!(result.exit, 0);
    assert_eq!(result.out.rolling_text(), "outerr");
}

#[test]
fn failure_keys_match_ruby_reference_and_strip_volatile_or_sensitive_values() {
    assert_eq!(verification_state(&json!("  failed: example")), "failed");
    assert_eq!(verification_state(&json!("Passed: example")), "unverified");
    assert!(failure_key(&json!("blocked"), &json!("reason")).is_none());
    let verification = json!("failed: x");
    let a = json!({"exit":1, "diagnostics":"bad /tmp/a/greet.rb:3 at 2026-12-10T13:32:40Z"});
    let b = json!({"exit":1, "diagnostics":"bad /private/tmp/b/greet.rb:3 at 2026-12-11T04:32:00Z", "pid":32});
    let key = failure_key(&verification, &a).unwrap();
    assert_eq!(
        key,
        "761fda571bd8aa53b36df20cd4f5308c4503c7d5c53165d878a85e2a9366360f"
    );
    assert_eq!(failure_key(&verification, &b), Some(key));
    assert_eq!(
        failure_key(&verification, &json!("Cookie: session=alpha\nassert left")),
        failure_key(&verification, &json!("Cookie: session=beta\nassert left"))
    );
    assert_eq!(
        failure_key(
            &verification,
            &json!("password=\"sample \\\"one\\\" tail\" exit 1")
        ),
        failure_key(&verification, &json!("password=\"other sample\" exit 1"))
    );
    assert_ne!(
        failure_key(&verification, &json!("unexpected token: ELSE")),
        failure_key(&verification, &json!("unexpected token: END"))
    );
}

#[test]
fn positional_cli_denies_using_the_checkpoint() {
    let f = Fixture::new();
    let state = f.approval(
        &mut f.state(),
        &json!({"tool":"web","url":"https://example.invalid/"}),
    );
    let args = [
        "deny".to_owned(),
        ID.to_owned(),
        state["pending"]["nonce"].as_str().unwrap().to_owned(),
    ];
    run(f.base(), &args).unwrap();
    let (state, _) = snapshot(&f.job()).unwrap().unwrap();
    assert_eq!(state["info"]["status"], "agent_denied");
}

#[test]
fn ambiguous_mutation_failure_requires_user_confirmation() {
    let f = Fixture::new();
    f.script(
        "doc-runtime/bin/python",
        "printf 'fixture error' >&2; exit 1",
    );
    let mut state = f.state();
    set_mode(&mut state, "turbo", &Value::Null).unwrap();
    let request = json!({"tool":"github","method":"POST","path":"repos/user/repo/issues","body":{"title":"fixture"}});
    let result = execute(f.base(), &mut state, &request).unwrap();
    assert_eq!(result["exit"], 1);
    assert_eq!(state["info"]["status"], "needs_user");
    assert!(truth(&state["finished"]));
    assert!(execute(f.base(), &mut state, &request).is_err());
}

#[test]
fn shell_run_never_falls_back_if_seatbelt_cannot_start() {
    let f = Fixture::new();
    f.script("doc-runtime/bin/python", "exit 0");
    let mut state = f.state();
    let result = execute(f.base(), &mut state, &json!({
        "tool":"shell","command":"printf local > started; printf escape > ../outside; printf done"
    })).unwrap();
    let work = f.job().join("work");
    assert!(!f.job().join("outside").exists());
    if result["exit"] == 0 {
        assert_eq!(fs::read_to_string(work.join("started")).unwrap(), "local");
    } else {
        assert!(
            !work.join("started").exists(),
            "failed sandbox ran a command anyway"
        );
    }
    assert!(state.get("active_command").is_none());
}

#[test]
fn browser_interactions_need_fresh_consent_even_in_turbo() {
    let f = Fixture::new();
    f.script("browser-runtime/bin/python", "touch called");
    let mut state = f.state();
    set_mode(&mut state, "turbo", &Value::Null).unwrap();
    state["capability_run"] = json!(ID);
    state["capabilities"] =
        json!({"enabled":[],"automatic":true,"team":"manual","browser":true,"servers":[]});
    let proposal = json!({"tool":"browser","url":"https://example.org/","method":"GET","steps":[{"click":"button"}]});
    let mut s = f.approval(&mut state, &proposal);
    assert_eq!(s["pending"]["action"]["method"], "INTERACT");
    let code = s["pending"]["nonce"].as_str().unwrap().to_owned();
    s["pending"]["web_created"] = json!(web_time() - 301);
    checkpoint(&f.job(), &mut s).unwrap();
    assert!(decision(f.base(), ID, &code, "allow", None, no_launch).is_err());
    let (fresh, _) = snapshot(&f.job()).unwrap().unwrap();
    let new_code = fresh["pending"]["nonce"].as_str().unwrap();
    assert_ne!(new_code, code);
    assert!(valid_web_time(&fresh["pending"]["web_created"]));
    assert!(decision(f.base(), ID, &code, "allow", None, no_launch).is_err());
    decision(f.base(), ID, new_code, "deny", None, no_launch).unwrap();
    assert!(!f.job().join("called").exists());
}

#[test]
fn lost_reply_does_not_resend_after_restart() {
    for _ in 0..30 {
        let f = Fixture::new();
        f.script("doc-runtime/bin/python", "echo sent >> receipts; exit 1");
        let mut s = f.state();
        set_mode(&mut s, "turbo", &Value::Null).unwrap();
        let request = json!({"tool":"github","method":"POST","path":"repos/user/repo/issues","body":{"title":"fixture"}});
        assert_eq!(execute(f.base(), &mut s, &request).unwrap()["exit"], 1);
        let (mut restored, _) = snapshot(&f.job()).unwrap().unwrap();
        assert!(execute(f.base(), &mut restored, &request).is_err());
        assert_eq!(
            fs::read_to_string(f.job().join("receipts")).unwrap(),
            "sent\n"
        );
    }
}

#[test]
fn offline_browser_selector_error_does_not_end_the_job() {
    let f = Fixture::new();
    f.script(
        "browser-runtime/bin/python",
        "echo 'missing selector' >&2; exit 1",
    );
    let mut state = f.state();
    state["capability_run"] = json!(ID);
    state["capabilities"] =
        json!({"enabled":[],"automatic":true,"team":"manual","browser":true,"servers":[]});
    fs::write(f.job().join("work/case.html"), "<button>ok</button>").unwrap();
    let proposal = json!({"tool":"browser","file":"case.html","steps":[{"click":"#missing"}]});
    let s = f.approval(&mut state, &proposal);
    decision(
        f.base(),
        ID,
        s["pending"]["nonce"].as_str().unwrap(),
        "allow",
        None,
        || Ok(()),
    )
    .unwrap();
    let (mut restored, _) = snapshot(&f.job()).unwrap().unwrap();
    let request = restored["authorized"].clone();
    let result = execute(f.base(), &mut restored, &request).unwrap();
    assert_eq!(result["exit"], 1);
    assert!(!truth(&restored["finished"]));
    assert!(!truth(&restored["authorized"]));
}

#[test]
fn auto_workspace_observation_needs_no_interaction_timestamp() {
    let f = Fixture::new();
    f.script(
        "browser-runtime/bin/python",
        r#"echo called > called; printf image > "$4.png"; echo checked"#,
    );
    let mut state = f.state();
    set_mode(&mut state, "auto", &Value::Null).unwrap();
    state["capability_run"] = json!(ID);
    state["capabilities"] =
        json!({"enabled":[],"automatic":true,"team":"manual","browser":true,"servers":[]});
    fs::write(f.job().join("work/case.html"), "<p>ok</p>").unwrap();
    let proposal = json!({"tool":"browser","file":"case.html","steps":[{"wait":"p"}]});
    let result = execute(f.base(), &mut state, &proposal).unwrap();
    assert_eq!(result["exit"], 0);
    assert!(f.job().join("called").exists());
    assert!(!truth(&state["pending"]));
}

#[test]
fn android_approval_is_single_use_and_bound_to_source() {
    let f = Fixture::new();
    let mut s = f.state();
    s["kind"] = json!("run");
    let action = json!({"tool":"android","mode":"install","sdk":35,"source":sha("original")});
    android::ask(&mut s, &action).unwrap();
    checkpoint(&f.job(), &mut s).unwrap();
    let code = s["pending"]["nonce"].as_str().unwrap();
    assert!(decision(f.base(), ID, code, "allow", Some("turbo"), no_launch).is_err());
    decision(f.base(), ID, code, "allow", None, || Ok(())).unwrap();
    let (mut queued, _) = snapshot(&f.job()).unwrap().unwrap();
    assert_eq!(queued["authorized"], action);
    assert!(decision(f.base(), ID, code, "allow", None, no_launch).is_err());
    let changed = json!({"app/build.gradle.kts":"compileSdk = 35"});
    assert!(android::build(f.base(), &mut queued, &changed)
        .unwrap_err()
        .contains("변경"));
}

#[test]
fn only_a_request_for_the_file_starts_an_apk_build() {
    for text in [
        "apk 빌드 진행해줘",
        "로그인 화면을 추가하고 APK까지 만들어줘",
        "버그 고치고 apk 빌드까지 해줘",
        "디버그 APK 파일로 뽑아줘",
        "APK를 다시 생성해주세요",
        "APK와 설명서를 만들어줘",
        "앱을 빌드해서 APK로 전달해줘",
        "안드로이드 설치 파일 만들어줘",
        "apk 빌드",
        "Build the APK and explain how to install it",
        "Fix the crash, then build a debug APK",
        "Please create an installable APK.",
        "APK 만들어 주세요",
        "apk로 빌드해서 줘",
        "APK 파일 하나 만들어 줄래?",
        "APK 만들어줄 수 있어?",
        "앱 만들고 apk 파일도 줘",
        "apk 파일 줘",
        "APK 좀 만들어줘",
        "설치용 apk를 만들어줘",
        "APK 파일을 생성해 줘",
        "apk도 같이 만들어줘",
        "apk도 함께 빌드해줘",
        "APK까지 빌드 부탁드립니다",
        "APK 빌드 부탁해요",
        "코드 수정한 다음에 APK 뽑아주세요",
        "apk로 내보내기 해줘",
        "APK 빌드해",
        "apk 빌드하자",
        "APK빌드해주세요",
        "app-debug.apk 만들어줘",
        "안드로이드 앱 만들어서 apk로 줘",
        "APK 형태로 만들어줘",
        "APK 형식으로 뽑아줘",
        "apk 추출해줘",
        "APK를 최신 코드로 다시 빌드해줘",
        "APK가 필요해. 빌드해줘",
        "이 앱 빌드해서 APK 파일 제공해줘",
        "APK 새로 하나 뽑아줘",
        "APK 빌드한 뒤 알려줘",
        "Build an APK for me",
        "Could you build the APK?",
        "Can you make an APK",
        "I need an APK of this app",
        "Build the app and give me the APK",
        "Package the app as an APK",
        "Compile the app into an APK",
        "Generate a signed debug build APK",
        "Build it as an apk",
        "Create APKs for both flavors",
        "Build the APK file",
        "Explain what you changed and build the APK",
        "Fix what is broken and build the APK",
        "Make the build output an APK",
        "Build app-debug.apk",
        "Build the 2.0 APK",
        "Create MyApp.apk",
        "Build version 1.2.3 of the APK",
        "Fix the crash, then create app.apk",
        "Build v2.1 as an APK",
        "Generate the release-candidate 1.0 APK",
        "app.apk 만들어줘",
        "app-debug.apk 파일로 빌드해줘",
        "버전 1.2 APK 만들어줘",
        "버그 고치고 APK 만들어 놔줘",
        "APK 만들어놔",
        "APK 하나 만들어다오",
        "APK 만들어주시면 감사하겠습니다",
        "APK 생성 바랍니다",
        "APK 빌드 바랍니다",
        "APK 만들어 달라고 했잖아. 만들어줘",
        "APK로 변환해줘. 빌드도 해줘",
        "APK 빌드하세요",
        "APK 만드세요. 만들고 알려줘",
        "친구한테 보낼 APK 만들어줘",
        "갤럭시에 설치할 수 있게 APK로 만들어줘",
        "APK 만들어줘 그리고 권한 설명도 해줘",
        "아이콘 바꿔서 APK로 뽑아줘",
        "다크 모드 넣고 테스트 코드 작성하고 APK 만들어줘",
        "앱을 완성해서 APK로 만들어줘",
        "APK 파일 생성까지 해줘",
        "APK 생성까지 마쳐줘",
        "APK를 이 코드로 만들어줘",
        "APK는 디버그용으로 만들어줘",
        "APK를 앱 이름 바꿔서 만들어줘",
        "APK는 arm64용으로 만들어줘",
        "이 프로젝트의 APK를 제일 작은 크기로 만들어줘",
        "APK에 서명해서 만들어줘",
        "apk 서명까지 해서 만들어줘",
        "APK 방금 것처럼 만들어줘",
        "APK를 에뮬레이터에서 돌아가게 만들어줘",
        "APK를 폰에서 테스트할 수 있게 만들어줘",
        "APK를 내 휴대폰에 설치하게 만들어줘",
        "APK 최종본 만들어줘",
        "Build an APK of the app",
        "Can you create an APK from this project?",
        "Create a QR code page and an APK",
        "Make an app for tracking water and build the APK",
        "Create an app that tracks water and export the APK",
        "Build the app for Android as an APK",
        "Create a build of the app and export it to APK",
        "Build the app from source to an APK",
        "Make a timer app; I want it as an APK",
        "Create a notes app, APK please",
        "Build a notes app and deliver an APK",
        "Build the Android project (APK)",
        "Build me the app - APK format",
        "Generate an installable app from this repo as an APK",
        "build apk",
        "apk build",
        "Build the APK size-optimized",
        "Build the APK tests included",
        "Create the APK signing it with the debug key",
        "Build the APK installer file",
        "Build the APK report any errors",
        "Build the app that we discussed as an APK",
        "Build what we have as an APK",
        "Export the project for testing as an APK",
        "APKs 만들어줘",
        "APK 만들어서 설치했는데 튕겨. 고쳐서 다시 만들어줘",
        "APK 만들어서 설치했더니 아이콘이 없어. 넣어서 다시 만들어줘",
        "APK 만들어 봤는데 화면이 깨져. 수정해서 다시 만들어줘",
        "APK 빌드하고 나서 오류가 있었어. 고치고 새로 뽑아줘",
        "apk 만들어봤는데 권한이 빠졌어. 다시 뽑아줘",
        "APK 및 설치 문서를 만들어줘",
        "APK 파일 및 사용 설명 문서를 만들어줘",
        "APK 그리고 테스트 보고서 만들어줘",
        "APK + 설명 문서 만들어줘",
        "APK 하나랑 변경 내역 문서 만들어줘",
        "APK하고 사용 설명 문서 만들어줘",
        "APK와 테스트 결과 보고서를 만들어줘",
        "APK 파일과 설치 방법 문서 정리해줘. APK도 꼭 만들어줘",
        "APK로 로그인 화면 추가한 버전 만들어줘",
        "APK에 로그인 화면 추가해줘. 그리고 빌드",
        "APK를 다크 화면으로 만들어줘",
        "APK를 새 화면 구성으로 만들어줘",
        "APK 새 화면 만들어서 뽑아줘",
        "APK 첫 화면 정리해서 뽑아줘",
        "apk 버전 코드 올려서 만들어줘",
        "APK 설정 화면 추가하고 뽑아줘",
        "APK를 결제 기능 추가된 걸로 뽑아줘",
        "APK 버튼 추가 후 뽑아줘",
        "APK로 만들어줘, 메모 기능 추가해서",
        "APK로 메모 기능 추가해서 뽑아줘",
        "메모 앱 APK 화면 두 개로 만들어줘",
        "이 프로젝트로 APK 만들 수 있어?",
        "APK 만들 수 있을까? 만들어줘",
        "APK 뽑아줄 수 있어?",
        "APK 만들어 줄래?",
        "APK 좀 만들어 줘봐",
        "APK 만들어 주면 좋겠어",
        "APK가 필요해. 만들어줘",
        "APK 파일 생성해",
        "안드로이드 설치 파일로 뽑아주세요",
        "새 기능 넣고 APK로 내보내기 해줘",
        "Build the APK and write a report",
        "Read the README and build the APK",
        "Create an APK, then create an APK parser",
        "Fix the error I get when I build the APK and make a new one",
        "Fix the error I get when I build the APK, then build it",
        "The script to build the APK fails. Fix it and make an APK",
        "Add a button to export an APK and build the APK",
        "Add an APK viewer screen to my app and build the app",
        "Make the APK downloadable",
        "Build APK",
        "please build the apk for my phone",
        "Can you make an apk of this?",
        "Could you generate the APK for me?",
        "Turn this into an APK and build it",
        "Package the app; I need an APK built",
        "Create an Android app and give me an APK",
        "I need an APK to test on my phone, make one",
        "Generate a signed debug APK",
        "Create a flashlight app and export an APK",
        "Make a release of the app as APK",
        "APK를 만들어서 써 봤는데 느려. 새로 만들어줘",
        "APK 새 기능 추가해서 다시 생성해줘",
        "APK에 새 화면을 추가해서 만들어줘",
        "APK를 만들고 테스트 보고서를 작성해줘",
        "APK를 만들어줘. 보고서도 작성해줘",
        "Build the APK viewer app as an APK",
        "Create a script to build the APK and build it",
        "Create an APK and a script that installs the APK",
        "apks 뽑아줘",
        "두 가지 APKs를 만들어줘",
        "APK 빌드가 실패했어. 다시 빌드해줘",
        "APK 빌드 오류 고치고 다시 빌드해줘",
        "apk 크기 줄여서 다시 만들어줘",
        "APK 용량을 줄여서 빌드해줘",
        "APK 서명해서 만들어줘",
        "APK에 새 아이콘 넣어서 빌드해줘",
        "APK 빌드 실패 원인 고치고 APK 만들어줘",
        "APK 이름을 바꿔서 다시 빌드해줘",
        "APK 권한 추가해서 빌드해줘",
        "알림 기능 추가하고 APK 만들어줘",
        "버튼 색 바꾸고 apk 빌드해줘",
        "apk 하나만 만들어줘",
        "최신 apk 만들어줘요",
        "APK 생성해주실 수 있나요",
        "APK로 만들어 주시겠어요?",
        "APK 빌드해줄래",
        "로그인 오류 고치고 APK 파일 만들어줘",
        "apk 빌드 다시 해줘",
        "APK 다시 만들어",
        "테스트용 APK 만들어줘",
        "앱 수정하고 APK도 부탁해",
        "APK 결과물도 빌드해줘",
        "안드로이드 설치 파일로 빌드해줘",
        "APK 빌드해서 다운로드할 수 있게 해줘",
        "APK 만들고 설치 방법도 알려줘",
        "APK를 만들어서 설치 방법과 같이 줘",
        "APK 빌드와 서명까지 해줘",
        "APK를 생성하고 권한 목록도 정리해줘",
        "Test the app and build the APK",
        "Open the project and build an APK",
        "Read the README, then build an APK",
        "Fix the install screen and build the APK",
        "Add a function to log out and build the APK",
        "Add a page for settings and generate an APK",
        "Compare both versions and build the APK",
        "Add a button to share and make an APK",
        "Build an APK and test it",
        "Build an APK that I can install",
        "Build an APK, no need to sign it",
        "Create the APK without ads",
        "Remove ads without breaking login and build the APK",
        "Build the APK. Do not generate docs",
        "Check if I broke the login and build the APK",
        "Create an APK with the new icon",
        "Build an APK and explain why it failed before",
        "Sign and build the APK",
        "Rebuild the APK",
        "Please run the tests and create an APK",
    ] {
        assert!(android::requested(text), "{text}");
    }
    for text in [
        "첨부한 APK를 분석해서 보고서를 만들어줘",
        "APK 빌드 방법을 문서로 만들어줘",
        "apk 용량 줄이는 코드 만들어줘",
        "APK 파일 권한 목록을 표로 만들어줘",
        "APK와 AAB 차이를 표로 만들어줘",
        "APK 빌드 스크립트 만들어줘",
        "APK 빌드가 왜 실패해?",
        "APK 빌드 실패 이유 설명",
        "APK 만들 수 있어?",
        "APK는 빌드하지 마",
        "Create a script that installs an APK",
        "Create an APK analyzer",
        "How do I build an APK?",
        "Explain how to build an APK",
        "APK 뜻이 뭐야?",
        "APK 분석 도구 만들어줘",
        "APK 비교 보고서를 작성해줘",
        "APK 설치 방법 문서 만들어줘",
        "Create an APK viewer",
        "Write a script that builds an APK",
        "APK 내용 분석해서 표로 만들어줘",
        "APK 서명 설명 글 작성해줘",
        "How can I build an APK?",
        "APK와 AAB 비교 문서 만들어줘",
        "APK가 뭐야?",
        "APK 분석 보고서 만들어줘",
        "APK 리더 앱을 만들어줘",
        "APK 목록을 보여주는 화면을 만들어줘",
        "Create an APK parser",
        "Analyze this APK and write a report",
        "APK 용량이 왜 커?",
        "APK 설치 가이드 문서를 만들어줘",
        "APK 업로드 서버를 만들어줘",
        "이 APK 뭐야?",
        "APK 파일을 열어 매니페스트를 표로 만들어줘",
        "APK 설치가 안 돼. 고쳐줘",
        "APK랑 AAB 중에 뭐가 좋아?",
        "apk 안의 이미지를 추출해줘",
        "I want to understand APK files",
        "We need to support APK uploads",
        "APK를 분석하는 앱을 만들어줘",
        "APK와 관련된 문서를 만들어줘",
        "APK 다운로드 페이지를 만들어줘",
        "APK 파일로 설치하는 방법을 만들어줘",
        "APK와 IPA를 비교하는 표를 만들어줘",
        "APK 빌드하고 나서 나는 오류 고쳐줘",
        "APK 빌드하고 있는데 오류가 나",
        "APK 생성 하는 스크립트 만들어줘",
        "apk 만들고 싶은데 어떻게 해?",
        "APK 생성 버튼을 만들어줘",
        "APK를 만들어 주는 CI 워크플로를 작성해줘",
        "APK를 빌드하지 말고 코드만 줘",
        "APK는 만들 필요 없어",
        "APK 빌드는 하지 않아도 돼",
        "APK 빌드 없이 코드만 고쳐줘",
        "APK 업로드 기능을 만들어줘",
        "APK와 서명 원리를 설명하는 글을 만들어줘",
        "APK, AAB 구조를 정리한 문서를 만들어줘",
        "APK 만들어 봤는데 실행이 안 돼",
        "APK 만들어서 설치했더니 튕겨",
        "APK 빌드 완료 알림 기능 추가해줘",
        "Without building an APK, fix the bug",
        "Do not try to build an APK",
        "No need to build the APK",
        "Create a CI workflow to build the APK",
        "Write docs. Create APK documentation",
        "Build an APK downloader",
        "Create an APK upload page",
        "Create an APK comparison table",
        "Make an APK signing guide",
        "Write a script that will build the APK",
        "Add a button to export an APK",
        "Fix the error I get when I build the APK",
        "The command to build the APK fails",
        "Don’t build the APK",
    ] {
        assert!(!android::requested(text), "{text}");
    }
}

/// The rule of 17.5.0. It asked too often, but it did not miss these requests.
fn requested_in_17_5_0(text: &str) -> bool {
    let text = text.trim();
    let question = rx!(r"(?i)이유|방법|원인|왜|설명|안됨|오류|실패|\b(?:why|how|explain)\b");
    let imperative = rx!(
        r"(?i)(?:빌드|생성|만들|제작|뽑아|내보내)(?:\s*진행)?(?:해|어)?\s*(?:줘|주세요|하고|고)|^(?:please\s+)?(?:build|generate|make|create|export|assemble)\b"
    );
    let negative = rx!(
        r"(?i)(?:빌드|생성|제작)(?:하)?지\s*(?:마|말)|만들지\s*(?:마|말)|\b(?:don't|do not|never)\s+(?:build|make|create|generate|export|assemble)\b"
    );
    rx!(r"(?i)(?:\bapk(?-u:\b)|안드로이드\s*설치\s*파일)").is_match(text) && rx!(r"(?i)빌드|생성|제작|만들|뽑아|내보내|패키징|\b(?:assemble|build|generate|produce|export|create|make)\b").is_match(text) && !negative.is_match(text) && (!question.is_match(text) || imperative.is_match(text))
}
#[test]
fn no_apk_request_that_17_5_0_noticed_is_missed() {
    for a in [
        "",
        "로그인 오류 고치고 ",
        "테스트 돌린 다음 ",
        "화면 색을 바꾸고 나서 ",
        "앱 이름을 변경한 뒤 ",
        "버튼 추가. ",
        "방금 수정한 코드로 ",
    ] {
        for o in [
            "APK",
            "apk 파일",
            "디버그 APK",
            "APK 파일을",
            "apk를",
            "APK도",
            "apk로",
            "APK까지",
            "APK만",
            "서명된 APK",
            "APK 최신본",
            "APK 새 버전을",
            "APK 두 개를",
            "APK와 설명서를",
            "APK 릴리즈 노트랑 같이",
            "APK 용량 줄여서",
            "APK 오류 수정해서",
            "APK에 로고 넣어서",
            "APK 권한 정리하고",
        ] {
            for v in [
                "만들어줘",
                "빌드해줘",
                "다시 만들어줘",
                "빌드해주세요",
                "생성해줘",
                "뽑아줘",
                "만들어 주실래요?",
                "빌드 부탁해",
                "새로 빌드해",
                "빌드하고 결과 알려줘",
                "만들어서 보내줘",
                "제작해줘",
                "내보내줘",
                "빌드 진행해줘",
                "빌드까지 끝내줘",
                "빌드 좀 해줄 수 있어?",
            ] {
                let t = format!("{a}{o} {v}");
                assert!(!requested_in_17_5_0(&t) || android::requested(&t), "{t}");
            }
        }
    }
    for a in [
        "",
        "Fix the login bug and ",
        "Run all tests, then ",
        "Update the readme for users. ",
        "Please ",
        "Can you ",
        "Once the tests pass, ",
        "Improve how it loads and ",
        "I changed the script that signs it, so ",
    ] {
        for v in [
            "build",
            "create",
            "make",
            "generate",
            "export",
            "produce",
            "assemble",
            "rebuild and make",
        ] {
            for o in [
                "the APK",
                "an APK",
                "me an APK",
                "a debug APK",
                "a new signed APK",
                "the apk file",
                "an APK for testing",
                "an APK with ads removed",
                "the app as an APK",
                "the project into an APK",
                "the APK and AAB",
                "a small, fast APK",
                "the APK from this branch",
                "everything including the APK",
            ] {
                let t = format!("{a}{v} {o}");
                assert!(!requested_in_17_5_0(&t) || android::requested(&t), "{t}");
            }
        }
    }
}

#[test]
fn declining_an_apk_build_keeps_written_code() {
    for (files, earlier, status) in [
        (json!({"a.kt":"new"}), Value::Null, "queued"),
        (json!({"a.kt":"old"}), Value::Null, "agent_denied"),
        // A later attempt went back to the original, but a checked version exists.
        (
            json!({"a.kt":"old"}),
            json!({"files":{"a.kt":"new"}}),
            "queued",
        ),
    ] {
        let f = Fixture::new();
        let mut s = f.state();
        s["kind"] = json!("run");
        s["original"] = json!({"a.kt":"old"});
        s["files"] = files;
        s["last_pass"] = earlier;
        android::ask(&mut s, &json!({"tool":"android","mode":"build","sdk":35})).unwrap();
        checkpoint(&f.job(), &mut s).unwrap();
        let code = s["pending"]["nonce"].as_str().unwrap().to_owned();
        let started = std::cell::Cell::new(false);
        decision(f.base(), ID, &code, "deny", None, || {
            started.set(true);
            Ok(())
        })
        .unwrap();
        let (next, _) = snapshot(&f.job()).unwrap().unwrap();
        assert_eq!(next["info"]["status"], status);
        assert_eq!(started.get(), status == "queued");
        assert!(next["authorized"].is_null());
    }
}

#[test]
fn resource_approval_cannot_be_widened_or_retargeted() {
    let f = Fixture::new();
    let mut s = f.approval(
        &mut f.state(),
        &json!({"tool":"download","url":"https://example.org/sample.txt"}),
    );
    let code = s["pending"]["nonce"].as_str().unwrap().to_owned();
    assert!(decision(f.base(), ID, &code, "allow", Some("turbo"), no_launch).is_err());
    s["pending"]["action"]["url"] = json!("https://example.org/other.txt");
    checkpoint(&f.job(), &mut s).unwrap();
    assert!(decision(f.base(), ID, &code, "allow", None, no_launch).is_err());
}

/// Records from real jobs: fifteen refused pages had an empty reason, and a third refused page
/// ended the job although each page was a different one.
#[test]
fn a_refused_page_says_why_and_other_pages_can_still_be_tried() {
    let f = Fixture::new();
    f.script(
        "doc-runtime/bin/python",
        "case \"$(cat \"$4\")\" in *moved*) echo 'HTTP 302 · 이동한 주소: https://example.org/new?key=abc' >&2;; *) echo 'HTTP 404' >&2;; esac; exit 1",
    );
    let mut state = f.state();
    state["permission"] = json!({"id":"a".repeat(24),"run":ID,"mode":"turbo"});
    let page = |name: &str| json!({"tool":"web","url":format!("https://example.org/{name}")});
    for name in ["a", "b", "c", "d"] {
        let result = execute(f.base(), &mut state, &page(name)).unwrap();
        assert_eq!(result["output"], "웹 조회 실패 · HTTP 404");
        assert!(!truth(&state["finished"]), "{name}");
    }
    let result = execute(f.base(), &mut state, &page("moved")).unwrap();
    assert_eq!(
        result["output"],
        "웹 조회 실패 · HTTP 302 · 이동한 주소: https://example.org/new"
    );
    // The same page again and again still stops.
    let _ = execute(f.base(), &mut state, &page("moved"));
    let _ = execute(f.base(), &mut state, &page("moved"));
    assert_eq!(state["info"]["status"], "tests_failed");
}

#[test]
fn a_failure_without_a_safe_line_still_tells_the_exit_code() {
    let mut state = json!({"info":{},"steps":[]});
    let mut result = json!({"exit":1,"output":"plain text"});
    record_result(
        &mut state,
        json!({"tool":"shell","command":"x"}),
        &mut result,
    )
    .unwrap();
    assert!(result["output"].as_str().unwrap().starts_with("exit 1 ·"));
    // The runner's own explanation stays as it is.
    let own = "자료 저장 경로 또는 작업당 파일 한도(8개)를 확인하세요.";
    let mut result = json!({"exit":1,"output":own,"explained":true});
    record_result(&mut state, json!({"tool":"download"}), &mut result).unwrap();
    assert_eq!(result, json!({"exit":1,"output":own}));
}

#[test]
fn github_lookups_accept_page_and_version_parameters_only() {
    let get = |path: &str| external_request(&json!({"tool":"github","path":path}));
    for path in [
        "repos/a/b/git/trees/main?recursive=1",
        "repos/a/b/commits?per_page=100&page=2&sha=v3",
        "/repos/a/b/contents/x.py?ref=main",
    ] {
        let request = get(path).unwrap();
        assert_eq!(request["path"], path.trim_start_matches('/'));
        assert_eq!(external_request(&request).unwrap(), request);
    }
    for path in [
        "repos/a/b/issues?x",
        "repos/a/b/issues?access_token=1",
        "repos/a/b/issues?ref=a b",
        "repos/a/b?ref=a#c",
        "//repos/a/b",
        "search/code?page=1",
    ] {
        assert!(
            get(path).unwrap_err().contains("repos/OWNER/NAME"),
            "{path}"
        );
    }
    let write =
        json!({"tool":"github","method":"POST","path":"repos/a/b/issues?state=open","body":{}});
    assert!(external_request(&write).is_err());
}

#[test]
fn an_apk_beside_another_result_or_asked_for_again_is_requested() {
    for text in [
        "APK 파일이랑 개발 문서 만들어줘",
        "APK하고 안내 문서 만들어줘",
        "APK & 안내 문서 만들어줘",
        "APK 만들어서 설치했는데 튕겨. 고치고 다시 만들어",
        "APK 만들어서 설치했는데 글씨가 작아. 키워서 다시 줘",
        "APK 만들어서 설치했는데 느려. 최적화해서 다시 빌드",
    ] {
        assert!(android::requested(text), "{text}");
    }
    for text in [
        "APK하고 AAB 차이를 표로 만들어줘",
        "APK 분석 보고서를 다시 만들어줘",
        "APK 만들어서 설치했더니 튕겨. 원인을 설명해줘",
    ] {
        assert!(!android::requested(text), "{text}");
    }
}
