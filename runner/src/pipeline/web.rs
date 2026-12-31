use super::*;
use std::ffi::OsString;
use std::os::fd::AsRawFd;
use std::process::Command;

pub(super) fn only(base: &Path, args: &[String]) -> Result<()> {
    let [repo] = args else {
        return Err("Usage: lidrelay check-web REPO".into());
    };
    let root = fs::canonicalize(repo).map_err(io)?;
    let commit = workspace::revision(&root, true)?;
    let mut s =
        json!({"info":{"base_commit":commit,"cycle":1},"files":{},"original":{},"web_root":root});
    let checks = base.join("web-checks");
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&checks)
        .map_err(io)?;
    if !checked_path(&checks) {
        return Err("Invalid diagnostics directory".into());
    }
    let dir = checks.join(format!(
        "{}-{}",
        chrono::Utc::now().format("%Y%m%d-%H%M%S"),
        random_hex(3)?
    ));
    private_dir(&dir)?;
    verify(base, &dir, &mut s, false)?;
    write_new(
        &dir.join("check.json"),
        serde_json::to_string_pretty(&s["info"])
            .map_err(|e| e.to_string())?
            .as_bytes(),
    )?;
    println!("{}", str_at(&s["info"]["verification"]));
    println!("Private diagnostics: {}", dir.display());
    if str_at(&s["info"]["verification"]).starts_with("passed:") {
        Ok(())
    } else {
        Err(str_at(&s["info"]["verification"]).into())
    }
}

struct Work(PathBuf);
impl Drop for Work {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn snapshot(s: &Value, dir: &Path) -> Result<(Value, Option<PathBuf>)> {
    let root = Path::new(str_at(&s["web_root"]));
    let commit = str_at(&s["info"]["base_commit"]);
    if !root.is_absolute() || !checked_path(root) || workspace::revision(root, false)? != commit {
        return Err("repository path or HEAD changed".into());
    }
    let entries = workspace::tree(root, commit)?;
    if entries.len() > 12_000 {
        return Err("repository too large".into());
    }
    let exclude = regex::Regex::new(r"(?i)\A(?:\.env.*|\.npmrc|\.git.*|\.ssh|\.netrc|.*\.(?:pem|p12|key)|node_modules|dist|coverage|build|\.next)\z").unwrap();
    let mut size = 0u64;
    for entry in entries {
        let p = &entry.path;
        if p.chars().any(char::is_control) || p.split('/').any(|x| matches!(x, "" | "." | "..")) {
            return Err("unsafe repository path".into());
        }
        if p.split('/')
            .any(|x| SENSITIVE.is_match(x) || exclude.is_match(x))
        {
            continue;
        }
        if !entry.regular() {
            return Err("symlink or submodule in web snapshot".into());
        }
        let n = entry.size.unwrap();
        size = size.saturating_add(n);
        if size > 128 * 1024 * 1024 {
            return Err("web snapshot exceeds 128 MiB".into());
        }
        let dst = dir.join(p);
        fs::create_dir_all(dst.parent().unwrap()).map_err(io)?;
        write_new(&dst, &workspace::blob(root, &entry.id, n)?)?;
    }
    let package = dir.join("package.json");
    let read_pkg = || -> Result<Value> {
        let bytes =
            read_file(&package, 4 * 1024 * 1024).map_err(|_| "no committed package.json")?;
        serde_json::from_slice::<Value>(&bytes)
            .ok()
            .filter(Value::is_object)
            .ok_or_else(|| "invalid package.json".into())
    };
    let original = read_pkg()?;
    for (p, data) in file_map(&s["files"])? {
        if s["original"][&p].as_str() == Some(&data) {
            continue;
        }
        if !safe_path(&p) || !valid_text(&data) {
            return Err("invalid candidate path".into());
        }
        let dst = dir.join(p);
        fs::create_dir_all(dst.parent().unwrap()).map_err(io)?;
        if dst.exists() {
            if !checked_path(&dst) {
                return Err("invalid candidate path".into());
            }
            fs::remove_file(&dst).map_err(io)?;
        }
        write_new(&dst, data.as_bytes())?;
    }
    let candidate = read_pkg()?;
    for key in [
        "scripts",
        "dependencies",
        "devDependencies",
        "optionalDependencies",
        "peerDependencies",
        "overrides",
        "packageManager",
        "workspaces",
        "bin",
        "config",
    ] {
        if original.get(key) != candidate.get(key) {
            return Err("changed scripts or dependencies require review".into());
        }
    }
    let deps = root.join("node_modules");
    let deps = match fs::symlink_metadata(&deps) {
        Ok(m) if m.is_dir() && !m.file_type().is_symlink() && checked_path(&deps) => {
            std::os::unix::fs::symlink(&deps, dir.join("node_modules")).map_err(io)?;
            Some(deps)
        }
        Ok(_) => return Err("linked or invalid node_modules not accepted".into()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            if ["dependencies", "devDependencies"]
                .iter()
                .any(|key| original[*key].as_object().is_some_and(|v| !v.is_empty()))
            {
                return Err("missing node_modules; automatic install disabled".into());
            }
            None
        }
        Err(e) => return Err(io(e)),
    };
    Ok((original["scripts"].clone(), deps))
}

fn runtime(base: &Path, check: impl Fn() -> Result<()>) -> Result<PathBuf> {
    let root = base.join(process::NODE);
    let ready = || {
        checked_path(&root)
            && executable(&root.join("bin/node"))
            && root.join("lib/node_modules/npm/bin/npm-cli.js").is_file()
    };
    if ready() {
        return Ok(root);
    }
    let lock = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(base.join(format!("{}.lock", process::NODE)))
        .map_err(io)?;
    if !lock.metadata().map_err(io)?.is_file() {
        return Err("Invalid Node runtime lock".into());
    }
    loop {
        check()?;
        if unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0 {
            break;
        }
        if std::io::Error::last_os_error().raw_os_error() != Some(libc::EWOULDBLOCK) {
            return Err("Node runtime lock unavailable".into());
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    if ready() {
        return Ok(root);
    }
    let bytes = read_file(
        &base.join(format!("{}.tgz", process::NODE)),
        128 * 1024 * 1024,
    )
    .map_err(|_| "Node 24.21.0 runtime unavailable")?;
    if digest(&bytes) != "bed7eea5325e1108f32ce5228ddd6a5f0f08a499ee42aa7442aea583702f6057" {
        return Err("Node archive checksum error".into());
    }
    let setup = Work(temp_dir(base, "install-node")?);
    let archive = setup.0.join("runtime.tgz");
    write_new(&archive, &bytes)?;
    let mut cmd = Command::new("/usr/bin/tar");
    cmd.arg("-xzf").arg(&archive).arg("-C").arg(&setup.0);
    let result = process::capture(cmd, &setup.0, "unpack", 120, check)?;
    let installed = setup.0.join("node-v24.21.0-darwin-arm64");
    if result.code != Some(0) || !executable(&installed.join("bin/node")) {
        return Err("Node unpack failed".into());
    }
    fs::rename(installed, &root).map_err(io)?;
    Ok(root)
}

/// A command that ran and failed is a defect, even when another one could not run here.
fn outcome(blocked: bool, records: &[Value]) -> &'static str {
    let has = |status: &str| records.iter().any(|r| r["status"] == status);
    if has("failed") {
        "failed"
    } else if blocked || has("blocked") || has("timed_out") {
        "blocked"
    } else if !records.is_empty() && records.iter().all(|r| r["status"] == "passed") {
        "passed"
    } else if has("passed") {
        "partial"
    } else {
        "not run"
    }
}

pub(super) fn verify(base: &Path, job: &Path, s: &mut Value, locked: bool) -> Result<()> {
    remove(s, "verification_log");
    let round = s["info"]["cycle"].clone();
    let file_rows = file_map(&s["files"])?.into_iter().collect::<Vec<_>>();
    let fingerprint = digest_json(&json!([s["info"]["base_commit"], file_rows]));
    let check = |s: &Value| {
        if locked {
            crate::check(base, s)
        } else {
            Ok(())
        }
    };
    let mut records = Vec::new();
    let mut failures = Vec::new();
    let result = (|| -> Result<()> {
        if !executable(Path::new(process::SANDBOX)) {
            return Err("sandbox-exec unavailable".into());
        }
        let runtime = runtime(base, || check(s))?;
        let node = runtime.join("bin/node");
        let npm = runtime.join("lib/node_modules/npm/bin/npm-cli.js");
        for stage in ["test", "build"] {
            check(s)?;
            let work = Work(temp_dir(job, "web")?);
            let (scripts, deps) = snapshot(s, &work.0)?;
            if nonempty(&scripts[stage]).is_none_or(|script| script.contains("no test specified")) {
                records.push(json!({"script":stage,"status":"not_run"}));
                continue;
            }
            let args = [
                npm.clone().into_os_string(),
                OsString::from("--offline"),
                "--ignore-scripts".into(),
                "--userconfig=/dev/null".into(),
                "run".into(),
                stage.into(),
            ];
            let mut roots = vec![runtime.as_path()];
            roots.extend(deps.as_deref());
            let mut cmd = process::sandbox(&work.0, &roots, &node, &args)?;
            cmd.env(
                "PATH",
                std::env::join_paths([
                    runtime.join("bin"),
                    PathBuf::from("/usr/bin"),
                    PathBuf::from("/bin"),
                ])
                .map_err(|_| "Invalid Node runtime path")?,
            );
            let start = utc();
            let out = process::capture(cmd, &work.0, "command", 600, || check(s))?;
            let joined = format!("{}\n{}", out.out, out.err);
            let status = if out.timed_out {
                "timed_out"
            } else if out.code == Some(0) {
                "passed"
            } else if process::unavailable(&out)
                || (!matches_regex(r#"(?i)cannot find module ['"]\.{1,2}/"#, &joined)
                    && matches_regex(
                        r"(?i)cannot find module|ERR_MODULE_NOT_FOUND|EACCES|ENOENT|ERR_DLOPEN_FAILED",
                        &joined,
                    ))
            {
                "blocked"
            } else {
                "failed"
            };
            if status == "failed" {
                failures.push(json!({"script":stage,"exit":out.code,"diagnostics":process::diagnostic(&joined)}));
            }
            records.push(json!({"script":stage,"started":start,"finished":utc(),"exit":out.code,"status":status}));
        }
        Ok(())
    })();
    check(s)?;
    let blocked = result.err().map(|s| clean_note(&s, 160));
    let status = outcome(blocked.is_some(), &records);
    let mut detail = records
        .iter()
        .map(|r| {
            format!(
                "npm run {} {}{}",
                str_at(&r["script"]),
                str_at(&r["status"]),
                r["exit"]
                    .as_i64()
                    .map(|exit| format!(" (exit {exit})"))
                    .unwrap_or_default()
            )
        })
        .collect::<Vec<_>>();
    if let Some(blocked) = &blocked {
        detail.push(blocked.clone());
    }
    let verification = format!("{status}: {}", detail.join(", "));
    if records.iter().any(|r| r.get("started").is_some()) {
        s["verification_log"] = json!(format!(
            "Node 24.21.0 · cycle {round} · {fingerprint}\n{verification}\n"
        ));
    }
    if status == "failed" {
        s["failure_evidence"] = json!(failures);
    }
    let mut record =
        json!({"cycle":round,"candidate_sha256":fingerprint,"commands":records,"status":status});
    if let Some(blocked) = blocked {
        record["blocked"] = json!(blocked);
    }
    push(&mut s["info"]["web_checks"], record);
    s["info"]["verification"] = json!(verification);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_real_failure_is_reported_beside_a_blocked_command() {
        let of = |blocked, rows: &[&str]| {
            let rows: Vec<_> = rows.iter().map(|s| json!({"status":s})).collect();
            outcome(blocked, &rows)
        };
        assert_eq!(of(false, &["failed", "blocked"]), "failed");
        assert_eq!(of(true, &["failed"]), "failed");
        assert_eq!(of(false, &["passed", "timed_out"]), "blocked");
        assert_eq!(of(true, &["passed"]), "blocked");
        assert_eq!(of(false, &["passed", "passed"]), "passed");
        assert_eq!(of(false, &["passed", "not_run"]), "partial");
        assert_eq!(of(false, &["not_run", "not_run"]), "not run");
    }
}
