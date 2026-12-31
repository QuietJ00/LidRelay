use super::files::*;
use super::*;
use regex::Regex;
use sha2::{Digest, Sha256};
use std::io::{BufReader, Cursor, Seek};
use std::sync::LazyLock;

static REF_ID: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\AR[1-9][0-9]{0,3}\z").unwrap());
static CITATION: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"@(R[1-9][0-9]{0,3}):L([1-9][0-9]{0,7})\b").unwrap());
static LINE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\A\+?[0-9](?:_?[0-9])*\z").unwrap());
static PRIVATE_NOTE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
    r"(?i)https?://|인증|비밀번호|로그인|권한|승인|토큰|password|api.?key|token|sudo|ignore previous"
).unwrap()
});

fn path_error(_: io::Error) -> String {
    "자료 경로 오류".into()
}

pub(super) fn api(base: &Path, req: &Value) -> Reply<Value> {
    let run = string(&req["thread"]);
    let s = state::snapshot(base, run).map_err(|error| {
        if matches!(
            error.as_str(),
            "올바른 RUN_ID를 입력하세요." | "체크포인트 ID 불일치"
        ) {
            error
        } else {
            PROJECT_ERROR.into()
        }
    })?;
    let db = projects::catalog(base)?;
    if db["runs"].get(run).is_none() {
        return Err(PROJECT_ERROR.into());
    }
    if truth(&projects::thread_for(&db, run)["trashed_at"]) {
        return Err("삭제된 작업입니다.".into());
    }
    let id = string(&req["id"]);
    let line_arg = string(&req["line"]).trim();
    if !LINE.is_match(line_arg) {
        return Err(PROJECT_ERROR.into());
    }
    let line = line_arg
        .replace('_', "")
        .parse::<u64>()
        .ok()
        .filter(|n| (1..=10_000_000).contains(n))
        .ok_or(PROJECT_ERROR)?;
    if !REF_ID.is_match(id) {
        return Err(PROJECT_ERROR.into());
    }
    let refs = job(base, run).map_err(|_| PROJECT_ERROR)?.join("refs");
    let mut bytes = Vec::new();
    regular(&refs.join("manifest.json"))
        .and_then(|mut f| f.read_to_end(&mut bytes))
        .map_err(path_error)?;
    if s["refs_digest"] != sha(&bytes) {
        return Err("자료가 변경됐습니다.".into());
    }
    let manifest: Value = serde_json::from_slice(&bytes).map_err(|_| PROJECT_ERROR)?;
    let item = array(&manifest["items"])
        .iter()
        .find(|r| r["id"] == id)
        .ok_or("자료를 찾을 수 없습니다.")?;
    let mut reader: Box<dyn BufRead> = if truth(&item["stored"]) {
        let mut file = regular(&refs.join(id)).map_err(path_error)?;
        let mut hasher = Sha256::new();
        io::copy(&mut file, &mut hasher).map_err(|_| PROJECT_ERROR)?;
        if item["stored"] != format!("{:x}", hasher.finalize()) {
            return Err("자료가 변경됐습니다.".into());
        }
        file.rewind().map_err(|_| PROJECT_ERROR)?;
        Box::new(BufReader::new(file))
    } else {
        Box::new(Cursor::new(string(&item["text"]).as_bytes()))
    };
    let extract = lines(&mut *reader, line, 24_000)?;
    Ok(
        json!({"extract":{"id":id,"line":line,"nextLine":extract.0,"text":extract.1,"name":clean(&item["name"],200)}}),
    )
}

fn lines(reader: &mut dyn BufRead, from: u64, limit: usize) -> Reply<(Option<u64>, String)> {
    let mut number = 1;
    let mut continued = false;
    let mut total = 0;
    let mut rows = Vec::new();
    let mut bytes = Vec::new();
    loop {
        bytes.clear();
        if read_line_chunk(reader, &mut bytes, 65_536).map_err(|_| PROJECT_ERROR)? == 0 {
            break;
        }
        let first = !continued;
        continued =
            !bytes.ends_with(b"\n") && !reader.fill_buf().map_err(|_| PROJECT_ERROR)?.is_empty();
        if first && number >= from {
            if bytes.ends_with(b"\n") {
                bytes.pop();
            }
            if bytes.ends_with(b"\r") {
                bytes.pop();
            }
            let mut text = clean_str(&String::from_utf8_lossy(&bytes), limit);
            if !rows.is_empty() && (total + text.len() > limit || rows.len() >= 160) {
                return Ok((Some(number), rows.join("\n")));
            }
            if text.len() > limit || continued || bytes.len() > limit {
                let end = (0..=limit.min(text.len()))
                    .rev()
                    .find(|&n| text.is_char_boundary(n))
                    .unwrap_or(0);
                text.truncate(end);
                text.push('…');
            }
            total += text.len();
            rows.push(format!("{number}  {text}"));
        }
        if !continued {
            number += 1;
        }
    }
    if rows.is_empty() {
        return Err("해당 줄에 추출된 텍스트가 없습니다.".into());
    }
    Ok((None, rows.join("\n")))
}

pub(super) fn citations(s: &Value, answer: &str) -> Vec<String> {
    if !truth(&s["refs_digest"]) {
        return Vec::new();
    }
    let ids = array(&s["info"]["references"]["ids"]);
    let mut citations = Vec::new();
    for capture in CITATION.captures_iter(answer) {
        if ids.iter().any(|id| id == &capture[1])
            && capture[2].parse::<u32>().is_ok_and(|n| n <= 10_000_000)
        {
            let entry = format!("{}:L{}", &capture[1], &capture[2]);
            if !citations.contains(&entry) {
                citations.push(entry);
            }
            if citations.len() == 32 {
                break;
            }
        }
    }
    citations
}

pub(super) fn search(base: &Path, db: &Value, query: &Value) -> Vec<Value> {
    // File names from Finder are decomposed, typed Korean is composed.
    let q = projects::normalize::nfc(text(query).trim()).to_lowercase();
    if !(2..=120).contains(&q.chars().count()) || SECRET.is_match(&q) {
        return Vec::new();
    }
    let mut hits = Vec::new();
    for (id, _) in db["runs"]
        .as_object()
        .into_iter()
        .flatten()
        .rev()
        .take(5000)
    {
        let thread = projects::thread_for(db, id);
        if thread.is_null() || truth(&thread["trashed_at"]) {
            continue;
        }
        let Ok(s) = state::snapshot(base, id) else {
            continue;
        };
        let mut summary = either(&s["info"]["final_answer"], &s["info"]["agent_summary"]);
        if !truth(summary) {
            summary = array(&s["history"])
                .iter()
                .rev()
                .map(|row| &row["summary"])
                .find(|v| truth(v))
                .unwrap_or(&Value::Null);
        }
        let attachments = json!(array(&s["turn_files"])
            .iter()
            .map(text)
            .collect::<Vec<_>>()
            .join(" "));
        let prompt = either(&s["turn_text"], &s["task"]);
        let steering = json!(array(&s["steering"])
            .iter()
            .map(|row| text(&row["text"]))
            .collect::<Vec<_>>()
            .join("\n"));
        let fields = [
            ("요청", prompt),
            ("답변", summary),
            ("추가 요청", &steering),
            ("첨부", &attachments),
        ]
        .into_iter()
        .chain(
            s["files"]
                .as_object()
                .into_iter()
                .flatten()
                .map(|(k, v)| (k.as_str(), v)),
        );
        for (kind, value) in fields {
            let Some(raw) = value.as_str() else {
                continue;
            };
            let raw = projects::normalize::nfc(raw);
            let lowered = raw.to_lowercase();
            if let Some(offset) = lowered.find(&q) {
                let pos = lowered[..offset].chars().count();
                let sample: String = raw.chars().skip(pos.saturating_sub(25)).take(108).collect();
                hits.push(json!({"id":id,"kind":clean_str(kind,64),
                    "snippet":clean_str(&sample,108).split_whitespace().collect::<Vec<_>>().join(" ")}));
                break;
            }
        }
        if hits.len() >= 60 {
            break;
        }
    }
    hits
}

fn admissible(value: &str) -> bool {
    !SECRET.is_match(value) && !PRIVATE_NOTE.is_match(value)
}

pub(super) fn suggest(base: &Path, db: &Value, folder: &str) -> Reply<Vec<Value>> {
    static PREF: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)항상|선호|매번|앞으로|반드시|하지 말|하지 마|유지해|해줘|해주세요|always|prefer|never").unwrap()
    });
    static BULLET: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\A[-*•] +").unwrap());
    if db["folders"].get(folder).is_none() {
        return Err("프로젝트를 찾을 수 없습니다.".into());
    }
    let mut learned: Vec<(String, String, Vec<String>)> = Vec::new();
    let mut knowledge = Vec::new();
    let ids = db["runs"]
        .as_object()
        .into_iter()
        .flatten()
        .rev()
        .filter(|(id, _)| {
            let thread = projects::thread_for(db, id);
            thread["folder"] == folder && !truth(&thread["trashed_at"])
        })
        .take(24);
    for (id, _) in ids {
        // One damaged record must not hide what the other conversations show.
        let Ok(s) = state::snapshot(base, id) else {
            continue;
        };
        if !truth(&s["finished"]) {
            continue;
        }
        let user = std::iter::once(&s["turn_text"])
            .chain(array(&s["steering"]).iter().map(|row| &row["text"]));
        for raw in user
            .filter_map(Value::as_str)
            .filter(|raw| raw.len() <= 4000 && !raw.contains("```"))
        {
            for line in raw.lines() {
                let note = BULLET
                    .replace(line.trim(), "")
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ");
                let note = note.trim_end_matches(['.', '!', '。']);
                if !(8..=180).contains(&note.chars().count())
                    || !PREF.is_match(note)
                    || !admissible(note)
                {
                    continue;
                }
                let hash = sha(note.to_lowercase());
                if let Some((_, _, sources)) = learned.iter_mut().find(|(key, _, _)| *key == hash) {
                    if !sources.contains(id) {
                        sources.push(id.clone());
                    }
                } else {
                    learned.push((hash, note.into(), vec![id.clone()]));
                }
            }
        }
        if knowledge.len() < 12 {
            knowledge_notes(&s, id, &mut knowledge);
        }
    }
    let mut rows: Vec<_> = learned
        .into_iter()
        .filter(|(_, _, sources)| sources.len() >= 2)
        .take(8)
        .map(|(key, note, sources)| json!({"id":key,"text":note,"sources":sources}))
        .collect();
    rows.extend(knowledge.into_iter().take(12));
    Ok(rows)
}

fn knowledge_notes(s: &Value, id: &str, rows: &mut Vec<Value>) {
    let history = array(&s["history"]);
    let decisions = history[history.len().saturating_sub(4)..]
        .iter()
        .flat_map(|row| ruby_array(&row["decisions"]))
        .collect();
    let remaining = history
        .last()
        .map(|row| ruby_array(&row["remaining"]))
        .unwrap_or_default();
    let tech = json!(platforms(&s["files"]).join(" · "));
    let cycles = array(&s["info"]["cycles"]);
    let fixes = if cycles.len() > 1 && truth(&cycles[cycles.len() - 1]["approved"]) {
        ruby_array(&cycles[cycles.len() - 2]["fixes"])
    } else {
        Vec::new()
    };
    for (category, values) in [
        ("설계", decisions),
        ("남은 일", remaining),
        (
            "기술",
            if s["kind"] == "run" {
                vec![&tech]
            } else {
                Vec::new()
            },
        ),
        ("해결 기록", fixes),
    ] {
        if let Some(value) = values
            .into_iter()
            .filter_map(Value::as_str)
            .find(|v| (2..=220).contains(&v.trim().chars().count()) && admissible(v))
        {
            let note = format!(
                "[{category}] {}",
                clean_str(value, 220)
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
            );
            let key = sha(&note);
            if !rows.iter().any(|row| row["id"] == key) {
                rows.push(json!({"id":key,"text":note,"sources":[id],"category":category}));
            }
        }
    }
}

fn platforms(files: &Value) -> Vec<&'static str> {
    static SETTINGS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?m)^\s*(?:SDKROOT|SUPPORTED_PLATFORMS)\s*=\s*([^;]+)").unwrap()
    });
    static UIKIT: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?m)^\s*import\s+UIKit\b").unwrap());
    static APPKIT: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?m)^\s*import\s+(?:AppKit|Cocoa)\b").unwrap());
    static IOS: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\.iOS\s*\(|\b(?:iphoneos|iphonesimulator)\b").unwrap());
    static MAC: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\.macOS\s*\(|\bmacosx\b").unwrap());
    let Some(files) = files.as_object() else {
        return Vec::new();
    };
    fn filename(path: &str) -> &str {
        path.rsplit('/').next().unwrap_or("")
    }
    let has = |name| files.keys().any(|path| filename(path) == name);
    let suffix = |exts: &[&str]| {
        files
            .keys()
            .any(|path| exts.iter().any(|ext| path.ends_with(ext)))
    };
    let source = |ext: &str| {
        files
            .iter()
            .filter(|(path, _)| path.ends_with(ext))
            .map(|(_, v)| string(v))
            .collect::<Vec<_>>()
            .join("\n")
    };
    let swift = source(".swift");
    let packages = files
        .iter()
        .filter(|(p, _)| filename(p) == "Package.swift")
        .flat_map(|(_, v)| string(v).lines())
        .map(|line| line.split("//").next().unwrap_or(""))
        .collect::<Vec<_>>()
        .join("\n");
    let config = source(".pbxproj");
    let settings = SETTINGS
        .captures_iter(&config)
        .map(|c| c[1].to_owned())
        .collect::<Vec<_>>()
        .join(" ");
    let ios = if settings.is_empty() {
        UIKIT.is_match(&swift) || IOS.is_match(&packages)
    } else {
        IOS.is_match(&settings)
    };
    let mac = if settings.is_empty() {
        APPKIT.is_match(&swift) || MAC.is_match(&packages)
    } else {
        MAC.is_match(&settings)
    };
    let web = has("index.html") || suffix(&[".tsx", ".jsx", ".vue", ".svelte"]);
    let android = has("AndroidManifest.xml")
        || files.iter().any(|(p, v)| {
            p.starts_with("android/")
                || [".gradle", ".kts", ".kt", ".java"]
                    .iter()
                    .any(|e| p.ends_with(e))
                    && (string(v).contains("com.android.application")
                        || string(v).contains("import android."))
        });
    let desktop = has("tauri.conf.json")
        || files
            .iter()
            .any(|(p, v)| filename(p) == "package.json" && string(v).contains("\"electron\""));
    [
        (web, "웹"),
        (ios, "iOS"),
        (mac, "macOS"),
        (
            settings.is_empty() && !swift.is_empty() && !ios && !mac,
            "Swift",
        ),
        (android, "Android"),
        (has("pubspec.yaml") && suffix(&[".dart"]), "Flutter"),
        (desktop, "데스크톱"),
        (has("package.json") && !web && !desktop, "Node.js"),
        (has("go.mod"), "Go"),
        (has("Cargo.toml"), "Rust"),
        (
            !android && (has("pom.xml") || has("build.gradle") || has("build.gradle.kts")),
            "JVM",
        ),
        (suffix(&[".csproj", ".sln"]), ".NET"),
        (has("CMakeLists.txt"), "C/C++"),
        (has("pyproject.toml") || has("requirements.txt"), "Python"),
        (has("Gemfile"), "Ruby"),
    ]
    .into_iter()
    .filter_map(|(yes, name)| yes.then_some(name))
    .collect()
}
