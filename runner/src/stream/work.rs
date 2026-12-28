//! Display-only output. No tool input, reviewer reasoning, notes or raw JSON.
use super::*;

fn text(v: &Value, n: usize) -> String {
    let s = v.as_str().unwrap_or_default();
    if sensitive(s) {
        return String::new();
    }
    s.chars()
        .filter(|c| !c.is_control() || *c == '\n')
        .take(n)
        .collect()
}

// Close only outer containers following a complete object in an array.
// The regular JSON decoder then checks the full prefix and its schema path.
fn partial(raw: &str, base: &Value) -> Option<Value> {
    fn document(v: &Value, base: &Value) -> Option<Value> {
        if v.get("repair").is_some() {
            return crate::pipeline::patched_slide(base, v);
        }
        match &v["files"]["document.json"] {
            Value::String(s) => serde_json::from_str(s).ok(),
            d => Some(d.clone()),
        }
    }
    let raw = raw
        .trim_start()
        .trim_start_matches("\u{feff}")
        .trim_start_matches("\u{60}\u{60}\u{60}json")
        .trim_start();
    if !raw.starts_with('{') {
        return None;
    }
    if let Ok(v) = serde_json::from_str::<Value>(raw) {
        return document(&v, base);
    }
    // Some providers serialize document.json as an escaped JSON string.
    static ENCODED: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#""document\.json"\s*:\s*""#).unwrap());
    if let Some(m) = ENCODED.find(raw) {
        let key = &raw[..m.end() - 1];
        let probe = serde_json::from_str::<Value>(&format!("{key}null}}}}")).ok()?;
        if !probe["files"].get("document.json")?.is_null() {
            return None;
        }
        let quoted = &raw[m.end() - 1..];
        let inner = (0..=6).find_map(|n| {
            serde_json::from_str::<String>(&format!(
                "{}\"",
                quoted.get(..quoted.len().checked_sub(n)?)?
            ))
            .ok()
        })?;
        let mut prefix = String::from("{\"files\":{\"document.json\":");
        prefix.push_str(&inner);
        if !ENCODED.is_match(&prefix) {
            return partial(&prefix, base);
        }
        return None;
    }
    let mut stack = Vec::new();
    let (mut quoted, mut escape) = (false, false);
    let mut end = 0;
    let mut tail = Vec::new();
    for (i, b) in raw.bytes().enumerate() {
        if quoted {
            if escape {
                escape = false
            } else if b == b'\\' {
                escape = true
            } else if b == b'"' {
                quoted = false
            }
            continue;
        }
        match b {
            b'"' => quoted = true,
            b'{' => stack.push(b'}'),
            b'[' => stack.push(b']'),
            b'}' | b']' => {
                if stack.pop() != Some(b) {
                    return None;
                }
                if (b == b']' && stack.as_slice() == b"}}}]}]")
                    || b == b'}' && (stack.as_slice() == b"}}}]" || stack.as_slice() == b"}}]")
                {
                    end = i + 1;
                    tail.clone_from(&stack)
                }
            }
            _ => {}
        }
        if stack.len() > 48 {
            return None;
        }
    }
    if end == 0 {
        return None;
    }
    let mut prefix = raw[..end].to_owned();
    prefix.extend(tail.iter().rev().map(|b| *b as char));
    let v: Value = serde_json::from_str(&prefix).ok()?;
    document(&v, base)
}

fn pages(doc: &Value) -> Vec<Value> {
    let mut pages = Vec::new();
    let mut remaining = 36000;
    let mut previous = String::new();
    for (group, key) in [
        ("slides", "title"),
        ("sections", "heading"),
        ("sheets", "name"),
    ] {
        for (i, p) in doc[group]
            .as_array()
            .into_iter()
            .flatten()
            .take(100)
            .enumerate()
        {
            let title = text(&p[key], 120);
            if title.is_empty() {
                continue;
            }
            let mut body = Vec::new();
            for k in [
                "caption",
                "paragraphs",
                "bullets",
                "table",
                "rows",
                "takeaway",
            ] {
                let render = |v: &Value| {
                    if let Some(row) = v.as_array() {
                        row.iter()
                            .take(8)
                            .map(|x| {
                                if x.is_number() {
                                    x.to_string()
                                } else {
                                    text(x, 48)
                                }
                            })
                            .collect::<Vec<_>>()
                            .join("  ·  ")
                    } else {
                        text(v, 260)
                    }
                };
                if let Some(a) = p[k].as_array() {
                    body.extend(a.iter().take(5).map(render))
                } else {
                    body.push(render(&p[k]))
                }
            }
            body.retain(|v| !v.is_empty());
            let sample = body.join("\n").chars().take(720).collect::<String>();
            let mut visible = p.clone();
            if let Some(v) = visible.as_object_mut() {
                v.remove("notes");
            }
            let fingerprint = format!(
                "{:x}",
                <sha2::Sha256 as sha2::Digest>::digest(
                    json!([doc["theme"], doc["title"], previous, visible]).to_string()
                )
            );
            previous.clone_from(&fingerprint);
            let row = json!({"fingerprint":fingerprint,"name":title,"body":sample,"key":format!("{group}-{}",i+1)});
            let size = row.to_string().len();
            if size > remaining {
                return pages;
            }
            remaining -= size;
            pages.push(row);
        }
    }
    pages
}

pub(super) fn write(path: &Path, attempt: &str, raw: &str, base: &Value, rendered: &mut Value) {
    if let Some(doc) = partial(raw, base) {
        let rows = pages(&doc);
        if !rows.is_empty() {
            let mut frame = json!({"attempt":attempt,"pages":rows});
            if let Some(group) = ["sections", "sheets"].into_iter().find(|&g| {
                rows.last()
                    .is_some_and(|r| r["key"].as_str().unwrap_or("").starts_with(g))
            }) {
                if let Some(item) = doc[group].as_array().and_then(|a| a.last()) {
                    let mut part = item.clone();
                    if let Some(obj) = part.as_object_mut() {
                        obj.retain(|k, _| {
                            matches!(
                                k.as_str(),
                                "heading"
                                    | "paragraphs"
                                    | "bullets"
                                    | "table"
                                    | "visual"
                                    | "rows"
                                    | "name"
                            )
                        });
                        if let Some(cells) = obj.get_mut("rows").and_then(Value::as_array_mut) {
                            if cells.len() > 12 {
                                cells.drain(1..cells.len() - 11);
                            }
                        }
                    }
                    let canvas = json!({"title":doc["title"].as_str().unwrap_or("Preview"),"theme":doc["theme"],(group):[part]});
                    let encoded = canvas.to_string();
                    if encoded.len() < 140000
                        && !sensitive(&encoded)
                        && rows.last().is_some_and(|r| {
                            r["key"] == format!("{group}-{}", doc[group].as_array().unwrap().len())
                        })
                    {
                        frame["canvas"] = canvas;
                    }
                }
            } else if let Some(slides) = doc["slides"]
                .as_array()
                .filter(|v| !v.is_empty() && v.len() <= 80 && v.len() == rows.len())
            {
                let mut clean = slides.clone();
                for slide in &mut clean {
                    if let Some(obj) = slide.as_object_mut() {
                        obj.retain(|k, _| {
                            matches!(
                                k.as_str(),
                                "title"
                                    | "layout"
                                    | "image_side"
                                    | "labels"
                                    | "visual"
                                    | "bullets"
                                    | "table"
                                    | "focus"
                                    | "caption"
                                    | "takeaway"
                                    | "byline"
                                    | "kicker"
                                    | "source"
                            )
                        });
                    }
                }
                let canvas = json!({"title":"Preview","theme":doc["theme"],"slides":clean});
                let encoded = canvas.to_string();
                if encoded.len() < 140000 && !sensitive(&encoded) {
                    frame["canvas"] = canvas;
                }
            }
            if *rendered != frame && crate::atomic(path, &frame).is_ok() {
                *rendered = frame;
            }
        }
    }
}

pub(super) fn producing(tag: &str, s: &Value) -> bool {
    static TAG: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^phase-[1-9][0-9]{0,5}(-promoted)?(-retry[1-9])?$").unwrap());
    s["kind"] == "document"
        && TAG.is_match(tag)
        && s["info"]["stages"]
            .as_array()
            .and_then(|a| a.last())
            .is_some_and(|r| {
                matches!(
                    r["stage"].as_str(),
                    Some("claude-plan-code" | "codex-implement")
                ) && r["status"] == "running"
                    && r["work_tag"] == tag
            })
}

pub(super) fn snapshot(s: &Value) -> Value {
    let mut rows = vec![];
    if s["kind"] == "agent" && s["draft_run"].is_string() && s["draft_run"] == s["info"]["run_id"] {
        for p in s["draft_files"].as_array().into_iter().flatten().take(16) {
            let key = text(&p["name"], 180);
            if !key.is_empty()
                && !key.contains("..")
                && !key
                    .split('/')
                    .any(|part| part.is_empty() || part.starts_with('.'))
            {
                rows.push(json!({"key":key,"name":key,"body":text(&p["body"],360),"revision":p["revision"].as_u64()}));
            }
        }
    } else if s["kind"] == "document" {
        if let Some(raw) = s["files"]["document.json"]
            .as_str()
            .filter(|r| r.len() <= 2_000_000)
        {
            if let Ok(doc) = serde_json::from_str(raw) {
                rows = pages(&doc)
            }
        }
    } else if let Some(files) = s["files"]
        .as_object()
        .filter(|_| s["kind"] == "run" || s["kind"] == "pilot")
    {
        for (key, value) in files
            .iter()
            .filter(|(k, v)| s["original"][*k] != **v)
            .take(40)
        {
            if sensitive(key)
                || key.starts_with('/')
                || key.contains("..")
                || key.split('/').any(|v| v.starts_with('.'))
            {
                continue;
            }
            if let Some(code) = value.as_str() {
                let before = s["original"][key].as_str().unwrap_or_default();
                let start = before
                    .lines()
                    .zip(code.lines())
                    .take_while(|(a, b)| a == b)
                    .count();
                let old = before.lines().count() - start;
                let new = code.lines().count() - start;
                let common = before
                    .lines()
                    .rev()
                    .zip(code.lines().rev())
                    .take(old.min(new))
                    .take_while(|(a, b)| a == b)
                    .count();
                let mut summary = format!(
                    "L{} · +{} / −{} · {} B",
                    start + 1,
                    new - common,
                    old - common,
                    code.len()
                );
                // Only show newly authored, plain source lines. Never copy the original context.
                if new > common
                    && key.rsplit_once('.').is_some_and(|(_, ext)| {
                        matches!(
                            ext,
                            "rs" | "swift"
                                | "py"
                                | "js"
                                | "ts"
                                | "tsx"
                                | "jsx"
                                | "go"
                                | "java"
                                | "css"
                                | "cpp"
                                | "c"
                                | "h"
                                | "kt"
                                | "rb"
                                | "sql"
                        )
                    })
                    && !sensitive(code)
                    && !code.contains('\0')
                {
                    for line in code.lines().skip(start).take((new - common).min(5)) {
                        if !line.chars().any(|c| {
                            (c.is_control() && c != '\t')
                                || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
                        }) {
                            summary.push('\n');
                            summary.extend(line.chars().take(100));
                        }
                    }
                }
                rows.push(json!({"key":text(&json!(key),160),"name":text(&json!(key),160),"body":summary}));
            }
        }
    }
    // Until the new version is captured, the previous screens are shown as old.
    let delivered = s["finished"] == true && s["shown_samples"]["delivered"] == true;
    let missing = s["visual_samples"].as_array().is_none_or(Vec::is_empty);
    let samples = if delivered || missing {
        &s["shown_samples"]["rows"]
    } else {
        &s["visual_samples"]
    };
    // Project and document screens belong to the files that were checked.
    let edited = s["sampled_files"]
        .as_str()
        .is_some_and(|d| d != crate::pipeline::digest_json(&s["files"]));
    let stale = !delivered && (missing || edited || s["screens_stale"] == true);
    let proofs: Vec<_> = samples
        .as_array()
        .into_iter()
        .flatten()
        .take(12)
        .filter_map(|v| {
            v[2].as_str()
                .filter(|t| t.len() == 64 && t.bytes().all(|b| b.is_ascii_hexdigit()))
        })
        .collect();
    let stale = stale && !proofs.is_empty();
    let mut frame = json!({"pages":rows,"proofs":proofs,"cycle":s["info"]["cycle"].as_u64().unwrap_or(1),"attempt":text(&s["attempt_id"],80)});
    if stale {
        frame["stale"] = true.into();
    }
    frame
}

/// The snapshot, plus the reason when a web page cannot be shown as a screen.
pub(super) fn frame(base: &Path, s: &Value) -> Value {
    let mut frame = snapshot(s);
    let web = frame["pages"].as_array().into_iter().flatten().any(|p| {
        let name = p["name"].as_str().unwrap_or_default().to_lowercase();
        name.ends_with(".html")
    });
    // A project run can show a static page without the browser and notes the rest itself.
    if web && s["kind"] == "agent" {
        if let Some(reason) = crate::pipeline::screens_unavailable(base, s) {
            frame["screens"] = reason.into();
        }
    }
    frame
}

#[cfg(test)]
pub(super) fn live(job: &Path, s: &Value) -> Option<Value> {
    Some(packet(job, s)?["pages"].clone())
}
pub(super) fn packet(job: &Path, s: &Value) -> Option<Value> {
    let row = s["info"]["stages"].as_array()?.last()?;
    let tag = row["work_tag"].as_str()?;
    if !producing(tag, s) {
        return None;
    }
    let path = job.join(format!("{tag}.work"));
    let meta = path.symlink_metadata().ok()?;
    if !meta.is_file() || meta.len() > 185000 {
        return None;
    }
    let v: Value = serde_json::from_slice(&fs::read(path).ok()?).ok()?;
    if !s["attempt_id"].is_string() || v["attempt"] != s["attempt_id"] {
        return None;
    }
    Some(v)
}

#[test]
fn isolated_agent_frames_exclude_other_runs_and_hidden_files() {
    let mut s = json!({"kind":"agent","info":{"run_id":"current"},"draft_run":"other","draft_files":[{"name":"a.md","body":"actual text","revision":2},{"name":".hidden","body":"omit"}]});
    assert_eq!(snapshot(&s)["pages"], json!([]));
    s["draft_run"] = json!("current");
    assert_eq!(
        snapshot(&s)["pages"],
        json!([{"key":"a.md","name":"a.md","body":"actual text","revision":2}])
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn complete_units_only() {
        let raw = r#"{"files":{"document.json":{"slides":[{"title":"한국어 }","notes":"hidden","bullets":["a \"title\""]},{"title":"half"#;
        let v = pages(&partial(raw, &Value::Null).unwrap());
        assert_eq!(v.len(), 1);
        assert_eq!(v[0]["name"], "한국어 }");
        assert!(!json!(v).to_string().contains("hidden"));
        assert!(pages(&partial(&raw.replace("files", "review"), &Value::Null).unwrap()).is_empty());
        assert!(pages(&json!({"slides":[{"title":"ghp_aaaaaaaaaaaaaaaaaaaaaa"}]})).is_empty());
    }
    #[test]
    fn writing_sheet_before_close() {
        let raw = r#"{"files":{"document.json":{"sheets":[{"name":"Sales","rows":[["Name","Price"],["A",123],["B","#;
        assert_eq!(
            partial(raw, &Value::Null).unwrap()["sheets"][0]["rows"][1][1],
            123
        );
    }
    #[test]
    fn encoded_slides() {
        let doc =
            json!({"slides":[{"title":"Page one","bullets":["A"]},{"title":"half"}]}).to_string();
        let raw = json!({"files":{"document.json":doc}}).to_string();
        let cut = raw.find("half").unwrap();
        assert_eq!(pages(&partial(&raw[..cut], &Value::Null).unwrap()).len(), 1);
    }
    #[test]
    fn planning_previews_hide_notes_and_reject_review() {
        let mut state = json!({"kind":"document","info":{"stages":[{"stage":"claude-plan-code","status":"running","work_tag":"phase-1"}]}});
        assert!(producing("phase-1", &state));
        let temp = std::env::temp_dir().join(format!("preview-{}", crate::nonce().unwrap()));
        let raw=json!({"files":{"document.json":{"slides":[{"title":"visible","notes":"private","bullets":["abc"]}]}}}).to_string();
        let mut packet = Value::Null;
        write(&temp, "attempt", &raw, &Value::Null, &mut packet);
        assert_eq!(packet["canvas"]["slides"][0]["title"], "visible");
        assert!(!packet.to_string().contains("private"));
        fs::remove_file(temp).unwrap();
        state["info"]["stages"][0]["stage"] = "antigravity-review-refine".into();
        assert!(!producing("phase-1", &state));
    }
    #[test]
    fn source_changes_exclude_context_and_secrets() {
        let s = json!({"kind":"run","files":{"x.rs":"unchanged\nfn new() {}\nend","y.py":"ghp_aaaaaaaaaaaaaaaaa"},"original":{"x.rs":"unchanged\nend"}});
        let sample = snapshot(&s).to_string();
        assert!(
            sample.contains("fn new") && !sample.contains("unchanged") && !sample.contains("ghp_")
        );
    }
    #[test]
    fn old_screens_are_marked_and_replaced() {
        let (a, b) = ("a".repeat(64), "b".repeat(64));
        let mut s =
            json!({"kind":"agent","shown_samples":{"name":"i.html","rows":[["d","n.png",a]]}});
        let v = snapshot(&s);
        assert_eq!((&v["proofs"], &v["stale"]), (&json!([a]), &json!(true)));
        s["visual_samples"] = json!([["d", "n.png", b]]);
        let v = snapshot(&s);
        assert_eq!((&v["proofs"], &v["stale"]), (&json!([b]), &Value::Null));
        assert!(snapshot(&json!({"kind":"agent"}))["stale"].is_null());
        s["screens_stale"] = json!(true);
        assert_eq!(snapshot(&s)["stale"], true);
    }
    #[test]
    fn project_screens_follow_the_checked_and_delivered_files() {
        let (a, b) = ("a".repeat(64), "b".repeat(64));
        let mut s = json!({"kind":"run","files":{"index.html":"one"},"original":{},
            "visual_samples":[["d","n.png",a]]});
        s["sampled_files"] = json!(crate::pipeline::digest_json(&s["files"]));
        assert!(snapshot(&s)["stale"].is_null());
        s["files"]["index.html"] = json!("two");
        assert_eq!(snapshot(&s)["stale"], true);
        // The earlier candidate is delivered, so its own screens are current.
        s["shown_samples"] = json!({"name":"","delivered":true,"rows":[["d","n.png",b]]});
        s["finished"] = json!(true);
        let v = snapshot(&s);
        assert_eq!((&v["proofs"], &v["stale"]), (&json!([b]), &Value::Null));
    }
    #[test]
    fn a_missing_web_screen_has_a_reason() {
        let base = std::env::temp_dir().join(format!("screens-{}", crate::nonce().unwrap()));
        fs::create_dir(&base).unwrap();
        let mut s = json!({"kind":"agent","info":{"run_id":"r"},"capability_run":"r","capabilities":{"browser":false},
            "draft_run":"r","draft_files":[{"name":"index.html","body":"1 B"}]});
        assert_eq!(frame(&base, &s)["screens"], "off");
        s["capabilities"]["browser"] = json!(true);
        assert_eq!(frame(&base, &s)["screens"], "missing");
        s["kind"] = json!("run");
        assert!(frame(&base, &s)["screens"].is_null());
        s["kind"] = json!("agent");
        s["draft_files"][0]["name"] = json!("notes.md");
        assert!(frame(&base, &s)["screens"].is_null());
        fs::remove_dir_all(base).unwrap();
    }
    #[test]
    fn bounded_rows() {
        let s = json!({"kind":"document","files":{"document.json":json!({"sheets":[{"name":"Data","rows":[[1,2]]}],"sections":[{"heading":"First","paragraphs":["Hello"]}]}).to_string()}});
        let v = snapshot(&s);
        assert_eq!(v["pages"][1]["body"], "1  ·  2");
        assert_eq!(v["pages"][0]["body"], "Hello");
    }
}
