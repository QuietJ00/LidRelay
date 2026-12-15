use super::{flag, list, models};
use regex::Regex;
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;
use std::sync::LazyLock;

const MAX_SCOPE: usize = 12_000;
const MAX_MANIFEST: u64 = 32 * 1024 * 1024;
static SECRET: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"-----BEGIN [A-Z ]*PRIVATE KEY-----|(?:sk-(?:proj-|ant-)?[A-Za-z0-9_-]{20,}|github_pat_[A-Za-z0-9_]{20,}|gh[pousr]_[A-Za-z0-9]{25,}|AIza[A-Za-z0-9_-]{30,})").unwrap()
});
static SENSITIVE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(?:secret|credential|password|private[_-]?key|token)|^(?:google-services\.json|vendor|node_modules|dist|build|coverage|fixtures_private)$").unwrap()
});
static SOURCE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\.(?:rb|py|js|jsx|ts|tsx|mjs|cjs|go|rs|swift|java|kt|kts|c|cc|cpp|h|hpp|cs|html|css|scss|vue|svelte|sh|sql|md|txt|json|ya?ml|toml|xml|proto|dart|gradle|pbxproj|xcscheme|storyboard|xib|csproj|sln|php|r|m|mm|graphql|prisma|cmake)$").unwrap()
});

fn safe_component(name: &str) -> bool {
    name.bytes()
        .next()
        .is_some_and(|b| b.is_ascii_alphanumeric() || b == b'_')
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_.@+-".contains(&b))
}

pub(super) fn safe_tag(tag: &str) -> bool {
    tag.len() <= 180 && safe_component(tag)
}

fn safe_path(path: &str) -> bool {
    let basename = path.rsplit('/').next().unwrap_or_default();
    path.len() <= 180
        && path
            .split('/')
            .all(|part| safe_component(part) && !SENSITIVE.is_match(part))
        && (SOURCE.is_match(basename)
            || matches!(
                basename,
                "Makefile" | "Dockerfile" | "Gemfile" | "Info.plist" | "go.mod" | "go.sum"
            ))
        && !matches!(
            basename,
            "package-lock.json" | "pnpm-lock.yaml" | "yarn.lock"
        )
}

pub(super) fn clean_note(text: &str, limit: usize) -> String {
    SECRET
        .replace_all(text, "[redacted]")
        .chars()
        .filter(|&c| !c.is_ascii_control() || matches!(c, '\n' | '\r' | '\t'))
        .take(limit)
        .collect()
}

pub(super) fn open_regular(path: &Path) -> io::Result<File> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    let meta = file.metadata()?;
    if !meta.is_file() || meta.nlink() != 1 {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(file)
}

fn catalog(s: &Value) -> impl Iterator<Item = (&str, &Value)> {
    s["files"]
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(path, _)| safe_path(path))
        .take(120)
        .map(|(path, value)| (path.as_str(), value))
}

pub(super) fn evidence(base: &Path, s: &Value) -> Result<Value, String> {
    let mut names: Vec<_> = catalog(s).map(|(path, _)| path).collect();
    if let Some(tree) = s["source_index"]["tree"].as_object() {
        for name in tree.keys().filter(|name| safe_path(name)).take(60) {
            if names.len() == 120 {
                break;
            }
            if !names.contains(&name.as_str()) {
                names.push(name);
            }
        }
    }
    let source: Vec<_> = catalog(s)
        .take(6)
        .filter_map(|(path, text)| Some(json!([path, clean_note(text.as_str()?, 1400)])))
        .collect();
    let mut evidence = json!({
        "request": clean_note(models::task(s), 8000),
        "kind": s["kind"], "source_names": names, "source": source
    });
    if !flag(&s["refs_digest"]) {
        return Ok(evidence);
    }
    let run = s["info"]["run_id"]
        .as_str()
        .filter(|id| safe_tag(id))
        .ok_or("Invalid run ID")?;
    let mut root = base.to_owned();
    for part in ["runs", run, "refs"] {
        root.push(part);
        if !fs::symlink_metadata(&root).is_ok_and(|meta| meta.is_dir()) {
            return Err("Reference changed".into());
        }
    }
    let mut raw = Vec::new();
    open_regular(&root.join("manifest.json"))
        .and_then(|f| f.take(MAX_MANIFEST + 1).read_to_end(&mut raw))
        .map_err(|_| "Reference changed")?;
    if raw.len() as u64 > MAX_MANIFEST || s["refs_digest"] != format!("{:x}", Sha256::digest(&raw))
    {
        return Err("Reference changed".into());
    }
    let refs: Value = serde_json::from_slice(&raw).map_err(|_| "Invalid reference manifest")?;
    let items = refs["items"]
        .as_array()
        .ok_or("Invalid reference manifest")?;
    let mut excerpts = Vec::new();
    for item in items.iter().take(12) {
        let id = item["id"]
            .as_str()
            .filter(|id| {
                id.strip_prefix('R').is_some_and(|n| {
                    !n.is_empty() && !n.starts_with('0') && n.bytes().all(|b| b.is_ascii_digit())
                })
            })
            .ok_or("Invalid reference")?;
        let limit = MAX_SCOPE / items.len().min(12);
        let excerpt = if flag(&s["indexed_refs"]) {
            let mut f = open_regular(&root.join(id)).map_err(|_| "Invalid extract")?;
            let mut hash = Sha256::new();
            let mut buf = [0; 8192];
            let mut head = Vec::new();
            loop {
                let n = f.read(&mut buf).map_err(|_| "Invalid extract")?;
                if n == 0 {
                    break;
                }
                hash.update(&buf[..n]);
                head.extend_from_slice(&buf[..n.min(limit - head.len())]);
            }
            if item["stored"] != format!("{:x}", hash.finalize()) {
                return Err("Invalid extract".into());
            }
            clean_note(&String::from_utf8_lossy(&head), limit)
        } else {
            clean_note(item["text"].as_str().unwrap_or_default(), limit)
        };
        excerpts.push(json!([
            id,
            clean_note(item["name"].as_str().unwrap_or_default(), 160),
            excerpt
        ]));
    }
    evidence["image_count"] = json!(list(&refs["images"]).len());
    evidence["file_count"] = json!(items.len());
    evidence["references"] = json!(excerpts);
    Ok(evidence)
}

pub(super) fn partition(s: &Value, item: Option<&Value>, data: &Value) -> Value {
    let mut scoped = data.clone();
    let allowed: BTreeMap<_, _> = catalog(s).collect();
    let mut seen = BTreeSet::new();
    let mut files = Map::new();
    let mut remaining = MAX_SCOPE;
    if let Some(item) = item {
        for path in list(&item["paths"])
            .iter()
            .filter_map(Value::as_str)
            .filter(|path| allowed.contains_key(path) && seen.insert(*path))
            .take(4)
        {
            let Some(text) = allowed[path].as_str() else {
                continue;
            };
            if text.len() <= remaining && !SECRET.is_match(text) && !text.contains('\0') {
                files.insert(path.into(), json!(text));
                remaining -= text.len();
            }
        }
    }
    if !files.is_empty() {
        scoped["workspace"] = Value::Object(files);
    }
    scoped
}

pub(super) fn edits(data: &Value, result: &Value) -> Map<String, Value> {
    let Some(base) = data["workspace"].as_object() else {
        return Map::new();
    };
    let mut candidate = base.clone();
    for edit in list(&result["edits"]).iter().take(6) {
        let (Some(path), Some(old), Some(new)) = (
            edit["path"].as_str(),
            edit["old"].as_str(),
            edit["new"].as_str(),
        ) else {
            continue;
        };
        let Some(text) = candidate.get(path).and_then(Value::as_str) else {
            continue;
        };
        if old.is_empty()
            || old.len() > 3000
            || new.len() > 3000
            || new.contains('\0')
            || SECRET.is_match(new)
        {
            continue;
        }
        // rfind also detects overlapping matches, e.g. "aa" in "aaa".
        if let Some(start) = text.find(old).filter(|&i| text.rfind(old) == Some(i)) {
            let mut updated = text.to_owned();
            updated.replace_range(start..start + old.len(), new);
            candidate.insert(path.into(), json!(updated));
        }
    }
    candidate.retain(|path, value| {
        value != &base[path]
            && value
                .as_str()
                .is_some_and(|v| v.len() <= MAX_SCOPE && !SECRET.is_match(v))
    });
    candidate
}

pub(super) fn merge(proposals: impl IntoIterator<Item = Map<String, Value>>) -> Value {
    let mut files = Map::new();
    let mut conflicts = BTreeSet::new();
    let mut variants = Map::new();
    let mut remaining = MAX_SCOPE * 2;
    for proposal in proposals {
        for (path, text) in proposal {
            if let Some(old) = files.get(&path) {
                if old != &text {
                    let pair = json!([old, text]);
                    let size = pair.to_string().len();
                    if size <= remaining && !variants.contains_key(&path) {
                        remaining -= size;
                        variants.insert(path.clone(), pair);
                    }
                    conflicts.insert(path);
                }
            } else {
                files.insert(path, text);
            }
        }
    }
    files.retain(|path, _| !conflicts.contains(path));
    let mut merged = json!({"candidates": files, "conflicts": conflicts});
    if !variants.is_empty() {
        merged["alternatives"] = Value::Object(variants);
    }
    merged
}
