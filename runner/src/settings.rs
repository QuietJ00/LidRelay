mod capabilities;
mod codex_update;
mod connectors;
pub(crate) mod models;
mod packages;
mod process;
mod quota;
mod storage;
mod toolchain;

use serde_json::{json, Value};
use std::fs::File;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

type Result<T> = std::result::Result<T, String>;

pub(crate) struct Settings {
    base: PathBuf,
    home: PathBuf,
}

impl Settings {
    fn new(base: &Path) -> Result<Self> {
        let base = base.canonicalize().map_err(|_| "설정 폴더를 확인하세요.")?;
        if !base.is_dir() {
            return Err("설정 폴더를 확인하세요.".into());
        }
        let home = base
            .ancestors()
            .nth(3)
            .filter(|p| base.parent() == Some(p.join(".local/share").as_path()))
            .map(Path::to_owned)
            .or_else(|| std::env::var_os("HOME").map(PathBuf::from))
            .filter(|path| path.is_absolute())
            .unwrap_or_else(|| base.clone());
        Ok(Self { base, home })
    }

    fn projects(&self) -> Result<Value> {
        let data = storage::json(&self.base.join("projects.json"), 16 * 1024 * 1024)?;
        Ok(data.unwrap_or_else(|| json!({"folders": {}, "threads": {}, "runs": {}})))
    }
}

pub fn profile(base: &Path, name: &str) -> Result<Value> {
    models::profile(&Settings::new(base)?, name)
}

pub fn capabilities(base: &Path, scope: &str, provider: &str, request: &str) -> String {
    Settings::new(base)
        .map(|s| capabilities::selected(&s, scope, provider, request))
        .unwrap_or_default()
}

/// Hold this guard while a run is using provider executables.
pub fn guard_cli_updates(base: &Path) -> Result<File> {
    codex_update::run_guard(&Settings::new(base)?)
}

/// Wait for an eligible provider, using the caller's checkpoint and cancellation-aware wait.
pub fn after_quota(
    base: &Path,
    state: &mut Value,
    eligible: &[&str],
    checkpoint: impl FnOnce(&Value) -> Result<()>,
    wait: impl FnOnce(u64) -> Result<()>,
) -> Result<()> {
    let s = Settings::new(base)?;
    quota::after_quota(
        state,
        eligible,
        || chrono::Utc::now().timestamp(),
        |p| quota::exhausted_until(&s, p),
        checkpoint,
        wait,
    )
}

pub fn run(base: &Path, args: &[String]) -> Result<()> {
    dispatch(
        &Settings::new(base)?,
        args,
        io::stdin().lock(),
        io::stdout().lock(),
    )
}

fn dispatch(s: &Settings, args: &[String], input: impl Read, mut out: impl Write) -> Result<()> {
    let mode = args.first().map(String::as_str).unwrap_or("quota");
    let json_reply = match mode {
        "models" if args.len() == 1 => request(input, 65536, models::ERROR)
            .and_then(|v| models::api(s, v))
            .unwrap_or_else(|e| json!({"error":e})),
        "capabilities" if args.len() == 1 => {
            request(input, 524288, "스킬과 도구 설정을 확인하세요.")
                .and_then(|v| capabilities::api(s, &v))
                .unwrap_or_else(|e| json!({"error":e}))
        }
        "toolchain" | "projects" if args.len() == 1 => request(input, 65536, toolchain::ERROR)
            .and_then(|v| toolchain::api(s, &v))
            .unwrap_or_else(|e| json!({"error":e})),
        "quota" | "usage" => quota::menu(s, args.get(1..).unwrap_or_default())?,
        "cli" => {
            let report = match args.get(1).map(String::as_str) {
                Some("models") if args.len() == 2 => models::report(s)?,
                Some("quota") => quota::report(s, &args[2..])?,
                _ => return Err("Usage: lidrelay models | quota [--setup-claude]".into()),
            };
            return out.write_all(report.as_bytes()).map_err(|e| e.to_string());
        }
        _ => return Err("Invalid settings mode".into()),
    };
    serde_json::to_writer(&mut out, &json_reply).map_err(|e| e.to_string())?;
    writeln!(out).map_err(|e| e.to_string())
}

fn request(input: impl Read, limit: usize, message: &str) -> Result<Value> {
    let mut buf = Vec::new();
    input
        .take(limit as u64 + 1)
        .read_to_end(&mut buf)
        .map_err(|_| message)?;
    if buf.len() > limit {
        return Err(message.into());
    }
    serde_json::from_slice(&buf).map_err(|_| message.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    pub(super) fn fixture() -> (storage::TempDir, Settings) {
        let root = storage::TempDir::new(Path::new(env!("CARGO_MANIFEST_DIR")), "fixture").unwrap();
        let home = root.path().canonicalize().unwrap();
        let base = home.join(".local/share/lidrelay");
        fs::create_dir_all(&base).unwrap();
        (root, Settings { base, home })
    }

    #[test]
    fn dispatch_bounds_and_cli_models() {
        let (_root, s) = fixture();
        assert_eq!(
            profile(&s.base, "deep").unwrap()["providers"],
            json!(["AUTO", "AUTO", "AUTO", "AUTO"])
        );
        assert!(profile(&s.base, "../../deep").is_err());
        assert_eq!(capabilities(&s.base, "", "CODEX", "without settings"), "");
        let mut out = Vec::new();
        dispatch(&s, &["models".into()], &b"{}"[..], &mut out).unwrap();
        let v: Value = serde_json::from_slice(&out).unwrap();
        assert_eq!(v["adaptiveModels"], true);
        out.clear();
        dispatch(
            &s,
            &["models".into()],
            vec![b' '; 65537].as_slice(),
            &mut out,
        )
        .unwrap();
        assert!(serde_json::from_slice::<Value>(&out).unwrap()["error"].is_string());
        out.clear();
        dispatch(&s, &["cli".into(), "models".into()], &[][..], &mut out).unwrap();
        assert!(String::from_utf8(out)
            .unwrap()
            .contains("balanced (default)"));
        assert!(dispatch(&s, &["quota".into(), "CODEX,".into()], &[][..], Vec::new()).is_err());
        assert!(run(&s.base, &["quota".into(), "CODEX,".into()]).is_err());
        assert!(guard_cli_updates(&s.base).is_ok());
        assert!(after_quota(&s.base, &mut json!({}), &[], |_| Ok(()), |_| Ok(())).is_err());
    }
}
