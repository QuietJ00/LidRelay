use super::files::sha;
use regex::{Captures, Regex};
use serde_json::{json, Value};

fn token() -> &'static Regex {
    rx!(
        r"(?:(?:(?:(?-u:\b)|_|\\[nrt]|\\u[0-9a-fA-F]{4}|%[0-9a-fA-F]{2})sk-|sk-(?:proj-|ant-))[A-Za-z0-9_-]{20,}|github_pat_[A-Za-z0-9_]{20,}|gh[pousr]_[A-Za-z0-9]{25,}|AIza[A-Za-z0-9_-]{30,})"
    )
}

fn private_key() -> &'static Regex {
    rx!(r"(?s)-----BEGIN [^\n]*PRIVATE KEY-----.*?(?:-----END [^\n]*PRIVATE KEY-----|\z)")
}

pub(super) fn secret(text: &str) -> bool {
    rx!(r"-----BEGIN [^\n]*PRIVATE KEY-----").is_match(text) || token().is_match(text)
}

pub(super) fn clean_note(text: &str, limit: usize) -> String {
    let text = private_key().replace_all(text, "[redacted]");
    token()
        .replace_all(&text, "[redacted]")
        .chars()
        .filter(|c| !matches!(c, '\x00'..='\x08' | '\x0b' | '\x0c' | '\x0e'..='\x1f' | '\x7f'))
        .take(limit)
        .collect()
}

pub(super) fn sanitized_failure(text: &str) -> String {
    let text = rx!(r"\x1b\[[0-9;?]*[A-Za-z]").replace_all(text, "");
    let text = private_key().replace_all(&text, "[redacted]");
    let sensitive = rx!(
        r#"(?i)authorization|cookie|bearer\s|password|passwd|private.?key|api.?key|credential|[\w-]*(?:token|secret)\s*["']?\s*[:=]|\b[A-Z][A-Z0-9_]{2,}=|https?://|[\w.+-]+@[\w.-]+\.[a-z]+|[\w+/-]{32,}|\d{6}-[1-4]\d{6}"#
    );
    let diagnostic = rx!(
        r"(?i)error|fail|expected|received|actual|assert|exception|invalid|not found|cannot|missing|undefined|\.[a-z]{1,6}:\d+|^[-+]?\s*\d+\s*(?:[!=<>]+\s*\d+)?$|^[-+]\s+\d+|\bERR_[A-Z_]+"
    );
    let mut lines = Vec::new();
    for line in text.lines() {
        if line.len() > 1200 || secret(line) || sensitive.is_match(line) {
            continue;
        }
        let line = clean_note(line, 400);
        let line = rx!(r"/(?:Users|home|private|Volumes)/[^\s:()]*?/web-[^/\s]+/")
            .replace_all(line.trim(), "")
            .into_owned();
        if !rx!(r"/(?:Users|home|Volumes|private|var)/").is_match(&line)
            && diagnostic.is_match(&line)
            && !lines.contains(&line)
        {
            lines.push(line);
        }
    }
    lines[lines.len().saturating_sub(24)..]
        .join("\n")
        .chars()
        .take(2000)
        .collect()
}

pub fn verification_state(verification: &Value) -> &'static str {
    let text = verification.as_str().unwrap_or("").trim_start();
    ["passed", "failed", "blocked"]
        .into_iter()
        .find(|status| {
            text.strip_prefix(status)
                .is_some_and(|rest| rest.starts_with(':') || rest.trim().is_empty())
        })
        .unwrap_or("unverified")
}

pub fn failure_key(verification: &Value, diagnostic: &Value) -> Option<String> {
    (verification_state(verification) == "failed").then(|| {
        sha(format!(
            "[\"execution-policy-v1\",{},{}]",
            json!(normalize(verification.as_str().unwrap_or_default())),
            canonical(diagnostic, 0),
        ))
    })
}

fn canonical(value: &Value, depth: usize) -> String {
    if depth >= 32 {
        return json!("<deep>").to_string();
    }
    match value {
        Value::Object(map) => {
            let volatile = rx!(
                r"(?i)\A(?:at|pid|port|seed|time|timestamp|date|started|finished|elapsed|duration|delay_seconds|cycle|attempts?|retry|retries|round|run_id|.+_(?:at|utc|seconds|ms))\z"
            );
            let secret = rx!(
                r"(?i)api[_-]?key|token|secret|passw(?:or)?d|cookie|authorization|credential|private[_-]?key"
            );
            let mut fields: Vec<_> = map
                .iter()
                .filter(|(key, _)| !volatile.is_match(key))
                .map(|(key, value)| {
                    let encoded = if secret.is_match(key) {
                        json!("[redacted]").to_string()
                    } else {
                        canonical(value, depth + 1)
                    };
                    format!("{}:{encoded}", json!(key))
                })
                .collect();
            fields.sort_unstable();
            format!("{{{}}}", fields.join(","))
        }
        Value::Array(list) => {
            let items: Vec<_> = list.iter().map(|v| canonical(v, depth + 1)).collect();
            format!("[{}]", items.join(","))
        }
        Value::String(text) => json!(normalize(text)).to_string(),
        Value::Number(n) if n.is_f64() => json!(normalize(&n.to_string())).to_string(),
        _ => value.to_string(),
    }
}

fn guarded_replace(
    text: &str,
    regex: &Regex,
    replace: impl Fn(&Captures<'_>, &str, &str) -> Option<String>,
) -> String {
    regex
        .replace_all(text, |caps: &Captures<'_>| {
            let m = caps.get(0).unwrap();
            replace(caps, &text[..m.start()], &text[m.end()..]).unwrap_or_else(|| m.as_str().into())
        })
        .into_owned()
}

fn normalize(input: &str) -> String {
    let text: String = input.chars().take(20_000).collect();
    let text = rx!(r"\x1b\[[0-9;?]*[ -/]*[@-~]").replace_all(&text, "");
    let text = rx!(r"(?im)^([ \t]*(?:set-cookie|cookie|(?:proxy-)?authorization)[ \t]*:)[^\r\n]*")
        .replace_all(&text, "${1}[redacted]");
    let text = private_key().replace_all(&text, "[redacted]");
    let text = token().replace_all(&text, "[redacted]");
    let text =
        rx!(r"(?i)\b(?:bearer|basic)\s+[A-Za-z0-9._~+/=-]{8,}").replace_all(&text, "[redacted]");
    let assignments = rx!(
        r#"(?im)((api[_-]?key|access[_-]?token|auth[_-]?token|refresh[_-]?token|token|secret|password|passwd|cookie|authorization)["']?[ \t]*[:=][ \t]*)(?:"(?:\\[^\r\n]|[^"\\\r\n])*(?:"|\r?$)|'(?:\\[^\r\n]|[^'\\\r\n])*(?:'|\r?$)|[^\s"',;]+)"#
    );
    let text = guarded_replace(&text, assignments, |cap, before, _| {
        if before.ends_with(|c: char| c.is_ascii_alphanumeric())
            || (cap[2].eq_ignore_ascii_case("token")
                && before.to_ascii_lowercase().ends_with("unexpected "))
        {
            return None;
        }
        Some(format!("{}[redacted]", &cap[1]))
    });
    let text = rx!(r"[\x00-\x08\x0b\x0c\x0e-\x1f\x7f]").replace_all(&text, " ");
    let text = rx!(r#"(?i)\b([a-z][a-z0-9+.-]*)://(?:[^/\s'"<>?@#]*@)?([^/\s:'"<>?#]*)[^\s'"<>]*"#)
        .replace_all(&text, |cap: &Captures<'_>| {
            format!("{}://{}", cap[1].to_lowercase(), cap[2].to_lowercase())
        });
    let text = rx!(r"[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}").replace_all(&text, "<email>");
    let text = guarded_replace(
        &text,
        rx!(r#"~?(?:/[^/\s:'"()\[\]<>,;`]+)+/([^/\s:'"()\[\]<>,;`]*)"#),
        |cap, before, _| {
            (!before.ends_with(|c: char| c.is_alphanumeric() || "_.~/-".contains(c)))
                .then(|| cap[1].to_owned())
        },
    );
    let text = rx!(r"\bdev-[0-9]{8}-[0-9]{6}-[a-f0-9]{6}\b").replace_all(&text, "<run>");
    let text = rx!(
        r"\b\d{4}-\d{2}-\d{2}(?:[T ]\d{2}:\d{2}(?::\d{2}(?:[.,]\d+)?)?(?:Z|[+-]\d{2}:?\d{2})?)?\b"
    )
    .replace_all(&text, "<time>");
    let word_or_colon = |c: char| c.is_alphanumeric() || matches!(c, '_' | ':');
    let text = guarded_replace(
        &text,
        rx!(r"\d{1,2}:\d{2}:\d{2}(?:[.,]\d+)?"),
        |_, before, after| {
            (!before.ends_with(|c| word_or_colon(c) || c == '.')
                && !after.starts_with(word_or_colon))
            .then(|| "<time>".into())
        },
    );
    let text = rx!(r"--seed[=\s]+\d+").replace_all(&text, "--seed <n>");
    let text = rx!(r"(?i)\bpid[\s=:#]*\d+").replace_all(&text, "pid <n>");
    let text = rx!(r"(?i)\b((?:\d{1,3}\.){3}\d{1,3}|localhost):\d{2,5}\b")
        .replace_all(&text, "${1}:<port>");
    let text = rx!(r"(?i)\b\d+(?:\.\d+)?\s?(?:ms|us|ns|s|secs?|seconds?|mins?|minutes?)\b")
        .replace_all(&text, "<duration>");
    let text = rx!(r"(?i)\b(?:0x)?[0-9a-f]{12,}\b").replace_all(&text, "<hex>");
    let text = guarded_replace(&text, rx!(r"(?i)\b[0-9a-f]{6,11}\b"), |cap, before, _| {
        (before.ends_with(['-', '.'])
            && cap[0].bytes().any(|b| b.is_ascii_digit())
            && cap[0].bytes().any(|b| b.is_ascii_alphabetic()))
        .then(|| "<id>".into())
    });
    let text = rx!(r"(?i)\bcycle\s*#?\d+").replace_all(&text, "cycle <n>");
    let text = rx!(r"\b\d+차").replace_all(&text, "<n>차");
    let text = rx!(r"\bweb-\d+-").replace_all(&text, "web-<n>-");
    text.to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}
