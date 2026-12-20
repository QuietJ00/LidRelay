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
fn partial(raw: &str) -> Option<Value> {
    let raw = raw
        .trim_start()
        .trim_start_matches("\u{feff}")
        .trim_start_matches("\u{60}\u{60}\u{60}json")
        .trim_start();
    if !raw.starts_with('{') {
        return None;
    }
    if let Ok(v) = serde_json::from_str::<Value>(raw) {
        let d = &v["files"]["document.json"];
        return match d.as_str() {
            Some(s) => serde_json::from_str(s).ok(),
            None => Some(d.clone()),
        };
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
                if b == b'}' && stack.as_slice() == b"}}}]" {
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
    Some(v["files"]["document.json"].clone())
}

fn pages(doc: &Value) -> Vec<Value> {
    let mut pages = Vec::new();
    let mut remaining = 36000;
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
            let row = json!({"name":title,"body":sample,"key":format!("{group}-{}",i+1)});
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

pub(super) fn write(path: &Path, attempt: &str, raw: &str, rendered: &mut Value) {
    if let Some(doc) = partial(raw) {
        let rows = pages(&doc);
        if !rows.is_empty() {
            let frame = json!({"attempt":attempt,"pages":rows});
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
                r["stage"] == "codex-implement" && r["status"] == "running" && r["work_tag"] == tag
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
                let summary = format!(
                    "L{} · +{} / −{} · {} B",
                    start + 1,
                    new - common,
                    old - common,
                    code.len()
                );
                rows.push(json!({"key":text(&json!(key),160),"name":text(&json!(key),160),"body":summary}));
            }
        }
    }
    let proofs: Vec<_> = s["visual_samples"]
        .as_array()
        .into_iter()
        .flatten()
        .take(12)
        .filter_map(|v| {
            v[2].as_str()
                .filter(|t| t.len() == 64 && t.bytes().all(|b| b.is_ascii_hexdigit()))
        })
        .collect();
    json!({"pages":rows,"proofs":proofs,"cycle":s["info"]["cycle"].as_u64().unwrap_or(1),"attempt":text(&s["attempt_id"],80)})
}

pub(super) fn live(job: &Path, s: &Value) -> Option<Value> {
    let row = s["info"]["stages"].as_array()?.last()?;
    let tag = row["work_tag"].as_str()?;
    if !producing(tag, s) {
        return None;
    }
    let path = job.join(format!("{tag}.work"));
    let meta = path.symlink_metadata().ok()?;
    if !meta.is_file() || meta.len() > 48000 {
        return None;
    }
    let v: Value = serde_json::from_slice(&fs::read(path).ok()?).ok()?;
    if !s["attempt_id"].is_string() || v["attempt"] != s["attempt_id"] {
        return None;
    }
    Some(v["pages"].clone())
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
        let v = pages(&partial(raw).unwrap());
        assert_eq!(v.len(), 1);
        assert_eq!(v[0]["name"], "한국어 }");
        assert!(!json!(v).to_string().contains("hidden"));
        assert!(pages(&partial(&raw.replace("files", "review")).unwrap()).is_empty());
        assert!(pages(&json!({"slides":[{"title":"ghp_aaaaaaaaaaaaaaaaaaaaaa"}]})).is_empty());
    }
    #[test]
    fn bounded_rows() {
        let s = json!({"kind":"document","files":{"document.json":json!({"sheets":[{"name":"Data","rows":[[1,2]]}],"sections":[{"heading":"First","paragraphs":["Hello"]}]}).to_string()}});
        let v = snapshot(&s);
        assert_eq!(v["pages"][1]["body"], "1  ·  2");
        assert_eq!(v["pages"][0]["body"], "Hello");
    }
}
