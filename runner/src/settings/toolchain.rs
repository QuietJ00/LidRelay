use super::{capabilities, codex_update, packages, process, storage, Result, Settings};
use regex::Regex;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

pub(super) const ERROR: &str = "프로젝트를 처리할 수 없습니다. 새로고침 후 다시 시도하세요.";
const INSTALL: &[&str] = &[
    "node", "pnpm", "uv", "go", "rust", "cmake", "gradle", "maven",
];
const SYSTEM: &[&str] = &["/usr/bin", "/bin", "/usr/sbin", "/sbin"];
const USER: &[&str] = &[
    ".local/bin",
    ".cargo/bin",
    ".bun/bin",
    "go/bin",
    ".dotnet/tools",
    ".npm-global/bin",
    ".volta/bin",
    ".pyenv/shims",
    ".asdf/shims",
    ".local/share/mise/shims",
    "Library/pnpm",
];
const TOOLS: &[(&str, &str, &str, &[&str])] = &[
    ("node", "Node.js", "node", &["web", "node", "desktop"]),
    ("pnpm", "pnpm", "pnpm", &["web", "node"]),
    ("python", "Python", "python3", &["python"]),
    ("uv", "uv", "uv", &["python"]),
    ("go", "Go", "go", &["go"]),
    ("rust", "Rust", "cargo", &["rust", "desktop"]),
    ("cmake", "CMake", "cmake", &["cpp"]),
    ("gradle", "Gradle", "gradle", &["jvm", "android"]),
    ("maven", "Maven", "mvn", &["jvm"]),
    ("ruby", "Ruby", "ruby", &["ruby"]),
    ("dotnet", ".NET", "dotnet", &["dotnet"]),
    ("flutter", "Flutter", "flutter", &["flutter"]),
    ("openjdk", "OpenJDK", "javac", &["jvm", "android"]),
    (
        "android-commandlinetools",
        "Android SDK · sdkmanager",
        "sdkmanager",
        &["android"],
    ),
    ("adb", "Android SDK · adb", "adb", &["android"]),
    ("swift", "Swift", "swift", &["swift", "ios", "macos"]),
    ("simctl", "Xcode · Simulator", "simctl", &["ios", "macos"]),
    ("docker", "Docker CLI", "docker", &[]),
];
static RUN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\Adev-[0-9]{8}-[0-9]{6}-[a-f0-9]{6}\z").unwrap());
static EXE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\A[\p{L}\p{N}_][\p{L}\p{N}_.+@-]{0,95}\z").unwrap());
static VERSION: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"/Cellar/[^/]+/([0-9][0-9a-z._-]*)/|/node-v([0-9.]+)-|/python([0-9]+\.[0-9]+)\z")
        .unwrap()
});
static SDK: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?m)^\s*(?:SDKROOT|SUPPORTED_PLATFORMS)\s*=\s*([^;]+)").unwrap());
static IOS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?m)^\s*import\s+UIKit\b|\.iOS\s*\(").unwrap());
static MAC: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?m)^\s*import\s+(?:AppKit|Cocoa)\b|\.macOS\s*\(").unwrap());
static COMMENTS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"//[^\n]*").unwrap());

pub(super) fn run_id(id: &str) -> bool {
    RUN.is_match(id)
}

fn paths(s: &Settings) -> Vec<PathBuf> {
    let mut seen = BTreeSet::new();
    USER.iter()
        .map(|d| s.home.join(d))
        .chain(
            ["/opt/homebrew/bin", "/usr/local/bin"]
                .into_iter()
                .map(PathBuf::from),
        )
        .chain(
            std::env::var_os("PATH")
                .into_iter()
                .flat_map(|p| std::env::split_paths(&p).collect::<Vec<_>>()),
        )
        .chain(SYSTEM.iter().map(PathBuf::from))
        .filter(|p| p.is_absolute() && p != Path::new("/") && seen.insert(p.clone()))
        .collect()
}

fn location(s: &Settings, dirs: &[PathBuf], exe: &str) -> bool {
    match exe {
        "swift" | "simctl" => {
            let Some(xcrun) = process::trusted(Path::new("/usr/bin/xcrun")) else {
                return false;
            };
            let mut cmd = process::command(s, &xcrun, Path::new("/"));
            cmd.args(["--find", exe]);
            process::capture(cmd, 5, 4096).is_ok()
        }
        "javac" => {
            if let Some(java_home) = process::trusted(Path::new("/usr/libexec/java_home")) {
                let mut cmd = process::command(s, &java_home, Path::new("/"));
                cmd.arg("-F");
                if process::capture(cmd, 5, 4096).is_ok() {
                    return true;
                }
            }
            dirs.iter()
                .filter(|p| !SYSTEM.iter().any(|v| p.as_path() == Path::new(v)))
                .any(|p| storage::executable(&p.join(exe)))
        }
        _ => dirs.iter().any(|p| storage::executable(&p.join(exe))),
    }
}

fn version_hint(dirs: &[PathBuf], exe: &str) -> Option<String> {
    let path = dirs
        .iter()
        .map(|p| p.join(exe))
        .find(|p| storage::executable(p))?
        .canonicalize()
        .ok()?;
    let m = VERSION.captures(path.to_str()?)?;
    (1..=3).find_map(|n| m.get(n)).map(|m| m.as_str().into())
}

fn discover(dirs: &[PathBuf]) -> (Vec<String>, Vec<String>) {
    let mut commands = BTreeMap::new();
    for d in dirs {
        let Ok(real) = d.canonicalize() else {
            continue;
        };
        let system = SYSTEM.iter().any(|p| real == Path::new(p));
        for entry in fs::read_dir(d).into_iter().flatten().flatten().take(32768) {
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            if !EXE.is_match(&name)
                || TOOLS.iter().any(|(_, _, exe, _)| *exe == name)
                || [
                    "claude",
                    "codex",
                    "agy",
                    "lidrelay",
                    "lidrelay-local",
                    "codex-code-mode-host",
                    "lidrelay-runner",
                ]
                .contains(&name.as_str())
                || commands.contains_key(&name)
                || !storage::executable(&entry.path())
            {
                continue;
            }
            commands.insert(name, system);
            if commands.len() >= 8192 {
                break;
            }
        }
        if commands.len() >= 8192 {
            break;
        }
    }
    let mut sorted: Vec<_> = commands.into_iter().collect();
    sorted.sort_by_key(|(k, _)| k.to_lowercase());
    let (extra, system): (Vec<_>, Vec<_>) = sorted.into_iter().partition(|(_, system)| !*system);
    (
        extra.into_iter().map(|(k, _)| k).collect(),
        system.into_iter().map(|(k, _)| k).collect(),
    )
}

fn recommendations(state: &Value) -> Vec<&'static str> {
    let mut files = BTreeMap::new();
    for key in ["original", "files"] {
        if let Some(map) = state[key].as_object() {
            files.extend(map);
        }
    }
    let names: HashSet<_> = files
        .keys()
        .map(|path| path.rsplit('/').next().unwrap_or(""))
        .collect();
    let has = |names_to_find: &[&str]| names_to_find.iter().any(|n| names.contains(n));
    let ext = |suffixes: &[&str]| {
        files
            .keys()
            .any(|p| suffixes.iter().any(|suffix| p.ends_with(suffix)))
    };
    let contents = |name: &str| {
        files
            .get(&name.to_owned())
            .and_then(|v| v.as_str())
            .unwrap_or("")
    };
    let mut kinds = HashSet::new();
    if has(&["index.html"]) || ext(&[".tsx", ".jsx", ".vue", ".svelte"]) {
        kinds.insert("web");
    }
    let mut settings = String::new();
    let mut swift = false;
    let (mut ios, mut mac) = (false, false);
    for (path, text) in &files {
        let Some(text) = text.as_str() else {
            continue;
        };
        if path.ends_with(".swift") {
            swift |= !text.is_empty();
            let source = if path.rsplit('/').next() == Some("Package.swift") {
                COMMENTS.replace_all(text, "")
            } else {
                text.into()
            };
            ios |= IOS.is_match(&source);
            mac |= MAC.is_match(&source);
        }
        if path.ends_with(".pbxproj") {
            for m in SDK.captures_iter(text) {
                settings.push_str(&m[1]);
                settings.push(' ');
            }
        }
    }
    if !settings.is_empty() {
        let tags: Vec<_> = settings
            .split(|c: char| !c.is_ascii_alphanumeric())
            .collect();
        ios = tags.contains(&"iphoneos") || tags.contains(&"iphonesimulator");
        mac = tags.contains(&"macosx");
    }
    if ios {
        kinds.insert("ios");
    }
    if mac {
        kinds.insert("macos");
    }
    if settings.is_empty() && swift && !ios && !mac {
        kinds.insert("swift");
    }
    let android = has(&["AndroidManifest.xml"])
        || files.iter().any(|(p, v)| {
            p.starts_with("android/")
                || ([".gradle", ".kts", ".kt", ".java"]
                    .iter()
                    .any(|s| p.ends_with(s))
                    && v.as_str().is_some_and(|v| {
                        v.contains("com.android.application") || v.contains("import android.")
                    }))
        });
    if android {
        kinds.insert("android");
    }
    if has(&["pubspec.yaml"]) && ext(&[".dart"]) {
        kinds.insert("flutter");
    }
    let desktop = has(&["tauri.conf.json"])
        || files.iter().any(|(p, v)| {
            p.rsplit('/').next() == Some("package.json")
                && v.as_str().is_some_and(|v| v.contains("\"electron\""))
        });
    if desktop {
        kinds.insert("desktop");
    }
    if has(&["package.json"]) && !desktop && !kinds.contains("web") {
        kinds.insert("node");
    }
    if has(&["go.mod"]) {
        kinds.insert("go");
    }
    if has(&["Cargo.toml"]) {
        kinds.insert("rust");
    }
    if !android && has(&["pom.xml", "build.gradle", "build.gradle.kts"]) {
        kinds.insert("jvm");
    }
    if ext(&[".csproj", ".sln"]) {
        kinds.insert("dotnet");
    }
    if has(&["CMakeLists.txt"]) {
        kinds.insert("cpp");
    }
    if has(&["pyproject.toml", "requirements.txt"]) {
        kinds.insert("python");
    }
    if has(&["Gemfile"]) {
        kinds.insert("ruby");
    }

    let mut result: Vec<_> = TOOLS
        .iter()
        .filter(|(_, _, _, targets)| targets.iter().any(|t| kinds.contains(t)))
        .filter_map(|(id, _, _, _)| match *id {
            "pnpm" if !has(&["pnpm-lock.yaml"]) && !contents("package.json").contains("pnpm@") => {
                None
            }
            "maven" if !has(&["pom.xml"]) => None,
            "gradle"
                if has(&["gradlew"])
                    || (kinds.contains("jvm")
                        && !names.iter().any(|n| n.starts_with("build.gradle"))) =>
            {
                None
            }
            _ => Some(*id),
        })
        .collect();
    if has(&["Dockerfile"]) {
        result.push("docker");
    }
    if has(&["yarn.lock"]) {
        result.push("yarn");
    }
    result
}

fn requested(state: &Value) -> Vec<String> {
    let mut seen = HashSet::new();
    state["info"]["requested_tools"]
        .as_array()
        .into_iter()
        .flatten()
        .take(8)
        .filter_map(Value::as_str)
        .filter(|v| packages::name(v) && seen.insert(*v))
        .map(str::to_owned)
        .collect()
}

fn snapshot(s: &Settings, id: &str) -> Result<Value> {
    if !run_id(id) {
        return Err("올바른 RUN_ID를 입력하세요.".into());
    }
    let dir = s.base.join("runs").join(id);
    if !storage::exact(&dir) {
        return Err(ERROR.into());
    }
    let data = storage::json(&dir.join("checkpoint.json"), 128 * 1024 * 1024)?.ok_or(ERROR)?;
    if data["info"]["run_id"] != id {
        return Err("체크포인트 ID 불일치".into());
    }
    Ok(data)
}

fn suggest(s: &Settings, req: &Value) -> Result<Value> {
    let db = s.projects()?;
    let run = req
        .get("run")
        .map(|v| v.as_str().filter(|id| run_id(id)).ok_or(ERROR))
        .transpose()?;
    let folder = if run.is_none() {
        req["folder"].as_str().ok_or(ERROR)?
    } else {
        ""
    };
    let mut ids: Vec<_> = db["runs"]
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(id, root)| {
            let thread = &db["threads"][root.as_str()?];
            (thread.is_object()
                && thread["trashed_at"].is_null()
                && run.map_or_else(
                    || thread["folder"].as_str().unwrap_or("") == folder,
                    |run| id == run,
                ))
            .then_some(id.as_str())
        })
        .collect();
    ids.sort_unstable();
    let (mut related, mut reqs) = (Vec::new(), Vec::new());
    for id in ids.into_iter().rev().take(5) {
        let state = match snapshot(s, id) {
            Ok(state) => state,
            // One damaged record must not hide what the other runs need.
            Err(_) if run.is_none() => continue,
            Err(error) => return Err(error),
        };
        if state["kind"] == "run" {
            for tool in recommendations(&state) {
                if !related.contains(&tool) {
                    related.push(tool);
                }
            }
        }
        for tool in requested(&state) {
            if !reqs.contains(&tool) {
                reqs.push(tool);
            }
        }
    }
    related.retain(|tool| {
        let alias = match *tool {
            "adb" => "android-platform-tools",
            "dotnet" => "dotnet-sdk",
            tool => tool,
        };
        !reqs
            .iter()
            .any(|name| name.split('@').next() == Some(alias))
    });
    Ok(json!({"recommendations":related,"requestedTools":reqs}))
}

fn keys(req: &Value, allowed: &[&str]) -> bool {
    req.as_object()
        .is_some_and(|req| req.keys().all(|k| allowed.contains(&k.as_str())))
}

pub(super) fn api(s: &Settings, req: &Value) -> Result<Value> {
    if req["action"] != "toolchain" {
        return Err(ERROR.into());
    }
    if req.get("_updateWorker").is_some() {
        return codex_update::worker(s, req);
    }
    if req["packages"] == "suggest" && keys(req, &["action", "packages", "folder", "run"]) {
        return suggest(s, req);
    }
    if let Some(owner) = req["installProgress"]
        .as_str()
        .filter(|_| keys(req, &["action", "installProgress"]))
    {
        return Ok(json!({"installProgress":crate::host::bottles::progress(&s.base,owner)}));
    }
    if req.get("operation").is_some() {
        return packages::apply(s, packages::brew().as_deref(), req);
    }
    let check = req["check"].as_str().unwrap_or("");
    let mut update = "";
    let mut auto = None;
    let mut run = None;
    let mut install = None;
    if req == &json!({"action":"toolchain","packages":"list"}) {
        return packages::list(s, packages::brew().as_deref());
    } else if let Some(id) = req["update"].as_str() {
        if !codex_update::IDS.contains(&id)
            || req != &json!({"action":"toolchain","update":id,"confirm":id})
        {
            return Err(ERROR.into());
        }
        update = id;
    } else if let Some(value) = req["automatic"].as_str() {
        if !matches!(value, "true" | "false")
            || req != &json!({"action":"toolchain","automatic":value,"confirm":value})
        {
            return Err(ERROR.into());
        }
        auto = Some(value == "true");
    } else if req.get("check").is_some() {
        if !matches!(check, "periodic" | "refresh") || !keys(req, &["action", "check"]) {
            return Err(ERROR.into());
        }
    } else if let Some(key) = req["install"].as_str() {
        if !INSTALL.contains(&key)
            || req["confirm"] != key
            || !keys(req, &["action", "install", "confirm", "run"])
        {
            return Err(ERROR.into());
        }
        install = Some(key);
        run = req
            .get("run")
            .map(|v| v.as_str().ok_or(ERROR))
            .transpose()?;
    } else {
        if !keys(req, &["action", "run"]) {
            return Err(ERROR.into());
        }
        run = req
            .get("run")
            .map(|v| v.as_str().ok_or(ERROR))
            .transpose()?;
    }
    let periodic = check == "periodic";
    let db = if periodic { Value::Null } else { s.projects()? };
    let mut related = Vec::new();
    let mut reqs = Vec::new();
    if let Some(id) = run {
        let root = db["runs"][id]
            .as_str()
            .filter(|_| run_id(id))
            .ok_or(ERROR)?;
        if !db["threads"][root]["trashed_at"].is_null() {
            return Err(ERROR.into());
        }
        let state = snapshot(s, id)?;
        if state["kind"] == "run" {
            related = recommendations(&state);
        }
        reqs = requested(&state);
    }
    let dirs = paths(s);
    let brew = packages::brew();
    if let Some(key) = install {
        if brew.is_none() {
            return Err(ERROR.into());
        }
        let exe = TOOLS
            .iter()
            .find(|(id, _, _, _)| *id == key)
            .ok_or(ERROR)?
            .2;
        if !location(s, &dirs, exe) {
            let reply = packages::apply(
                s,
                brew.as_deref(),
                &json!({"action":"toolchain","operation":"install",
                "install":format!("formula:{key}"),"confirm":format!("install:formula:{key}")}),
            )?;
            if reply.get("upgradeNeeded").is_some() {
                return Ok(reply);
            }
        }
    }
    let auto = codex_update::automatic(s, auto)?;
    let mut rows: Vec<_> = TOOLS.iter().map(|(key,name,exe,_)|json!({
        "id":key,"name":name,"found":location(s,&dirs,exe),
        "version":if periodic {None} else {version_hint(&dirs,exe)},
        "installable":brew.is_some() && INSTALL.contains(key),"relevant":related.contains(key)
    })).collect();
    let (extra, system) = if periodic {
        (Vec::new(), Vec::new())
    } else {
        discover(&dirs)
    };
    rows.extend(extra.iter().map(|v|json!({"id":format!("path:{v}"),"name":v,"found":true,"installable":false,"relevant":false})));
    let updates = std::thread::scope(|scope| {
        let jobs: Vec<_> = codex_update::IDS
            .into_iter()
            .map(|id| {
                (
                    id,
                    scope.spawn(move || codex_update::inspect(s, id, check, id == update)),
                )
            })
            .collect();
        jobs.into_iter()
            .map(|(id, job)| {
                let result = job.join().unwrap_or_else(|_| Err(ERROR.into()));
                if id == update {
                    result
                } else {
                    Ok(result.unwrap_or_else(|_| json!({"id":id,"state":"unknown"})))
                }
            })
            .collect::<Result<Vec<_>>>()
    })?;
    let worker = s.base.join("check-worker");
    let worker = storage::exact(&worker)
        && storage::executable(&worker)
        && fs::metadata(worker).is_ok_and(|m| m.uid() == storage::uid() && m.mode() & 0o077 == 0);
    Ok(
        json!({"folders":capabilities::folders(&db),"recommendations":related,"requestedTools":reqs,
        "tools":rows,"systemCommands":system,"cliUpdates":updates,"automaticCLI":auto,"codexCLI":updates[1],
        "worker":worker,"brew":brew.is_some()}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{symlink, PermissionsExt};

    #[test]
    fn suggestions_and_read_only_path_discovery() {
        let (_root, s) = super::super::tests::fixture();
        let id = "dev-20250101-000000-abcdef";
        let dir = s.base.join("runs").join(id);
        fs::create_dir_all(&dir).unwrap();
        storage::write(
            &s.base.join("projects.json"),
            json!({"runs":{id:"thread"},"threads":{"thread":{"folder":"f"}}})
                .to_string()
                .as_bytes(),
        )
        .unwrap();
        storage::write(
            &dir.join("checkpoint.json"),
            json!({"kind":"run","info":{"run_id":id,"requested_tools":["pnpm@9","vendor/tap"]},
            "files":{"src/view.tsx":"","pnpm-lock.yaml":"","Cargo.toml":"","Dockerfile":""}})
            .to_string()
            .as_bytes(),
        )
        .unwrap();
        let answer = api(
            &s,
            &json!({"action":"toolchain","packages":"suggest","folder":"f"}),
        )
        .unwrap();
        assert_eq!(answer["recommendations"], json!(["node", "rust", "docker"]));
        assert_eq!(answer["requestedTools"], json!(["pnpm@9"]));
        // A newer run without a readable record leaves the suggestions of the others alone.
        let gone = "dev-20250102-000000-abcdef";
        storage::write(
            &s.base.join("projects.json"),
            json!({"runs":{id:"thread",gone:"thread"},"threads":{"thread":{"folder":"f"}}})
                .to_string()
                .as_bytes(),
        )
        .unwrap();
        let again = json!({"action":"toolchain","packages":"suggest","folder":"f"});
        assert_eq!(api(&s, &again).unwrap(), answer);
        let one = json!({"action":"toolchain","packages":"suggest","run":gone});
        assert!(api(&s, &one).is_err());
        assert!(api(
            &s,
            &json!({"action":"toolchain","update":"../command","confirm":"../command"})
        )
        .is_err());
        assert!(api(
            &s,
            &json!({"action":"toolchain","install":"--force","confirm":"--force"})
        )
        .is_err());
        let d = s.base.join("bin");
        fs::create_dir(&d).unwrap();
        let path = d.join("z-custom");
        fs::write(&path, "not a command").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
        symlink(&path, d.join("cargo")).unwrap();
        assert_eq!(discover(&[d]), (vec!["z-custom".into()], vec![]));
    }
}
