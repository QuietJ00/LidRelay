use super::*;
use std::ffi::OsStr;

use crate::dashboard::result_path;

fn artifact_path(name: &str) -> bool {
    name.strip_prefix("document.")
        .is_some_and(|format| word("pdf pptx docx xlsx md txt", format))
}

fn output_root(path: &Path) -> Option<&Path> {
    path.ancestors().find(|p| {
        p.file_name()
            .and_then(OsStr::to_str)
            .is_some_and(|n| matches!(n, "LidRelay-Results" | "LidRelay-Local-Results"))
    })
}

pub(super) fn commit(
    base: &Path,
    s: &mut Value,
    summary: &str,
    changes: &Files,
    artifacts: &Files,
) -> Result<()> {
    let run_id = id(s)?.to_owned();
    let partial = s["finished"] == false;
    let empty = Files::new();
    let (changes, artifacts) = if partial {
        (&empty, &empty)
    } else {
        (changes, artifacts)
    };
    let agent = s["info"]["mode"] == "agent" || s["kind"] == "agent";
    if agent && changes.len() > MAX_FILES {
        return Err("결과 파일은 최대 20개입니다.".into());
    }
    validate_tree(changes)?;
    let mut total = 0usize;
    let limit = if agent {
        MAX_BYTES
    } else if artifact_limit(s) == DECK_LIMIT {
        // Keep the small edit manifest separate from the preserved binary.
        if artifacts.len() > 1 || artifacts.values().any(|v| v.len() > DECK_LIMIT) {
            return Err("PPTX size limit".into());
        }
        DECK_LIMIT + MAX_BYTES
    } else {
        artifact_limit(s)
    };
    for (key, bytes) in changes.iter().chain(artifacts.iter()) {
        total = total.saturating_add(bytes.len());
        if total > limit {
            return Err("결과물 크기 한도를 초과했습니다.".into());
        }
        if SECRET.is_match(bytes) {
            return Err("결과 파일에 민감정보가 포함됐습니다.".into());
        }
        if key.len() > 180 {
            return Err("결과 파일 경로를 확인하세요.".into());
        }
    }
    for (key, bytes) in changes {
        if !(if agent {
            allowed_agent(key, s)
        } else {
            output_path(key, false)
        }) {
            return Err(format!("결과 파일 경로를 확인하세요: {}", clean(key, 180)));
        }
        if !agent && (std::str::from_utf8(bytes).is_err() || bytes.contains(&0)) {
            return Err(format!("{key}: UTF-8 텍스트 파일이 필요합니다."));
        }
    }
    let allow_image_bleed = s["kind"] == "document" && !s["slide_source"].is_null();
    for (key, bytes) in artifacts {
        if key == "app-debug.apk"
            && s["kind"] == "run"
            && s["info"]["android_sha"] == sha(bytes)
            && bytes.starts_with(b"PK\x03\x04")
        {
            continue;
        }
        if !artifact_path(key) {
            return Err(format!("잘못된 문서 결과 경로: {}", clean(key, 180)));
        }
        inspect::validate_artifact(key, bytes, allow_image_bleed)
            .map_err(|err| format!("{key}: {err}"))?;
    }

    s["info"]["changes"] = json!(hashes(changes));
    if !artifacts.is_empty() || s["info"]["mode"] == "document" || s["kind"] == "document" {
        if !artifacts.contains_key("app-debug.apk") {
            s["info"]["mode"] = json!("document");
        }
        s["info"]["artifacts"] = json!(hashes(artifacts));
    } else {
        remove(&mut s["info"], "artifacts");
    }
    if !agent {
        let mut bases = BTreeMap::new();
        for name in changes.keys() {
            if let Some(old) = s["original"][name].as_str() {
                bases.insert(name, sha(old.as_bytes()));
            } else if let Some(old) = s["info"]["base_digests"][name].as_str() {
                if old.len() == 64
                    && old
                        .bytes()
                        .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
                {
                    bases.insert(name, old.to_owned());
                }
            }
        }
        s["info"]["base_digests"] = json!(bases);
        s["info"]["file_history"] = json!(file_history(s));
    }
    let result_name = if partial {
        let status = s["info"]["status"]
            .as_str()
            .filter(|v| {
                !v.is_empty()
                    && v.len() < 40
                    && v.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
            })
            .unwrap_or("running");
        let nonce = sha(json!([s["info"], summary]).to_string().as_bytes());
        format!("{run_id}-{status}-{}", &nonce[..4])
    } else {
        run_id.clone()
    };
    let dest = result_path(base, &result_name)?;
    if !dest.is_absolute() || dest.file_name() != Some(OsStr::new(&result_name)) {
        return Err("결과 경로 오류".into());
    }
    let parent = dest.parent().ok_or("결과 경로 오류")?;
    let root = output_root(&dest);
    if let Some(root) = root {
        fs::dir(root, false).map_err(|e| format!("LidRelay-Results folder: {e}"))?;
    }
    fs::dir(parent, true).map_err(|e| format!("프로젝트 폴더 경로를 확인하세요: {e}"))?;

    let report = if agent {
        clean(summary, 60_000)
    } else {
        report(s, summary, changes, artifacts)
    };
    let tests = s["verification_log"].as_str().map(|v| clean(v, 256_000));
    // Publish the manifest last within a private staging directory, then expose everything at once.
    let stage = fs::Stage::new(parent, ".publishing-").map_err(write_error)?;
    for (name, bytes) in changes {
        fs::write(&stage.root, &Path::new("changes").join(name), bytes).map_err(write_error)?;
    }
    for (name, bytes) in artifacts {
        fs::write(&stage.root, Path::new(name), bytes).map_err(write_error)?;
    }
    fs::write(&stage.root, Path::new("report.md"), report.as_bytes()).map_err(write_error)?;
    if let Some(log) = &tests {
        fs::write(&stage.root, Path::new("tests.txt"), log.as_bytes()).map_err(write_error)?;
    }
    let manifest = serde_json::to_string_pretty(&s["info"]).map_err(|e| e.to_string())? + "\n";
    if SECRET.is_match(manifest.as_bytes()) {
        return Err("결과 기록에 민감정보가 포함됐습니다.".into());
    }
    fs::write(&stage.root, Path::new("run.json"), manifest.as_bytes()).map_err(write_error)?;

    if artifacts.contains_key("app-debug.apk") {
        // Bind every byte before the atomic rename. A retry can adopt this exact
        // signed APK without generating another disposable signing key.
        let mut intent = s.clone();
        intent["finished"] = json!(false);
        intent["approved"] = json!(false);
        intent["info"]["status"] = json!("running");
        intent["info"]["approved"] = json!(false);
        intent["info"]["phase"] = json!("결과 저장");
        for key in [
            "delivery",
            "final_action",
            "final_answer",
            "stop_reason",
            "artifacts",
            "finished_utc",
        ] {
            remove(&mut intent["info"], key);
        }
        intent["pipeline_publication"] = json!({"apk_manifest":sha(manifest.as_bytes()),"apk_report":sha(report.as_bytes()),"apk_tests":tests.as_ref().map(|t|sha(t.as_bytes())), "accepted":s["approved"]});
        save(base, &intent)?;
    }
    if let Err(error) = stage.commit(OsStr::new(&result_name)) {
        if error.kind() != std::io::ErrorKind::AlreadyExists {
            return Err(write_error(error));
        }
        let saved = existing(
            &dest,
            &s["info"],
            report.as_bytes(),
            tests.as_deref(),
            changes,
            artifacts,
        )
        .ok_or("결과가 이미 있습니다. 기존 결과의 내용이 다릅니다.")?;
        s["info"] = saved;
    }
    if !partial && s["info"]["status"] == "verified" {
        if let Some(root) = root {
            let rel = dest.strip_prefix(root).map_err(|_| "결과 경로 오류")?;
            let index = format!(
                "Latest verified run: {run_id}\nOpen {}/report.md\n",
                rel.display()
            );
            let stage = fs::Stage::new(root, ".latest-").map_err(write_error)?;
            fs::write(&stage.root, Path::new("index"), index.as_bytes()).map_err(write_error)?;
            let root_dir = fs::dir(root, false).map_err(write_error)?;
            stage
                .replace_file(
                    OsStr::new("index"),
                    &root_dir,
                    OsStr::new("LATEST-lidrelay.txt"),
                )
                .map_err(write_error)?;
        }
    }
    Ok(())
}

// A commit can outlive the process that was about to checkpoint it. The intent
// checkpoint binds the only manifest and bytes that a resume can adopt.
pub(super) fn recover_commit(base: &Path, s: &Value) -> Result<Option<Value>> {
    let id = id(s)?;
    let dest = result_path(base, id)?;
    if !dest.is_absolute() || dest.file_name() != Some(OsStr::new(id)) {
        return Err("결과 경로 오류".into());
    }
    let root = match fs::dir(&dest, false) {
        Ok(root) => root,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(write_error(e)),
    };
    let pending = &s["output_commit"];
    let bytes = fs::read(&root, Path::new("run.json"), 8 * 1024 * 1024).map_err(write_error)?;
    let recorded: Value = serde_json::from_slice(&bytes).map_err(|_| "잘못된 결과 기록")?;
    let report = fs::read(&root, Path::new("report.md"), 256_000).map_err(write_error)?;
    if SECRET.is_match(&bytes)
        || recorded["run_id"] != id
        || recorded["mode"] != "agent"
        || recorded["status"] != pending["status"]
        || recorded["changes"] != pending["changes"]
        || recorded["delivery"] != "files"
        || pending["report_sha"] != sha(&report)
        || recorded["agent_summary"]
            .as_str()
            .is_none_or(|text| clean(text, 60_000).as_bytes() != report)
    {
        return Err("게시된 결과가 저장된 작업과 다릅니다.".into());
    }
    let changes = recorded["changes"]
        .as_object()
        .filter(|map| !map.is_empty() && map.len() <= MAX_FILES)
        .ok_or("잘못된 결과 파일 기록")?;
    let mut left = MAX_BYTES;
    for (name, digest) in changes {
        if !allowed_agent(name, s) {
            return Err("잘못된 결과 경로".into());
        }
        let bytes = fs::read(&root, &Path::new("changes").join(name), left).map_err(write_error)?;
        if *digest != sha(&bytes) {
            return Err("게시된 파일이 변경됐습니다.".into());
        }
        left -= bytes.len();
    }
    Ok(Some(recorded))
}

fn write_error(e: std::io::Error) -> String {
    format!("결과 게시 실패: {e}")
}

fn existing(
    dest: &Path,
    expected: &Value,
    report: &[u8],
    tests: Option<&str>,
    changes: &Files,
    artifacts: &Files,
) -> Option<Value> {
    let root = fs::dir(dest, false).ok()?;
    let bytes = fs::read(&root, Path::new("run.json"), 8 * 1024 * 1024).ok()?;
    let saved: Value = serde_json::from_slice(&bytes).ok()?;
    let mut comparable = saved.clone();
    let mut expected = expected.clone();
    remove(&mut comparable, "finished_utc");
    remove(&mut expected, "finished_utc");
    if comparable != expected {
        return None;
    }
    let equal = |path: &Path, bytes: &[u8]| {
        fs::read(&root, path, bytes.len()).is_ok_and(|old| old == bytes)
    };
    if !equal(Path::new("report.md"), report)
        || tests.is_some_and(|tests| !equal(Path::new("tests.txt"), tests.as_bytes()))
        || changes
            .iter()
            .any(|(k, v)| !equal(&Path::new("changes").join(k), v))
        || artifacts.iter().any(|(k, v)| !equal(Path::new(k), v))
    {
        return None;
    }
    Some(saved)
}

fn file_history(s: &Value) -> BTreeMap<String, Vec<Value>> {
    let mut index: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    for h in rows(&s["history"]) {
        for name in strings(&h["changed_paths"]).filter(|p| output_path(p, false)) {
            index.entry(name.into()).or_default().push(json!({
                "cycle":h["cycle"].as_u64().unwrap_or(1),"provider":h["actual"],"stage":h["stage"]
            }));
        }
    }
    index
}

fn field<'a>(v: &'a Value, key: &str, default: &'a str) -> &'a str {
    v[key].as_str().unwrap_or(default)
}

fn report(s: &mut Value, summary: &str, changes: &Files, artifacts: &Files) -> String {
    use std::fmt::Write as _;
    let formats = s["document_formats"].clone();
    let history = s["history"].clone();
    let finished = s["finished"] != false;
    let info = &mut s["info"];
    let document = info["mode"] == "document";
    let mut report = format!(
        "# {} · {}\n\nStatus: {}\n\nModel profile: {}\n\nTests: {}\n\n",
        if document {
            "Document"
        } else {
            "Development run"
        },
        field(info, "run_id", ""),
        field(info, "status", ""),
        field(info, "model_profile", ""),
        field(info, "verification", "not run")
    );
    if document {
        let _ = writeln!(
            report,
            "Formats: {}\n",
            strings(&formats).collect::<Vec<_>>().join(", ")
        );
    } else {
        let _ = writeln!(
            report,
            "Base: {}\n",
            field(info, "base_commit", "synthetic fixture")
        );
    }
    if let Some(cycle) = info["cycle"].as_u64() {
        let _ = writeln!(
            report,
            "Cycles: {cycle}/{}\n",
            info["max_cycles"].as_u64().unwrap_or(cycle)
        );
    }
    for entry in rows(&info["cycles"]) {
        let _ = writeln!(
            report,
            "### {}차 · {}\n\n{}\n",
            entry["cycle"],
            field(entry, "outcome", ""),
            field(entry, "verification", "")
        );
        for fix in strings(&entry["fixes"]) {
            let _ = writeln!(report, "- {fix}");
        }
    }
    if !summary.trim().is_empty() {
        let _ = writeln!(
            report,
            "\n{}\n",
            crate::bounded_answer(clean(summary, crate::ANSWER_LIMIT + 1))
        );
    }
    report.push_str("\n## Stages\n\n");
    for stage in rows(&info["stages"]) {
        let _ = writeln!(
            report,
            "- [{}] {} (assigned {}): {} / {} / {} / {}",
            stage["cycle"].as_u64().unwrap_or(1),
            field(stage, "stage", ""),
            field(stage, "requested", ""),
            field(stage, "provider_attempted", ""),
            field(stage, "model_requested", "not recorded"),
            field(stage, "effort", "not recorded"),
            field(stage, "status", "")
        );
        for key in ["summary", "error"] {
            if let Some(text) = stage[key].as_str() {
                let _ = writeln!(report, "  {}", text.replace('\n', "\n  "));
            }
        }
        for retry in rows(&stage["retries"]) {
            let _ = writeln!(
                report,
                "  - Retry: {}, {}s",
                field(retry, "reason", ""),
                retry["delay_seconds"]
            );
        }
    }
    if !info["references"].is_null() {
        let refs = &info["references"];
        let _ = writeln!(
            report,
            "\n## Reference delivery\n\nIDs: {}. Exclusions/partial items: {}.",
            strings(&refs["ids"]).collect::<Vec<_>>().join(", "),
            refs["omitted"]
        );
        for stage in rows(&info["stages"])
            .iter()
            .filter(|r| !r["reference_input"].is_null())
        {
            let _ = writeln!(
                report,
                "- {} ({}): {} · visuals: {}",
                field(stage, "provider_attempted", ""),
                field(stage, "status", ""),
                field(stage, "reference_input", ""),
                strings(&stage["visual_input"])
                    .collect::<Vec<_>>()
                    .join(", ")
            );
        }
        for v in rows(&refs["visuals"]) {
            let _ = writeln!(
                report,
                "- {}: {}",
                v[0].as_str().unwrap_or(""),
                v[1].as_str().unwrap_or("")
            );
        }
        if !rows(&refs["visuals"]).is_empty()
            && !rows(&info["stages"])
                .iter()
                .any(|r| r["status"] == "ok" && !rows(&r["visual_input"]).is_empty())
        {
            report.push_str("\nWARNING: No successful visual input. Human review required.\n");
            info["visual_warning"] = json!("no successful visual input");
        } else {
            remove(info, "visual_warning");
        }
    }
    if let Some(note) = info["review_note"].as_str() {
        let _ = writeln!(report, "\nReview: {note}");
    }
    if info["independent_review"] == false {
        report.push_str(
            "\nIndependent approval of the final candidate is missing; human review is needed.\n",
        );
    }
    if !rows(&history).is_empty() {
        report.push_str("\n## Decisions and next steps\n\n");
    }
    for item in rows(&history) {
        let _ = writeln!(
            report,
            "- {}: {}",
            field(item, "stage", ""),
            field(item, "actual", "")
        );
        for (key, label) in [
            ("decisions", "Decision"),
            ("remaining", "Remaining"),
            ("checks_proposed_by_model", "Suggested check (not evidence)"),
        ] {
            for text in strings(&item[key]) {
                let _ = writeln!(report, "  - {label}: {text}");
            }
        }
    }
    if !finished {
        let _ = writeln!(
            report,
            "\nResume from saved checkpoint: lidrelay resume {}",
            field(info, "run_id", "")
        );
    }
    report.push_str("\n## Files\n\n");
    if changes.is_empty() {
        report.push_str("No candidate files published.\n");
    }
    for key in changes.keys() {
        let _ = writeln!(report, "- changes/{key}");
    }
    if !artifacts.is_empty() {
        report.push_str("\n## Documents\n\n");
    }
    for key in artifacts.keys() {
        let _ = writeln!(report, "- [{key}]({key})");
    }
    if let Some(error) = info["error"].as_str() {
        let _ = writeln!(report, "\nError: {error}");
    }
    clean(&report, 512_000)
}

pub(crate) fn recover_apk(base: &Path, s: &mut Value) -> Result<bool> {
    let pending = &s["pipeline_publication"];
    if !pending["apk_manifest"].is_string() {
        return Ok(false);
    }
    let dest = result_path(base, id(s)?)?;
    let root = match fs::dir(&dest, false) {
        Ok(r) => r,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(write_error(e)),
    };
    let read = |name: &str, limit, expected: &Value| -> Result<Vec<u8>> {
        let data = fs::read(&root, Path::new(name), limit).map_err(write_error)?;
        if expected != &sha(&data) {
            return Err("저장된 빌드 결과가 변경됐습니다.".into());
        }
        Ok(data)
    };
    let info: Value = serde_json::from_slice(&read("run.json", 8 << 20, &pending["apk_manifest"])?)
        .map_err(|e| e.to_string())?;
    if info["run_id"] != id(s)? {
        return Err("빌드 기록 불일치".into());
    }
    read("report.md", 8 << 20, &pending["apk_report"])?;
    if pending["apk_tests"].is_string() {
        read("tests.txt", 2 << 20, &pending["apk_tests"])?;
    }
    read(
        "app-debug.apk",
        32 << 20,
        &info["artifacts"]["app-debug.apk"],
    )?;
    for (name, digest) in info["changes"].as_object().ok_or("빌드 파일 기록 오류")? {
        read(&format!("changes/{name}"), MAX_BYTES, digest)?;
    }
    s["info"] = info;
    s["approved"] = s["info"]["approved"].clone();
    s["finished"] = json!(true);
    remove(s, "pipeline_publication");
    save(base, s)?;
    Ok(true)
}
