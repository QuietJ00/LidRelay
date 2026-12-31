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
