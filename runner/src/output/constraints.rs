//! Only enforce unambiguous, standalone output instructions. Never run user code.
use regex::Regex;
use std::sync::LazyLock;

pub(crate) fn json_only(task: &str) -> bool {
    static JSON: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?im)(?:^|[.!?] +)(?:(?:return|output|respond with) only (?:valid |raw )?json|json only|json(?:으로)?만 (?:반환|출력|답변)(?:해줘|하세요)?)[.!]?[ \t]*$").unwrap()
    });
    JSON.is_match(task)
}

pub(crate) fn inline_json(task: &str) -> bool {
    static FILE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\b(?:files?|save|export|download|attachment|write to|upload|generate|create|convert|deliverables?)\b|\.json\b|파일|저장|첨부|다운로드|생성|내보내|변환").unwrap()
    });
    json_only(task) && !FILE.is_match(task)
}

pub(super) fn normalize(task: &str, answer: String) -> String {
    if json_only(task) {
        let t = answer.trim();
        if let Some((head, body)) = t.split_once('\n') {
            if matches!(head.trim().to_ascii_lowercase().as_str(), "```json" | "```") {
                if let Some(data) = body.trim_end().strip_suffix("```") {
                    if serde_json::from_str::<serde_json::Value>(data).is_ok() {
                        return data.trim().to_owned();
                    }
                }
            }
        }
    }
    answer
}

pub(super) fn violation(task: &str, answer: &str) -> Option<String> {
    static MAX: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(?i)(?:^|[.!?] +)(at most |maximum |no more than |exactly )([1-9][0-9]{0,3}) words[.!]?$",
        )
        .unwrap()
    });
    static KEEP: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)(?:^|[.!?] +)keep `([^`\n]{1,100})` (?:unchanged|exactly)\b").unwrap()
    });
    if let Some(c) = MAX.captures(task.trim()) {
        let words = answer.split_whitespace().count();
        let limit = c[2].parse::<usize>().unwrap();
        if c[1].eq_ignore_ascii_case("exactly ") && words != limit {
            return Some(format!("The answer has {words} whitespace-separated words. Revise to exactly {limit} words and recount before sending. Preserve all required facts."));
        }
        if words > limit {
            return Some(format!(
                "Shorten from {words} words to at most {} without dropping facts.",
                &c[2]
            ));
        }
    }
    for c in KEEP.captures_iter(task) {
        if !answer.contains(&c[1]) {
            return Some(
                "A literal marked for exact preservation is missing. Check the request.".into(),
            );
        }
    }
    static CODE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?im)(?:^|[.!?] +)(?:(?:return |output )?only one (?:[a-z0-9+#]+ )?code block|(?:파이썬 |python )?코드 ?블록 하나만)[.!]?(?:[ \t]*$|\. )").unwrap()
    });
    let t = answer.trim();
    if json_only(task) {
        if let Err(e) = serde_json::from_str::<serde_json::Value>(t) {
            return Some(format!("Return exactly one valid JSON value inside summary without prose or Markdown. Parser: {e}"));
        }
    } else if CODE.is_match(task) {
        let lines: Vec<_> = t.lines().collect();
        let valid = lines.len() >= 3
            && ["```", "~~~"].iter().any(|&mark| {
                let n = lines[0]
                    .chars()
                    .take_while(|c| mark.starts_with(*c))
                    .count();
                n >= 3
                    && lines.last().unwrap().trim() == &lines[0][..n]
                    && lines[1..lines.len() - 1]
                        .iter()
                        .any(|l| !l.trim().is_empty())
                    && !lines[1..lines.len() - 1]
                        .iter()
                        .any(|l| l.trim().starts_with(&lines[0][..n]))
            });
        if !valid {
            return Some("Return exactly one nonempty fenced code block in summary. Omit all surrounding prose.".into());
        }
    }
    None
}

#[test]
fn explicit_formats_only() {
    assert!(violation("Calculate. Return only JSON.", "{broken}").is_some());
    assert!(violation("JSON으로만 출력해줘", "[1,2]").is_none());
    assert!(violation("Explain how to return only JSON.", "Use a parser").is_none());
    for bad in [
        "intro\n```py\nx\n```",
        "```\n\n```",
        "```\nx\n```\n```\ny\n```",
    ] {
        assert!(violation("Only one Python code block. Cross-check it.", bad).is_some());
    }
    assert!(violation("코드 블록 하나만", "~~~python\nx\n~~~").is_none());
}

#[test]
fn preserve_literals_and_validate_only_explicit_limits() {
    assert!(violation("Keep `A` unchanged. Keep `B` unchanged.", "A").is_some());
    assert!(violation("Keep `A` unchanged. Keep `B` unchanged.", "A B").is_none());
    assert!(violation("Translate. Keep `Ab-01` unchanged.", "ab-01").is_some());
    assert!(violation("Explain how to keep `x` unchanged.", "OK").is_none());
    assert!(violation("Write a blurb. Exactly 3 words.", "One two").is_some());
    assert!(violation("Exactly 3 words.", "One two three").is_none());
    assert!(violation("At most 2 words.", "one two three").is_some());
    assert!(violation("Quote: at most 2 words.", "one two three").is_none());
    for (a, b) in [
        ("```json\n[1]\n```", "[1]"),
        ("```\n[]\n```more", "```\n[]\n```more"),
        ("```json\n[bad]\n```", "```json\n[bad]\n```"),
    ] {
        assert_eq!(normalize("Return only JSON.", a.to_owned()), b);
        assert_eq!(normalize("Use Markdown", a.to_owned()), a);
    }
}
