use super::*;
use std::{collections::BTreeSet, sync::LazyLock};

pub(super) const FORMATS: [&str; 6] = ["pdf", "docx", "pptx", "xlsx", "md", "txt"];

pub(super) fn validate_options(s: &Value) -> Result<()> {
    if s["kind"] != "document" {
        return Ok(());
    }
    let list = list(&s["document_formats"]);
    if list.is_empty()
        || list.iter().any(|x| !FORMATS.contains(&str_at(x)))
        || list
            .iter()
            .filter_map(Value::as_str)
            .collect::<BTreeSet<_>>()
            .len()
            != list.len()
        || (!s["slide_source"].is_null()
            && (list != [json!("pptx")]
                || !matches_regex(r"\A[a-f0-9]{64}\z", str_at(&s["slide_source"]))
                || !s["slide_runs"].is_object()))
    {
        return Err("Invalid document formats or PPTX source".into());
    }
    Ok(())
}

pub(super) fn prompt(s: &Value, ix: usize, data: &mut Value, format: &str) -> String {
    remove(data, "base_commit");
    if !s["slide_source"].is_null() {
        data["source_runs"] = if yes(&s["indexed_refs"])
            && s["slide_runs"].as_object().is_some_and(Map::is_empty)
        {
            let reference = s["slide_ref"].as_str().unwrap_or("R1");
            json!(format!("Read @{reference} with inspect. Each line contains [exact run ID, text]. Only edit inspected IDs."))
        } else {
            s["slide_runs"].clone()
        };
        let format = if ix < 2 {
            r#"Return JSON only {"summary":"reply to the user","decisions":[],"remaining":[],"checks":[],"files":{"document.json":{"edits":{"ID":"replacement text"}}}}. Supply the complete cumulative map of changed runs only, or files:{} if unchanged."#
        } else {
            format
        };
        return format!("Work only on existing PowerPoint text. Read adjacent source_runs in order. Preserve meaning, language, numbers, citations, names, order, paragraph boundaries, and leading and trailing spaces. Avoid length increases. Do not add lines, markup or edits to unrelated runs. Formatting is handled locally. {format}");
    }
    data["formats"] = s["document_formats"].clone();
    if let Some(raw) = s["files"]["document.json"].as_str() {
        if let Ok(doc) = serde_json::from_str::<Value>(raw) {
            data["editorial_checks"] = crate::production::inspect_document(&doc);
        }
    }
    let format = if ix < 2 {
        r#"Return JSON only {"summary":"reply to the user","decisions":[],"remaining":[],"checks":[],"files":{"document.json":{"title":"..."}}}. Replace the title example with the complete document object. Return files:{} if no further changes are needed. The user reads summary beside the file. Say there what was made, and answer everything that the request asks to be told, such as key results, reasons or excluded items, even if the file has it too. Keep the rest short."#
    } else {
        format
    };
    let deck = if list(&s["document_formats"]).contains(&json!("pptx")) {
        r#"PPTX: choose one theme at the top level (forest, ink, amber, marine or plum) to match the brief. slides:[{"title":"...","layout":"...","bullets":["..."],"notes":"...","source":"..."}]. Count the cover. Use a short title (≤40 characters), 1–5 unnumbered lines ≤60 characters each. Design the visible slide to stand alone. Give each non-reserved slide a short contextual kicker (field kicker, ≤24 characters, no page numbers). Do not repeat it in title. For illustrated case or scene analysis use layout:"case", visual, caption (≤62 characters, explain the pivotal event using verified source material, not a literal description of a still; distinguish illustrative photos), and exactly three bullets with complete, distinct arguments (each 32–60 Korean characters when possible): explain the causal mechanism, compare to the user's specific problem, then propose a testable action. Optional labels: three parallel short subheads (≤16 characters) for these bullets. Do not invent a scene, observation or attribution. For a matrix use optional focus:[row,column] (one-based including headers) for a key cell. For comparisons give concrete mechanisms, thresholds or examples under each heading and add a concise concluding takeaway field (≤55 characters) for the decision. For multiple illustrated cases, the renderer alternates the photo side unless you set image_side:"left" or "right". Use genuine variation based on role. In a reflective or argumentative talk orient the audience before examples: what happened, why select this case, what makes the comparison useful and where does the analogy break down? Make user-supplied positions explicit in the user's own voice and distinguish them from facts and proposals. Avoid repeated passive headings and internal source labels. A caption should tell a pivotal moment, with illustration provenance in credits rather than repetitive stock disclaimers. Distinguish an illustrative scene from a verified event. No unsupported claims about images. Use substantive sentences rather than repeating the heading. No editorial directions, question numbers or placeholders on visible slides. For a user-reserved slide set layout:"reserved" with a title and bullets:[] only. Keep one idea per slide. Put extra context in optional speaker notes (≤4000 chars) and short verifiable source credits in source (≤80 chars). Avoid duplicating headlines, automatic numbering and filler.
Choose a visual argument, not a default business theme. For narrative material open on the strongest meaningful photo with an incisive, short title. Use short parallel labels for scene analysis, then switch to a concrete comparison, decision and consequence. Keep a distinctive voice and intentional visual rhythm. Resolve ambiguous technical abbreviations in every individual visual label. Put the actual source URL in notes when supplied. Keep the mechanism linking a cause to its consequence visible. Pair each visual with an interpretation that adds information. Design recurring scenes as a sequence with a change of scale or emphasis where the evidence changes. Compose by purpose: first slide is a cover with minimal metadata. For identification required in the upper right, put the exact verified name and affiliation in byline (≤40 characters). Never duplicate byline in bullets. Keep internal reference IDs in notes, use human-readable credits on screen. Use editorial for a short lead plus supporting evidence, steps only for ordered processes, compare for two sides (exactly four lines: left heading, left explanation, right heading, right explanation), body for one claim or a list. Use a native table via table:[["Axis","A","B"],["X","...","..."],["Y","...","..."]] plus short interpretation for a matrix or data comparison (2–5 rows and 2–4 columns including headers, ≤18 chars/cell, no visual on the same slide). When photographs are requested, use distinct relevant inspected images on the cover and across cases, with short credits and exact source URLs in notes if available. Never treat an illustrative still as evidence of an event it does not depict. Include substantive, ready-to-present notes. Use each scene to develop the argument rather than retell the plot. Avoid scaffolding, coaching instructions and placeholders in the final content. Keep slides reserved by the user editable and free of invented opinions. For case studies, connect a specific observed detail to a consequence and a decision. Keep repeated cases aligned. Carry the opening question into the conclusion: explain what changed, what to do and how to tell if it worked. Preserve the user's own conclusions and any slides explicitly reserved for them. Do not fabricate personal reactions. During revision retain stronger existing material unless a specific correction or requested change justifies replacement. Never substitute invented image IDs or describe a requested image as embedded when absent. Check evidence, missing assets, layout choice, consistency and unresolved placeholders during review."#
    } else {
        ""
    };
    let role = [
        "Write a complete first draft.",
        "Edit the candidate for standalone readability. Act on the supplied editorial checks. Bring supporting evidence from speaker notes into the visible body. Rewrite tautologies, preserve factual details and respect all reserved work. Use the case structure for analytical photo sequences.",
        "Review the exact candidate without edits.",
        "Decide whether the deliverable meets the request. Consider the renderer result.",
    ][ix];
    format!(
        r##"{role} Use the user's language. Deliver the actual content. Respect lengths and exact slide counts. Do not invent sources. Preserve accepted work on revisions. Use plain text with no markup and no filenames except document.json.
One object contains title, optional subtitle, theme (marine, ink, amber, forest or plum) and, directly beside title, the arrays for the requested formats. Choose one palette for the audience and keep it consistent across related files. Use headings that summarize the result. Place evidence next to the argument and supply units and column labels for data.
pdf/docx/md/txt use sections:[{{"heading":"...","paragraphs":["..."],"bullets":["..."],"table":[["header"],["value"]]}}]. For a section with a visual include a concise caption giving its implication and source. Each section needs content; tables are rectangular and at most six columns.
{deck}
xlsx uses sheets:[{{"name":"...","rows":[["column","amount"],["item",100],["total","=SUM(B2:B2)"]]}}]. Use up to 30 columns. Prefer live formulas for totals, ratios and changes. Formulas may use cell references, ranges, other sheets ('Sheet name'!B2), + - * / ^ & %, comparisons and SUM, AVERAGE, MIN, MAX, COUNT, COUNTA, MEDIAN, ROUND, ABS, INT, SQRT, IF, IFERROR, AND, OR, NOT, SUMIF, COUNTIF, AVERAGEIF, SUMIFS, COUNTIFS and AVERAGEIFS. SUMIF tests one condition only: when rows such as cancelled or duplicate entries are excluded, test their status as well with SUMIFS. The runner calculates them and rejects circular references, division by zero and text in arithmetic. Start every formula with = and nothing before it. A leading apostrophe turns it into text that is never calculated, so use one only when the request asks to show the formula itself. Optional formats:{{"C":"0.0%"}} sets the number format per column: 0, 0.0, 0.00, #,##0, #,##0.0, #,##0.00, 0%, 0.0%, 0.00%, "₩"#,##0, "$"#,##0.00, yyyy-mm-dd or @. No external links.
For PDF/DOCX sections, PPTX slides and XLSX sheets supply an optional visual when useful and always include requested visuals. Use a verified image {{"kind":"image","id":"V1"}}, bar/line chart {{"kind":"bar","title":"...","labels":["A","B"],"values":[3,7]}}, flow {{"kind":"flow","title":"...","labels":["first","next"]}}, timing diagram {{"kind":"timing","title":"Cycles","labels":["load","use"],"rows":[["IF","EX"],["","IF"]]}}, paths with 2–4 nodes per row, or bit fields {{"kind":"fields","title":"Address","labels":["Tag","Set","Byte"],"widths":[22,6,4]}}. Use only supplied IDs, never paths. Use real values, units and short labels. Use specific, clear sentences even with visuals. If the editorial checks flag a weakness, address it on the actual slide, section or sheet when warranted. Keep supporting detail in notes. Do not rely on notes for key evidence.
{format}"##
    )
}

// Targeted repairs keep unrelated, previously checked material intact.
// This is a bounded data transformation. It never accepts a path or code.
pub(super) fn revision(s: &Value, answer: &Value) -> Result<Files> {
    let Some(patch) = answer.get("repair") else {
        return writes(answer);
    };
    if !s["slide_source"].is_null()
        || !answer["files"].as_object().is_some_and(Map::is_empty)
        || patch["base"] != digest_json(&s["files"])
    {
        return Err("Stale or ambiguous document revision".into());
    }
    let mut doc: Value = serde_json::from_str(
        s["files"]["document.json"]
            .as_str()
            .ok_or("Missing base document")?,
    )
    .map_err(|_| "Invalid base document")?;
    let items = list(&patch["items"]);
    if !(1..=80).contains(&items.len()) {
        return Err("Invalid repair count".into());
    }
    let mut seen = BTreeSet::new();
    for row in items {
        let group = str_at(&row["group"]);
        let fields: &[&str] = match group {
            "slides" => &[
                "image_side",
                "takeaway",
                "byline",
                "kicker",
                "labels",
                "caption",
                "focus",
                "title",
                "bullets",
                "layout",
                "table",
                "notes",
                "source",
                "visual",
            ],
            "sections" => &[
                "heading",
                "paragraphs",
                "bullets",
                "table",
                "visual",
                "caption",
            ],
            "sheets" => &["name", "rows", "visual", "formats"],
            _ => return Err("Unknown repair group".into()),
        };
        let number = row["number"]
            .as_u64()
            .and_then(|n| n.checked_sub(1))
            .and_then(|n| usize::try_from(n).ok())
            .ok_or("Invalid item number")?;
        if !seen.insert((group, number)) {
            return Err("Duplicate document repair".into());
        }
        let current = doc[group]
            .get_mut(number)
            .and_then(Value::as_object_mut)
            .ok_or("No such document item")?;
        let edits = row["set"]
            .as_object()
            .filter(|e| !e.is_empty())
            .ok_or("No changes")?;
        for (key, value) in edits {
            if !fields.contains(&key.as_str()) {
                return Err("Unknown repair field".into());
            }
            if value.is_null() {
                current.remove(key);
            } else {
                current.insert(key.clone(), value.clone());
            }
        }
    }
    writes(&json!({"files":{"document.json":doc}}))
}

pub(super) fn writes(answer: &Value) -> Result<Files> {
    let files = answer["files"]
        .as_object()
        .ok_or("files must be an object")?;
    if files.is_empty() {
        return Ok(Files::new());
    }
    if files.len() != 1 || !files.contains_key("document.json") {
        return Err("Use document.json only".into());
    }
    let raw = &files["document.json"];
    let value: Value = if let Some(raw) = raw.as_str() {
        serde_json::from_str(raw).map_err(|_| "Invalid document JSON")?
    } else {
        raw.clone()
    };
    if !value.is_object() {
        return Err("Expected a document object".into());
    }
    let value = flat(value);
    validate_content(&value)?;
    Ok(BTreeMap::from([(
        "document.json".into(),
        value.to_string(),
    )]))
}

/// Some models put the content of a format below its name, as in {"xlsx":{"sheets":[]}}.
fn flat(mut doc: Value) -> Value {
    for format in FORMATS {
        let Some(inner) = doc[format].as_object().cloned() else {
            continue;
        };
        if inner.is_empty()
            || !inner.iter().all(|(key, v)| {
                matches!(key.as_str(), "sheets" | "sections" | "slides")
                    && v.is_array()
                    && doc[key].is_null()
            })
        {
            continue;
        }
        remove(&mut doc, format);
        for (key, v) in inner {
            doc[key.as_str()] = v;
        }
    }
    doc
}

fn validate_content(v: &Value) -> Result<()> {
    match v {
        Value::String(s) if !valid_text(s) => Err("Invalid document text".into()),
        Value::Object(rows) => {
            for (k, v) in rows {
                if !valid_text(k) {
                    return Err("Invalid document key".into());
                }
                validate_content(v)?;
            }
            Ok(())
        }
        Value::Array(items) => items.iter().try_for_each(validate_content),
        _ => Ok(()),
    }
}

fn image(job: &Path, row: &Value, remaining: u64) -> Result<(PathBuf, Vec<u8>)> {
    let id = str_at(&row["id"]);
    if !matches_regex(r"\AV[1-9][0-9]*\z", id) {
        return Err("Invalid visual ID".into());
    }
    let p = job.join("refs").join(format!("{id}.jpg"));
    if !checked_path(&p) {
        return Err("Invalid reference path".into());
    }
    let data = read_file(&p, remaining)?;
    if !data.starts_with(&[255, 216]) || digest(&data) != str_at(&row["sha256"]) {
        return Err("Visual reference changed".into());
    }
    Ok((p, data))
}
pub(super) fn reference_images(job: &Path, manifest: &Value) -> Result<Vec<String>> {
    let mut remaining = 32 * 1024 * 1024;
    let mut paths = Vec::new();
    for row in list(&manifest["images"]).iter().take(48) {
        let (p, data) = image(job, row, remaining)?;
        remaining -= data.len() as u64;
        paths.push(p.to_str().ok_or("Invalid visual path")?.into());
    }
    Ok(paths)
}

fn stage_visuals(job: &Path, dir: &Path, s: &Value, doc: &Value) -> Result<()> {
    let mut ids = BTreeSet::new();
    for ext in list(&s["document_formats"]) {
        let key = match str_at(ext) {
            "pdf" | "docx" => "sections",
            "pptx" => "slides",
            "xlsx" => "sheets",
            _ => continue,
        };
        for v in list(&doc[key]).iter().map(|item| &item["visual"]) {
            if v["kind"] == "image" {
                ids.insert(v["id"].as_str().ok_or("Invalid visual ID")?);
            }
        }
    }
    if ids.is_empty() {
        return Ok(());
    }
    if ids.len() > 80 {
        return Err("Too many visual references".into());
    }
    let manifest = workspace::manifest(s, job)?;
    let mut remaining = 32 * 1024 * 1024;
    for id in ids {
        let row = list(&manifest["images"])
            .iter()
            .find(|row| row["id"] == id)
            .ok_or("Unknown visual ID")?;
        let (p, data) = image(job, row, remaining)?;
        remaining -= data.len() as u64;
        write_new(&dir.join(p.file_name().unwrap()), &data)?;
    }
    Ok(())
}

// Isolated display-only render. Never publish or modify the worker checkpoint.
pub(crate) fn slide_preview(base: &Path, job: &Path, s: &Value, doc: &Value) -> Result<String> {
    let formats = list(&s["document_formats"]);
    let has = |ext: &str| formats.contains(&json!(ext));
    let (format, view) = if doc["sections"].is_array() && (has("pdf") || has("docx")) {
        ("pdf", "live-page")
    } else if doc["sheets"].is_array() && has("xlsx") {
        ("xlsx", "live-grid")
    } else if doc["slides"].is_array() && s["slide_source"].is_null() && has("pptx") {
        ("pptx", "live-slide")
    } else {
        return Err("Unsupported preview".into());
    };
    validate_content(doc)?;
    let dir = temp_dir(job, "liveppt")?;
    let result = (|| {
        stage_visuals(job, &dir, s, doc)?;
        write_new(
            &dir.join("input.json"),
            &serde_json::to_vec(doc).map_err(|_| "invalid preview")?,
        )?;
        for (script, arg, tag) in [
            ("doc-render.py", format, "slides"),
            ("layout_check.py", view, "sample"),
        ] {
            let mut cmd = process::python(base, "doc-runtime", script)?;
            cmd.arg(arg);
            if process::capture(cmd, &dir, tag, 8, || crate::check(base, s))?.code != Some(0) {
                return Err("no preview".into());
            }
        }
        let data = read_file(&dir.join("slide.b64"), 320000)?;
        String::from_utf8(data).map_err(|_| "invalid preview".into())
    })();
    let _ = fs::remove_dir_all(&dir);
    result
}

/// The exact number of slides that the user asked for. A slide position, a range, an
/// approximate number or the size of an attachment is not a requirement.
fn slide_count(task: &str) -> Option<usize> {
    let re = |p: &str| regex::Regex::new(p).unwrap();
    let marker = "User revision request (apply to the supplied previous result):";
    let turn = task.rsplit(marker).next().unwrap_or(task);
    let earlier = turn.len() < task.len();
    let resized = re(
        r"(?i)([1-9][0-9]{0,2})\s*(?:장|매|페이지|슬라이드)(?:짜리)?(?:으로|로)\s*(?:줄|늘|압축|요약|정리|축소|확장|맞|만들|구성|작성|다시)",
    );
    let total = re(
        r"(?i)(?:pptx?|슬라이드|발표\s*자료|파워포인트)(?:를|는|로|총|분량|\s|의|[:：]){0,12}([1-9][0-9]{0,2})\s*(?:장|매|슬라이드|페이지)|([1-9][0-9]{0,2})\s*(?:장(?:짜리|의|으로|분량의)?\s*(?:pptx?|슬라이드|발표\s*자료)|[- ]?slides?\b)",
    );
    let position = re(
        r"(?i)\A(?:짜리)?\s*(?:째|번|에\b|에서|에는|에만|부터|까지|만\s|이내|이하|이상|내외|안팎|정도|미만|초과|쯤|[~–-]|의\s*(?:제목|내용|본문|표|그림|이미지|차트|그래프|글|텍스트|문구|배경|레이아웃|오타|디자인|색)|(?:을|를|은|는)?\s*[^.,\n]{0,12}(?:수정|고쳐|바꿔|교체|삭제|빼|오타|추가))",
    );
    let approximate = re(
        r"(?i)(?:약|대략|최대|최소|about|around|up to|at least|at most|under|over|[0-9]\s*[~–-])\s*\z",
    );
    let find = |text: &str| {
        if let Some(m) = resized.captures_iter(text).last() {
            return m[1].parse::<usize>().ok();
        }
        total
            .captures_iter(text)
            .filter_map(|c| {
                let number = c.get(1).or_else(|| c.get(2))?;
                let whole = c.get(0)?;
                let digit = |ch: Option<char>| ch.is_some_and(|ch| ch.is_ascii_digit());
                let exact = !digit(text[..number.start()].chars().last())
                    && !position.is_match(&text[whole.end()..])
                    && !approximate.is_match(&text[..number.start()]);
                exact
                    .then(|| number.as_str().parse::<usize>().ok())
                    .flatten()
            })
            .last()
    };
    let changed = re(
        r"(?i)추가|삭제|제거|빼\s*줘|빼고|늘려|줄여|합쳐|나눠|\b(?:add|remove|delete|insert|split|merge)\b",
    );
    let count = find(turn).or_else(|| {
        // An earlier total no longer holds once slides are added or removed.
        (earlier && !changed.is_match(turn))
            .then(|| find(&task[..task.len() - turn.len()]))
            .flatten()
    });
    count.filter(|n| *n < 100)
}

pub(super) fn verify(base: &Path, job: &Path, s: &mut Value) -> Result<()> {
    remove(s, "rendered");
    remove(s, "calculated");
    remove(&mut s["info"], "artifacts");
    let result = render(base, job, s);
    crate::check(base, s)?;
    match result {
        Ok((dir, raw_digest, artifacts, message, calculated)) => {
            if !list(&calculated).is_empty() {
                s["calculated"] = calculated;
            }
            s["rendered"] = json!({"dir": folder_name(&dir)?, "digest": raw_digest});
            s["info"]["artifacts"] = json!(artifacts);
            let names = requested_names(s);
            if !names.is_empty() {
                s["info"]["requested_names"] = json!(names);
            }
            s["info"]["verification"] = json!(message);
        }
        Err(e) => {
            s["info"]["verification"] = json!(format!(
                "failed: document rendering · {}",
                clean_note(&e, 320)
            ))
        }
    }
    Ok(())
}

type Rendered = (PathBuf, String, BTreeMap<String, String>, String, Value);
fn render(base: &Path, job: &Path, s: &Value) -> Result<Rendered> {
    validate_options(s)?;
    let raw = s["files"]["document.json"]
        .as_str()
        .ok_or("document.json missing")?;
    let doc: Value = serde_json::from_str(raw).map_err(|_| "Invalid document JSON")?;
    validate_content(&doc)?;
    let dir = temp_dir(job, "render")?;
    let mut cmd;
    if s["slide_source"].is_null() {
        stage_visuals(job, &dir, s, &doc)?;
        if list(&s["document_formats"]).contains(&json!("pptx")) {
            if let Some(n) = slide_count(str_at(&s["task"])) {
                if list(&doc["slides"]).len() != n {
                    return Err(format!("Expected {n} slides"));
                }
            }
        }
        cmd = process::python(base, "doc-runtime", "doc-render.py")?;
        cmd.args(list(&s["document_formats"]).iter().map(str_at));
    } else {
        let source = job.join("refs/original.pptx");
        if !checked_path(&source)
            || digest(&read_file(&source, 512 * 1024 * 1024)?) != str_at(&s["slide_source"])
        {
            return Err("원본이 변경되었습니다. 다시 제출하세요.".into());
        }
        cmd = process::python(base, "doc-runtime", "ppt-edit.py")?;
        cmd.arg("render")
            .arg(source)
            .arg(str_at(&s["slide_source"]));
    }
    write_new(&dir.join("input.json"), raw.as_bytes())?;
    let output = process::capture(cmd, &dir, "render", 120, || crate::check(base, s))?;
    if output.code != Some(0) {
        return Err(if output.timed_out {
            "renderer timed out".into()
        } else {
            output
                .err
                .lines()
                .last()
                .map(|x| clean_note(x, 300))
                .filter(|x| !x.is_empty())
                .unwrap_or_else(|| "renderer failed".into())
        });
    }
    let mut artifacts = BTreeMap::new();
    for ext in list(&s["document_formats"]).iter().map(str_at) {
        let name = format!("document.{ext}");
        let bytes = read_file(&dir.join(&name), crate::output::artifact_limit(s) as u64)?;
        if bytes.is_empty() {
            return Err("Empty rendered document".into());
        }
        artifacts.insert(name, digest(&bytes));
    }
    let detail = if s["slide_source"].is_null() {
        format!(
            "파일 생성 및 다시 열기 확인 · {} (사실 검증 제외)",
            artifacts.keys().cloned().collect::<Vec<_>>().join(", ")
        )
    } else {
        format!("PPTX · {}", clean_note(output.out.trim(), 300))
    };
    Ok((
        dir,
        digest(raw.as_bytes()),
        artifacts,
        format!("passed: {detail}"),
        calculated(&output.out),
    ))
}

/// The file names that the user chose for new documents, by format. A name that is only
/// mentioned, such as an input, does not count, and neither do two names for one format.
fn requested_names(s: &Value) -> BTreeMap<String, String> {
    static NAME: LazyLock<regex::Regex> = LazyLock::new(|| {
        let name = r"([\p{L}\p{N}_-][\p{L}\p{N}_.-]{0,50}?)\.(pdf|docx|pptx|xlsx|md|txt)";
        let make = "만들|만든|저장|작성|생성|출력|내보내|변환|제작|정리";
        regex::Regex::new(&format!(
            r#"(?i)(?:^|[\s"'`“‘(]){name}["'`”’)]*\s*(?:파일|문서)?\s*(?:으?로|[을를])\s*(?:\S+\s+){{0,2}}?(?:{make})|\b(?:as|to|into|named|called)\s+["'`“‘]?{name}\b"#
        ))
        .unwrap()
    });
    let text = s["turn_text"].as_str().unwrap_or(str_at(&s["task"]));
    let mut found: BTreeMap<String, Option<String>> = BTreeMap::new();
    for hit in NAME.captures_iter(text) {
        let (Some(stem), Some(ext)) = (hit.get(1).or(hit.get(3)), hit.get(2).or(hit.get(4))) else {
            continue;
        };
        let stem = Some(stem.as_str().to_string());
        found
            .entry(ext.as_str().to_lowercase())
            .and_modify(|old| {
                if *old != stem {
                    *old = None;
                }
            })
            .or_insert(stem);
    }
    found
        .into_iter()
        .filter_map(|(ext, stem)| Some((ext, stem?)))
        .collect()
}

/// The results of the formulas, as the renderer computed them.
fn calculated(out: &str) -> Value {
    out.lines()
        .find_map(|line| line.strip_prefix("calculated "))
        .and_then(|raw| serde_json::from_str(raw).ok())
        .unwrap_or_default()
}

pub(super) fn render_folder(s: &Value) -> Result<String> {
    saved_folder(&s["rendered"]["dir"])
        .filter(|name| matches_regex(r"\Arender-[a-f0-9]{16}\z", name))
        .ok_or_else(|| "Invalid render directory".into())
}

// Share the document allowlist and checkpoint validation with read-only previews.
pub(crate) fn working_folder(s: &Value, candidate: &Value) -> Result<String> {
    validate_options(s)?;
    let dir = render_folder(candidate)?;
    let raw = candidate["files"]["document.json"]
        .as_str()
        .ok_or("Invalid document snapshot")?;
    if digest(raw.as_bytes()) != str_at(&candidate["rendered"]["digest"]) {
        return Err("Invalid document snapshot".into());
    }
    Ok(dir)
}

pub(super) fn outputs(job: &Path, s: &Value) -> Result<BTreeMap<String, Vec<u8>>> {
    let mut artifacts = BTreeMap::new();
    if s["kind"] != "document"
        || s["rendered"].is_null()
        || !str_at(&s["info"]["verification"]).starts_with("passed:")
    {
        return Ok(artifacts);
    }
    let dir = working_folder(s, s)?;
    for ext in list(&s["document_formats"]).iter().map(str_at) {
        let name = format!("document.{ext}");
        let path = job.join(&dir).join(&name);
        if !checked_path(&path) {
            return Err("Invalid output path".into());
        }
        let data = read_file(&path, crate::output::artifact_limit(s) as u64)?;
        if digest(&data) != str_at(&s["info"]["artifacts"][&name]) {
            return Err("Output changed".into());
        }
        artifacts.insert(name, data);
    }
    Ok(artifacts)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_chosen_file_name_is_found_and_a_mentioned_one_is_not() {
        let names = |text: &str| json!(requested_names(&json!({"turn_text":text})));
        assert_eq!(
            names(
                "취소를 뺀 매출을 수식이 살아 있는 엑셀 sales.xlsx로 만들고, 제외한 주문을 알려줘."
            ),
            json!({"xlsx":"sales"})
        );
        assert_eq!(
            names("Save it as report-2.docx and report-2.pdf로 저장해줘"),
            json!({"docx":"report-2","pdf":"report-2"})
        );
        for text in [
            "sales.xlsx 요약해서 발표 자료 만들어줘",
            "엑셀로 만들어줘",
            "a.xlsx로 저장하고 b.xlsx로 저장해줘",
            "../x/.xlsx로 만들어줘",
        ] {
            assert_eq!(names(text), json!({}), "{text}");
        }
    }
    #[test]
    fn preview_stops_at_the_changed_slide_and_checks_base() {
        let files = json!({"document.json":json!({"slides":[{"title":"before"},{"title":"two"}]}).to_string()});
        let mut answer = json!({"files":{},"repair":{"base":digest_json(&files),"items":[{"group":"slides","number":1,"set":{"title":"after"}}]}});
        let preview = super::super::patched_slide(&files, &answer).unwrap();
        assert_eq!(preview["slides"], json!([{"title":"after"}]));
        assert!(files["document.json"].as_str().unwrap().contains("before"));
        answer["repair"]["base"] = "old".into();
        assert!(super::super::patched_slide(&files, &answer).is_none());
    }

    #[test]
    fn scoped_repairs_preserve_siblings_and_reject_stale_edits() {
        let doc = json!({"slides":[{"title":"one","notes":"keep"},{"title":"two"}],"sheets":[{"name":"data"}],"sections":[{"heading":"before"}]});
        let s = json!({"files":{"document.json":doc.to_string()}});
        let mut a = json!({"files":{},"repair":{"base":digest_json(&s["files"]),"items":[{"group":"slides","number":1,"set":{"title":"corrected"}},{"group":"sections","number":1,"set":{"heading":"after"}},{"group":"sheets","number":1,"set":{"name":"results","formats":{"B":"0.0%"}}}]}});
        let out = revision(&s, &a).unwrap();
        let updated: Value = serde_json::from_str(&out["document.json"]).unwrap();
        assert_eq!(updated["slides"][0]["notes"], "keep");
        assert_eq!(updated["slides"][1], doc["slides"][1]);
        assert_eq!(updated["sections"][0]["heading"], "after");
        assert_eq!(updated["sheets"][0]["name"], "results");
        assert_eq!(updated["sheets"][0]["formats"]["B"], "0.0%");
        for invalid in [json!(0), json!(3), json!(-1)] {
            let mut bad = a.clone();
            bad["repair"]["items"][0]["number"] = invalid;
            assert!(revision(&s, &bad).is_err());
        }
        a["repair"]["base"] = "stale".into();
        assert!(revision(&s, &a).is_err());
    }

    #[test]
    fn rendered_directory_survives_layout_checkpoint_and_publication() {
        let base = temp_dir(&std::env::temp_dir().canonicalize().unwrap(), "doc-test").unwrap();
        let job = temp_dir(&base, "job").unwrap();
        let bin = base.join("doc-runtime/bin");
        fs::create_dir_all(&bin).unwrap();
        let renderer = bin.join("python");
        write_new(&renderer, b"#!/bin/sh\nprintf 'fixture' > document.txt\n").unwrap();
        fs::set_permissions(&renderer, fs::Permissions::from_mode(0o700)).unwrap();
        write_new(&base.join("doc-render.py"), b"").unwrap();
        let mut state = json!({"kind":"document","info":{},"document_formats":["txt"],
            "files":{"document.json":"{}"}});
        verify(&base, &job, &mut state).unwrap();
        platform::layout(&base, &job, &mut state).unwrap();
        let mut saved: Value =
            serde_json::from_slice(&serde_json::to_vec(&state).unwrap()).unwrap();
        let name = saved["rendered"]["dir"].as_str().unwrap().to_owned();
        let dir = job.join(&name);
        assert!(dir.is_dir());
        assert_eq!(outputs(&job, &saved).unwrap()["document.txt"], b"fixture");
        let image = b"\x89PNG\r\n\x1a\nsample";
        write_new(&dir.join("sample.png"), image).unwrap();
        for field in [json!(name), json!({"Unix":name.as_bytes()})] {
            saved["rendered"]["dir"] = field.clone();
            platform::layout(&base, &job, &mut saved).unwrap();
            assert_eq!(outputs(&job, &saved).unwrap()["document.txt"], b"fixture");
            saved["visual_samples"] = json!([[field, "sample.png", digest(image)]]);
            assert_eq!(platform::samples(&job, &saved).len(), 1);
        }
        for invalid in [
            json!("../escape"),
            json!({"Unix":b"../escape"}),
            json!({"Unix":[256]}),
            json!(null),
        ] {
            saved["rendered"]["dir"] = invalid;
            assert!(platform::layout(&base, &job, &mut saved).is_err());
            assert!(outputs(&job, &saved).is_err());
        }
        saved["rendered"]["dir"] = json!(name);
        fs::write(dir.join("document.txt"), "changed").unwrap();
        assert!(outputs(&job, &saved).is_err());
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn deck_contract_reaches_writer_and_reviewer_without_changing_text_only_edits() {
        let mut state = json!({"document_formats":["pptx"]});
        for phase in 0..4 {
            let text = prompt(&state, phase, &mut json!({}), "decision");
            assert!(text.contains("native table") && text.contains("source credit"));
        }
        state["slide_source"] = json!("existing");
        assert!(!prompt(&state, 1, &mut json!({}), "").contains("native table"));
        state = json!({"document_formats":["pdf"]});
        assert!(!prompt(&state, 0, &mut json!({}), "").contains("native table"));
    }

    #[test]
    fn draft_json_and_slide_counts_follow_the_renderer_contract() {
        let files =
            writes(&json!({"files":{"document.json":{"title":"보고서","sections":[]}}})).unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(&files["document.json"]).unwrap()["title"],
            "보고서"
        );
        assert!(writes(&json!({"files":{"output.txt":"data"}})).is_err());
        let named =
            json!({"files":{"document.json":{"title":"표","xlsx":{"sheets":[{"name":"a"}]}}}});
        let doc: Value = serde_json::from_str(&writes(&named).unwrap()["document.json"]).unwrap();
        assert_eq!(doc, json!({"title":"표","sheets":[{"name":"a"}]}));
        let own = json!({"title":"표","sheets":[],"xlsx":{"sheets":[1]}});
        assert_eq!(flat(own.clone()), own, "never replace content");
        assert!(writes(&json!({"files":{"document.json":{"title":"invalid\u{0000}"}}})).is_err());
        assert_eq!(slide_count("PPT 총 12장으로 만들어줘"), Some(12));
        assert_eq!(slide_count("Make a 3-slide presentation"), Some(3));
        assert_eq!(slide_count("Write a document"), None);
        let next = "\n\nUser revision request (apply to the supplied previous result):\n";
        for (task, expected) in [
            ("발표자료 5장 만들어줘", Some(5)),
            ("10장짜리 PPT를 만들어줘", Some(10)),
            ("10장의 PPT를 만들어 줘", Some(10)),
            ("첨부한 PPT 30장을 10장으로 줄여줘", Some(10)),
            ("발표자료 12장 만들고 PPT 5장에 표를 넣어줘", Some(12)),
            ("PPT 10장 이내로 만들어줘", None),
            ("PPT 약 10장으로 부탁해", None),
            ("PPT 5~7장으로 부탁해", None),
            ("슬라이드 3장의 제목을 고쳐줘", None),
            ("Make about 8 slides", None),
        ] {
            assert_eq!(slide_count(task), expected, "{task}");
        }
        for (turn, expected) in [
            ("슬라이드 3장의 제목을 고쳐줘", Some(10)),
            ("슬라이드 3페이지 오타 수정", Some(10)),
            ("슬라이드 한 장 추가해줘", None),
            ("PPT 총 12장으로 다시 만들어줘", Some(12)),
        ] {
            let task = format!("PPT 10장 만들어줘{next}{turn}");
            assert_eq!(slide_count(&task), expected, "{turn}");
        }
    }
}
