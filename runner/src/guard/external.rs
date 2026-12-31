use super::files::{
    compact, error, executable, exists, file_sha, hex, json_at, member, open_regular, read_text,
    sha, Scratch,
};
use super::policy::{clean_note, secret};
use super::process::{capture, trusted_command, Control, Failure};
use serde_json::{json, Value};
use std::fs;
use std::io::Read;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

pub(super) fn external_request(action: &Value) -> Result<Value, String> {
    match action["tool"].as_str() {
        Some("github") => {
            let method = action.get("method").unwrap_or(&DEFAULT_METHOD);
            let method = method.as_str().ok_or("허용되지 않은 API 요청")?;
            let path = action["path"].as_str().unwrap_or_default();
            let path = path.strip_prefix('/').unwrap_or(path);
            let (target, query) = path
                .split_once('?')
                .map_or((path, None), |(p, q)| (p, Some(q)));
            // Only parameters that choose a page or a version of the same data.
            let narrows = |q: &str| {
                method == "GET"
                    && rx!(r"\A(?:ref|sha|path|recursive|per_page|page|state|since|until|sort|direction)=[A-Za-z0-9_./:-]{1,100}(?:&(?:ref|sha|path|recursive|per_page|page|state|since|until|sort|direction)=[A-Za-z0-9_./:-]{1,100}){0,7}\z").is_match(q)
            };
            if !rx!(r"\A(?:user|user/repos|repos/[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+(?:/[A-Za-z0-9_.-]+)*)\z").is_match(target)
                || target.split('/').any(|part| matches!(part, "." | ".."))
                || query.is_some_and(|q| !narrows(q))
            {
                return Err("잘못된 API 경로 · Use user, user/repos or repos/OWNER/NAME with its children. GET also takes ref, sha, path, recursive, per_page, page, state, since, until, sort and direction after a question mark. Use the web action for other public pages.".into());
            }
            let body = action.get("body").cloned().unwrap_or_else(|| json!({}));
            if !body.is_object() || !matches!(method, "GET" | "POST" | "PUT" | "PATCH") {
                return Err("허용되지 않은 API 요청".into());
            }
            if method != "GET"
                && !(path.starts_with("repos/")
                    || (method == "POST" && path == "user/repos" && body["private"] == true))
            {
                return Err("허용되지 않은 대상".into());
            }
            Ok(json!({
                "tool": "github", "method": method, "path": path,
                "body": if method == "GET" { json!({}) } else { body },
            }))
        }
        Some("download") => super::resource::request(action),
        Some("web") => Ok(json!({"tool": "web", "url": url(&action["url"])?})),
        _ => Err("허용되지 않은 API 요청".into()),
    }
}

static DEFAULT_METHOD: std::sync::LazyLock<Value> = std::sync::LazyLock::new(|| json!("GET"));

fn url(value: &Value) -> Result<&str, String> {
    let text = value.as_str().ok_or("HTTPS 주소가 필요합니다.")?;
    if !rx!(r"\Ahttps://[a-zA-Z0-9.-]+(?:/[^\s\x00-\x1f\x7f]*)?\z").is_match(text) {
        return Err("HTTPS 주소가 필요합니다.".into());
    }
    Ok(text)
}

fn read_settings(path: &Path) -> Result<Value, String> {
    if !exists(path) {
        return Ok(json!({}));
    }
    let settings = json_at(path, 524_288)?;
    if !settings.is_object() {
        return Err("설정 파일을 확인하세요.".into());
    }
    Ok(settings)
}

pub(super) fn catalog(base: &Path) -> Result<Value, String> {
    let path = base.join("projects.json");
    if exists(&path) {
        let catalog = json_at(&path, 32 * 1024 * 1024)?;
        if catalog["runs"].is_object() && catalog["threads"].is_object() {
            return Ok(catalog);
        }
        return Err("프로젝트 설정 파일을 확인하세요.".into());
    }
    Ok(json!({"runs": {}, "threads": {}}))
}

fn ids(values: &Value) -> bool {
    values
        .as_array()
        .is_some_and(|list| list.iter().all(|v| hex(v.as_str(), 64)))
}

fn valid_policy(value: &Value) -> bool {
    value.as_object().is_some_and(|obj| obj.len() == 5)
        && value["automatic"].is_boolean()
        && value["browser"].is_boolean()
        && matches!(value["team"].as_str(), Some("off" | "manual" | "auto"))
        && ids(&value["enabled"])
        && ids(&value["servers"])
}

/// The project that the run belongs to, or an empty text.
pub(super) fn folder(base: &Path, state: &Value) -> Result<String, String> {
    let db = catalog(base)?;
    let id = state["info"]["run_id"].as_str().unwrap_or_default();
    let parent = state["parent_run"].as_str().unwrap_or_default();
    let root = db["runs"][id]
        .as_str()
        .or_else(|| db["runs"][parent].as_str());
    Ok(root
        .and_then(|root| db["threads"][root]["folder"].as_str())
        .or_else(|| state["folder_id"].as_str())
        .unwrap_or_default()
        .to_owned())
}

fn load_policy(base: &Path, state: &Value) -> Result<Value, String> {
    let all = read_settings(&base.join("capabilities.json"))?;
    let map = all.as_object().ok_or("설정 파일을 확인하세요.")?;
    if !map.values().all(valid_policy) {
        return Err("설정 파일을 확인하세요.".into());
    }
    let folder = folder(base, state)?;
    let folder = folder.as_str();
    let modes = read_settings(&base.join("team-modes.json"))?;
    if !modes.as_object().is_some_and(|obj| {
        obj.values()
            .all(|mode| matches!(mode.as_str(), Some("off" | "manual" | "auto")))
    }) {
        return Err("AI 협업 설정 오류".into());
    }
    let mut preferences = map
        .get(folder)
        .or_else(|| map.get(""))
        .cloned()
        .unwrap_or_else(defaults);
    if exists(&base.join("team-modes.json")) {
        preferences["team"] = modes
            .get(folder)
            .or_else(|| modes.get(""))
            .cloned()
            .unwrap_or(json!("manual"));
    } else {
        preferences["team"] = map
            .get(folder)
            .or_else(|| map.get(""))
            .map_or(json!("manual"), |v| v["team"].clone());
    }
    Ok(preferences)
}

fn defaults() -> Value {
    json!({"enabled": [], "automatic": true, "team": "manual", "browser": false, "servers": []})
}

fn capabilities(base: &Path, state: &mut Value) -> Value {
    if state["capability_run"] == state["info"]["run_id"] && valid_policy(&state["capabilities"]) {
        return state["capabilities"].clone();
    }
    state["capability_run"] = state["info"]["run_id"].clone();
    super::remove(state, "helpers");
    super::remove(state, "collaboration");
    let prefs = load_policy(base, state).unwrap_or_else(|_| {
        state["capability_warning"] = json!("스킬 및 도구 설정을 읽지 못해 확장을 끕니다.");
        let mut prefs = defaults();
        prefs["team"] = json!("off");
        prefs
    });
    state["capabilities"] = prefs.clone();
    prefs
}

fn config_binding(base: &Path, server: &str) -> Result<(Value, String), String> {
    let raw = read_text(&base.join("mcp-servers.json"), 65_535, true)?;
    let servers = member(&raw, "mcpServers").ok_or("MCP 설정 오류")?;
    let entry = member(servers, server).ok_or("MCP 설정 오류")?;
    let value: Value = serde_json::from_str(entry).map_err(error)?;
    let obj = value.as_object().ok_or("MCP 설정 오류")?;
    let path = value["command"]
        .as_str()
        .map(Path::new)
        .ok_or("MCP 설정 오류")?;
    let valid_name = |name: &str| rx!(r"\A[a-zA-Z0-9][a-zA-Z0-9._-]{0,79}\z").is_match(name);
    if !valid_name(server)
        || !obj
            .keys()
            .all(|key| matches!(key.as_str(), "command" | "args" | "tools"))
        || !path.is_absolute()
        || !executable(path)
        || !value["tools"].as_array().is_some_and(|tools| {
            (1..=64).contains(&tools.len())
                && tools.iter().all(|t| t.as_str().is_some_and(valid_name))
        })
        || !value.get("args").is_none_or(|a| {
            a.as_array().is_some_and(|args| {
                args.iter()
                    .all(|arg| arg.as_str().is_some_and(|s| !s.contains('\0')))
            })
        })
    {
        return Err("MCP 설정 오류".into());
    }
    let ordered = rx!(r#""(?:[^"\\]|\\.)*""#)
        .replace_all(&compact(entry), |c: &regex::Captures<'_>| {
            serde_json::from_str::<Value>(&c[0]).map_or_else(|_| c[0].to_owned(), |v| v.to_string())
        })
        .into_owned();
    let binding = sha(format!("[{},{}]", json!(server), ordered));
    Ok((value, binding))
}

pub(super) fn extension_request(
    base: &Path,
    state: &mut Value,
    action: &Value,
    job: &Path,
) -> Result<Value, String> {
    let prefs = capabilities(base, state);
    if action["tool"] == "mcp" {
        let server = action["server"].as_str().ok_or("MCP 서버를 확인하세요.")?;
        let (config, binding) = config_binding(base, server)?;
        let name = action["name"].as_str().ok_or("MCP 도구를 확인하세요.")?;
        if !super::includes(&prefs["servers"], &binding)
            || (name != "tools/list" && !super::includes(&config["tools"], name))
            || !action["arguments"].is_object()
        {
            return Err("허용되지 않은 MCP 요청입니다.".into());
        }
        return Ok(json!({
            "tool": "mcp", "server": server, "name": name, "arguments": action["arguments"],
            "binding": binding, "method": if name == "tools/list" {"GET"} else {"CALL"},
        }));
    }
    if action["tool"] != "browser"
        || prefs["browser"] != true
        || !executable(&base.join("browser-runtime/bin/python"))
    {
        return Err("브라우저 설정을 확인하세요.".into());
    }
    let steps = action.get("steps").cloned().unwrap_or_else(|| json!([]));
    if !steps.as_array().is_some_and(|steps| {
        steps.len() <= 8
            && steps.iter().all(|step| {
                step.as_object().is_some_and(|obj| {
                    ((obj.len() == 1 && (obj.contains_key("click") || obj.contains_key("wait")))
                        || (obj.len() == 2
                            && obj.contains_key("fill")
                            && obj.contains_key("value")))
                        && obj.values().all(|v| {
                            v.as_str()
                                .is_some_and(|s| (1..=400).contains(&s.len()) && !s.contains('\0'))
                        })
                })
            })
    }) {
        return Err("잘못된 브라우저 동작입니다.".into());
    }
    let interactive = steps
        .as_array()
        .unwrap()
        .iter()
        .any(|step| step.get("wait").is_none());
    let method = if interactive { "INTERACT" } else { "GET" };
    let mut request = json!({"tool": "browser", "steps": steps, "method": method});
    if let Some(file) = action.get("file") {
        let name = file.as_str().ok_or("잘못된 HTML 경로입니다.")?;
        if name.len() > 180
            || !name.ends_with(".html")
            || action.get("url").is_some()
            || !crate::rules::scope(name)
        {
            return Err("잘못된 HTML 경로입니다.".into());
        }
        let work = super::shell::workspace(job)?;
        let src = work.join(name);
        if fs::canonicalize(&src).map_err(error)? != src {
            return Err("잘못된 HTML 경로입니다.".into());
        }
        let file = open_regular(&src)?;
        let info = file.metadata().map_err(error)?;
        if info.nlink() != 1 || info.len() > 2_000_000 {
            return Err("잘못된 HTML 파일입니다.".into());
        }
        let mut data = Vec::new();
        file.take(2_000_001).read_to_end(&mut data).map_err(error)?;
        if data.len() > 2_000_000 {
            return Err("HTML 파일 크기 한도를 초과했습니다.".into());
        }
        request["file"] = json!(name);
        request["sha256"] = json!(sha(data));
    } else {
        request["url"] = json!(url(&action["url"])?);
    }
    Ok(request)
}

pub(super) fn check_description(description: &str) -> Result<(), String> {
    if description.len() > 3800
        || secret(description)
        || description.contains(|c| matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
    {
        return Err("요청 크기 또는 민감정보 확인 필요".into());
    }
    Ok(())
}

pub(super) fn impact(request: &Value) -> &'static str {
    match request["tool"].as_str() {
        Some("download") => "공개 파일을 검사한 뒤 이 작업에서만 읽을 수 있도록 저장합니다.",
        Some("mcp") => "연결된 외부 도구에 입력을 전달합니다. 계정 데이터가 변경될 수 있습니다.",
        Some("browser") => "격리 브라우저에서 화면과 동작을 확인합니다.",
        _ if mutating(request) => {
            "GitHub에 아래 내용을 전송해 계정의 데이터를 생성하거나 변경합니다."
        }
        _ => "지정한 주소에서 데이터를 한 번 읽습니다.",
    }
}

/// Why a page could not be read, in the words of our own helper. The address of a redirect
/// loses its query, which may hold a key.
fn web_refusal(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    let line = text.lines().next_back().unwrap_or_default();
    let line = rx!(r"(https://[^\s?#]*)[?#]\S*").replace_all(line, "$1");
    let line = clean_note(line.trim(), 300);
    if line.is_empty() || secret(&line) {
        "웹 페이지를 읽지 못했습니다.".into()
    } else {
        format!("웹 조회 실패 · {line}")
    }
}

pub(super) fn mutating(request: &Value) -> bool {
    request
        .get("method")
        .and_then(Value::as_str)
        .is_some_and(|m| m != "GET")
}

pub(super) fn dispatch(
    base: &Path,
    job: &Path,
    state: &mut Value,
    request: &Value,
) -> Result<Value, Failure> {
    if request["tool"] == "download" {
        return match super::resource::fetch(job, state, request) {
            Err(Failure::Io(_)) => {
                Ok(json!({"exit":1,"output":"다운로드 저장 경로를 확인하세요.","explained":true}))
            }
            other => other,
        };
    }
    let extension = matches!(request["tool"].as_str(), Some("mcp" | "browser"));
    let browser = request["tool"] == "browser";
    if extension && !extension_request(base, state, request, job).is_ok_and(|v| v == *request) {
        return Ok(
            json!({"exit": 1, "output": "도구 설정 또는 입력이 변경되었습니다.", "not_started": true, "explained": true}),
        );
    }
    let control = Control::new(job, state);
    let failed = |message: &str| json!({"exit": 1, "output": message, "not_started": true, "explained": true});
    let tag = if extension { "extension" } else { "external" };
    let scratch = match Scratch::file(job, tag, request.to_string().as_bytes()) {
        Ok(scratch) => scratch,
        Err(_) => return Ok(failed("도구 요청을 저장할 수 없습니다.")),
    };
    let runtime = if browser {
        "browser-runtime"
    } else {
        "doc-runtime"
    };
    let script = if extension {
        "extension_tools.py"
    } else {
        "agent_http.py"
    };
    let mut command = match trusted_command(&base.join(runtime).join("bin/python"), job) {
        Ok(command) => command,
        Err(_) => return Ok(failed("도구 실행 환경을 확인하세요.")),
    };
    command
        .args(["-I", "-B"])
        .arg(base.join(script))
        .arg(scratch.path());
    let result = match capture(command, control, if extension { 75 } else { 60 }, false) {
        Ok(result) => result,
        Err(Failure::Stopped) => return Err(Failure::Stopped),
        Err(_) => {
            return Ok(
                json!({"exit": 1, "output": "도구 실행 결과를 확인할 수 없습니다.", "explained": true}),
            )
        }
    };
    if request["tool"] == "mcp" && result.exit == 78 {
        return Ok(failed(
            "MCP 연결 실패 · 실행 Mac의 로그인과 설정을 확인하세요.",
        ));
    }
    if browser {
        let image = scratch.path().with_extension("json.png");
        let stored = (|| {
            if result.exit != 0 {
                return Ok(());
            }
            let file = open_regular(&image)?;
            let info = file.metadata().map_err(error)?;
            if info.nlink() != 1 || info.len() > 8 * 1024 * 1024 {
                return Err("스크린샷 크기 한도 초과".to_owned());
            }
            let dest = super::shell::workspace(job)?.join("screenshot.png");
            if exists(&dest) {
                let dest_info = fs::symlink_metadata(&dest).map_err(error)?;
                if !dest_info.is_file() || dest_info.nlink() != 1 {
                    return Err("스크린샷 저장 경로 오류".into());
                }
            }
            let digest = file_sha(&image)?;
            fs::rename(&image, &dest).map_err(error)?;
            state["browser_image"] = json!(digest);
            Ok(())
        })();
        let _ = fs::remove_file(image);
        if stored.is_err() {
            return Ok(
                json!({"exit": 1, "output": "도구 실행 결과를 확인할 수 없습니다.", "explained": true}),
            );
        }
    }
    if request["tool"] == "web" && result.exit != 0 {
        return Ok(
            json!({"exit": result.exit, "output": web_refusal(result.err.bytes()), "explained": true}),
        );
    }
    let bytes = if result.exit == 0 {
        result.out.bytes()
    } else {
        result.err.bytes()
    };
    Ok(json!({"exit": result.exit, "output": clean_note(&String::from_utf8_lossy(bytes), 5500)}))
}
