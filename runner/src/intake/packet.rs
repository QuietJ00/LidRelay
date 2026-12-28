use super::{
    fsutil,
    project::{self, Context},
    route::{re, DOC_TYPES},
    state::{self, text, truth, Flags, Job},
};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    fs,
    io::Read,
    path::{Path, PathBuf},
};

const MIB: u64 = 1024 * 1024;
const IMAGE_LIMIT: u64 = 31 * MIB;

fn array<'a>(value: &'a Value, key: &str) -> Result<&'a [Value], String> {
    value[key]
        .as_array()
        .map(Vec::as_slice)
        .ok_or_else(|| format!("Invalid {key}"))
}

fn digest(value: &Value) -> bool {
    re!(r"^[a-f0-9]{64}$").is_match(text(value))
}

pub(super) fn receive(base: &Path, input: impl Read, context: &Context) -> Result<String, String> {
    let mut input = input;
    let mut header = [0; 65];
    input.read_exact(&mut header).map_err(fsutil::io_error)?;
    if header[64] != b'\n' {
        return Err("Invalid packet header".into());
    }
    let mut raw = Vec::new();
    input
        .take(40 * MIB + 1)
        .read_to_end(&mut raw)
        .map_err(fsutil::io_error)?;
    if raw.len() as u64 > 40 * MIB
        || std::str::from_utf8(&header).unwrap_or("").trim() != fsutil::sha(&raw)
    {
        return Err("Incomplete or oversized upload".into());
    }
    let packet = serde_json::from_slice(&raw).map_err(|_| "Invalid packet JSON")?;
    submit(base, packet, context)
}

fn decode64(data: &str) -> Result<Vec<u8>, String> {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = Vec::with_capacity(data.len() / 4 * 3);
    let chunks = data.as_bytes().chunks_exact(4);
    if !chunks.remainder().is_empty() {
        return Err("Invalid image encoding".into());
    }
    let mut chunks = chunks.peekable();
    while let Some(chunk) = chunks.next() {
        let padding = match &chunk[2..] {
            b"==" => 2,
            [_, b'='] => 1,
            _ => 0,
        };
        let mut number = 0_u32;
        for &byte in &chunk[..4 - padding] {
            let value = match byte {
                b'A'..=b'Z' => byte - b'A',
                b'a'..=b'z' => byte - b'a' + 26,
                b'0'..=b'9' => byte - b'0' + 52,
                b'+' => 62,
                b'/' => 63,
                _ => return Err("Invalid image encoding".into()),
            };
            debug_assert_eq!(ALPHABET[value as usize], byte);
            number = (number << 6) | u32::from(value);
        }
        if padding != 0 && (chunks.peek().is_some() || number & ((1 << (2 * padding)) - 1) != 0) {
            return Err("Invalid image encoding".into());
        }
        let bytes = (number << (6 * padding)).to_be_bytes();
        out.extend_from_slice(&bytes[1..4 - padding]);
    }
    Ok(out)
}

fn submit(base: &Path, packet: Value, context: &Context) -> Result<String, String> {
    if packet["version"] != 1 {
        return Err("Bad request version".into());
    }
    let items = array(&packet, "items")?;
    let mut images = array(&packet, "images")?.to_vec();
    if items.len() > 3000
        || packet["items"].to_string().len() as u64 > 4 * MIB
        || images.len() > 512
    {
        return Err("Reference limit".into());
    }
    for (i, item) in items.iter().enumerate() {
        if item["id"] != format!("R{}", i + 1)
            || !digest(&item["sha256"])
            || ["text", "name"]
                .iter()
                .any(|key| item[*key].as_str().is_none_or(state::secret))
        {
            return Err("Invalid reference".into());
        }
    }
    let spool = if truth(&packet["spool"]) {
        let name = text(&packet["spool"]);
        if !re!(r"^extract-[a-z0-9_]+$").is_match(name) {
            return Err("Invalid spool".into());
        }
        let spool = base.join(name);
        if !spool.is_dir() {
            return Err("Invalid directory".into());
        }
        fsutil::real_path(&spool).map_err(|_| "Invalid directory")?;
        let mut size = 0_u64;
        for item in items {
            let len = item["size"]
                .as_u64()
                .filter(|_| item["text"] == "")
                .ok_or("Invalid size")?;
            size = size.saturating_add(len);
        }
        if size > 512 * MIB {
            return Err("Invalid size".into());
        }
        Some(spool)
    } else {
        if items.iter().any(|item| truth(&item["stored"])) {
            return Err("Missing spool".into());
        }
        None
    };
    let mut image_size = 0;
    let mut blobs = Vec::with_capacity(images.len());
    for (i, image) in images.iter_mut().enumerate() {
        let data = state::remove(image, "data").ok_or("Invalid image metadata")?;
        let data = data.as_str().ok_or("Invalid image metadata")?;
        if !image["source"].is_string() || !image["sha256"].is_string() {
            return Err("Invalid image metadata".into());
        }
        image_size += data.len() as u64;
        if image_size > IMAGE_LIMIT {
            return Err("Image byte limit".into());
        }
        let bytes = decode64(data)?;
        if image["id"] != format!("V{}", i + 1)
            || !bytes.starts_with(&[0xff, 0xd8])
            || fsutil::sha(&bytes) != image["sha256"]
        {
            return Err("Invalid image".into());
        }
        blobs.push(bytes);
    }
    let name = text(&packet["project"]);
    let repo = project::resolve(base, name)?;
    let request = text(&packet["request"]);
    let profile = text(&packet["profile"]);
    if request.trim().is_empty()
        || request.len() > 30000
        || state::secret(request)
        || state::cycles(profile).is_err()
    {
        return Err("Invalid request".into());
    }
    let mut flags = Flags {
        profile: Some(profile.to_owned()),
        auto: packet["auto_resume"] == true,
        max_wait: truth(&packet["max_wait"]).then(|| text(&packet["max_wait"]).to_owned()),
        ..Flags::default()
    };
    let formats = &packet["document_formats"];
    let automatic = truth(&packet["automatic"]) && packet["agent"] == true;
    let slide = truth(&packet["slide_source"]);
    let (mode, project_name) = if packet["agent"] == true {
        if truth(&packet["new"]) || (slide && !automatic) {
            return Err("Invalid agent task".into());
        }
        ("agent", None)
    } else if truth(formats) {
        let mut names = Vec::new();
        for format in formats.as_array().ok_or("Bad document options")? {
            let format = text(format);
            if names.contains(&format) || !DOC_TYPES.contains(&format) {
                return Err("Bad document options".into());
            }
            names.push(format);
        }
        if names.is_empty()
            || truth(&packet["new"])
            || packet["scopes"] != json!([])
            || truth(&packet["verify_web"])
        {
            return Err("Bad document options".into());
        }
        (
            "document",
            Some(format!("문서 · {}", names.join("/").to_uppercase())),
        )
    } else {
        flags.web = packet["verify_web"] == true;
        for scope in array(&packet, "scopes")? {
            let scope = text(scope);
            if !project::safe_scope(scope) {
                return Err("Invalid scope".into());
            }
            flags.scopes.push(scope.to_owned());
        }
        ("run", None)
    };
    let deck = if slide {
        if !packet["slide_runs"].is_object()
            || (!automatic && !images.is_empty())
            || !((formats == &json!(["pptx"])
                && (items.is_empty()
                    || (truth(&packet["indexed_slides"]) && spool.is_some() && items.len() == 1)))
                || (automatic && !items.is_empty() && items[0]["sha256"] == packet["slide_source"]))
        {
            return Err("Invalid PPTX request".into());
        }
        let path = PathBuf::from(text(&packet["slide_path"]));
        if !path.is_absolute() || !path.is_file() || path.is_symlink() {
            return Err("Invalid PPTX path".into());
        }
        // macOS's /tmp and /var aliases are accepted by the extractor.
        Some(path.canonicalize().map_err(fsutil::io_error)?)
    } else {
        None
    };
    let sources = if let Some(bundle) = &context.bundle {
        if !automatic || slide || context.fork || truth(&context.artifact) {
            return Err("새 작업으로 소스 폴더를 제출하세요.".into());
        }
        Some(source_bundle(base, bundle)?)
    } else {
        None
    };
    if mode == "run" {
        if truth(&packet["new"]) {
            if !re!(r"^[\p{L}\p{N}_][\p{L}\p{N}_ .+\-]{0,100}$").is_match(name)
                || !flags.scopes.is_empty()
            {
                return Err("Use a new single project name and no --scope".into());
            }
            project::start_new(&repo, name)?;
        }
        if !repo.is_dir() || fsutil::real_path(&repo).is_err() {
            return Err("Project not found or symlinked".into());
        }
    }
    let mut state = state::initial(
        base,
        (mode == "run").then_some(repo.as_path()),
        Some(request),
        flags,
        &context.options["solo"],
    )?;
    if mode == "agent" {
        state::agent(&mut state, request)?;
        if automatic {
            state["automatic"] = json!(true);
            state["project"] = json!("작업 분석 중");
        }
    } else if mode == "document" {
        state::merge(
            &mut state,
            &json!({"kind":"document","task":request,"document_formats":formats,
            "project":project_name,"files":{},"original":{},"scopes":["document.json"]}),
        );
        state::merge(
            &mut state["info"],
            &json!({"mode":"document","document_formats":formats}),
        );
    }
    if deck.is_some() {
        if automatic {
            state["deck_digest"] = packet["slide_source"].clone();
            state["deck_runs"] = packet["slide_runs"].clone();
        } else {
            state["slide_source"] = packet["slide_source"].clone();
            state["slide_runs"] = packet["slide_runs"].clone();
            state["project"] = json!("PPTX · 텍스트 편집");
        }
    }
    if let Some((sources, digest, _, _)) = &sources {
        state::remove(&mut state, "automatic");
        state::merge(
            &mut state,
            &json!({"kind":"run","next":0,"original":sources,"files":sources,
            "project":"소스 폴더","scopes":[]}),
        );
        let cycles = state::cycles(profile)?;
        state::merge(
            &mut state["info"],
            &json!({"mode":"run","max_cycles":cycles,"base_commit":digest}),
        );
    }
    let job = Job::create(base, &state)?;
    if let Some((_, _, assets, exclusions)) = &sources {
        if !exclusions.is_empty() {
            state["source_exclusions"] = json!(exclusions);
        }
        let dir = job.path.join("assets");
        if !assets.is_empty() {
            fsutil::create_dir(&dir)?;
        }
        for (n, (path, data)) in assets.iter().enumerate() {
            fsutil::write(&dir.join(n.to_string()), data)?;
            state["source_assets"][path] =
                json!({"id":n,"size":data.len(),"sha":fsutil::sha(data)});
        }
    }
    let dir = job.path.join("refs");
    fsutil::create_dir(&dir)?;
    if let Some(deck) = deck {
        fsutil::verified(
            &deck,
            512 * MIB,
            None,
            text(&packet["slide_source"]),
            Some(&dir.join("original.pptx")),
        )
        .map_err(|_| "원본이 변경되었습니다. 다시 제출하세요.")?;
    }
    if let Some(spool) = spool {
        for item in items {
            let id = text(&item["id"]);
            fsutil::verified(
                &spool.join(id),
                512 * MIB,
                item["size"].as_u64(),
                text(&item["stored"]),
                Some(&dir.join(id)),
            )
            .map_err(|_| "Invalid extract")?;
        }
        state["indexed_refs"] = json!(true);
    }
    for (i, blob) in blobs.iter().enumerate() {
        fsutil::write(&dir.join(format!("V{}.jpg", i + 1)), blob)?;
    }
    manifest(
        &mut state,
        &dir,
        &json!({"items":items,"images":images,"omitted":packet["omitted"]}),
    )?;
    let mut turn_files: Vec<_> = items
        .iter()
        .take(64)
        .map(|item| item["name"].clone())
        .collect();
    let mut notes = match &packet["attachment_notes"] {
        Value::Null => Vec::new(),
        Value::Array(rows) => rows.clone(),
        row => vec![row.clone()],
    };
    if let Some((sources, _, assets, exclusions)) = sources {
        notes.extend(exclusion_note(&exclusions));
        if !exclusions.is_empty() {
            turn_files.insert(
                0,
                json!(format!(
                    "제외 {}개 · {}",
                    exclusions.len(),
                    exclusions
                        .iter()
                        .take(3)
                        .cloned()
                        .collect::<Vec<_>>()
                        .join(", ")
                )),
            );
        }
        turn_files.insert(
            0,
            json!(format!(
                "소스 폴더 · {}개",
                sources.as_object().unwrap().len() + assets.len()
            )),
        );
    }
    finish(
        base,
        job,
        state,
        context,
        request,
        turn_files,
        &json!(notes),
    )
}

type FolderBundle = (Value, String, Vec<(String, Vec<u8>)>, Vec<String>);

/// Files left out of the upload are listed with the attachments, never dropped in silence.
fn exclusion_note(names: &[String]) -> Option<Value> {
    let shown: Vec<_> = names
        .iter()
        .take(20)
        .map(|n| state::clean(n, 160))
        .collect();
    let more = names.len().saturating_sub(shown.len());
    (!names.is_empty()).then(|| {
        json!(format!(
            "프로젝트에서 제외한 파일: {}{}",
            shown.join(", "),
            if more > 0 {
                format!(" 외 {more}개")
            } else {
                String::new()
            }
        ))
    })
}
fn source_bundle(base: &Path, path: &Path) -> Result<FolderBundle, String> {
    if path
        .strip_prefix(base)
        .ok()
        .and_then(|rest| rest.components().next())
        .is_none_or(|c| !c.as_os_str().to_string_lossy().starts_with("input-"))
    {
        return Err("Invalid folder snapshot".into());
    }
    let bytes = fsutil::read(path, 512 * MIB)?;
    let mut assets = Vec::new();
    let mut exclusions = Vec::new();
    let bad = "Invalid folder snapshot";
    let sources: Value = if let Some(buf) = bytes.strip_prefix(b"LR2\n") {
        let n = buf
            .iter()
            .take(32 * 1024 * 1024 + 1)
            .position(|b| *b == 10)
            .ok_or(bad)?;
        let header: Value = serde_json::from_slice(&buf[..n]).map_err(|_| bad)?;
        if let Some(excluded) = header.get("excluded") {
            let list = excluded.as_array().filter(|l| l.len() <= 2000).ok_or(bad)?;
            for name in list {
                let name = name
                    .as_str()
                    .filter(|s| {
                        !s.is_empty()
                            && s.chars().count() <= 160
                            && !s.chars().any(char::is_control)
                    })
                    .ok_or(bad)?;
                exclusions.push(
                    if crate::rules::SECRET.is_match(name) || crate::rules::SENSITIVE.is_match(name)
                    {
                        "보호된 파일".to_owned()
                    } else {
                        name.to_owned()
                    },
                );
            }
        }
        let mut raw = &buf[n + 1..];
        let mut names = std::collections::HashSet::new();
        let rows = header["assets"].as_array().ok_or(bad)?;
        if rows.len() > 2000 {
            return Err(bad.into());
        }
        for row in rows {
            let key = row[0].as_str().ok_or(bad)?;
            let len = row[1].as_u64().ok_or(bad)? as usize;
            if !project::safe_scope(key)||key.len()>180||!names.insert(key)||!re!(r"(?i)\.(?:tflite|onnx|wasm|mp4|webm|mp3|wav|jpg|jpeg|png|webp|gif|woff2?|zip)\z").is_match(key)||len>raw.len(){return Err(bad.into())}
            assets.push((key.to_owned(), raw[..len].to_vec()));
            raw = &raw[len..];
        }
        if !raw.is_empty() {
            return Err(bad.into());
        }
        header["sources"].clone()
    } else {
        if bytes.len() > 32 * 1024 * 1024 {
            return Err(bad.into());
        }
        serde_json::from_slice(&bytes).map_err(|_| bad)?
    };
    let entries = sources.as_object().ok_or("소스 목록을 확인하세요.")?;
    let mut size = 0;
    if assets.len() + entries.len() > 2000
        || !(1..=2000).contains(&entries.len())
        || entries.iter().any(|(path, value)| {
            let Some(value) = value.as_str() else {
                return true;
            };
            size += value.len() as u64;
            !project::safe_path(path) || value.contains('\0') || state::secret(value)
        })
        || size > 12 * MIB
    {
        return Err("소스 목록을 확인하세요.".into());
    }
    Ok((sources, fsutil::sha(&bytes), assets, exclusions))
}

pub(super) fn finish(
    base: &Path,
    job: Job,
    mut state: Value,
    context: &Context,
    request: &str,
    files: Vec<Value>,
    notes: &Value,
) -> Result<String, String> {
    if !context.parent.is_empty() {
        if !job.path.join("refs").exists() {
            let dir = job.path.join("refs");
            fsutil::create_dir(&dir)?;
            manifest(
                &mut state,
                &dir,
                &json!({"items":[],"images":[],"omitted":0}),
            )?;
        }
        state = project::continue_project(base, &job.path, &state, context, request)?;
    }
    if !notes.is_null() {
        let notes = notes
            .as_array()
            .cloned()
            .unwrap_or_else(|| vec![notes.clone()]);
        if !notes.is_empty() {
            state["info"]["attachment_notes"] = json!(notes);
        }
    }
    state::mission(&mut state, &context.options)?;
    if context.fork {
        state["forked_from"] =
            state::remove(&mut state, "parent_run").unwrap_or_else(|| json!(context.parent));
        state::remove(&mut state["info"], "parent_run");
    } else {
        state::remove(&mut state, "forked_from");
    }
    if truth(&context.artifact) {
        state["base_artifact"] = context.artifact.clone();
    }
    state["turn_text"] = json!(request);
    state::permission(&mut state, &context.permission)?;
    state["turn_files"] = json!(files);
    state["folder_id"] = json!(context.folder);
    job.save(base, &mut state, context)
}

fn manifest(state: &mut Value, dir: &Path, manifest: &Value) -> Result<(), String> {
    let raw = manifest.to_string();
    fsutil::write(&dir.join("manifest.json"), raw.as_bytes())?;
    state["refs_digest"] = json!(fsutil::sha(raw.as_bytes()));
    let ids: Vec<_> = array(manifest, "items")?.iter().map(|x| &x["id"]).collect();
    let visuals: Vec<_> = array(manifest, "images")?
        .iter()
        .map(|x| json!([x["id"], x["source"]]))
        .collect();
    state["info"]["references"] =
        json!({"ids":ids,"visuals":visuals,"omitted":manifest["omitted"]});
    Ok(())
}

pub(super) fn merge_refs(
    next: &mut Value,
    job: &Path,
    state: &Value,
    old: &Value,
    parent: &Path,
) -> Result<(), String> {
    let new_deck = state["slide_source"]
        .as_str()
        .or_else(|| state["deck_digest"].as_str());
    if let Some(digest) = new_deck {
        let runs = if state["slide_source"].is_string() {
            &state["slide_runs"]
        } else {
            &state["deck_runs"]
        };
        for key in ["slide_source", "slide_runs", "deck_digest", "deck_runs"] {
            state::remove(next, key);
        }
        if next["kind"] == "document" && next["document_formats"] == json!(["pptx"]) {
            next["slide_source"] = json!(digest);
            next["slide_runs"] = runs.clone();
            // Text edit IDs and old proposals are specific to the original deck.
            next["files"] = json!({});
            next["original"] = json!({});
            next["history"] = json!([]);
        } else if next["kind"] == "agent" {
            next["deck_digest"] = json!(digest);
            next["deck_runs"] = runs.clone();
        }
    }
    if !truth(&old["refs_digest"]) {
        next["refs_digest"] = state["refs_digest"].clone();
        next["indexed_refs"] = state["indexed_refs"].clone();
        next["info"]["references"] = state["info"]["references"].clone();
        return Ok(());
    }
    let dir = job.join("refs");
    let previous = parent.join("refs");
    let src = fsutil::read(&previous.join("manifest.json"), 40 * MIB)?;
    if fsutil::sha(&src) != old["refs_digest"] {
        return Err("원본 첨부가 변경됐습니다.".into());
    }
    let old_data: Value = serde_json::from_slice(&src).map_err(|_| "Invalid reference manifest")?;
    let new_data = fsutil::json_file(&dir.join("manifest.json"))?;
    if array(&old_data, "items")?.len() + array(&new_data, "items")?.len() > 3000 {
        return Err("누적 첨부 자료가 너무 많습니다.".into());
    }
    if new_deck.is_some() {
        next["slide_ref"] = json!(format!("R{}", array(&old_data, "items")?.len() + 1));
    } else if array(&new_data, "items")?
        .iter()
        .any(|item| text(&item["name"]).to_ascii_lowercase().ends_with(".pptx"))
    {
        for key in [
            "slide_source",
            "slide_runs",
            "deck_digest",
            "deck_runs",
            "slide_ref",
        ] {
            state::remove(next, key);
        }
        if next["kind"] == "document" && old["slide_source"].is_string() {
            return Err("편집할 프레젠테이션을 한 개만 선택하세요.".into());
        }
    }
    let indexed = truth(&old["indexed_refs"])
        || truth(&state["indexed_refs"])
        || old_data["items"].to_string().len() + new_data["items"].to_string().len() > 32000;
    let merged = job.join("merged");
    fsutil::create_dir(&merged)?;
    let new_images = array(&new_data, "images")?;
    let mut old_budget = IMAGE_LIMIT;
    for image in new_images {
        let key = image_id(image)?;
        let len = fsutil::open_regular(&dir.join(format!("{key}.jpg")))?
            .metadata()
            .map_err(fsutil::io_error)?
            .len();
        old_budget = old_budget.saturating_sub(len.div_ceil(3) * 4);
    }
    let mut kept = 0;
    let mut omitted = 0_i64;
    let mut all_images = Vec::new();
    let mut all_items = Vec::new();
    for (data, src) in [(&old_data, &previous), (&new_data, &dir)] {
        omitted = omitted.saturating_add(
            data["omitted"]
                .as_i64()
                .or_else(|| data["omitted"].as_str()?.parse().ok())
                .unwrap_or(0),
        );
        let mut ids = HashMap::new();
        for mut item in array(data, "items")?.iter().cloned() {
            let key = text(&item["id"]).to_owned();
            if !re!(r"^R[0-9]+$").is_match(&key) {
                return Err("Bad text id".into());
            }
            let dest = format!("R{}", all_items.len() + 1);
            if indexed {
                let out = merged.join(&dest);
                if truth(&item["stored"]) {
                    fsutil::verified(
                        &src.join(&key),
                        512 * MIB,
                        None,
                        text(&item["stored"]),
                        Some(&out),
                    )
                    .map_err(|_| "Bad text")?;
                } else {
                    let raw = item["text"].as_str().ok_or("Bad text")?.as_bytes();
                    fsutil::write(&out, raw)?;
                    let update = json!({"stored":fsutil::sha(raw),"size":raw.len(),"text":""});
                    state::merge(&mut item, &update);
                }
            }
            item["id"] = json!(dest);
            ids.insert(key, dest);
            all_items.push(item);
        }
        for mut image in array(data, "images")?.iter().cloned() {
            let key = image_id(&image)?;
            let input = src.join(format!("{key}.jpg"));
            let cap = 24 * MIB;
            let bytes = fsutil::read(&input, cap).map_err(|_| "Bad image")?;
            if fsutil::sha(&bytes) != image["sha256"] {
                return Err("Bad image".into());
            }
            if src == &previous {
                let size = (bytes.len() as u64).div_ceil(3) * 4;
                if kept + new_images.len() >= 512 || size > old_budget {
                    omitted = omitted.saturating_add(1);
                    continue;
                }
                old_budget -= size;
                kept += 1;
            }
            let target = format!("V{}", all_images.len() + 1);
            fsutil::write(&merged.join(format!("{target}.jpg")), &bytes)?;
            let source = text(&image["source"]);
            if let Some(found) = re!(r"^R[0-9]+").find(source) {
                if let Some(id) = ids.get(found.as_str()) {
                    image["source"] = json!(format!("{id}{}", &source[found.end()..]));
                }
            }
            image["id"] = json!(target);
            all_images.push(image);
        }
    }
    all_images.rotate_left(kept);
    // Automatic deck editing uses the same private source as document revisions.
    let old_deck = old["slide_source"]
        .as_str()
        .or_else(|| old["deck_digest"].as_str());
    if let Some(digest) = new_deck.or(old_deck) {
        let deck_dir = if new_deck.is_some() { &dir } else { &previous };
        fsutil::verified(
            &deck_dir.join("original.pptx"),
            512 * MIB,
            None,
            digest,
            Some(&merged.join("original.pptx")),
        )
        .map_err(|_| "원본 PPTX 변경")?;
    }
    manifest(
        next,
        &merged,
        &json!({"items":all_items,"images":all_images,"omitted":omitted}),
    )?;
    fs::remove_dir_all(&dir).map_err(fsutil::io_error)?;
    fs::rename(&merged, &dir).map_err(fsutil::io_error)?;
    next["indexed_refs"] = json!(indexed);
    Ok(())
}

fn image_id(image: &Value) -> Result<&str, String> {
    let id = text(&image["id"]);
    if !re!(r"^V[0-9]+$").is_match(id) {
        return Err("Bad image".into());
    }
    Ok(id)
}
