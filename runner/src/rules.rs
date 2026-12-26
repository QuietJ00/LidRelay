//! One definition of the names and contents a job may accept, change, publish or download.
//! Intake, pipeline, publisher and download previously kept copies, and a file accepted
//! by one of them could fail in another after all model work had finished.
use regex::Regex;
use std::sync::LazyLock;

pub(crate) const SOURCE: &str = "rb py js jsx ts tsx mjs cjs go rs swift java kt kts c cc cpp h hpp cs html css scss vue svelte sh sql md txt json yaml yml toml xml proto dart gradle pbxproj xcscheme storyboard xib csproj sln php r m mm graphql prisma cmake csv tsv geojson sha256 command svg";
pub(crate) const MEDIA: &str = "jsonl pdf xlsx pptx docx png jpg jpeg webp gif wav mp3 mp4 zip log";
const NAMED: &str = "Makefile Dockerfile Gemfile Info.plist go.mod go.sum";
const LOCKS: &str = "package-lock.json pnpm-lock.yaml yarn.lock";

// A key prefix must not continue an ordinary word such as "task-list-item-checkbox".
// The boundary is ASCII so a key directly after Hangul is still found.
macro_rules! secret {
    () => {
        r"-----BEGIN [A-Z ]*PRIVATE KEY-----|(?:(?:(?-u:\b)|_|\\[nrt]|\\u[0-9a-fA-F]{4}|%[0-9a-fA-F]{2})sk-|sk-(?:proj-|ant-))[A-Za-z0-9_-]{20,}|github_pat_[A-Za-z0-9_]{20,}|gh[pousr]_[A-Za-z0-9]{25,}|AIza[A-Za-z0-9_-]{30,}"
    };
}
pub(crate) static SECRET: LazyLock<Regex> = LazyLock::new(|| Regex::new(secret!()).unwrap());
pub(crate) static SECRET_BYTES: LazyLock<regex::bytes::Regex> =
    LazyLock::new(|| regex::bytes::Regex::new(concat!("(?-u:", secret!(), ")")).unwrap());

/// Applies to one path component.
pub(crate) static SENSITIVE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)secret|credential|password|private[_-]?key|token|\A(?:google-services\.json|vendor|node_modules|dist|build|coverage|fixtures_private)\z").unwrap()
});
static COMPONENT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\A[\p{L}\p{N}_][\p{L}\p{N} ._@+-]*\z").unwrap());

fn word(list: &str, value: &str) -> bool {
    list.split_ascii_whitespace().any(|x| x == value)
}
fn leaf(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}
fn extension(path: &str) -> String {
    leaf(path)
        .rsplit_once('.')
        .filter(|(stem, _)| !stem.is_empty())
        .map(|(_, ext)| ext.to_ascii_lowercase())
        .unwrap_or_default()
}

/// Every component is visible, relative and free of protected names.
pub(crate) fn scope(path: &str) -> bool {
    path.split('/')
        .all(|part| COMPONENT.is_match(part) && !SENSITIVE.is_match(part))
}

/// A text file that belongs to a source project.
pub(crate) fn project(path: &str) -> bool {
    path.len() <= 180
        && scope(path)
        && !word(LOCKS, leaf(path))
        && (word(SOURCE, &extension(path)) || word(NAMED, leaf(path)))
}

/// A file that an agent may deliver from its workspace.
pub(crate) fn deliverable(path: &str) -> bool {
    let ext = extension(path);
    path.len() <= 180 && scope(path) && (word(SOURCE, &ext) || word(MEDIA, &ext))
}

#[test]
fn accepted_names_stay_publishable() {
    for name in [
        "자료/측정 결과.csv",
        "내 사이트/앱.js",
        "data.TSV",
        "map.geojson",
        "run.command",
        "Makefile",
        "src/go.mod",
        "a/b/c.swift",
    ] {
        assert!(project(name), "{name}");
    }
    for name in [
        "",
        "/a.js",
        "a//b.js",
        "../a.js",
        ".env",
        ".a.js",
        "a/.git/b.js",
        "secret/a.js",
        "node_modules/a.js",
        "yarn.lock",
        "a.exe",
        "a\n.js",
        "x.pem",
        "a\\b.js",
    ] {
        assert!(!project(name), "{name:?}");
    }
    assert!(deliverable("결과 보고서.pptx") && !project("결과 보고서.pptx"));
    assert!(!deliverable("Makefile"));
}

#[test]
fn secret_prefix_does_not_match_inside_words() {
    let key = ["s", "k-proj-", &"a1B2".repeat(8)].concat();
    for text in [
        key.clone(),
        format!("\"{key}\""),
        format!("키는{key}"),
        format!("KEY_{key}"),
        format!("x={key}"),
        format!("\\n{key}"),
        format!("%3D{key}"),
    ] {
        assert!(SECRET.is_match(&text) && SECRET_BYTES.is_match(text.as_bytes()));
    }
    for text in [
        ".task-list-item-checkbox-wrapper-large",
        "https://example.com/risk-management-dashboard-panel",
        "disk-usage-overview-container-card",
    ] {
        assert!(
            !SECRET.is_match(text) && !SECRET_BYTES.is_match(text.as_bytes()),
            "{text}"
        );
    }
}
