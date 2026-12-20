//! Only enforce unambiguous, standalone output instructions. Never run user code.
use regex::Regex;
use std::sync::LazyLock;

pub(super) fn violation(task: &str, answer: &str) -> Option<String> {
    static JSON: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?im)(?:^|[.!?] +)(?:(?:return|output|respond with) only (?:valid |raw )?json|json only|json(?:으로)?만 (?:반환|출력|답변)(?:해줘|하세요)?)[.!]?[ \t]*$").unwrap()
    });
    static CODE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?im)(?:^|[.!?] +)(?:(?:return |output )?only one (?:[a-z0-9+#]+ )?code block|(?:파이썬 |python )?코드 ?블록 하나만)[.!]?(?:[ \t]*$|\. )").unwrap()
    });
    let t = answer.trim();
    if JSON.is_match(task) {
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
