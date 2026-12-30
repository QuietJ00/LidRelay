//! Register and remove MCP servers in mcp-servers.json on the execution Mac.
use super::{
    capabilities::{fields, NAME},
    process, storage, Result, Settings,
};
use serde_json::{json, Value};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

const FILE: &str = "mcp-servers.json";
const LIMIT: usize = 65_535;
const BROKEN: &str = "mcp-servers.json의 형식, 소유자, 권한(600)을 확인하세요.";

/// The optional bridge that connects a web address over stdio.
pub(super) fn bridge(s: &Settings) -> Option<PathBuf> {
    let path = s.base.join("mcp-runtime/node_modules/.bin/mcp-remote");
    storage::executable(&path).then_some(path)
}

fn web(url: &str) -> bool {
    // An address with an account, a query or a fragment can carry a credential.
    url.len() <= 300
        && url
            .strip_prefix("https://")
            .and_then(|rest| rest.split('/').next())
            .is_some_and(|host| {
                !host.is_empty()
                    && host
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':'))
            })
        && url
            .chars()
            .all(|c| c.is_ascii_graphic() && !matches!(c, '?' | '#' | '@' | '\\'))
}

fn target(s: &Settings, req: &Value) -> Result<(PathBuf, Vec<String>)> {
    if let Some(url) = req["url"].as_str() {
        if !web(url) {
            return Err("https:// 주소를 입력하세요. 계정, 토큰, ?, #은 넣을 수 없습니다.".into());
        }
        let bridge = bridge(s)
            .ok_or("실행 Mac에서 bash setup-tools.sh (local|remote) mcp를 먼저 실행하세요.")?;
        return Ok((bridge, vec![url.into()]));
    }
    let command = req["command"].as_str().unwrap_or("");
    let path = if NAME.is_match(command) {
        process::locate(s, command)
    } else {
        Some(PathBuf::from(command))
            .filter(|p| p.is_absolute() && process::trusted(p).is_some())
    }
    .ok_or("실행 Mac에 있는 실행 파일의 전체 경로를 입력하세요. 다른 사용자가 수정할 수 있는 파일은 쓸 수 없습니다.")?;
    let args: Option<Vec<String>> = match &req["args"] {
        Value::Null => Some(vec![]),
        Value::Array(list) if list.len() <= 24 => list
            .iter()
            .map(|v| {
                v.as_str()
                    .filter(|a| a.len() <= 500 && !a.chars().any(char::is_control))
                    .map(str::to_owned)
            })
            .collect(),
        _ => None,
    };
    Ok((
        path,
        args.ok_or("인수를 확인하세요. 한 줄에 하나씩 최대 24개입니다.")?,
    ))
}

/// Starts the server once to read its tool names. Registers nothing.
pub(super) fn tools(s: &Settings, req: &Value) -> Result<Value> {
    let (path, args) = target(s, req)?;
    let dir = storage::TempDir::new(&s.base, "mcp")?;
    let file = dir.path().join("request.json");
    let body = json!({"tool":"mcp-tools","command":path,"args":args});
    storage::write(&file, body.to_string().as_bytes())?;
    let mut cmd = process::command(s, &s.base.join("doc-runtime/bin/python"), Path::new("/"));
    cmd.args(["-I", "-B"])
        .arg(s.base.join("extension_tools.py"))
        .arg(&file);
    // The client stops waiting after 42 seconds.
    let found = process::capture(cmd, 32, 65_536)
        .ok()
        .and_then(|out| serde_json::from_slice::<Value>(&out).ok())
        .filter(Value::is_array)
        .ok_or("서버에서 도구 목록을 받지 못했습니다. 실행 Mac에서 로그인했는지 확인하거나 도구 이름을 직접 입력하세요.")?;
    Ok(json!({ "tools": found }))
}

fn read(s: &Settings) -> Result<String> {
    let path = s.base.join(FILE);
    if std::fs::symlink_metadata(&path).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound) {
        return Ok(r#"{"mcpServers":{}}"#.into());
    }
    let file = storage::open(&path).map_err(|_| BROKEN)?;
    if !file
        .metadata()
        .is_ok_and(|m| m.is_file() && m.uid() == storage::uid() && m.mode() & 0o077 == 0)
    {
        return Err(BROKEN.into());
    }
    let raw = String::from_utf8(storage::bounded(file, LIMIT)?).map_err(|_| BROKEN)?;
    let valid = serde_json::from_str::<Value>(&raw).is_ok_and(|v| v["mcpServers"].is_object());
    valid.then_some(raw).ok_or_else(|| BROKEN.into())
}

fn join<'a>(rows: impl Iterator<Item = (&'a str, &'a str)>) -> String {
    let rows: Vec<_> = rows
        .map(|(key, raw)| format!("{}:{raw}", json!(key)))
        .collect();
    format!("{{{}}}", rows.join(","))
}

/// Other entries keep their exact text. Their approval is bound to it.
fn rewrite(
    s: &Settings,
    change: impl FnOnce(&mut Vec<(String, String)>) -> Result<()>,
) -> Result<()> {
    let raw = read(s)?;
    let top = fields(&raw).ok_or(BROKEN)?;
    let servers = top
        .iter()
        .rev()
        .find(|(k, _)| k == "mcpServers")
        .ok_or(BROKEN)?;
    let mut rows: Vec<(String, String)> = fields(servers.1)
        .ok_or(BROKEN)?
        .into_iter()
        .map(|(k, v)| (k, v.to_owned()))
        .collect();
    change(&mut rows)?;
    let servers = join(rows.iter().map(|(k, v)| (k.as_str(), v.as_str())));
    let others = top
        .iter()
        .filter(|(k, _)| k != "mcpServers")
        .map(|(k, v)| (k.as_str(), *v));
    let text = join(others.chain([("mcpServers", servers.as_str())]));
    if text.len() > LIMIT {
        return Err("MCP 설정 크기 한도 초과".into());
    }
    storage::write(&s.base.join(FILE), text.as_bytes())
}

pub(super) fn add(s: &Settings, req: &Value) -> Result<()> {
    let name = req["name"]
        .as_str()
        .filter(|n| NAME.is_match(n))
        .ok_or("이름은 영문, 숫자, 점, 밑줄, 하이픈으로 입력하세요.")?;
    let mut seen = std::collections::HashSet::new();
    let tools = req["tools"]
        .as_array()
        .filter(|list| {
            (1..=64).contains(&list.len())
                && list.iter().all(|t| {
                    t.as_str()
                        .is_some_and(|t| NAME.is_match(t) && seen.insert(t))
                })
        })
        .ok_or("사용할 도구를 1개 이상 64개 이하로 선택하세요.")?;
    let (path, args) = target(s, req)?;
    let entry = json!({"command":path,"args":args,"tools":tools}).to_string();
    rewrite(s, |rows| {
        if rows.iter().any(|(k, _)| k == name) {
            return Err("같은 이름의 연결이 있습니다. 먼저 제거하거나 다른 이름을 쓰세요.".into());
        }
        rows.push((name.to_owned(), entry));
        Ok(())
    })
}

pub(super) fn remove(s: &Settings, name: &str) -> Result<()> {
    rewrite(s, |rows| {
        let count = rows.len();
        rows.retain(|(k, _)| k != name);
        (rows.len() < count)
            .then_some(())
            .ok_or_else(|| "연결을 찾지 못했습니다. 다시 불러오세요.".into())
    })
}

#[cfg(test)]
mod tests {
    use super::super::{capabilities::api, tests::fixture};
    use super::*;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    fn program(path: &Path, body: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, body).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
    }

    fn act(s: &Settings, mut req: Value) -> Result<Value> {
        req["revision"] = api(s, &json!({})).unwrap()["revision"].clone();
        api(s, &req)
    }

    #[test]
    fn adding_and_removing_keeps_other_servers_enabled() {
        let (_root, s) = fixture();
        let exe = s.base.join("server");
        program(&exe, "#!/bin/sh\n");
        // Key order and an unknown top-level field were written by hand.
        let hand = format!(
            r#"{{"note": 1, "mcpServers": {{"old": {{"tools": ["read"], "command": {}}}}}}}"#,
            json!(exe)
        );
        storage::write(&s.base.join(FILE), hand.as_bytes()).unwrap();
        let old = api(&s, &json!({})).unwrap()["servers"][0]["id"].clone();
        let made = act(
            &s,
            json!({"action":"mcpAdd","name":"new","command":exe,"args":["--x"],"tools":["look"]}),
        )
        .unwrap();
        assert_eq!(made["servers"].as_array().unwrap().len(), 2);
        assert!(made["servers"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v["id"] == old));
        let id = made["servers"]
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v["name"] == "new")
            .unwrap()["id"]
            .clone();
        let mode = fs::metadata(s.base.join(FILE)).unwrap().mode();
        assert_eq!(mode & 0o777, 0o600);
        let policy = json!({"enabled":[],"automatic":true,"team":"manual","browser":false,"servers":[old, id]});
        act(
            &s,
            json!({"action":"save","skillsOnly":true,"scope":"","policy":policy}),
        )
        .unwrap();

        let add =
            json!({"action":"mcpAdd","name":"new","command":exe,"args":["--x"],"tools":["look"]});
        assert!(act(&s, add.clone()).is_err(), "never replaces silently");
        let gone = act(&s, json!({"action":"mcpRemove","name":"new"})).unwrap();
        assert_eq!(gone["policies"][""]["servers"], json!([old]));
        let back = act(&s, add).unwrap();
        assert_eq!(
            back["policies"][""]["servers"],
            json!([old]),
            "added again but off"
        );
        assert!(fs::read_to_string(s.base.join(FILE))
            .unwrap()
            .contains(r#""note":1"#));
        assert!(act(&s, json!({"action":"mcpRemove","name":"none"})).is_err());
        assert!(api(
            &s,
            &json!({"action":"mcpRemove","name":"new","revision":"old"})
        )
        .is_err());
    }

    #[test]
    fn unsafe_servers_and_broken_files_change_nothing() {
        let (_root, s) = fixture();
        let exe = s.base.join("server");
        program(&exe, "#!/bin/sh\n");
        let open = s.base.join("shared");
        program(&open, "#!/bin/sh\n");
        fs::set_permissions(&open, fs::Permissions::from_mode(0o777)).unwrap();
        for bad in [
            json!({"name":"../x","command":exe,"tools":["a"]}),
            json!({"name":"x","command":"server","tools":["a"]}),
            json!({"name":"x","command":open,"tools":["a"]}),
            json!({"name":"x","command":exe,"tools":[]}),
            json!({"name":"x","command":exe,"tools":["a","a"]}),
            json!({"name":"x","command":exe,"tools":["a"],"args":["a\nb"]}),
            json!({"name":"x","url":"https://example.org/mcp","tools":["a"]}),
        ] {
            let mut req = bad.clone();
            req["action"] = json!("mcpAdd");
            assert!(act(&s, req).is_err(), "{bad}");
        }
        assert!(!s.base.join(FILE).exists());
        for body in ["{", r#"{"mcpServers":[]}"#] {
            storage::write(&s.base.join(FILE), body.as_bytes()).unwrap();
            assert!(act(
                &s,
                json!({"action":"mcpAdd","name":"x","command":exe,"tools":["a"]})
            )
            .is_err());
            assert_eq!(fs::read_to_string(s.base.join(FILE)).unwrap(), body);
        }
    }

    #[test]
    fn web_addresses_carry_no_credentials_and_use_the_bridge() {
        let (_root, s) = fixture();
        program(
            &s.base.join("mcp-runtime/node_modules/.bin/mcp-remote"),
            "#!/bin/sh\n",
        );
        for bad in [
            "http://example.org/mcp",
            "https://user@example.org/",
            "https://example.org/?key=1",
            "https:///mcp",
            "https://example.org/a b",
            "--help",
        ] {
            assert!(
                act(
                    &s,
                    json!({"action":"mcpAdd","name":"x","url":bad,"tools":["a"]})
                )
                .is_err(),
                "{bad}"
            );
        }
        let made = act(
            &s,
            json!({"action":"mcpAdd","name":"x","url":"https://example.org/mcp","tools":["a"]}),
        )
        .unwrap();
        assert_eq!(made["webServers"], true);
        assert!(fs::read_to_string(s.base.join(FILE))
            .unwrap()
            .contains(r#""args":["https://example.org/mcp"]"#));
    }
}
