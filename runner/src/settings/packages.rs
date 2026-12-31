use super::{process, storage, Result, Settings};
use regex::Regex;
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

static NAME: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\A[a-z0-9][a-z0-9+_.@-]{0,119}\z").unwrap());
static ARCHIVE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\.bottle(?:\.[0-9]+)?\.tar\.gz\z").unwrap());
static PREFIX: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\A[0-9a-f]{64}--").unwrap());
static VERSION: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\A[A-Za-z0-9][A-Za-z0-9.+_-]{0,99}\z").unwrap());
const BAD: &str = "프로젝트를 처리할 수 없습니다. 새로고침 후 다시 시도하세요.";
const BREW_FAILED: &str = "Homebrew 요청 실패 · 실행 Mac의 권한과 네트워크를 확인하세요.";
const LIMIT: usize = 700_000;

pub(super) fn name(v: &str) -> bool {
    NAME.is_match(v)
}

pub(super) fn brew() -> Option<PathBuf> {
    ["/opt/homebrew/bin/brew", "/usr/local/bin/brew"]
        .into_iter()
        .find_map(|p| process::trusted(Path::new(p)))
}

struct Brew<'a> {
    settings: &'a Settings,
    executable: &'a Path,
    temp: storage::TempDir,
    install: bool,
}

impl<'a> Brew<'a> {
    fn new(settings: &'a Settings, executable: &'a Path, install: bool) -> Result<Self> {
        Ok(Self {
            settings,
            executable,
            temp: storage::TempDir::new(&settings.base, "brew")?,
            install,
        })
    }

    fn call(&self, args: &[&str]) -> Result<String> {
        let mut cmd = process::command(self.settings, self.executable, self.temp.path());
        cmd.args(args)
            .env("TMPDIR", self.temp.path())
            .env("HOMEBREW_NO_INSTALLED_DEPENDENTS_CHECK", "1")
            .env("HOMEBREW_NO_AUTO_UPDATE", "1")
            .env("HOMEBREW_API_AUTO_UPDATE_SECS", "86400")
            .env("HOMEBREW_NO_BOTTLE_SOURCE_FALLBACK", "1")
            .env("HOMEBREW_NO_INSTALL_CLEANUP", "1")
            .env("HOMEBREW_NO_ANALYTICS", "1")
            .env("HOMEBREW_NO_ENV_HINTS", "1");
        if self.install {
            cmd.env("HOMEBREW_CACHE", self.temp.path().join("cache"));
        }
        let seconds = match args.first() {
            Some(&"install" | &"upgrade") => 840,
            Some(&"fetch") => 300,
            // The private cache of an installation starts empty, so this loads the whole catalogue.
            Some(&"info") if self.install => 180,
            _ => 15,
        };
        let out = process::capture(cmd, seconds, LIMIT).map_err(|_| BREW_FAILED)?;
        Ok(String::from_utf8_lossy(&out).into_owned())
    }

    fn names(&self, kind: &str) -> Result<Vec<String>> {
        let word = if kind == "formula" {
            "formulae"
        } else {
            "casks"
        };
        let mut seen = BTreeSet::new();
        Ok(self
            .call(&[word])?
            .split_whitespace()
            .filter(|v| name(v) && seen.insert((*v).to_owned()))
            .map(str::to_owned)
            .collect())
    }

    fn installed(&self, kind: &str) -> Result<BTreeMap<String, String>> {
        Ok(self
            .call(&["list", "--versions", &format!("--{kind}")])?
            .lines()
            .filter_map(|line| {
                let mut words = line.split_whitespace();
                let key = words.next().filter(|v| name(v))?;
                let versions = words.collect::<Vec<_>>().join(", ");
                (!versions.is_empty()).then(|| (format!("{kind}:{key}"), versions))
            })
            .collect())
    }

    fn external(&self, kind: &str) -> Result<BTreeSet<String>> {
        let prefix = if kind == "formula" {
            "homebrew/core/"
        } else {
            "homebrew/cask/"
        };
        Ok(self
            .call(&["list", "--full-name", &format!("--{kind}")])?
            .split_whitespace()
            .filter_map(|v| {
                let (_, token) = v.rsplit_once('/')?;
                (!v.starts_with(prefix) && name(token)).then(|| format!("{kind}:{token}"))
            })
            .collect())
    }

    fn origin(&self, token: &str) -> Result<Value> {
        let qualified = format!("homebrew/core/{token}");
        let raw = self.call(&["info", "--json=v2", "--formula", &qualified])?;
        origin(&raw, token)
    }

    fn require_formula(&self, token: &str) -> Result<()> {
        // On a private, empty Homebrew cache, formulae can return success with
        // zero names. The qualified lookup loads the catalog before membership checks.
        self.origin(token)?;
        if !self.names("formula")?.iter().any(|v| v == token) {
            return Err("Homebrew 목록을 다시 확인하세요.".into());
        }
        Ok(())
    }

    fn outdated(&self) -> Result<Value> {
        let mut excluded = self.external("formula")?;
        excluded.extend(self.external("cask")?);
        let data: Value = serde_json::from_str(&self.call(&["outdated", "--json=v2"])?)
            .map_err(|_| BREW_FAILED)?;
        let mut result = Map::new();
        for (key, kind) in [("formulae", "formula"), ("casks", "cask")] {
            for row in data[key].as_array().ok_or(BREW_FAILED)? {
                if let Some(token) = row["name"].as_str().filter(|v| name(v)) {
                    let id = format!("{kind}:{token}");
                    if !excluded.contains(&id) {
                        if let Some(version) = row["current_version"]
                            .as_str()
                            .filter(|v| VERSION.is_match(v))
                        {
                            result.insert(id, json!(version));
                        }
                    }
                }
            }
        }
        Ok(json!(result))
    }
}

fn origin(raw: &str, token: &str) -> Result<Value> {
    let data: Value = serde_json::from_str(raw).map_err(|_| BREW_FAILED)?;
    let rows = data["formulae"].as_array().ok_or(BREW_FAILED)?;
    if rows.len() != 1 || rows[0]["tap"] != "homebrew/core" || rows[0]["full_name"] != token {
        return Err("Homebrew 공식 패키지의 출처를 확인할 수 없습니다.".into());
    }
    Ok(rows[0].clone())
}

pub(super) fn list(s: &Settings, brew: Option<&Path>) -> Result<Value> {
    let Some(exe) = brew else {
        return Ok(json!({"brew":false}));
    };
    let brew = Brew::new(s, exe, false)?;
    std::thread::scope(|scope| {
        let formulae = scope.spawn(|| brew.names("formula"));
        let casks = scope.spawn(|| brew.names("cask"));
        let versions = scope.spawn(|| brew.installed("formula"));
        let apps = scope.spawn(|| brew.installed("cask"));
        let upgrades = scope.spawn(|| brew.outdated().ok());
        let formulae = formulae.join().map_err(|_| BREW_FAILED)??;
        let casks = casks.join().map_err(|_| BREW_FAILED)??;
        let mut versions = versions.join().map_err(|_| BREW_FAILED)??;
        versions.extend(apps.join().map_err(|_| BREW_FAILED)??);
        Ok(
            json!({"formulae":formulae,"casks":casks,"versions":versions,
            "upgrades":upgrades.join().map_err(|_| BREW_FAILED)?}),
        )
    })
}

struct Operation<'a> {
    verb: &'a str,
    token: &'a str,
    approved: Value,
}

fn operation(req: &Value) -> Result<Operation<'_>> {
    let verb = req["operation"]
        .as_str()
        .filter(|v| matches!(*v, "install" | "upgrade"))
        .ok_or(BAD)?;
    let key = req["install"].as_str().ok_or(BAD)?;
    let (kind, token) = key.split_once(':').ok_or(BAD)?;
    if req["action"] != "toolchain"
        || req["confirm"] != format!("{verb}:{key}")
        || !name(token)
        || !req.as_object().is_some_and(|obj| {
            obj.keys().all(|k| {
                matches!(
                    k.as_str(),
                    "action" | "install" | "operation" | "confirm" | "upgrades"
                )
            })
        })
    {
        return Err(BAD.into());
    }
    if kind == "cask" {
        return Err("Cask는 자동 설치할 수 없습니다.".into());
    }
    if kind != "formula" {
        return Err(BAD.into());
    }
    let approved: Value = match req.get("upgrades") {
        None => json!({}),
        Some(v) => serde_json::from_str(v.as_str().ok_or(BAD)?).map_err(|_| BAD)?,
    };
    if !approved.as_object().is_some_and(|o| {
        o.iter()
            .all(|(k, v)| name(k) && v.as_str().is_some_and(|v| VERSION.is_match(v)))
    }) {
        return Err(BAD.into());
    }
    Ok(Operation {
        verb,
        token,
        approved,
    })
}

fn file_hash(path: &Path) -> Result<String> {
    if !storage::exact(path) {
        return Err("설치 파일을 확인하세요.".into());
    }
    let file = storage::open(path).map_err(|_| "설치 파일을 확인하세요.")?;
    let mut sha = Sha256::new();
    let n = std::io::copy(&mut file.take(4 * 1024 * 1024 * 1024 + 1), &mut sha)
        .map_err(|_| "설치 파일을 확인하세요.")?;
    if n > 4 * 1024 * 1024 * 1024 {
        return Err("설치 파일을 확인하세요.".into());
    }
    Ok(format!("{:x}", sha.finalize()))
}

fn official(info: &Value, token: &str, sha: &str) -> bool {
    let archive = format!("/blobs/sha256:{sha}");
    let versioned = token.replace('@', "/");
    info.pointer("/bottle/stable/files")
        .and_then(Value::as_object)
        .is_some_and(|m| {
            m.values().any(|b| {
                b["sha256"] == sha
                    && b["url"]
                        .as_str()
                        .and_then(|url| url.strip_prefix("https://ghcr.io/v2/homebrew/core/"))
                        .and_then(|url| url.strip_suffix(&archive))
                        .is_some_and(|repo| repo == token || repo == versioned)
            })
        })
}

fn attested(doc: &Value, file: &str, sha: &str) -> bool {
    doc.as_array().into_iter().flatten().any(|entry| {
        entry
            .pointer("/verificationResult/statement/subject")
            .and_then(Value::as_array)
            .is_some_and(|subjects| {
                subjects
                    .iter()
                    .any(|v| crate::host::bottle_subject(v, file, sha))
            })
    })
}

struct Bottle {
    path: PathBuf,
    sha: String,
    version: String,
}

impl Bottle {
    fn verify(
        brew: &Brew<'_>,
        gh: &Path,
        token: &str,
        session: &crate::host::bottles::Session,
    ) -> Result<Self> {
        let qualified = format!("homebrew/core/{token}");
        let info = brew.origin(token)?;
        if info["disabled"] == true || info["deprecated"] == true {
            return Err("지원이 종료된 패키지입니다.".into());
        }
        let stable = info["versions"]["stable"]
            .as_str()
            .filter(|v| VERSION.is_match(v))
            .ok_or("공식 바이너리 버전이 다릅니다.")?;
        let revision = info["revision"].as_u64().unwrap_or(0);
        let version = if revision > 0 {
            format!("{stable}_{revision}")
        } else {
            stable.into()
        };
        let path = PathBuf::from(
            brew.call(&["--cache", "--force-bottle", &qualified])?
                .trim(),
        );
        let cache = brew.temp.path().join("cache");
        let file = path
            .file_name()
            .and_then(|v| v.to_str())
            .ok_or("공식 바이너리가 필요합니다.")?;
        let file = PREFIX.replace(file, "");
        if !path.starts_with(&cache)
            || !file.starts_with(&format!("{token}--{version}."))
            || !ARCHIVE.is_match(&file)
        {
            return Err("공식 바이너리가 필요합니다.".into());
        }
        let file = file.into_owned();
        let path = if let Some(p) = session.hit(&file, &info, file_hash) {
            session.report(token, "cache");
            p
        } else {
            session.report(token, "fetch");
            brew.call(&["fetch", "--force-bottle", "--formula", &qualified])?;
            path
        };
        session.report(token, "check");
        let sha = file_hash(&path)?;
        if !official(&info, token, &sha) {
            return Err("공식 파일과 체크섬이 다릅니다.".into());
        }
        let tmp = storage::TempDir::new(&brew.settings.base, "attest")?;
        let mut cmd = process::command(brew.settings, gh, tmp.path());
        cmd.env("PATH", "/usr/bin:/bin")
            .env("GH_HOST", "github.com")
            .env("GH_PROMPT_DISABLED", "1")
            .arg("attestation")
            .arg("verify")
            .arg(&path)
            .args(["--repo", "Homebrew/homebrew-core", "--format", "json"]);
        let ok = process::capture(cmd, 60, LIMIT)
            .ok()
            .and_then(|data| serde_json::from_slice(&data).ok())
            .is_some_and(|doc| attested(&doc, &file, &sha));
        if !ok {
            return Err("GitHub 빌드 증명을 확인하지 못했습니다.".into());
        }
        session.save(&file, &sha, &path);
        Ok(Self { path, sha, version })
    }
}

fn dependencies(raw: &str, token: &str) -> Result<BTreeSet<String>> {
    std::iter::once(token)
        .chain(raw.split_whitespace())
        .map(|v| {
            let v = v.strip_prefix("homebrew/core/").unwrap_or(v);
            if !name(v) {
                return Err("외부 의존성은 설치할 수 없습니다.".into());
            }
            Ok(v.to_owned())
        })
        .collect()
}

pub(super) fn apply(s: &Settings, exe: Option<&Path>, req: &Value) -> Result<Value> {
    let op = operation(req)?;
    let exe = exe.ok_or(BAD)?;
    let _lock = storage::lock(
        &s.base.join("toolchain.lock"),
        libc::LOCK_EX | libc::LOCK_NB,
    )
    .map_err(|_| "다른 설치가 진행 중입니다.")?;
    let brew = Brew::new(s, exe, true)?;
    let target = format!("homebrew/core/{}", op.token);
    let key = format!("formula:{}", op.token);
    brew.require_formula(op.token)?;
    let excluded = brew.external("formula")?;
    let initial = brew.installed("formula")?;
    let before = initial.get(&key);
    if op.verb == "upgrade" && before.is_none() {
        return Err("설치 버전을 확인하세요.".into());
    }
    let raw = brew.call(&["deps", "--topological", "--full-name", "--formula", &target])?;
    let tokens = dependencies(&raw, op.token)?;
    if tokens.len() > 128
        || tokens
            .iter()
            .any(|v| excluded.contains(&format!("formula:{v}")))
    {
        return Err("외부 저장소 패키지는 직접 관리하세요.".into());
    }
    let gh = process::host(s, "gh").ok_or("실행 Mac에서 GitHub CLI 설치와 로그인이 필요합니다.")?;
    let session = crate::host::bottles::Session::new(&s.base, op.token, tokens.len())?;
    let prefix = PathBuf::from(brew.call(&["--prefix"])?.trim());
    let bottles = crate::host::bottles::verify(tokens.into_iter().collect(), |token| {
        session.report(token, "start");
        let b = Bottle::verify(&brew, &gh, token, &session)?;
        if initial
            .get(&format!("formula:{token}"))
            .is_some_and(|v| v.split(", ").any(|v| v == b.version))
        {
            session.check(&prefix, token, &b.version, &b.sha)?;
        }
        session.report(token, "verified");
        Ok(b)
    })?;
    let mut changes = BTreeMap::new();
    for (token, bottle) in &bottles {
        let upgrading_target = op.verb == "upgrade" && token == op.token;
        let needs_update = initial
            .get(&format!("formula:{token}"))
            .is_some_and(|vs| !vs.split(", ").any(|v| v == bottle.version));
        if needs_update || upgrading_target {
            let users = brew.call(&[
                "uses",
                "--installed",
                "--recursive",
                "--formula",
                &format!("homebrew/core/{token}"),
            ])?;
            if !users.trim().is_empty() {
                return Err(format!("다른 설치 패키지가 사용 중입니다 · {token}"));
            }
        }
        if needs_update || upgrading_target {
            changes.insert(token.as_str(), bottle.version.as_str());
        }
    }
    if changes.iter().any(|(token, v)| op.approved[*token] != *v) {
        return Ok(json!({"upgradeNeeded":changes}));
    }
    if brew.installed("formula")? != initial {
        return Err("설치 버전을 확인하세요.".into());
    }
    for bottle in bottles.values() {
        if file_hash(&bottle.path)? != bottle.sha {
            return Err("설치 파일이 변경되었습니다.".into());
        }
    }
    let planned: Vec<_> = crate::host::order(&raw, op.token)
        .filter(|&token| {
            (op.verb == "upgrade" && token == op.token)
                || changes.contains_key(token)
                || !initial.contains_key(&format!("formula:{token}"))
        })
        .collect();
    for (index, &token) in planned.iter().enumerate() {
        let b = &bottles[token];
        session.installing(token, index + 1, planned.len());
        crate::host::pour(&b.path, &b.sha, |args| brew.call(args))?;
        session.poured(&prefix, token, &b.version, &b.sha)?;
    }
    let after = brew.installed("formula")?;
    let mut checked = BTreeMap::new();
    for (token, bottle) in bottles {
        if !after
            .get(&format!("formula:{token}"))
            .is_some_and(|v| v.split(", ").any(|v| v == bottle.version))
        {
            return Err(format!("설치 버전 확인 실패 · {token}"));
        }
        checked.insert(token, bottle.version);
    }
    if (op.verb == "upgrade" || before.is_none()) && after.get(&key) == before {
        return Err("설치 버전을 확인하세요.".into());
    }
    Ok(json!({"verified":checked,"cacheHits":session.hits()}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cold_install_cache_requires_official_metadata_and_membership() {
        use std::{fs, os::unix::fs::PermissionsExt};
        let (_root, settings) = super::super::tests::fixture();
        let exe = settings.base.join("brew");
        fs::write(
            &exe,
            r#"#!/bin/sh
set -eu
case "$1" in
info)
    test "$2 $3 $4" = "--json=v2 --formula homebrew/core/numpy"
    mkdir -p "$HOMEBREW_CACHE"
    echo numpy > "$HOMEBREW_CACHE/catalog"
    echo '{"formulae":[{"full_name":"numpy","tap":"homebrew/core"}]}'
    ;;
formulae) if test -f "$HOMEBREW_CACHE/catalog"; then cat "$HOMEBREW_CACHE/catalog"; fi ;;
*) exit 1 ;;
esac
"#,
        )
        .unwrap();
        fs::set_permissions(&exe, fs::Permissions::from_mode(0o700)).unwrap();
        let brew = Brew::new(&settings, &exe, true).unwrap();
        assert!(brew.names("formula").unwrap().is_empty());
        brew.require_formula("numpy").unwrap();
        assert!(brew.require_formula("unknown").is_err());
        let script = fs::read_to_string(&exe).unwrap();
        for bad in [
            script.replace("echo numpy", "echo other"),
            script.replace("homebrew/core\"", "third/tap\""),
        ] {
            fs::write(&exe, bad).unwrap();
            assert!(brew.require_formula("numpy").is_err());
        }
    }

    #[test]
    fn enforce_package_boundary() {
        let good = json!({"action":"toolchain","operation":"install","install":"formula:node","confirm":"install:formula:node"});
        assert_eq!(operation(&good).unwrap().token, "node");
        for token in ["formula:other/tap/node", "formula:--help", "cask:node"] {
            let mut req = good.clone();
            req["install"] = json!(token);
            req["confirm"] = json!(format!("install:{token}"));
            assert!(operation(&req).is_err());
        }
        assert!(dependencies("external/tap/node", "pnpm").is_err());
        assert!(origin(
            r#"{"formulae":[{"tap":"other/tap","full_name":"node"}]}"#,
            "node"
        )
        .is_err());
        let sha = "00";
        let info = json!({"bottle":{"stable":{"files":{"mac":{"url":"https://ghcr.io/v2/homebrew/core/node/blobs/sha256:00","sha256":sha}}}}});
        assert!(official(&info, "node", sha));
        assert!(!official(&info, "other", sha));
        assert!(attested(
            &json!([{"verificationResult":{"statement":{"subject":[{"name":"node.bottle.tar.gz","digest":{"sha256":sha}}]}}}]),
            "node.bottle.tar.gz",
            sha
        ));
        assert!(!attested(&json!([]), "node.bottle.tar.gz", sha));
    }
}
