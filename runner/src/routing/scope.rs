// Local first-pass triage. Only a narrowly scoped direct answer can omit a
// second reader. Never infer permission to run tools from an assessment.
use super::{flag, models, nonempty};
use serde_json::Value;

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Scope {
    Direct,
    Review,
    Plan,
    Split,
}

// The desktop packet includes a manifest digest even for an empty
// upload. Only accept the explicit empty intake shape; unknown evidence fails closed.
fn has_inputs(s: &Value) -> bool {
    let refs = &s["info"]["references"];
    if refs.is_null() && s["refs_digest"].is_null() {
        return nonempty(&s["turn_files"]);
    }
    s["turn_files"].as_array().is_none_or(|a| !a.is_empty())
        || refs["ids"].as_array().is_none_or(|a| !a.is_empty())
        || refs["visuals"].as_array().is_none_or(|a| !a.is_empty())
        || refs["omitted"] != 0
}

/// The user asks for another reader. The text has no spaces or punctuation.
fn asks_second_reader(compact: &str) -> bool {
    [
        "twoais",
        "2ais",
        "twomodels",
        "2models",
        "twoproviders",
        "twoagents",
        "bothmodels",
        "bothais",
        "multipleais",
        "multiplemodels",
        "두모델",
        "2개모델",
        "모델두개",
        "두개의모델",
        "두개의ai",
        "ai두개",
        "ai2개",
        "secondprovider",
        "differentai",
        "differentmodel",
        "separateai",
        "separatemodel",
        "다른인공지능",
        "다른제공자",
        "별도ai",
        "독립된ai",
        "secondai",
        "secondopinion",
        "secondreader",
        "secondmodel",
        "anotherai",
        "anothermodel",
        "othermodel",
        "independentcheck",
        "doublecheck",
        "factcheck",
        "peercheck",
        "peerreview",
        "independentlycheck",
        "checkit",
        "검수",
        "교차확인",
        "교차점검",
        "재확인",
        "다른ai",
        "다른모델",
        "재검",
        "더블체크",
        "두번째ai",
        "별도확인",
        "다시확인",
        "독립확인",
        "테스트해",
        "검산",
        "점검해",
        "독립적으로확인",
    ]
    .iter()
    .any(|phrase| compact.contains(phrase))
}

pub(super) fn second_reader(text: &str) -> bool {
    let compact: String = text
        .to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect();
    asks_second_reader(&compact) || compact.contains("crosscheck") || compact.contains("교차검증")
}

pub(super) fn assess(s: &Value, visual: bool) -> (Scope, &'static str) {
    use Scope::*;
    let raw = models::task(s).trim().to_lowercase();
    let size = raw.chars().count();
    // Thanks are not an audit and a photo is not an authentication.
    let text = regex::Regex::new(r"감사(?:합니다|해요|드립니다|드려요|하겠습니다|했습니다)|감사\s*(?:인사|편지|카드|메일|문자|메시지|문구|의\s*말)|인증\s*샷")
        .unwrap()
        .replace_all(&raw, " ")
        .into_owned();
    // English words match from their beginning: "improve" is not "prove".
    let matches_words = |text: &str, words: &[&str]| {
        words.iter().any(|w| {
            text.match_indices(w).any(|(at, _)| {
                !w.starts_with(|c: char| c.is_ascii_alphabetic())
                    || !text[..at].ends_with(|c: char| c.is_ascii_alphabetic())
            })
        })
    };
    let has = |words: &[&str]| matches_words(&text, words);
    let code = has(&[
        "function",
        "함수",
        "snippet",
        "python",
        "파이썬",
        "코드",
        "javascript",
        "swift",
        "rust",
        "sql",
    ]);
    let kind = if s["kind"] == "document"
        || has(&["ppt", "slides", "보고서", "presentation", "슬라이드"])
    {
        "document"
    } else if crate::research::requested(&text) || has(&["research", "조사", "출처", "인용"])
    {
        "research"
    } else if code || nonempty(&s["source_index"]) {
        "code"
    } else if has(&["dataset", "analysis", "분석", "통계", "csv"]) {
        "analysis"
    } else {
        "text"
    };
    let split_text = super::course::instruction(&text);
    let split = matches_words(
        &split_text,
        &[
            "independent agents",
            "different ais",
            "서로 다른 ai",
            "parallel implementations",
            "separate workstreams",
            "cross-check sources",
            "병렬로",
            "두 ai",
            "분업",
            "협업해",
        ],
    );
    if split {
        return (Split, kind);
    }
    let translation = size <= 320
        && text.split_once(':').is_some_and(|(instruction, source)| {
            (instruction.starts_with("translate into ") || instruction.ends_with("로 번역"))
                && !source.trim().is_empty()
                && !text.contains('\n')
                && !has(&[
                    "취소해",
                    "주문해",
                    "주문하",
                    "실행",
                    "해줘",
                    "해주세요",
                    "send ",
                    "place an order",
                    "then cancel",
                    "로그인",
                    "/",
                ])
        });
    if visual
        || s["kind"] != "agent"
        || s["automatic"] != true
        || [
            "parent_run",
            "base_artifact",
            "mission",
            "source_index",
            "repair",
            "failure_evidence",
            "feedback",
            "comparison_authors",
        ]
        .iter()
        .any(|k| flag(&s[k]))
        || [
            "files",
            "deliverables",
            "previous_outputs",
            "visual_samples",
            "steps",
            "history",
        ]
        .iter()
        .any(|k| nonempty(&s[k]))
        || (has(&["주문"]) && !translation)
        || has_inputs(s)
        || (has(&["검증"]) && !has(&["교차검증", "교차 검증"]))
        || size == 0
        || size > 1200
        || matches!(kind, "document" | "research")
        || has(&[
            "/team",
            "/research",
            "https:",
            "http:",
            "review",
            "verify",
            "audit",
            "independent check",
            "look up",
            "search the web",
            "최신",
            "검색",
            "확인해",
            "실시간",
            "요금",
            "비밀번호",
            "신용",
            "배치 작업",
            "서로 다른 파일",
            "schema",
            "network",
            "send email",
            "race condition",
            "parallelism",
            "parallelize",
            "parallel processing",
            "approved",
            "competing implementations",
            "alternative answers",
            "alternative drafts",
            "대안 작성",
            "복수 시안",
            "여러 시안",
            "검토",
            "감사",
            "security",
            "authentic",
            "password",
            "secret",
            "credential",
            "encrypt",
            "payment",
            "transaction",
            "production",
            "deploy",
            "migrat",
            "delete",
            "database",
            "concurren",
            "thread safe",
            "distributed",
            "multi-file",
            "repository",
            "architecture",
            "refactor",
            "debug",
            "보안",
            "배포",
            "결제",
            "인증",
            "삭제",
            "암호",
            "마이그레이션",
            "설계",
            "디버그",
            "동시성",
            "의료",
            "법률",
            "투자",
            "medical",
            "legal",
            "financial",
            "diagnos",
            "dosage",
            "취약",
            "실행해",
            "파일로",
            "저장해",
            "install",
            "설치",
            "prove",
            "증명",
            "최적화",
        ])
    {
        return (Plan, kind);
    }
    // Tokens allow punctuation and a language/version between the quantity and function.
    let tokens: Vec<_> = text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    // Check requests for another reader before accepting a short answer.
    let compact = tokens.concat();
    // Two methods on a bounded example need not imply two authors.
    let methods = [
        "independentapproaches",
        "twomethods",
        "twoapproaches",
        "독립적인두방법",
        "두가지방법",
        "두가지방식",
        "두풀이",
    ]
    .iter()
    .any(|w| compact.contains(w));
    let inline_methods = methods
        && size <= 800
        && has(&[
            "code block",
            "코드 블록",
            "코드만",
            "no files",
            "답변만",
            "in your reply",
            "inline",
        ])
        && !has(&[
            "reviewer",
            "agent",
            "claude",
            "gemini",
            "codex",
            "gpt",
            "검토자",
            "에이전트",
            "run tests",
            "test suite",
            "실행",
            "두 명",
            "전문가",
        ]);
    if asks_second_reader(&compact) {
        return (Review, kind);
    }
    if !inline_methods && (compact.contains("crosscheck") || compact.contains("교차검증")) {
        return (Review, kind);
    }
    if methods && !inline_methods {
        return (Plan, kind);
    }
    let one_function = has(&["함수 하나", "함수 한 개", "함수 1개", "snippet"])
        || tokens.iter().enumerate().any(|(index, word)| {
            *word == "function"
                && tokens[index.saturating_sub(5)..index]
                    .iter()
                    .any(|w| matches!(*w, "a" | "an" | "one" | "single" | "1"))
        })
        || (code && size <= 220 && (has(&["함수"]) || tokens.contains(&"function")));
    // Independent functions need not have separate authors. A single inline
    // deliverable with no external dependencies may still fit one answer.
    let inline_pair = size <= 720
        && has(&["code block", "snippet", "코드 블록", "코드블록", "코드만"])
        && (has(&["함수 두 개", "함수 2개", "두 함수"])
            || (tokens.contains(&"functions")
                && (tokens.contains(&"two") || tokens.contains(&"2"))));
    // Compact, in-message transformations only. Explicit second readers,
    // tools and external evidence have already been handled above.
    let bounded = size <= 720
        && matches!(kind, "text" | "analysis")
        && !has(&[
            "file",
            "browse",
            "attachment",
            "url",
            "execute",
            "command",
            "upload",
            "download",
            "source code",
            "run ",
            "test ",
            "use a tool",
            "첨부",
            "도구",
            "명령",
            "실행",
            "문서",
            "웹",
            "파일",
            "저장",
            "검토",
            "추가 요청",
            "payment",
            "password",
            "prescription",
            "bank",
            "credit card",
            "account number",
            "health",
            "lawyer",
            "privacy",
        ])
        && ((crate::output::json_only(&text)
            && text.chars().filter(char::is_ascii_digit).count() >= 3
            && has(&[
                "extract",
                "rows ",
                "data:",
                "values:",
                "in chat",
                "계산",
                "추출",
                "데이터",
            ]))
            || (has(&["in chat", "채팅으로"])
                && has(&[
                    "short notice",
                    "short customer notice",
                    "draft a short",
                    "write a short",
                    "안내문",
                    "공지문",
                ])));
    // One short question about settled knowledge. Anything current needs a lookup.
    let question = size <= 60
        && !raw.contains('\n')
        && has(&[
            "뭐야",
            "뭔가요",
            "무엇",
            "무슨 뜻",
            "뜻이",
            "어디야",
            "어디인가",
            "누구야",
            "누구인가",
            "몇 개야",
            "차이가 뭐",
            "what does ",
            "who was ",
            "who wrote ",
            "where is ",
            "what's ",
        ])
        && !has(&[
            "오늘",
            "지금",
            "현재",
            "최근",
            "요즘",
            "올해",
            "내일",
            "어제",
            "가격",
            "환율",
            "날씨",
            "뉴스",
            "today",
            "now",
            "current",
            "latest",
            "price",
            "weather",
            "news",
            "이 파일",
            "내 ",
            "우리",
        ]);
    let simple_text = size <= 320
        && (translation
            || question
            || models::routine(s)
            || has(&[
                "안녕",
                "hello",
                "간단히 설명",
                "한 줄로",
                "한 문장",
                "짧게",
                "요약해",
                "문장 다듬",
                "바꿔 써",
                "what is ",
                "explain briefly",
                "rephrase",
                "summarize in",
                "translate ",
            ]));
    if !has(&[
        "several functions",
        "multiple functions",
        "여러 함수",
        "테스트도",
        "and tests",
        "test suite",
        "tests for",
        "테스트 코드",
        "api server",
        "parser generator",
        "interpreter",
        "compiler",
        "서버",
        "분산",
        "lock-free",
        "recursive descent",
        "최단 경로",
        "스레드",
        "다중",
        "integrate",
        "integration",
        "데이터베이스",
        "로그인",
        "인프라",
        "플랫폼",
        "oauth",
        "token signing",
        "firewall",
        "의약",
        "진단",
        "약물",
        "처방",
        "대출",
        "보험",
        "세금",
        "contract",
        "주식",
        "투약",
        "docker",
        "kubernetes",
        "/plan",
        "/goal",
        "/debate",
        "and test",
        "and implement",
        "compare",
        "비교",
        "복잡한",
        "complex system",
    ]) && (bounded
        || inline_methods
        || (kind == "code" && (one_function || inline_pair))
        || (kind == "text" && simple_text))
    {
        return (Direct, kind);
    }
    if (code || kind == "text")
        && size <= 420
        && has(&[
            "코드",
            "구현",
            "implement",
            "write a",
            "설명",
            "explain",
            "비교",
            "compare",
            "정리해",
            "초안",
        ])
    {
        return (Review, kind);
    }
    (Plan, kind)
}

pub(crate) fn fingerprint(s: &Value) -> String {
    use sha2::{Digest, Sha256};
    format!("{:x}", Sha256::digest(models::task(s).as_bytes()))
}

// Bind the decision to this run and original turn. A steer, tool, attachment,
// revision, or failed attempt invalidates it even after a checkpoint restore.
pub(crate) fn direct_answer(s: &Value) -> bool {
    let d = &s["info"]["dispatch"];
    d["route"] == "direct"
        && d["run"].is_string()
        && d["run"] == s["info"]["run_id"]
        && d["request"] == fingerprint(s)
        && s["collaboration"].is_null()
        && s["promoted_run"] != d["run"]
        && !flag(&s["mission"])
        && !flag(&s["repair"])
        && !flag(&s["failure_evidence"])
        && !has_inputs(s)
        && s["info"]["cycle"] == 1
        && super::list(&s["info"]["stages"]).len() == 1
        && s["info"]["stages"][0]["status"] == "ok"
        && super::list(&s["steps"])
            .iter()
            .all(|step| step["tool"] == "answer")
        && !nonempty(&s["info"]["review_fixes"])
}
