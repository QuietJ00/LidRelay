use super::*;
use std::ffi::OsString;

pub(super) fn run(base: &Path, job: &Path, s: &mut Value) -> Result<()> {
    if s["kind"] == "document" {
        document::verify(base, job, s)?;
    } else if !s["web_root"].is_null() {
        web::verify(base, job, s, true)?;
    } else {
        project(base, job, s)?;
    }
    platform::layout(base, job, s)?;
    platform::run(base, job, s)
}

struct Check {
    verification: String,
    evidence: Value,
}
impl Check {
    fn new(text: impl Into<String>) -> Self {
        Self {
            verification: text.into(),
            evidence: Value::Null,
        }
    }
    fn failed(text: impl Into<String>, evidence: Value) -> Self {
        Self {
            verification: text.into(),
            evidence,
        }
    }
}

fn project(base: &Path, job: &Path, s: &mut Value) -> Result<()> {
    let Ok(original) = workspace::project_files(s) else {
        s["info"]["verification"] = json!("not run: snapshot too large or incomplete");
        return Ok(());
    };
    let mut current = original.clone();
    current.extend(file_map(&s["files"])?);
    validate_files(&current)?;
    if current.len() > 2000 || current.values().map(String::len).sum::<usize>() > 12 * 1024 * 1024 {
        s["info"]["verification"] = json!("not run: snapshot too large or incomplete");
        return Ok(());
    }
    let check = checked_sources(base, job, s, &current, &original);
    crate::check(base, s)?;
    let check = check.unwrap_or_else(|_| Check::new("not run: isolated environment unavailable"));
    if s["baseline_check"].is_null() {
        let baseline = if current == original || s["kind"] == "pilot" {
            check.verification.clone()
        } else {
            checked_sources(base, job, s, &original, &original)
                .map(|r| r.verification)
                .unwrap_or_else(|_| "not run: isolated environment unavailable".into())
        };
        crate::check(base, s)?;
        s["baseline_check"] = json!(baseline);
    }
    let state = |v: &str| {
        if v.starts_with("failed:") {
            "실패"
        } else if v.starts_with("passed:") {
            "통과"
        } else {
            "미실행"
        }
    };
    let mut tools = Vec::new();
    for p in current.keys() {
        let tag = match leaf(p) {
            "Package.swift" => "SwiftPM",
            "package.json" => "Node",
            "Gemfile" => "Ruby",
            "pyproject.toml" | "requirements.txt" => "Python",
            "Cargo.toml" => "Rust",
            "go.mod" => "Go",
            _ => p
                .rsplit_once('.')
                .map(|(_, ext)| ext)
                .filter(|e| {
                    matches!(
                        *e,
                        "swift" | "py" | "rb" | "js" | "ts" | "html" | "rs" | "go"
                    )
                })
                .unwrap_or(""),
        };
        if !tag.is_empty() && !tools.contains(&tag) {
            tools.push(tag);
        }
    }
    let transition = format!(
        "원본 {} → 수정본 {}",
        state(str_at(&s["baseline_check"])),
        state(&check.verification)
    );
    tools.push(&transition);
    s["info"]["environment"] = json!(tools.join(" · "));
    s["info"]["verification"] = json!(check.verification);
    if !check.evidence.is_null() {
        s["failure_evidence"] = check.evidence;
    }
    Ok(())
}

fn checked_sources(
    base: &Path,
    job: &Path,
    s: &Value,
    files: &Files,
    original: &Files,
) -> Result<Check> {
    let tests: Vec<_> = files
        .keys()
        .filter(|p| matches_regex(r"\A(?:tests/)?test_[a-zA-Z0-9_]+\.py\z", p))
        .collect();
    if tests.iter().any(|p| {
        original
            .get(*p)
            .is_some_and(|body| Some(body) != files.get(*p))
    }) {
        return Ok(Check::failed(
            "failed: existing test modified",
            json!([{"command":"unittest","excerpt":"Restore baseline tests and fix the implementation."}]),
        ));
    }
    let pilot = s["kind"] == "pilot";
    if pilot && (!files.contains_key("greet.py") || !files.contains_key("test_greet.py")) {
        return Ok(Check::new("not run: Python pilot fixtures unavailable"));
    }
    if !executable(Path::new(process::SANDBOX)) {
        return Ok(Check::new("not run: isolated parser unavailable"));
    }
    if !tests.is_empty() && (s["source_index"].is_null() || pilot) {
        return unit_tests(base, job, s, files, &tests, pilot);
    }
    let mut paths: Vec<_> = files
        .keys()
        .filter(|p| {
            p.ends_with(".py")
                || p.ends_with(".swift")
                || [".js", ".mjs", ".cjs"].iter().any(|ext| p.ends_with(ext))
        })
        .collect();
    paths.sort_by_key(|p| (files.get(*p) == original.get(*p), *p));
    paths.truncate(60);
    if paths.is_empty() {
        return Ok(Check::new("not run: no supported source checks"));
    }
    let dir = temp_dir(job, "source")?;
    let work = dir.join("work");
    private_dir(&work)?;
    let mut count = 0;
    for (i, path) in paths.into_iter().enumerate() {
        let target = work.join(path);
        fs::create_dir_all(target.parent().unwrap()).map_err(io)?;
        write_new(&target, files[path].as_bytes())?;
        let (program, roots, opts) = if path.ends_with(".py") {
            let (exe, runtime) = python_roots(base)?;
            (
                exe,
                runtime,
                vec![
                    OsString::from("-I"),
                    "-B".into(),
                    "-m".into(),
                    "py_compile".into(),
                ],
            )
        } else if path.ends_with(".swift") {
            let root = PathBuf::from("/Library/Developer/CommandLineTools/usr");
            (
                root.join("bin/swift-frontend"),
                vec![root],
                vec![OsString::from("-parse")],
            )
        } else {
            let root = base.join(process::NODE);
            (
                root.join("bin/node"),
                vec![root],
                vec![OsString::from("--check")],
            )
        };
        if !executable(&program) {
            return Ok(Check::new("not run: required parser unavailable"));
        }
        let mut args = opts;
        args.push(target.into_os_string());
        let roots: Vec<_> = roots.iter().map(PathBuf::as_path).collect();
        let cmd = process::sandbox(&work, &roots, &program, &args)?;
        let output = process::capture(cmd, &work, &format!("source-{i}"), 45, || {
            crate::check(base, s)
        })?;
        if process::unavailable(&output) {
            return Ok(Check::new("not run: isolated parser unavailable"));
        }
        if output.code != Some(0) {
            let code = output.code.unwrap_or(1);
            return Ok(Check::failed(
                format!("failed: syntax check exit {code}"),
                json!([{"check":"syntax","diagnostics":process::diagnostic(&format!("{}\n{}",output.out,output.err))}]),
            ));
        }
        count += 1;
    }
    Ok(Check::new(format!(
        "passed: 구문 검사 {count}개 · 빌드 및 실행 테스트 제외"
    )))
}

fn python_roots(base: &Path) -> Result<(PathBuf, Vec<PathBuf>)> {
    let venv = base.join("doc-runtime");
    let exe = venv.join("bin/python");
    let real = fs::canonicalize(&exe).map_err(io)?;
    let root = real
        .parent()
        .and_then(Path::parent)
        .ok_or("Invalid Python runtime")?
        .to_owned();
    Ok((exe, vec![root, venv]))
}
fn unit_tests(
    base: &Path,
    job: &Path,
    s: &Value,
    files: &Files,
    tests: &[&String],
    pilot: bool,
) -> Result<Check> {
    let (exe, roots) = python_roots(base)?;
    let roots: Vec<_> = roots.iter().map(PathBuf::as_path).collect();
    let dir = temp_dir(job, "check")?;
    let work = dir.join("work");
    private_dir(&work)?;
    for (p, data) in files.iter().filter(|(p, _)| p.ends_with(".py")) {
        let target = work.join(p);
        fs::create_dir_all(target.parent().unwrap()).map_err(io)?;
        write_new(&target, data.as_bytes())?;
    }
    if pilot {
        let driver = "from greet import greet\nfor x, value in [(None, 'World'), ('', 'World'), ('   ', 'World'), (' Neo ', 'Neo'), ('Li', 'Li')]:\n    assert greet(x) == 'Hello, ' + value + '!'\nprint('5/5 baseline assertions passed')";
        let args = [
            "-I",
            "-B",
            "-c",
            "import sys; sys.path.insert(0, '.'); exec(sys.argv[1])",
            driver,
        ]
        .map(OsString::from);
        let cmd = process::sandbox(&work, &roots, &exe, &args)?;
        let out = process::capture(cmd, &work, "pilot-tests", 45, || crate::check(base, s))?;
        if process::unavailable(&out) {
            return Ok(Check::new("not run: isolated environment unavailable"));
        }
        if out.code != Some(0) || !out.out.contains("5/5 baseline assertions passed") {
            return Ok(Check::failed(
                "failed: pilot baseline assertions",
                json!([{"script":"pilot-tests","exit":out.code,"diagnostics":process::diagnostic(&out.err)}]),
            ));
        }
    }
    let pattern = regex::Regex::new(r"(?m)^Ran (\d+) tests? in ").unwrap();
    let skipped = regex::Regex::new(r"(?m)^OK \([^\n]*skipped=(\d+)").unwrap();
    let mut count = 0u64;
    for (idx, folder) in [".", "tests"].into_iter().enumerate() {
        if !tests
            .iter()
            .any(|p| (folder == "tests") == p.starts_with("tests/"))
        {
            continue;
        }
        let args = [
            "-I",
            "-B",
            "-c",
            "import sys, unittest; sys.path.insert(0, '.'); unittest.main(module=None)",
            "discover",
            "-s",
            folder,
            "-p",
            "test_*.py",
        ]
        .map(OsString::from);
        let cmd = process::sandbox(&work, &roots, &exe, &args)?;
        let output = process::capture(cmd, &work, &format!("unittest-{idx}"), 45, || {
            crate::check(base, s)
        })?;
        let joined = format!("{}\n{}", output.out, output.err);
        if process::unavailable(&output) {
            return Ok(Check::new("not run: isolated environment unavailable"));
        }
        if output.code != Some(0) {
            return Ok(Check::failed(
                format!(
                    "failed: unittest {folder} exit {}",
                    output.code.unwrap_or(1)
                ),
                json!([{"command":"unittest","exit":output.code,"excerpt":process::diagnostic(&joined)}]),
            ));
        }
        let number = |re: &regex::Regex| -> u64 {
            re.captures(&joined)
                .and_then(|m| m[1].parse().ok())
                .unwrap_or(0)
        };
        let total = number(&pattern);
        let skipped = number(&skipped);
        if total <= skipped || !matches_regex(r"(?m)^OK(?: |$)", &joined) {
            return Ok(Check::new("not run: no confirmed unittest results"));
        }
        count += total - skipped;
    }
    Ok(Check::new(if pilot {
        "passed: 5/5 independent assertions plus candidate test suite".into()
    } else {
        format!("passed: Python unittest {count}건 통과 · 격리 실행")
    }))
}
