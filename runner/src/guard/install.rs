use super::files::{checkpoint, error, file_sha, hex, home, json_at, lock, Scratch};
use super::policy::clean_note;
use super::process::{capture, fixed_executable, trusted_command, Control};
use super::{pending, remove, state_job, truth, verify_authorized};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

fn valid_name(name: &str) -> bool {
    rx!(r"\A[a-z0-9][a-z0-9+_.@-]{0,119}\z").is_match(name)
}

fn formula(item: &Value) -> Option<&str> {
    item.as_str()?
        .strip_prefix("formula:")
        .filter(|name| valid_name(name))
}

fn items_of(action: &Value) -> Option<&Vec<Value>> {
    action["packages"].as_array().filter(|items| {
        (1..=8).contains(&items.len())
            && items.iter().all(|item| formula(item).is_some())
            && items
                .iter()
                .filter_map(formula)
                .collect::<BTreeSet<_>>()
                .len()
                == items.len()
    })
}

pub(super) fn request(
    state: &mut Value,
    items: Value,
    reason: &str,
    upgrades: Value,
) -> Result<(), String> {
    let mut action = json!({"tool": "homebrew", "packages": items, "run": state["info"]["run_id"]});
    if upgrades.as_object().is_some_and(|o| !o.is_empty()) {
        action["upgrades"] = upgrades;
    }
    if items_of(&action).is_none() {
        return Err("허용되지 않은 설치 요청입니다.".into());
    }
    state["pending"] = pending(&action, reason, 16)?;
    state["info"]["status"] = json!("awaiting_action");
    state["info"]["phase"] = json!("설치 승인 대기");
    state["info"]["agent_summary"] = json!(reason);
    Ok(())
}

trait Catalog: Sync {
    fn base(&self) -> &Path;
    fn owner(&self) -> &str;
    fn command(&self, args: &[&str]) -> Result<String, String>;
    fn attest(&self, path: &Path, filename: &str, digest: &str) -> Result<(), String>;
    fn prefix(&self) -> &Path;
}

struct Brew<'a> {
    owner: String,
    cache: Scratch,
    exe: PathBuf,
    base: &'a Path,
    control: Control<'a>,
}

impl<'a> Brew<'a> {
    fn new(base: &'a Path, control: Control<'a>) -> Result<Self, String> {
        let paths = [
            "/opt/homebrew/bin/brew".into(),
            "/usr/local/bin/brew".into(),
        ];
        let exe = fixed_executable(&paths)
            .ok_or("실행 Mac에서 Homebrew를 찾지 못했습니다.")?
            .to_path_buf();
        Ok(Self {
            exe,
            base,
            control,
            owner: String::new(),
            cache: Scratch::dir(base, "brew-cache")?,
        })
    }
}

impl Catalog for Brew<'_> {
    fn base(&self) -> &Path {
        self.base
    }
    fn owner(&self) -> &str {
        &self.owner
    }
    fn command(&self, args: &[&str]) -> Result<String, String> {
        self.control.check().map_err(error)?;
        let tmp = Scratch::dir(self.base, "brew")?;
        let mut cmd = trusted_command(&self.exe, tmp.path())?;
        cmd.args(args)
            .env("HOMEBREW_CACHE", self.cache.path())
            .env("HOMEBREW_API_AUTO_UPDATE_SECS", "86400")
            .env(
                "PATH",
                "/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin",
            )
            .env("HOMEBREW_NO_INSTALLED_DEPENDENTS_CHECK", "1")
            .env("HOMEBREW_NO_AUTO_UPDATE", "1")
            .env("HOMEBREW_NO_INSTALL_CLEANUP", "1")
            .env("HOMEBREW_NO_BOTTLE_SOURCE_FALLBACK", "1");
        let write = matches!(args.first(), Some(&"install" | &"upgrade"));
        let limit = if write {
            840
        } else if args.first() == Some(&"fetch") {
            300
        } else {
            15
        };
        let output = capture(cmd, self.control, limit, false).map_err(error)?;
        if output.exit != 0 {
            return Err("Homebrew 요청 실패 · 실행 Mac의 권한과 네트워크를 확인하세요.".into());
        }
        let bytes = output.out.bytes();
        if !write && bytes.len() >= 700_000 {
            return Err("Homebrew 목록이 너무 큽니다.".into());
        }
        Ok(String::from_utf8_lossy(bytes).into_owned())
    }

    fn attest(&self, path: &Path, filename: &str, digest: &str) -> Result<(), String> {
        self.control.check().map_err(error)?;
        let paths = [
            home()?.join(".local/bin/gh"),
            "/opt/homebrew/bin/gh".into(),
            "/usr/local/bin/gh".into(),
        ];
        let gh = fixed_executable(&paths)
            .ok_or("실행 Mac에서 GitHub CLI 설치와 로그인이 필요합니다.")?;
        let tmp = Scratch::dir(self.base, "attest")?;
        let mut cmd = trusted_command(gh, tmp.path())?;
        cmd.args(["attestation", "verify"])
            .arg(path)
            .args(["--repo", "Homebrew/homebrew-core", "--format", "json"])
            .env("GH_HOST", "github.com")
            .env("GH_PROMPT_DISABLED", "1")
            .env("GH_NO_UPDATE_NOTIFIER", "1");
        let output = capture(cmd, self.control, 60, false).map_err(error)?;
        if output.exit != 0 || !verified_subject(output.out.bytes(), filename, digest) {
            return Err("GitHub 빌드 증명을 확인하지 못했습니다.".into());
        }
        Ok(())
    }

    fn prefix(&self) -> &Path {
        self.exe
            .parent()
            .and_then(Path::parent)
            .expect("fixed Homebrew path")
    }
}

fn verified_subject(output: &[u8], filename: &str, digest: &str) -> bool {
    serde_json::from_slice::<Value>(output).is_ok_and(|result| {
        result.as_array().is_some_and(|entries| {
            entries.iter().any(|entry| {
                entry["verificationResult"]["statement"]["subject"]
                    .as_array()
                    .is_some_and(|subjects| {
                        subjects
                            .iter()
                            .any(|s| crate::host::bottle_subject(s, filename, digest))
                    })
            })
        })
    })
}

fn names(brew: &impl Catalog) -> Result<BTreeSet<String>, String> {
    Ok(brew
        .command(&["formulae"])?
        .split_whitespace()
        .filter(|name| valid_name(name))
        .map(str::to_owned)
        .collect())
}

fn origin(brew: &impl Catalog, name: &str, qualified: bool) -> Result<Value, String> {
    let target = if qualified {
        format!("homebrew/core/{name}")
    } else {
        name.to_owned()
    };
    let raw = brew.command(&["info", "--json=v2", "--formula", &target])?;
    let data: Value = serde_json::from_str(&raw)
        .map_err(|_| "Homebrew 공식 패키지의 출처를 확인할 수 없습니다.")?;
    let rows = data["formulae"]
        .as_array()
        .ok_or("Homebrew 공식 패키지의 출처를 확인할 수 없습니다.")?;
    if rows.len() != 1
        || rows[0]["tap"] != "homebrew/core"
        || !rows[0]["full_name"].as_str().is_some_and(valid_name)
        || (!qualified && rows[0]["full_name"] != name)
    {
        return Err("Homebrew 공식 패키지의 출처를 확인할 수 없습니다.".into());
    }
    Ok(rows[0].clone())
}

fn requested_names(state: &mut Value) -> Vec<String> {
    let values = remove(state, "required_packages");
    let mut seen = BTreeSet::new();
    values
        .as_array()
        .into_iter()
        .flatten()
        .take(8)
        .filter_map(Value::as_str)
        .filter(|name| {
            valid_name(name) && state["tool_versions"].get(*name).is_none() && seen.insert(*name)
        })
        .map(str::to_owned)
        .collect()
}

fn resolve(brew: &impl Catalog, requested: &[String]) -> Result<Vec<Value>, String> {
    let mut known = names(brew)?;
    let mut items = Vec::new();
    for name in requested {
        let resolved = if known.contains(name) {
            Some(name.clone())
        } else {
            let info = origin(brew, name, true).ok();
            if known.is_empty() && info.is_some() {
                known = names(brew)?;
            }
            info.and_then(|row| row["full_name"].as_str().map(str::to_owned))
                .filter(|name| known.contains(name))
        };
        if let Some(name) = resolved {
            let key = json!(format!("formula:{name}"));
            if !items.contains(&key) {
                items.push(key);
            }
        }
    }
    Ok(items)
}

pub fn request_install(base: &Path, state: &mut Value) -> Result<bool, String> {
    if truth(&state["finished"]) {
        return Ok(false);
    }
    if truth(&state["pending"]) {
        return Ok(state["pending"]["action"]["tool"] == "homebrew");
    }
    let requested = requested_names(state);
    if requested.is_empty() {
        return Ok(false);
    }
    let job = state_job(base, state)?;
    let _guard = super::guard_lock(&job)?;
    if truth(&state["inflight"])
        || truth(&state["active_command"])
        || truth(&state["installing_items"])
        || truth(&state["authorized"])
        || truth(&state["authorized_digest"])
    {
        return Err("현재 요청의 처리 결과를 먼저 확인하세요.".into());
    }
    super::check_disk_fence(&job, state)?;
    if super::stop_requested(&job, state)? {
        return Ok(true);
    }
    if super::yield_to_steering(base, &job, state)? {
        return Ok(true);
    }
    let control = Control::new(&job, state);
    let resolved = Brew::new(base, control).and_then(|brew| resolve(&brew, &requested));
    if super::stop_requested(&job, state)? {
        return Ok(true);
    }
    if super::yield_to_steering(base, &job, state)? {
        return Ok(true);
    }
    match resolved {
        Ok(items) if items.is_empty() => Ok(false),
        Ok(items) => {
            request(
                state,
                json!(items),
                "설치 후 같은 작업을 계속합니다.",
                Value::Null,
            )?;
            checkpoint(&job, state)?;
            Ok(true)
        }
        Err(_) if state["kind"] == "run" => Ok(false),
        Err(e) => {
            super::finish(state, "needs_user", &clean_note(&e, 180));
            checkpoint(&job, state)?;
            Ok(true)
        }
    }
}

struct Bottle {
    path: PathBuf,
    sha: String,
    version: String,
}

fn bottle(
    brew: &impl Catalog,
    name: &str,
    session: &crate::host::bottles::Session,
) -> Result<Bottle, String> {
    let qualified = format!("homebrew/core/{name}");
    let info = origin(brew, name, false)?;
    if truth(&info["disabled"]) || truth(&info["deprecated"]) {
        return Err("지원이 종료된 패키지입니다.".into());
    }
    let cached = brew.command(&["--cache", "--force-bottle", &qualified])?;
    let path = PathBuf::from(cached.trim());
    let file = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or("공식 바이너리가 필요합니다.")?;
    let file = rx!(r"\A[0-9a-f]{64}--").replace(file, "");
    if !path.is_absolute()
        || !file.starts_with(&format!("{name}--"))
        || !rx!(r"\.bottle(?:\.[0-9]+)?\.tar\.gz\z").is_match(&file)
    {
        return Err("공식 바이너리가 필요합니다.".into());
    }
    let file = file.into_owned();
    let path = if let Some(p) = session.hit(&file, &info, file_sha) {
        session.report(name, "cache");
        p
    } else {
        session.report(name, "fetch");
        brew.command(&["fetch", "--force-bottle", "--formula", &qualified])?;
        path
    };
    session.report(name, "check");
    let sha = file_sha(&path).map_err(|_| "설치 파일을 확인하세요.")?;
    let files = &info["bottle"]["stable"]["files"];
    if !files.as_object().is_some_and(|files| {
        files.values().any(|b| {
            b["sha256"] == sha
                && b["url"]
                    .as_str()
                    .is_some_and(|url| url.starts_with("https://ghcr.io/v2/homebrew/core/"))
        })
    }) {
        return Err("공식 파일과 체크섬이 다릅니다.".into());
    }
    brew.attest(&path, &file, &sha)?;
    let mut version = info["versions"]["stable"]
        .as_str()
        .filter(|v| !v.is_empty() && v.len() <= 120 && !v.contains(['/', '\\', '\0']))
        .ok_or("공식 바이너리 버전이 다릅니다.")?
        .to_owned();
    if let Some(revision) = info["revision"].as_u64().filter(|rev| *rev > 0) {
        version.push_str(&format!("_{revision}"));
    }
    if !file.starts_with(&format!("{name}--{version}.")) {
        return Err("공식 바이너리 버전이 다릅니다.".into());
    }
    session.save(&file, &sha, &path);
    Ok(Bottle { path, sha, version })
}

fn installed(brew: &impl Catalog) -> Result<BTreeMap<String, Vec<String>>, String> {
    Ok(brew
        .command(&["list", "--versions", "--formula"])?
        .lines()
        .filter_map(|line| {
            let mut values = line.split_whitespace();
            let name = values.next()?;
            let versions: Vec<_> = values.map(str::to_owned).collect();
            (valid_name(name) && !versions.is_empty()).then(|| (name.to_owned(), versions))
        })
        .collect())
}

enum InstallError {
    Upgrade(Map<String, Value>),
    Other(String),
}

impl From<String> for InstallError {
    fn from(value: String) -> Self {
        Self::Other(value)
    }
}

fn recheck(bottles: &BTreeMap<String, Bottle>) -> Result<(), String> {
    for bottle in bottles.values() {
        if file_sha(&bottle.path).as_deref() != Ok(bottle.sha.as_str()) {
            return Err("설치 파일이 변경되었습니다.".into());
        }
    }
    Ok(())
}

fn apply(
    brew: &impl Catalog,
    name: &str,
    approved: &Value,
) -> Result<(BTreeMap<String, Bottle>, String), InstallError> {
    let mut known = names(brew)?;
    if known.is_empty() {
        origin(brew, name, true)?;
        known = names(brew)?;
    }
    if !known.contains(name) {
        return Err("Homebrew 목록을 다시 확인하세요.".to_owned().into());
    }
    let qualified = format!("homebrew/core/{name}");
    origin(brew, name, false)?;
    let registry = brew.command(&["list", "--full-name", "--formula"])?;
    let external: BTreeSet<_> = registry
        .split_whitespace()
        .filter(|entry| entry.contains('/') && !entry.starts_with("homebrew/core/"))
        .filter_map(|entry| entry.rsplit('/').next())
        .collect();
    let inventory = installed(brew)?;
    let deps = brew.command(&[
        "deps",
        "--topological",
        "--full-name",
        "--formula",
        &qualified,
    ])?;
    let mut tokens = BTreeSet::new();
    for token in std::iter::once(name).chain(
        deps.split_whitespace()
            .map(|dep| dep.strip_prefix("homebrew/core/").unwrap_or(dep)),
    ) {
        if !valid_name(token) || external.contains(token) {
            return Err("외부 의존성은 설치할 수 없습니다.".to_owned().into());
        }
        tokens.insert(token.to_owned());
    }
    if tokens.len() > 128 {
        return Err("의존성 수를 확인하세요.".to_string().into());
    }
    let session = crate::host::bottles::Session::new(brew.base(), brew.owner(), tokens.len())?;
    let bottles = crate::host::bottles::verify(tokens.into_iter().collect(), |token| {
        session.report(token, "start");
        let b = bottle(brew, token, &session)?;
        if inventory
            .get(token)
            .is_some_and(|vs| vs.contains(&b.version))
        {
            session.check(brew.prefix(), token, &b.version, &b.sha)?;
        }
        session.report(token, "verified");
        Ok(b)
    })?;
    recheck(&bottles)?;
    let mut changes = Map::new();
    for (token, bottle) in &bottles {
        if inventory
            .get(token)
            .is_some_and(|versions| !versions.contains(&bottle.version))
        {
            let target = format!("homebrew/core/{token}");
            let users =
                brew.command(&["uses", "--installed", "--recursive", "--formula", &target])?;
            if !users.trim().is_empty() {
                return Err(format!("다른 설치 패키지가 사용 중입니다 · {token}").into());
            }
            changes.insert(token.clone(), json!(bottle.version));
        }
    }
    for (token, bottle) in &bottles {
        if approved
            .get(token)
            .is_some_and(|version| version != &bottle.version)
        {
            changes.insert(token.clone(), json!(bottle.version));
        }
    }
    if changes
        .iter()
        .any(|(token, version)| approved.get(token) != Some(version))
    {
        return Err(InstallError::Upgrade(changes));
    }
    if installed(brew)? != inventory {
        return Err("설치 버전을 확인하세요.".to_owned().into());
    }
    let planned: Vec<_> = crate::host::order(&deps, name)
        .filter(|&token| changes.contains_key(token) || !inventory.contains_key(token))
        .collect();
    for (index, &token) in planned.iter().enumerate() {
        let b = &bottles[token];
        session.installing(token, index + 1, planned.len());
        crate::host::pour(&b.path, &b.sha, |args| brew.command(args))?;
        session.poured(brew.prefix(), token, &b.version, &b.sha)?;
    }
    let inventory = installed(brew)?;
    for (token, bottle) in &bottles {
        if !inventory
            .get(token)
            .is_some_and(|versions| versions.contains(&bottle.version))
        {
            return Err(format!("설치 버전 확인 실패 · {token}").into());
        }
    }
    Ok((bottles, inventory[name].join(", ")))
}

fn roots(
    brew: &impl Catalog,
    name: &str,
    verified: &BTreeMap<String, Bottle>,
    seen: &mut BTreeMap<String, PathBuf>,
) -> Result<(), String> {
    if seen.contains_key(name) {
        return Ok(());
    }
    let bottle = verified
        .get(name)
        .filter(|_| valid_name(name))
        .ok_or("검증되지 않은 의존성입니다.")?;
    let prefix = fs::canonicalize(brew.prefix().join("opt").join(name)).map_err(error)?;
    let expected = brew
        .prefix()
        .join("Cellar")
        .join(name)
        .join(&bottle.version);
    if prefix != expected || !prefix.is_dir() {
        return Err("설치된 버전이 검증한 패키지와 다릅니다.".into());
    }
    let receipt = json_at(&prefix.join("INSTALL_RECEIPT.json"), 4 * 1024 * 1024)?;
    if receipt["poured_from_bottle"] != true || receipt["source"]["tap"] != "homebrew/core" {
        return Err("공식 바이너리 설치 기록이 필요합니다.".into());
    }
    seen.insert(name.to_owned(), prefix);
    if let Some(deps) = receipt
        .get("runtime_dependencies")
        .filter(|value| !value.is_null())
    {
        for dep in deps.as_array().ok_or("설치 의존성 기록 오류")? {
            roots(
                brew,
                dep["full_name"].as_str().ok_or("설치 의존성 기록 오류")?,
                verified,
                seen,
            )?;
        }
    }
    Ok(())
}

fn perform_install(
    brew: &impl Catalog,
    state: &mut Value,
    items: &[Value],
    approved: &Value,
) -> Result<(), InstallError> {
    for item in items {
        let name = formula(item).ok_or_else(|| "허용되지 않은 설치 요청입니다.".to_owned())?;
        let (verified, version) = apply(brew, name, approved)?;
        let mut paths = BTreeMap::new();
        roots(brew, name, &verified, &mut paths)?;
        for (token, path) in paths {
            state["tool_roots"][token] = json!(path);
        }
        state["tool_versions"][name] = json!(version);
    }
    Ok(())
}

pub(super) fn clear_grant(state: &mut Value) {
    remove(state, "authorized");
    remove(state, "authorized_digest");
    remove(state, "install_grant");
}

pub fn install(base: &Path, state: &mut Value) -> Result<(), String> {
    install_using(base, state, |base, control, state, items, approvals| {
        let _lock = lock(&base.join("toolchain.lock"), "다른 설치가 진행 중입니다.")?;
        let mut brew = Brew::new(base, control)?;
        brew.owner = state["attempt_id"].as_str().unwrap_or_default().to_string();
        perform_install(&brew, state, items, approvals)
    })
}

fn install_using(
    base: &Path,
    state: &mut Value,
    apply: impl FnOnce(&Path, Control<'_>, &mut Value, &[Value], &Value) -> Result<(), InstallError>,
) -> Result<(), String> {
    if truth(&state["finished"]) || truth(&state["pending"]) {
        return Ok(());
    }
    let job = state_job(base, state)?;
    let _guard = super::guard_lock(&job)?;
    super::check_disk_fence(&job, state)?;
    if state["tool_roots"].as_object().is_some_and(|roots| {
        roots
            .values()
            .any(|value| !value.as_str().is_some_and(|p| Path::new(p).is_dir()))
    }) {
        remove(state, "tool_roots");
        remove(state, "tool_versions");
    }
    if truth(&state["inflight"]) || truth(&state["active_command"]) {
        return Ok(());
    }
    let interrupted = remove(state, "installing_items");
    let interrupted_upgrades = remove(state, "installing_upgrades");
    if truth(&interrupted) {
        clear_grant(state);
        remove(state, "worker_pid");
        request(
            state,
            interrupted,
            "설치 확인 실패 · 이전 설치가 중단되었습니다. 다시 확인하세요.",
            interrupted_upgrades,
        )?;
        return checkpoint(&job, state);
    }
    let action = state["authorized"].clone();
    if action["tool"] != "homebrew" {
        return Ok(());
    }
    if super::stop_requested(&job, state)? {
        return Ok(());
    }
    let approvals = action["upgrades"].clone();
    let valid_approvals = approvals.is_null()
        || approvals.as_object().is_some_and(|items| {
            items.iter().all(|(name, version)| {
                valid_name(name)
                    && version
                        .as_str()
                        .is_some_and(|v| !v.is_empty() && v.len() <= 128)
            })
        });
    let grant = &state["install_grant"];
    let items = items_of(&action);
    if !hex(grant["nonce"].as_str(), 32)
        || grant["digest"] != state["authorized_digest"]
        || !verify_authorized(&job, state, &action)?
        || action["run"] != state["info"]["run_id"]
        || items.is_none()
        || !valid_approvals
    {
        clear_grant(state);
        super::finish(
            state,
            "needs_user",
            "설치 승인 정보가 변경되어 중단했습니다.",
        );
        checkpoint(&job, state)?;
        return Ok(());
    }
    let items = items.expect("validated items");
    state["info"]["status"] = json!("running");
    state["info"]["phase"] = json!("개발 도구 설치");
    state["info"]["agent_summary"] = json!("승인한 개발 도구를 설치하고 있습니다.");
    clear_grant(state);
    state["installing_items"] = json!(items);
    if !approvals.is_null() {
        state["installing_upgrades"] = approvals.clone();
    }
    state["worker_pid"] = json!(std::process::id());
    state["attempt_id"] = json!(super::files::nonce(16)?);
    checkpoint(&job, state)?;
    let control_state = json!({"attempt_id": state["attempt_id"]});
    let control = Control::new(&job, &control_state);
    let result = (|| {
        let base = job
            .parent()
            .and_then(Path::parent)
            .ok_or_else(|| "작업 경로 오류".to_owned())?;
        apply(base, control, state, items, &approvals)
    })();
    remove(state, "worker_pid");
    if control.stopped() {
        // Keep the marker. Resume must issue a fresh nonce after a partial install.
        super::interrupt(state);
        return checkpoint(&job, state);
    }
    remove(state, "installing_items");
    remove(state, "installing_upgrades");
    match result {
        Ok(()) => {
            if let Some(requested) = state["info"]["requested_tools"].as_array() {
                let mut requested = requested.clone();
                requested.retain(|name| {
                    name.as_str()
                        .is_some_and(|n| state["tool_versions"].get(n).is_none())
                });
                state["info"]["requested_tools"] = json!(requested);
            } else {
                state["info"]["requested_tools"] = json!([]);
            }
            state["info"]["status"] = json!("running");
            state["worker_pid"] = json!(std::process::id());
            state["info"]["phase"] = json!("작업 재개");
            state["info"]["agent_summary"] = json!("개발 도구 설치 확인 완료 · 작업을 계속합니다.");
            if state["kind"] == "agent" {
                state["repair"] =
                    json!(["Use the installed tools to continue the interrupted task."]);
            }
        }
        Err(InstallError::Upgrade(changes)) => {
            let mut updates = approvals.as_object().cloned().unwrap_or_default();
            updates.extend(changes);
            request(
                state,
                json!(items),
                "설치 확인 실패 · 기존 패키지 업데이트 승인이 필요합니다.",
                json!(updates),
            )?;
        }
        Err(InstallError::Other(error)) => {
            request(
                state,
                json!(items),
                &format!("설치 확인 실패 · {}", clean_note(&error, 180)),
                Value::Null,
            )?;
        }
    }
    checkpoint(&job, state)
}

#[cfg(test)]
mod tests;
