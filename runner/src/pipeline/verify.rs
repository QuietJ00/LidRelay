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

const NO_TESTS: &str = "not run: no unittest cases found";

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
        let check = unit_tests(base, job, s, (files, original), &tests, pilot)?;
        // Functions for pytest are not unittest cases. Check at least the syntax then.
        // A pilot was asked for a unittest file, so nothing less counts there.
        if pilot || check.verification != NO_TESTS {
            return Ok(check);
        }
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
        if output.code != Some(0) && jsx(files, path, &output.err) {
            // Node cannot parse JSX. That is not a defect of the file.
            continue;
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
    if count == 0 {
        return Ok(Check::new("not run: JSX requires a build"));
    }
    Ok(Check::new(format!(
        "passed: 구문 검사 {count}개 · 빌드 및 실행 테스트 제외"
    )))
}

fn jsx(files: &Files, path: &str, error: &str) -> bool {
    path.ends_with(".js")
        && error.contains("Unexpected token '<'")
        && (files.iter().any(|(p, v)| {
            leaf(p) == "package.json" && matches_regex(r#""(?:react|preact|solid-js|next)"\s*:"#, v)
        }) || matches_regex(r#"\bfrom\s+['"](?:react|preact)"#, &files[path]))
}

/// A package that neither the project nor this runtime provides.
fn missing_package(files: &Files, output: &str) -> Option<String> {
    let found =
        regex::Regex::new(r"ModuleNotFoundError: No module named '([A-Za-z0-9_]+)").unwrap();
    let mut names = found.captures_iter(output).map(|m| m[1].to_owned());
    let first = names.next()?;
    let local = |name: &str| {
        files.keys().any(|p| {
            p.ends_with(".py")
                && p.split('/')
                    .any(|part| part == name || part.strip_suffix(".py") == Some(name))
        })
    };
    // Any other failure next to it is a real one.
    let errors = output
        .lines()
        .filter(|l| l.starts_with("ERROR: ") || l.starts_with("FAIL: "))
        .count();
    let missing = 1 + names.filter(|n| !local(n)).count();
    (!local(&first) && errors <= missing).then_some(first)
}

/// The project already used the package, or names it as a dependency.
/// Anything else is more likely a module that was never written.
fn declared(files: &Files, original: &Files, name: &str) -> bool {
    let import = format!(r"(?m)^\s*(?:from|import)\s+{name}\b");
    if original
        .iter()
        .any(|(p, body)| p.ends_with(".py") && matches_regex(&import, body))
    {
        return true;
    }
    let plain = |s: &str| s.to_lowercase().replace(['_', '.'], "-");
    let own = plain(name);
    let mut accepted = vec![
        own.clone(),
        format!("python-{own}"),
        format!("py{own}"),
        format!("{own}-python"),
    ];
    accepted.extend(
        match name {
            "Crypto" => &["pycryptodome"][..],
            "MySQLdb" => &["mysqlclient"],
            "OpenSSL" => &["pyopenssl"],
            "PIL" => &["pillow"],
            "attr" => &["attrs"],
            "bs4" => &["beautifulsoup4"],
            "cv2" => &[
                "opencv-python",
                "opencv-python-headless",
                "opencv-contrib-python",
            ],
            "fitz" => &["pymupdf"],
            "git" => &["gitpython"],
            "pkg_resources" => &["setuptools"],
            "psycopg2" => &["psycopg2-binary"],
            "skimage" => &["scikit-image"],
            "sklearn" => &["scikit-learn"],
            "zmq" => &["pyzmq"],
            _ => &[],
        }
        .iter()
        .map(|s| s.to_string()),
    );
    files
        .iter()
        .flat_map(|(p, body)| dependencies(leaf(p), body))
        .any(|package| accepted.contains(&plain(&package)))
}

/// Distribution names in the usual dependency lists. The project's own name, scripts and
/// description do not count.
fn dependencies(file: &str, body: &str) -> Vec<String> {
    let find = |pattern: &str, text: &str| -> Vec<String> {
        regex::Regex::new(pattern)
            .unwrap()
            .captures_iter(text)
            .map(|m| m[1].to_owned())
            .collect()
    };
    const NAME: &str = r"([A-Za-z0-9][A-Za-z0-9._-]*)";
    let quoted = format!(r#"["']{NAME}[^"']*["']"#);
    let start = format!(r#"(?m)^\s*["']?{NAME}"#);
    if file.starts_with("requirements") && file.ends_with(".txt") {
        let mut found = find(&start, body);
        found.extend(find(&format!("[#&]egg={NAME}"), body));
        return found;
    }
    if matches!(file, "environment.yml" | "environment.yaml") {
        return find(&format!(r"(?m)^\s*-\s*{NAME}"), body);
    }
    if file == "setup.py" {
        let lists = regex::Regex::new(
            r"(?s)(?:install_requires|extras_require|tests_require)\s*=\s*(\[.*?\]\s*[,)]|\{.*?\})",
        )
        .unwrap();
        return lists
            .captures_iter(body)
            .flat_map(|m| find(&quoted, &m[1]))
            .collect();
    }
    if !matches!(file, "pyproject.toml" | "setup.cfg" | "Pipfile") {
        return vec![];
    }
    let strings = regex::Regex::new(r#""[^"]*"|'[^']*'"#).unwrap();
    let mut found = vec![];
    let (mut section, mut key, mut open) = (String::new(), String::new(), false);
    for line in body.lines() {
        let bare = strings.replace_all(line, "").into_owned();
        if bare.trim_start().starts_with('#') {
            continue;
        }
        if !open && line.starts_with('[') {
            section = line.trim_matches(|c| "[] \t".contains(c)).to_owned();
            key.clear();
            continue;
        }
        let mut value = line;
        if !open && !line.starts_with([' ', '\t']) {
            let Some((left, right)) = line.split_once('=') else {
                continue;
            };
            key = left.trim().trim_matches(['"', '\'']).to_owned();
            value = right;
        }
        if file == "setup.cfg" {
            let lists = section == "options.extras_require"
                || section == "options"
                    && matches!(key.as_str(), "install_requires" | "tests_require");
            if lists {
                found.extend(value.split(';').next().map(|v| find(&start, v)).unwrap());
            }
            continue;
        }
        // A table such as [tool.poetry.dependencies] or [packages] has one package per key.
        if matches!(section.as_str(), "packages" | "dev-packages")
            || section.starts_with("tool.") && section.ends_with("dependencies")
        {
            found.push(key.clone());
            continue;
        }
        let lists = section == "project" && key == "dependencies"
            || matches!(
                section.as_str(),
                "project.optional-dependencies" | "dependency-groups"
            )
            || section == "tool.uv" && key == "dev-dependencies";
        if lists {
            found.extend(find(&quoted, value));
        }
        let ends = bare.split('#').next().unwrap_or("");
        open = (open || ends.contains('[')) && !ends.contains(']');
    }
    found
}

pub(super) fn python_roots(base: &Path) -> Result<(PathBuf, Vec<PathBuf>)> {
    let venv = base.join("doc-runtime");
    let exe = venv.join("bin/python");
    let root = crate::host::python_root(base)?;
    Ok((exe, vec![root, venv]))
}
// Both paths are inside the disposable sandbox snapshot. Do not run package
// installers or execute project build hooks just to discover a src-layout module.
const UNITTEST_DRIVER: &str =
    "import sys, unittest; sys.path[:0] = ['.', 'src']; unittest.main(module=None)";

fn unit_tests(
    base: &Path,
    job: &Path,
    s: &Value,
    (files, original): (&Files, &Files),
    tests: &[&String],
    pilot: bool,
) -> Result<Check> {
    let (exe, roots) = python_roots(base)?;
    let roots: Vec<_> = roots.iter().map(PathBuf::as_path).collect();
    let dir = temp_dir(job, "check")?;
    let work = dir.join("work");
    private_dir(&work)?;
    // Tests read fixtures, so give them the whole snapshot.
    for (p, data) in files {
        let target = work.join(p);
        fs::create_dir_all(target.parent().unwrap()).map_err(io)?;
        write_new(&target, data.as_bytes())?;
    }
    for (p, row) in s["source_assets"].as_object().into_iter().flatten() {
        let (Some(id), true) = (row["id"].as_u64(), crate::rules::scope(p)) else {
            continue;
        };
        let source = job.join("assets").join(id.to_string());
        let target = work.join(p);
        if target.exists() || !checked_path(&source) {
            continue;
        }
        fs::create_dir_all(target.parent().unwrap()).map_err(io)?;
        fs::copy(&source, &target).map_err(io)?;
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
            UNITTEST_DRIVER,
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
        if nothing_to_run(output.code, &joined) {
            continue;
        }
        if output.code != Some(0) {
            if let Some(name) = missing_package(files, &joined) {
                if declared(files, original, &name) {
                    return Ok(Check::new(format!(
                        "not run: Python package {name} is not installed"
                    )));
                }
                return Ok(Check::failed(
                    format!("failed: Python module {name} is missing"),
                    json!([{"command":"unittest","exit":output.code,"excerpt":format!(
                        "Create the module {name}, or list its package in requirements.txt if it is an outside package.\n{}",
                        process::diagnostic(&joined)
                    )}]),
                ));
            }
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
    Ok(Check::new(conclusion(count, pilot)))
}

fn conclusion(count: u64, pilot: bool) -> String {
    match (count, pilot) {
        (0, _) => NO_TESTS.into(),
        (_, true) => "passed: 5/5 independent assertions plus candidate test suite".into(),
        _ => format!("passed: Python unittest {count}건 통과 · 격리 실행"),
    }
}

/// A module that fails while it is set up also ran no tests, but that is a failure.
/// Python 3.12 exits with 5 when there was nothing to run.
fn nothing_to_run(code: Option<i32>, output: &str) -> bool {
    matches!(code, Some(0 | 5))
        && matches_regex(r"(?m)^Ran 0 tests in ", output)
        && !matches_regex(r"(?m)^FAILED\b", output)
}

#[cfg(test)]
mod package_tests {
    use super::*;

    #[test]
    fn unittest_imports_project_root_and_src_without_installing() {
        let root = temp_dir(&std::env::temp_dir().canonicalize().unwrap(), "src-layout").unwrap();
        fs::create_dir_all(root.join("src/demo")).unwrap();
        fs::create_dir(root.join("tests")).unwrap();
        fs::write(root.join("src/demo/__init__.py"), "answer = 42").unwrap();
        fs::write(root.join("local_example.py"), "answer = 1").unwrap();
        fs::write(root.join("tests/test_import.py"), "import unittest, demo, local_example\nclass Case(unittest.TestCase):\n    def test_sum(self): self.assertEqual(demo.answer + local_example.answer, 43)\n").unwrap();
        let result = std::process::Command::new("/usr/bin/python3")
            .args(["-I", "-B", "-c", UNITTEST_DRIVER, "discover", "-s", "tests"])
            .current_dir(&root)
            .output()
            .unwrap();
        fs::remove_dir_all(root).unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert!(String::from_utf8_lossy(&result.stderr).contains("Ran 1 test"));
    }

    #[test]
    fn a_failed_setup_is_not_an_empty_suite() {
        let ran = "\nRan 0 tests in 0.000s\n\n";
        assert!(nothing_to_run(Some(5), &format!("{ran}NO TESTS RAN")));
        assert!(nothing_to_run(Some(0), &format!("{ran}OK")));
        assert!(!nothing_to_run(Some(1), &format!("{ran}FAILED (errors=1)")));
        assert!(!nothing_to_run(Some(1), ran));
    }

    #[test]
    fn a_pilot_without_unittest_cases_is_not_passed() {
        assert_eq!(conclusion(0, true), NO_TESTS);
        assert_eq!(conclusion(0, false), NO_TESTS);
        assert!(conclusion(2, true).starts_with("passed:"));
        assert!(conclusion(2, false).starts_with("passed:"));
    }

    #[test]
    fn a_module_nobody_wrote_is_not_an_outside_package() {
        let none = Files::new();
        let row = |p: &str, body: &str| Files::from([(p.to_owned(), body.to_owned())]);
        let project = r#"[project]
name = "calc"
description = "a helper for numpy"
dependencies = [
  "Pillow>=10",  # images
  "uvicorn[standard]>=0.3",
  "PyYAML",
]
keywords = ["orders"]

[project.scripts]
todo = "app:main"

[project.optional-dependencies]
dev = ["pytest", "python-docx ~= 1.1"]

[tool.poetry.dependencies]
python = "^3.12"
scikit-learn = {version = "1.5", extras = ["x"]}

[tool.other]
store = "ok"
"#;
        let setup = "from setuptools import setup\nsetup(name='calc', install_requires=['requests>=2', 'uvicorn[standard]'], entry_points={'a': ['tool=app:main']})";
        let cfg = "[metadata]\nname = calc\n[options]\npackages = find:\ninstall_requires =\n    requests>=2\n    mysqlclient; python_version > '3'\nzip_safe = no\n[options.extras_require]\ndev = pytest\n";
        for (file, body, listed, unlisted) in [
            (
                "requirements.txt",
                "# helper\nfastapi>=0.1\nnumpy\nPyMuPDF==1.24\ngit+https://example.com/x.git#egg=widget\n",
                vec!["fastapi", "numpy", "fitz", "widget"],
                vec!["api", "helper", "num", "example"],
            ),
            (
                "pyproject.toml",
                project,
                vec!["PIL", "uvicorn", "yaml", "pytest", "docx", "sklearn"],
                vec!["calc", "helper", "numpy", "orders", "todo", "app", "standard", "store", "x"],
            ),
            ("setup.py", setup, vec!["requests", "uvicorn"], vec!["calc", "app", "tool", "a"]),
            (
                "setup.cfg",
                cfg,
                vec!["requests", "MySQLdb", "pytest"],
                vec!["calc", "find", "no", "dev", "packages"],
            ),
            (
                "Pipfile",
                "[[source]]\nname = \"pypi\"\n[packages]\nopencv-python = \"*\"\n[requires]\npython_version = \"3.12\"\n",
                vec!["cv2"],
                vec!["pypi", "name", "python_version"],
            ),
            (
                "environment.yml",
                "name: calc\ndependencies:\n  - numpy=2.0\n  - pip:\n    - bs4\n",
                vec!["numpy", "bs4"],
                vec!["calc", "dependencies"],
            ),
            ("notes.md", "numpy", vec![], vec!["numpy"]),
        ] {
            let files = row(file, body);
            for name in listed {
                assert!(declared(&files, &none, name), "{file} lists {name}");
            }
            for name in unlisted {
                assert!(!declared(&files, &none, name), "{file} does not list {name}");
            }
        }
        // The candidate alone does not prove it, the original project does.
        assert!(!declared(&row("app.py", "import numpy"), &none, "numpy"));
        assert!(declared(
            &none,
            &row("old.py", "from numpy import array"),
            "numpy"
        ));
        assert!(!declared(
            &none,
            &row("old.py", "import numpy_extra"),
            "numpy"
        ));
    }

    #[test]
    fn isolated_check_smoke_pilot() {
        let Some(path) = std::env::var_os("LIDRELAY_TEST_SANDBOX") else {
            return;
        };
        let base = PathBuf::from(path);
        let job = base.join("runs/dev-20261215-000000-abc123");
        let state = json!({"kind":"pilot","info":{"run_id":"dev-20261215-000000-abc123"}});
        let greet =
            "def greet(name):\n    return 'Hello, ' + ((name or '').strip() or 'World') + '!'\n";
        let check = |test: &str| {
            let files = Files::from([
                ("greet.py".to_owned(), greet.to_owned()),
                ("test_greet.py".to_owned(), test.to_owned()),
            ]);
            checked_sources(&base, &job, &state, &files, &Files::new())
                .unwrap()
                .verification
        };
        assert_eq!(check("def test_greet():\n    assert True\n"), NO_TESTS);
        let real = "import unittest\nfrom greet import greet\nclass T(unittest.TestCase):\n    def test_it(self):\n        self.assertEqual(greet('Li'), 'Hello, Li!')\n";
        assert!(check(real).starts_with("passed: 5/5"));
        assert!(check(&format!("import helper\n{real}")).starts_with("failed:"));
    }

    #[test]
    fn only_a_missing_outside_package_excuses_a_failed_test() {
        let files = Files::from([
            ("app/core.py".to_owned(), String::new()),
            ("test_app.py".to_owned(), String::new()),
        ]);
        let missing = |name: &str| {
            format!("ERROR: test_app\nModuleNotFoundError: No module named '{name}'\nRan 1 test")
        };
        assert_eq!(
            missing_package(&files, &missing("numpy")).as_deref(),
            Some("numpy")
        );
        assert_eq!(missing_package(&files, &missing("app")), None);
        let mixed = format!("{}\nFAIL: test_total", missing("numpy"));
        assert_eq!(missing_package(&files, &mixed), None);
    }

    #[test]
    fn jsx_in_a_js_file_is_not_a_syntax_defect() {
        let error = "SyntaxError: Unexpected token '<'";
        let mut files = Files::from([("App.js".to_owned(), "return <p/>".to_owned())]);
        assert!(!jsx(&files, "App.js", error));
        files.insert(
            "package.json".into(),
            r#"{"dependencies":{"react":"19"}}"#.into(),
        );
        assert!(jsx(&files, "App.js", error));
        assert!(!jsx(
            &files,
            "App.js",
            "SyntaxError: Unexpected end of input"
        ));
    }
}
