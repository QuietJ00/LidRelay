use super::*;
use crate::guard::tests::Fixture;
use std::os::unix::fs::symlink;
use std::sync::Mutex;

struct FakeBrew {
    prefix: PathBuf,
    path: PathBuf,
    sha: String,
    installed: Mutex<bool>,
    outdated: bool,
    official: bool,
    attested: bool,
    dependents: bool,
    operations: Mutex<Vec<String>>,
}

impl FakeBrew {
    fn new(fixture: &Fixture) -> Self {
        let prefix = fixture.base().join("mock-brew");
        let root = prefix.join("Cellar/tree/2.0");
        fs::create_dir_all(&root).unwrap();
        fs::create_dir_all(prefix.join("opt")).unwrap();
        symlink(&root, prefix.join("opt/tree")).unwrap();
        fs::write(root.join("INSTALL_RECEIPT.json"), json!({
            "poured_from_bottle": true, "source": {"tap":"homebrew/core"}, "runtime_dependencies":[]
        }).to_string()).unwrap();
        let path = prefix.join("tree--2.0.arm64_test.bottle.tar.gz");
        fs::write(&path, b"fixture bottle").unwrap();
        Self {
            prefix,
            path,
            sha: super::super::files::sha(b"fixture bottle"),
            installed: Mutex::new(false),
            outdated: false,
            official: true,
            attested: true,
            dependents: false,
            operations: Mutex::new(Vec::new()),
        }
    }
}

impl Catalog for FakeBrew {
    fn base(&self) -> &Path {
        &self.prefix
    }
    fn owner(&self) -> &str {
        "test"
    }
    fn command(&self, args: &[&str]) -> Result<String, String> {
        self.operations.lock().unwrap().push(args.join(" "));
        Ok(match args {
            ["formulae"] if self.operations.lock().unwrap().len() == 1 => String::new(),
            ["formulae"] => "tree\n".into(),
            ["list", "--full-name", "--formula"] => "".into(),
            ["list", "--versions", "--formula"] if *self.installed.lock().unwrap() => "tree 2.0\n".into(),
            ["list", "--versions", "--formula"] if self.outdated => "tree 1.0\n".into(),
            ["list", "--versions", "--formula"] => "".into(),
            ["info", "--json=v2", "--formula", "homebrew/core/sample-alias" | "homebrew/core/tree" | "tree"] => json!({"formulae":[{
                "tap": if self.official { "homebrew/core" } else { "third/party" },
                "full_name":"tree", "versions":{"stable":"2.0"}, "bottle":{"stable":{"files":{
                    "arm64_test": {"sha256": self.sha, "url":"https://ghcr.io/v2/homebrew/core/tree/blobs/sha256:fixture"},
                }}}
            }]}).to_string(),
            ["info", "--json=v2", "--formula", "homebrew/core/unknown"] => json!({"formulae":[]}).to_string(),
            ["deps", "--topological", "--full-name", "--formula", "homebrew/core/tree"] => "".into(),
            ["--cache", "--force-bottle", "homebrew/core/tree"] => self.path.display().to_string(),
            ["fetch", "--force-bottle", "--formula", "homebrew/core/tree"] => "".into(),
            ["uses", "--installed", "--recursive", "--formula", "homebrew/core/tree"] => {
                if self.dependents { "consumer\n".into() } else { "".into() }
            }
            ["install", "--ignore-dependencies", "--formula", path] => {
assert_eq!(fs::read(path).unwrap(),b"fixture bottle");
                *self.installed.lock().unwrap()=true;
                "".into()
            }
            _ => panic!("unexpected package operation: {args:?}"),
        })
    }

    fn attest(&self, path: &Path, file: &str, digest: &str) -> Result<(), String> {
        assert_eq!(file_sha(path).unwrap(), self.sha);
        assert_eq!(file, "tree--2.0.arm64_test.bottle.tar.gz");
        assert_eq!(digest, self.sha);
        if self.attested {
            Ok(())
        } else {
            Err("fixture attestation rejected".into())
        }
    }

    fn prefix(&self) -> &Path {
        &self.prefix
    }
}

fn approve(f: &Fixture, state: &mut Value) -> String {
    request(
        state,
        json!(["formula:tree"]),
        "설치 후 같은 작업을 계속합니다.",
        Value::Null,
    )
    .unwrap();
    checkpoint(&f.job(), state).unwrap();
    let original = state["pending"]["nonce"].as_str().unwrap().to_owned();
    let id = state["info"]["run_id"].as_str().unwrap();
    assert!(
        super::super::decision(f.base(), id, &original, "allow", Some("turbo"), || panic!())
            .is_err()
    );
    super::super::decision(f.base(), id, &original, "allow", None, || Ok(())).unwrap();
    *state = super::super::snapshot(&f.job()).unwrap().unwrap().0;
    original
}

#[test]
fn resolves_only_official_formula_aliases_and_valid_suggestions() {
    let f = Fixture::new();
    let brew = FakeBrew::new(&f);
    let mut s = f.state();
    s["required_packages"] = json!(["sample-alias", "tree", "unknown", "-option", "third/tap"]);
    let requested = requested_names(&mut s);
    assert_eq!(requested, ["sample-alias", "tree", "unknown"]);
    assert_eq!(resolve(&brew, &requested).unwrap(), [json!("formula:tree")]);
    assert!(s.get("required_packages").is_none());
}

#[test]
fn verifies_cache_digest_provenance_receipt_and_version_before_exposing_roots() {
    let f = Fixture::new();
    let mut brew = FakeBrew::new(&f);
    brew.official = false;
    assert!(apply(&brew, "tree", &Value::Null).is_err());
    brew.official = true;
    brew.attested = false;
    assert!(apply(&brew, "tree", &Value::Null).is_err());
    brew.attested = true;
    fs::write(&brew.path, b"changed").unwrap();
    assert!(apply(&brew, "tree", &Value::Null).is_err());
    assert!(!brew
        .operations
        .lock()
        .unwrap()
        .iter()
        .any(|op| op.starts_with("install ")));
    fs::write(&brew.path, b"fixture bottle").unwrap();
    let (verified, version) = apply(&brew, "tree", &Value::Null).ok().unwrap();
    assert_eq!(version, "2.0");
    let mut seen = BTreeMap::new();
    roots(&brew, "tree", &verified, &mut seen).unwrap();
    assert_eq!(seen["tree"], brew.prefix.join("Cellar/tree/2.0"));
    fs::write(seen["tree"].join("INSTALL_RECEIPT.json"), "{}").unwrap();
    assert!(roots(&brew, "tree", &verified, &mut BTreeMap::new()).is_err());
}

#[test]
fn checked_upgrade_requires_the_same_version_and_no_installed_dependents() {
    let f = Fixture::new();
    let mut brew = FakeBrew::new(&f);
    // The previously installed version disappeared after the approval dialog opened.
    assert!(matches!(
        apply(&brew, "tree", &json!({"tree":"1.0"})),
        Err(InstallError::Upgrade(_))
    ));
    brew.outdated = true;
    let needs = apply(&brew, "tree", &json!({"tree":"1.0"}));
    assert!(matches!(needs, Err(InstallError::Upgrade(ref changes)) if changes["tree"] == "2.0"));
    brew.dependents = true;
    assert!(matches!(
        apply(&brew, "tree", &json!({"tree":"2.0"})),
        Err(InstallError::Other(_))
    ));
    assert!(!brew
        .operations
        .lock()
        .unwrap()
        .iter()
        .any(|op| op.starts_with("upgrade ")));
    brew.dependents = false;
    assert!(apply(&brew, "tree", &json!({"tree":"2.0"})).is_ok());
}

#[test]
fn approved_install_consumes_grant_before_fixture_and_resumes_same_work() {
    let f = Fixture::new();
    let brew = FakeBrew::new(&f);
    let mut state = f.state();
    state["kind"] = json!("run");
    state["next"] = json!(2);
    state["steps"] = json!([{"command":"saved"}]);
    approve(&f, &mut state);
    install_using(f.base(), &mut state, |_, _, state, items, approvals| {
        let (disk, _) = super::super::snapshot(&f.job()).unwrap().unwrap();
        assert_eq!(disk["installing_items"], json!(items));
        assert!(disk.get("authorized").is_none());
        assert!(disk.get("authorized_digest").is_none());
        assert!(disk.get("install_grant").is_none());
        perform_install(&brew, state, items, approvals)
    })
    .unwrap();
    assert_eq!(state["info"]["status"], "running");
    assert_eq!(state["worker_pid"], std::process::id());
    assert_eq!(state["tool_versions"]["tree"], "2.0");
    assert_eq!(state["next"], 2);
    assert_eq!(state["steps"], json!([{"command":"saved"}]));
    assert!(state.get("installing_items").is_none());
}

#[test]
fn forged_or_tampered_grant_never_reaches_installer() {
    let f = Fixture::new();
    let mut state = f.state();
    approve(&f, &mut state);
    state["authorized"]["packages"] = json!(["formula:other"]);
    install_using(f.base(), &mut state, |_, _, _, _, _| panic!()).unwrap();
    assert_eq!(state["info"]["status"], "needs_user");
    assert!(state.get("authorized").is_none());
    let f = Fixture::new();
    let mut state = f.state();
    state["authorized"] =
        json!({"tool":"homebrew","run":state["info"]["run_id"],"packages":["formula:tree"]});
    state["authorized_digest"] = json!(super::super::sha(state["authorized"].to_string()));
    state["permission"]["mode"] = json!("turbo");
    install_using(f.base(), &mut state, |_, _, _, _, _| panic!()).unwrap();
    assert_eq!(state["info"]["status"], "needs_user");
}

#[test]
fn interruption_and_failed_launch_request_a_fresh_approval() {
    let f = Fixture::new();
    let mut state = f.state();
    let old = approve(&f, &mut state);
    install_using(f.base(), &mut state, |_, _, state, _, _| {
        let token = state["attempt_id"].as_str().unwrap();
        fs::write(f.job().join(format!("stop-{token}")), "").unwrap();
        Err(InstallError::Other("stopped".into()))
    })
    .unwrap();
    assert_eq!(state["info"]["status"], "interrupted");
    assert!(truth(&state["installing_items"]));
    install_using(f.base(), &mut state, |_, _, _, _, _| panic!()).unwrap();
    let fresh = state["pending"]["nonce"].as_str().unwrap();
    assert_ne!(fresh, old);
    let id = state["info"]["run_id"].as_str().unwrap();
    assert!(
        super::super::decision(f.base(), id, fresh, "allow", None, || Err(
            "fixture error".into()
        ))
        .is_err()
    );
    let (restored, _) = super::super::snapshot(&f.job()).unwrap().unwrap();
    assert_ne!(restored["pending"]["nonce"], fresh);
    assert_eq!(restored["info"]["status"], "awaiting_action");
    assert!(restored.get("install_grant").is_none());
}

#[test]
fn checks_attestation_subject_name_and_hash() {
    let output = json!([{"verificationResult":{"statement":{"subject":[{"name":"file","digest":{"sha256":"digest"}}]}}}]).to_string();
    assert!(verified_subject(output.as_bytes(), "file", "digest"));
    assert!(!verified_subject(output.as_bytes(), "other", "digest"));
    assert!(!verified_subject(output.as_bytes(), "file", "other"));
    assert!(!verified_subject(b"invalid", "file", "digest"));
}

#[test]
fn warm_install_rechecks_provenance_and_local_tree_before_grant() {
    let f = Fixture::new();
    let mut brew = FakeBrew::new(&f);
    assert!(apply(&brew, "tree", &Value::Null).is_ok());
    brew.operations.lock().unwrap().clear();
    brew.attested = false;
    assert!(apply(&brew, "tree", &Value::Null).is_err());
    brew.attested = true;
    assert!(apply(&brew, "tree", &Value::Null).is_ok());
    fs::write(brew.prefix.join("Cellar/tree/2.0/extra"), b"changed").unwrap();
    assert!(apply(&brew, "tree", &Value::Null).is_err());
    assert!(!brew
        .operations
        .lock()
        .unwrap()
        .iter()
        .any(|line| line.starts_with("fetch ") || line.starts_with("install ")));
}
