use serde_json::{json, Map, Value};
use std::io::{self, BufRead, Read, Write};
use std::path::{Path, PathBuf};

mod bundle;
mod evidence;
mod files;
mod history;
mod projects;
mod review;
mod schedule;
mod session;
mod state;
mod studio;
mod timeline;

type Reply<T> = Result<T, String>;
type Object = Map<String, Value>;

const PROJECT_ERROR: &str = "프로젝트를 처리할 수 없습니다. 새로고침 후 다시 시도하세요.";
const ACTION_ERROR: &str = "처리 상태를 확인할 수 없습니다. 새로고침해 주세요.";

/// The project catalogue for every other part of the runner, repaired from its backup.
pub(crate) fn catalogue(base: &Path) -> Reply<Value> {
    projects::catalog(base)
}

pub fn result_path(base: &Path, id: &str) -> Reply<PathBuf> {
    projects::result_path(base, id, &projects::catalog(base)?)
}

pub fn run(base: &Path, args: &[String]) -> Reply<()> {
    if args.first().is_some_and(|s| s == "session") {
        return session::run(base);
    }
    dispatch(
        base,
        args,
        &mut io::stdin().lock(),
        &mut io::stdout().lock(),
    )
}

fn dispatch(
    base: &Path,
    args: &[String],
    input: &mut dyn Read,
    output: &mut dyn Write,
) -> Reply<()> {
    let arg = |i| args.get(i).map(String::as_str).unwrap_or("");
    match arg(0) {
        "jobs" => write_json(output, &state::jobs(base)?),
        "detail" => write_json(output, &state::detail(base, arg(1))?),
        "recording" | "screen" | "baseline" => {
            let data = files::media(base, arg(0), arg(1), arg(2))?;
            output.write_all(&data).map_err(io_error)
        }
        "upgrade" => files::upgrade(base, arg(1), output),
        "download" => {
            let req = request(input, 2048)?;
            if req["project"] == true {
                return bundle::write(base, &req, output);
            }
            files::download(base, &req, output)
        }
        "action" => {
            let value = request(input, 16_384)
                .and_then(|req| review::action(base, &req))
                .unwrap_or_else(|_| json!({"error": ACTION_ERROR}));
            write_json(output, &value)
        }
        "projects" if arg(1) == "--queue-worker" => studio::worker(base, arg(2)),
        "projects" if arg(1) == "--schedule-tick" => schedule::tick(base),
        "projects" => {
            let value = request(input, 65_536)
                .map_err(|_| PROJECT_ERROR.to_owned())
                .and_then(|req| projects::dispatch(base, &req))
                .unwrap_or_else(|error| json!({"error": error}));
            write_json(output, &value)
        }
        _ => Err("Unsupported dashboard mode".into()),
    }
}

fn request(input: &mut dyn Read, limit: u64) -> Reply<Value> {
    let mut bytes = Vec::new();
    input
        .take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(io_error)?;
    if bytes.len() as u64 > limit {
        return Err("Request too large".into());
    }
    let value: Value = serde_json::from_slice(&bytes).map_err(|_| "Invalid JSON request")?;
    if !value.is_object() {
        return Err("Expected a JSON object".into());
    }
    Ok(value)
}

fn write_json(output: &mut dyn Write, value: &Value) -> Reply<()> {
    serde_json::to_writer(&mut *output, value).map_err(|e| e.to_string())?;
    output.write_all(b"\n").map_err(io_error)
}

fn io_error(error: io::Error) -> String {
    error.to_string()
}

fn string(value: &Value) -> &str {
    value.as_str().unwrap_or("")
}

fn text(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(text) => text.clone(),
        _ => value.to_string(),
    }
}

fn truth(value: &Value) -> bool {
    !matches!(value, Value::Null | Value::Bool(false))
}

fn either<'a>(first: &'a Value, second: &'a Value) -> &'a Value {
    if truth(first) {
        first
    } else {
        second
    }
}

fn array(value: &Value) -> &[Value] {
    value.as_array().map(Vec::as_slice).unwrap_or_default()
}

fn ruby_array(value: &Value) -> Vec<&Value> {
    match value {
        Value::Null => Vec::new(),
        Value::Array(rows) => rows.iter().collect(),
        _ => vec![value],
    }
}

fn fields(value: &Value, names: &[&str]) -> Object {
    names
        .iter()
        .filter_map(|&key| Some((key.into(), value.get(key)?.clone())))
        .collect()
}

fn read_line_chunk(
    reader: &mut dyn BufRead,
    output: &mut Vec<u8>,
    limit: usize,
) -> io::Result<usize> {
    reader.take(limit as u64).read_until(b'\n', output)
}

#[cfg(test)]
mod tests;

// Historical rows use only metadata recorded at invocation time.
fn stage_model(row: &Value) -> &Value {
    let requested = &row["model_requested"];
    if row["actual"] == "CLAUDE"
        || (row["actual"].is_null() && row["provider_attempted"] == "CLAUDE")
    {
        if let Some(id) = row["usage"]
            .as_array()
            .and_then(|a| a.last())
            .and_then(|r| r.get("reported"))
            .filter(|v| {
                v.as_str().is_some_and(|s| {
                    s.starts_with("claude-") && s.bytes().any(|b| b.is_ascii_digit())
                })
            })
        {
            return id;
        }
    }
    requested
}
#[test]
fn claude_record_uses_its_own_version() {
    let mut r = json!({"actual":"CLAUDE","model_requested":"opus","usage":[{"reported":"claude-opus-4-6"}]});
    assert_eq!(stage_model(&r), "claude-opus-4-6");
    r["usage"] = json!([]);
    assert_eq!(stage_model(&r), "opus");
}
