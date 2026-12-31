//! One definition of the names and contents a job may accept, change, publish or download.
//! Intake, pipeline, publisher and download previously kept copies, and a file accepted
//! by one of them could fail in another after all model work had finished.
use regex::Regex;
use std::sync::LazyLock;

pub(crate) const SOURCE: &str = "rb py js jsx ts tsx mjs cjs go rs swift java kt kts c cc cpp h hpp cs html css scss vue svelte sh sql md txt json yaml yml toml xml proto dart gradle pbxproj xcscheme storyboard xib csproj sln php r m mm graphql prisma cmake csv tsv geojson sha256 command svg";
pub(crate) const MEDIA: &str = "jsonl pdf xlsx pptx docx png jpg jpeg webp gif wav mp3 mp4 zip log";
const NAMED: &str = "Makefile Dockerfile Gemfile Info.plist go.mod go.sum";
const LOCKS: &str = "package-lock.json pnpm-lock.yaml yarn.lock";

// A key prefix must not continue an ordinary word such as "task-list-item-checkbox".
// The boundary is ASCII so a key directly after Hangul is still found.
macro_rules! secret {
    () => {
        r"-----BEGIN [A-Z ]*PRIVATE KEY-----|(?:(?:(?-u:\b)|_|\\[nrt]|\\u[0-9a-fA-F]{4}|%[0-9a-fA-F]{2})sk-|sk-(?:proj-|ant-))[A-Za-z0-9_-]{20,}|github_pat_[A-Za-z0-9_]{20,}|gh[pousr]_[A-Za-z0-9]{25,}|AIza[A-Za-z0-9_-]{30,}"
    };
}
pub(crate) static SECRET: LazyLock<Regex> = LazyLock::new(|| Regex::new(secret!()).unwrap());
pub(crate) static SECRET_BYTES: LazyLock<regex::bytes::Regex> =
    LazyLock::new(|| regex::bytes::Regex::new(concat!("(?-u:", secret!(), ")")).unwrap());

/// Applies to one path component.
pub(crate) static SENSITIVE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)secret|credential|password|private[_-]?key|token|\A(?:google-services\.json|vendor|node_modules|dist|build|coverage|fixtures_private)\z").unwrap()
});
static COMPONENT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\A[\p{L}\p{N}_@(\[][\p{L}\p{N} ._@+()\[\]-]*\z").unwrap());

/// In "함수의 반환값을 JSON으로 바꿔줘" the format belongs to the code, not to a file.
pub(crate) fn code_value(before: &str) -> bool {
    static CODE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)(?:함수|메서드|반환|응답|코드|변수|서버|\bapi\b)[^.!?;\n]*\z").unwrap()
    });
    CODE.is_match(before)
}

// "PDF로 주지 말고" refuses the format, and "엑셀로 준 표" names the material.
pub(crate) fn excluded_format(after: &str) -> bool {
    static REFUSED: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^\s*(?:파일|문서|형식)?\s*(?:(?:으로|로|은|는|을|를)\s*)?(?:(?:주|보내|만들|하|저장하|작성하|출력하|생성하|제작하|변환하|바꾸)지\s*(?:는\s*)?(?:마|말|않)|(?:주|보내|만들|하|저장하|작성하)면\s*안)").unwrap()
    });
    static MATERIAL: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^\s*(?:파일|문서|형식)?\s*(?:으로|로)\s*(?:(?:저장|변환|출력|작성|정리|제출|제공|첨부)(?:한|된|했던|됐던)|저장해\s*둔|준|주신|받은|보낸|보내\s*준|보내주신|올린)\s+(?P<next>[^\s.,!?]*)").unwrap()
    });
    // "PDF로 저장한 뒤 보내줘" is still to be made.
    let material = MATERIAL.captures(after).is_some_and(|found| {
        ![
            "뒤", "다음", "후", "상태", "버전", "파일", "거", "것", "걸", "채",
        ]
        .iter()
        .any(|word| found["next"].starts_with(word))
    });
    REFUSED.is_match(after) || material
}

/// What the words around a file format say about it: the user wants such a file (true), only
/// talks about the format or about an existing file (false), or neither is clear.
/// `name` is the place of the format in the text.
pub(crate) fn wish(text: &str, name: std::ops::Range<usize>) -> Option<bool> {
    macro_rules! pattern {
        ($name:ident, $text:expr) => {
            static $name: LazyLock<Regex> = LazyLock::new(|| Regex::new($text).unwrap());
        };
    }
    pattern!(NEED, r"\A[^,]{0,12}필요(?:해|합니까|한가|하)[^,]{0,3}\z");
    pattern!(END, r"[!?;\n]|\.(?:\s|\z)");
    // "PDF로 저장하는 법", "PDF가 뭐야", "CSV와 JSON 중 뭐가", "PDF 말고", "PDF로 저장한 보고서"
    pattern!(
        TALK,
        r"(?i)\A\s*(?:파일|문서|형식)?\s*(?:(?:[가-힣]{1,3}\s+)?(?:[\p{L}\p{N}]{1,6}\s*){0,2}(?:하|만드|드|쓰|여|내보내|바꾸|합치)는\s*(?:법|방법|팁|이유)|(?:(?:으로|로)\s*)?(?:저장|변환|출력|작성|편집)\s*(?:방법|(?:이|가)?\s*안\s*(?:되|돼|됩))|(?:이|가|은|는|란|이란)?\s*(?:뭐|뭔|무엇|무슨|왜\s|어떤\s*(?:형식|파일))|(?:와|과|랑|이랑|하고)?\s*[\p{L}\p{N}]{0,8}\s*(?:의\s*)?(?:차이|중\s*(?:에\s*)?(?:뭐|뭘|어느|어떤|무엇))|(?:으로|로|은|는|을|를|이|가)?\s*(?:말고|필요\s*(?:는\s*)?없|없이\s|안\s*(?:만들|줘도)|(?:만들|주|보내|저장하|생성하|작성하|출력하|변환하)지\s*(?:는\s*)?(?:말|마|않))|(?:으로|로)\s*(?:주|보내|만들|하|저장하|작성하)면\s*안|(?:으로|로)\s*(?:저장|변환|출력|작성|정리|제출|제공|첨부)(?:했|해\s*(?:둔|놓은|뒀)|되어\s*있|돼\s*있))"
    );
    pattern!(
        ABOUT_EN,
        r#"(?i)(?:\bhow\s+(?:to|do\s+(?:i|you|we)|can\s+(?:i|you|we)|should\s+(?:i|we))\s+(?:save|export|create|make|convert|generate|open|read|edit|merge|split|print)\s+(?:(?:an?|the|my|files?|to|as|into|it|this)\s+)*|\bwhat(?:\s+is|['’]s)\s+(?:an?\s+|the\s+(?:difference\s+between\s+)?)?|\bdo\s+(?:i|we)\s+(?:really\s+)?need\s+(?:an?\s+)?|\bdifference\s+between\s+(?:an?\s+)?|\b(?:is\s+it\s+better|should\s+i|which\s+is\s+better)\b[^.!?;\n]*|\bwhy\s+(?:does|do|did|is|can['’]t|won['’]t)\s+(?:the|my|this|an?)\s+|\b(?:no|not|without)\s+(?:an?\s+|any\s+)?|\b(?:do\s+not|don['’]t|never)\s+(?:give|send|make|create|need|want|write|export|save|generate|produce)\s+(?:me\s+)?(?:it\s+|this\s+)?(?:as\s+)?(?:an?\s+|the\s+|any\s+)?)["'`]*\z"#
    );
    // "이 PDF로 정리해줘" names the material.
    pattern!(
        GIVEN,
        r"(?:\A|\s)(?:이|그|저|위|해당|기존|첨부|첨부한|첨부된|올린|보낸|준)\s*\z"
    );
    pattern!(OBJECT, r"[을를]\s");
    pattern!(
        GIVE,
        r"\A\s*(?:파일|문서|형식|버전)?\s*(?:으로|로)도?\s*(?:(?:좀|다시|깔끔하게|간단히|간단하게|보기\s*좋게)\s*)*(?:(?P<work>정리|요약|번역)\s*(?:해서|하여|해)?\s*)?(?:(?:(?:보내|옮겨|바꿔|써|(?:완성|마무리)?\s*해)\s*)?(?:줘|주세요|주십시오|줄래|부탁)|받고\s*싶|(?:다운로드|다운)\s*받|필요(?:해|합니다)(?:[^?]|\z))|\A\s*(?:파일|문서)(?:을|를|도|이|가)?\s*(?:(?:하나|한\s*개|좀|다시|새로)\s*)*(?:줘|주세요|주십시오|줄래|부탁|필요(?:해|합니다)(?:[^?]|\z))"
    );
    // "PDF로 떨궈줘", "엑셀로 볼 수 있게 해줘", "PDF로 하나", "정리해서 PDF로"
    pattern!(
        INTO,
        r"\A\s*(?:파일|문서|형식|형태|포맷|버전|시트)?\s*(?:[0-9]+\s*(?:장|쪽|페이지)\s*)?(?:으로|로)(?:만|도|는)?(?:\s*(?:변환|저장|출력)?\s*(?:해|좀)?\s*\z|(?P<gap>[^.,!?;\n]{0,20}?)(?:줘|주세요|주십시오|주시|주면|줄\s*(?:래|수)|부탁|받아\s*(?:볼|보)|받을|받고|제출할|하나|한\s*(?:부|개|장)|있으면\s*좋|필요(?:해|합|하)))"
    );
    pattern!(
        OTHER,
        r"요약|번역|분석|검토|비교|확인|설명|해석|풀이|알려|답|읽|찾|계산|열어|고치|고쳐|수정|말고|(?:\A|\s)(?:안|못)\s|기능|버튼|메뉴|함수|코드|지원|하는\s|되게|하도록|되도록|에서|(?:한|된|받은|온)\s"
    );
    pattern!(
        NOUN,
        r"(?:요약|번역|분석|비교|계산|확인|설명|해석|풀이|검토|답안)\s*(?:본|표|서|집|자료|보고서|지)"
    );
    // "PDF 한 부 부탁", "PDF가 필요해", "PPT 5장짜리 필요해", "PDF랑 엑셀 둘 다 줘", "PDF면 돼"
    pattern!(
        THING,
        r"\A\s*(?:파일|문서|버전|자료)?\s*(?:[0-9]+\s*(?:장|쪽|페이지|부|개)(?:짜리|로|정도)?|한\s*(?:부|개|장)|하나)?(?:만|이|가|도|을|를|로)?\s*(?:(?:하나만|하나|좀|꼭|둘\s*다|각각|모두|다시|새로)\s*){0,2}(?:줘|주세요|주십시오|부탁|있으면\s*좋|좋겠|있어야\s*(?:해|합|돼|됩)|(?:해|만들어|뽑아|만들어서)\s*(?:줘|주세요|주십시오)|필요(?:해|합|하)|원해|원합)|\A\s*(?:파일|문서)?(?:이|으로|로)?면\s*(?:돼|됩|되|좋|충분)|\A\s*(?:파일|문서)?(?:이었|였)으면\s*(?:해|좋|합)|\A\s*(?:파일|시트|문서)?에\s*(?:넣어|담아|옮겨|정리해|저장해)\s*(?:서\s*)?(?:줘|주)|\A\s*(?:[0-9]+\s*(?:장|쪽|페이지)(?:짜리)?)?(?:을|를)?\s*(?:만들|작성하|제작하)(?:고\s|어서|여\s)"
    );
    // "이 자료로 된 요약본을 PDF로": the form "PDF로 된 요약본 줘" asks for a new file.
    pattern!(
        SHAPED,
        r"\A\s*(?:으로|로)\s*된\s+[^\s.,!?]+(?:\s+[^\s.,!?]+)?\s*(?:줘|주세요|부탁|필요(?:해|합))"
    );
    pattern!(
        WANT_EN,
        r"(?i)(?:\b(?:i|we)\s+(?:need|want|would\s+like)|\b(?:i|we)['’]d\s+like|\b(?:can|could|may)\s+(?:i|we)\s+(?:get|have)|\b(?:send|hand|give|put|turn|provide|get|prepare|deliver|build|design|draft)\b)(?P<gap>[^.!?;\n]{0,60}?)\b(?:an?|as|in|into|to|both|two)(?:\s+[a-z0-9-]+){0,2}\s*\z"
    );
    pattern!(
        SOURCE_EN,
        r"(?i)\b(?:from|of|read|analy[sz]e|summari[sz]e|translate|review|parse|open|extract|check|explain|attached|this|that|these|those|the|my|our|your)\s+(?P<next>[a-z0-9-]+\s+)?\z"
    );
    pattern!(
        OTHER_EN,
        r"(?i)\b(?:help|trouble|issues?|problems?|open|read|edit|understand|extract|summar\w*|analy\w*|review|find|check|feedback|comments?|opinions?|advice|formulas?|errors?|from|with|about)\b"
    );
    pattern!(
        PLEASE,
        r"(?i)\A\s*(?:file|version|format|copy)?\s*(?:,?\s*please\b|would\s+be\s+(?:great|nice|good|perfect|ideal|enough)\b)"
    );

    let token = text[name.clone()].to_ascii_lowercase();
    let before = &text[..name.start];
    let mut from = before.len().saturating_sub(240);
    while !before.is_char_boundary(from) {
        from += 1;
    }
    let clause = &before[from..];
    let clause = &clause[END.find_iter(clause).last().map_or(0, |end| end.end())..];
    let mut to = (name.end + 240).min(text.len());
    while !text.is_char_boundary(to) {
        to -= 1;
    }
    let after = &text[name.end..to];
    let stop = END.find(after);
    let asks = stop.is_some_and(|end| end.as_str() == "?");
    let after = &after[..stop.map_or(after.len(), |end| end.start())];

    // "합치려면 PDF 파일 필요해?" asks about the format.
    // "줄 수" can describe a reduction in size rather than a handoff.
    pattern!(
        REDUCTION,
        r"\A\s*(?:으로|로)\s*(?:하면|바꾸면|변환하면|저장하면)\s*(?:파일\s*)?(?:용량|크기)(?:이|가|은|는)?\s*(?:얼마나|얼마만큼|몇\s*%)?\s*줄\s*수"
    );
    let need = asks && (NEED.is_match(after) || REDUCTION.is_match(after));
    // A how-to can itself be the requested document.
    pattern!(
        GUIDE,
        r"\A\s*(?:파일|문서|형식)?\s*(?:으로|로)\s*[^,;]{1,40}는\s*(?:법|방법|팁)(?:을|를)?\s*(?:만들어|작성해|제작해|보내)\s*(?:줘|주세요|주십시오|줄래)"
    );
    if excluded_format(after) || need || ABOUT_EN.is_match(clause) {
        return Some(false);
    }
    if GUIDE.is_match(after) && !GIVEN.is_match(clause) {
        return Some(true);
    }
    if TALK.is_match(after) {
        return Some(false);
    }
    let given = GIVEN.is_match(clause);
    let value = ["json", "html"]
        .iter()
        .any(|format| token.ends_with(format))
        && code_value(clause);
    if given || value {
        return None;
    }
    // "보고서 PDF로 요약해줘" can mean both, "보고서를 PDF로 요약해줘" cannot.
    let give = GIVE.captures(after).is_some_and(|found| {
        found
            .name("work")
            .is_none_or(|work| work.as_str() == "정리")
            || OBJECT.is_match(clause)
    });
    let into = INTO.captures(after).is_some_and(|found| {
        // "PDF로 요약본 만들어줘" names what is to be made.
        let gap = found.name("gap").map_or("", |gap| gap.as_str());
        let gap = NOUN.replace_all(gap, "");
        !OTHER.is_match(&gap)
    });
    let thing = THING.captures(after).is_some();
    let source = SOURCE_EN.captures(clause).is_some_and(|found| {
        // "this in PDF" is not "this new PDF".
        let next = found.name("next").map_or("", |word| word.as_str().trim());
        !["as", "in", "into", "to"].contains(&next.to_ascii_lowercase().as_str())
    });
    let english = !source
        && (PLEASE.is_match(after)
            || WANT_EN
                .captures(clause)
                .is_some_and(|found| !OTHER_EN.is_match(&found["gap"])));
    (give
        || into
        || thing
        || (SHAPED.is_match(after) && !OTHER.is_match(&NOUN.replace_all(after, "")))
        || english)
        .then_some(true)
}

/// "PDF로 줘", "워드로 정리해줘", "I need this as a PDF": the file is asked for without a word
/// such as "만들어".
pub(crate) fn delivered(text: &str, name: std::ops::Range<usize>) -> bool {
    wish(text, name) == Some(true)
}

/// The format is only a topic, refused, or the form of something that exists.
pub(crate) fn talked(text: &str, name: std::ops::Range<usize>) -> bool {
    wish(text, name) == Some(false)
}

fn word(list: &str, value: &str) -> bool {
    list.split_ascii_whitespace().any(|x| x == value)
}
fn leaf(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}
fn extension(path: &str) -> String {
    leaf(path)
        .rsplit_once('.')
        .filter(|(stem, _)| !stem.is_empty())
        .map(|(_, ext)| ext.to_ascii_lowercase())
        .unwrap_or_default()
}

/// Every component is visible, relative and free of protected names.
pub(crate) fn scope(path: &str) -> bool {
    path.split('/')
        .all(|part| COMPONENT.is_match(part) && !SENSITIVE.is_match(part))
}

/// A text file that belongs to a source project.
pub(crate) fn project(path: &str) -> bool {
    path.len() <= 180
        && scope(path)
        && !word(LOCKS, leaf(path))
        && (word(SOURCE, &extension(path)) || word(NAMED, leaf(path)))
}

/// A file that an agent may deliver from its workspace.
pub(crate) fn deliverable(path: &str) -> bool {
    let ext = extension(path);
    path.len() <= 180 && scope(path) && (word(SOURCE, &ext) || word(MEDIA, &ext))
}

/// How an image reviewer sorts its findings. Shared by both review prompts.
/// The macOS preview of a Word file draws every table only as wide as its text.
pub const WORD_PREVIEW: &str = "The picture of a docx file ignores the stored width of tables and columns and draws every table only as wide as its text. Never report a narrow table, tight columns or cell texts that touch because of that picture, not even as a suggestion. The measured table widths are the truth. Without a measured width do not judge the width of a table. Report a table width only when the measured value itself is wrong for the content.";
pub const VISUAL_IMPACT: &str = "impact says why a fix is needed: clipped, unreadable, incorrect (contradicts the request or supplied material), missing (requested content is absent), wording (the facts are right and the phrasing could be clearer) or style. Put wording and style ideas in suggestion, not in fix. Suggestions are shown to the user and never cause rework.";

/// A page's required correction and its optional ideas. A finding counts as optional only
/// when the reviewer says so. One without a known impact still has to be corrected.
pub fn visual_finding(page: &serde_json::Value) -> Option<(&str, Vec<&str>)> {
    let fix = page["fix"].as_str()?.trim();
    let idea = page["suggestion"].as_str().unwrap_or_default().trim();
    let optional = matches!(page["impact"].as_str(), Some("wording" | "style"));
    let (fix, demoted) = if optional { ("", fix) } else { (fix, "") };
    let ideas = [demoted, idea]
        .into_iter()
        .filter(|text| !text.is_empty())
        .collect();
    Some((fix, ideas))
}

/// The report for a later reviewer. Optional ideas stay out, or they would come back as defects.
pub fn visual_evidence(report: &serde_json::Value) -> serde_json::Value {
    let mut report = report.clone();
    if let Some(map) = report.as_object_mut() {
        map.remove("suggestions");
    }
    report
}

/// Fields of a review that the format does not have.
pub fn unknown_fields(a: &serde_json::Value, known: &[&str]) -> Vec<String> {
    a.as_object().map_or(Vec::new(), |o| {
        o.keys()
            .filter(|k| !known.contains(&k.as_str()))
            .cloned()
            .collect()
    })
}

/// A valid item must never hide an unparsed sibling.
pub fn review_checks(v: &serde_json::Value) -> bool {
    v.as_array().is_some_and(|items| {
        !items.is_empty()
            && items
                .iter()
                .all(|x| x.as_str().is_some_and(|s| !s.trim().is_empty()))
    })
}

/// Bring a review into the requested form when nothing is lost by it. A discarded review costs
/// another call. Only accept documented, harmless metadata on a positive review.
/// Leave ambiguous fields intact so both validators can require a corrected answer.
pub fn tidy_review(a: &mut serde_json::Value, known: &[&str]) {
    use serde_json::{json, Value};
    let word = |v: &Value| match v {
        Value::String(s) => Some(s.trim().to_owned()).filter(|s| !s.is_empty()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    };
    let Some(map) = a.as_object_mut() else {
        return;
    };
    let approved = map.get("review_ok") == Some(&json!(true));
    for key in ["remaining", "checks", "limits", "decisions", "advisory"] {
        for item in map
            .get_mut(key)
            .and_then(Value::as_array_mut)
            .into_iter()
            .flatten()
        {
            let Some(fields) = item.as_object() else {
                continue;
            };
            if approved {
                // Never turn a failed or partly understood check into positive evidence.
                if key != "checks"
                    || fields.len() != 2
                    || !fields.contains_key("evidence")
                    || !["requirement", "check", "claim", "item"]
                        .iter()
                        .any(|k| fields.contains_key(*k))
                    || !fields.values().all(|v| word(v).is_some())
                {
                    continue;
                }
            }
            let first: &[&str] = if key == "remaining" {
                &["defect", "issue", "problem", "summary"]
            } else {
                &["requirement", "check", "claim", "item"]
            };
            let rest = fields.iter().filter(|(k, _)| !first.contains(&k.as_str()));
            let words: Vec<_> = first
                .iter()
                .filter_map(|k| fields.get(*k))
                .chain(rest.map(|(_, v)| v))
                .filter_map(word)
                .collect();
            // Evidence needs two parts, the requirement and what was seen. A defect needs one.
            if words.len() > usize::from(key == "checks") {
                *item = json!(words.join(": "));
            }
        }
    }
    if known.contains(&"files") && map.get("files").is_none_or(Value::is_null) {
        map.insert("files".into(), json!({}));
    }
    if map.get("edits").is_some_and(Value::is_null) {
        map.remove("edits");
    }
    let extra: Vec<_> = map
        .keys()
        .filter(|k| !known.contains(&k.as_str()))
        .cloned()
        .collect();
    let place = ["limits", "advisory"]
        .into_iter()
        .find(|k| known.contains(k))
        .unwrap_or("limits");
    for key in extra {
        let value = &map[&key];
        if approved {
            let harmless = match key.as_str() {
                "tool" | "type" | "kind" => matches!(value.as_str(), Some("finish" | "review")),
                "verdict" => matches!(value.as_str(), Some("approve" | "pass" | "approved")),
                "approve" => value.as_bool() == Some(true),
                "has_errors" | "blocked" => value.as_bool() == Some(false),
                "defect_count" => value.as_u64() == Some(0),
                "defects" => {
                    value.as_str() == Some("none") || value.as_array().is_some_and(Vec::is_empty)
                }
                "question" => value.as_str().is_some_and(|v| v.trim().is_empty()),
                "confidence" => value.as_f64().is_some_and(|v| (0.0..=1.0).contains(&v)),
                // A free-form note could be an unparsed rejection. Only move a
                // simple disclosure of an untested platform into limitations.
                "note" => value.as_str().is_some_and(|s| {
                    matches!(
                        s.strip_suffix(" not run"),
                        Some("iOS" | "Android" | "macOS" | "Windows")
                    )
                }),
                _ => false,
            };
            if !harmless {
                continue;
            }
        }
        let empty = match value {
            Value::Array(v) => v.is_empty(),
            Value::Object(v) => v.is_empty(),
            Value::String(v) => v.trim().is_empty(),
            _ => true,
        };
        let text = match value {
            Value::String(v) => v.trim().to_owned(),
            v => v.to_string(),
        };
        map.remove(&key);
        if empty || matches!(key.as_str(), "tool" | "type" | "kind" | "verdict") {
            continue;
        }
        let list = map.entry(place).or_insert_with(|| json!([]));
        if list.is_null() {
            *list = json!([]);
        }
        if let Some(list) = list.as_array_mut() {
            let text: String = text.chars().take(400).collect();
            list.push(json!(format!("{key}: {text}")));
        }
    }
}

#[test]
fn only_a_finding_marked_as_wording_or_style_is_optional() {
    use serde_json::json;
    let find = |page| {
        let page: serde_json::Value = page;
        visual_finding(&page).map(|(fix, ideas)| (fix.to_owned(), ideas.join("|")))
    };
    let pair = |fix: &str, ideas: &str| Some((fix.to_owned(), ideas.to_owned()));
    for impact in [
        "clipped",
        "unreadable",
        "incorrect",
        "missing",
        "",
        "unknown",
    ] {
        assert_eq!(
            find(json!({"fix":"A","impact":impact})),
            pair("A", ""),
            "{impact}"
        );
    }
    assert_eq!(find(json!({"fix":"A"})), pair("A", ""));
    assert_eq!(find(json!({"fix":"A","impact":["wording"]})), pair("A", ""));
    assert_eq!(
        find(json!({"fix":"A","impact":"wording","suggestion":"B"})),
        pair("", "A|B")
    );
    assert_eq!(
        find(json!({"fix":"A","impact":"clipped","suggestion":"B"})),
        pair("A", "B")
    );
    assert_eq!(find(json!({"impact":"style"})), None);
    let report = json!({"state":"checked","suggestions":["B"]});
    assert_eq!(visual_evidence(&report), json!({"state":"checked"}));
}

#[test]
fn accepted_names_stay_publishable() {
    for name in [
        "자료/측정 결과.csv",
        "내 사이트/앱.js",
        "data.TSV",
        "assets/logo.svg",
        "map.geojson",
        "run.command",
        "Makefile",
        "src/go.mod",
        "a/b/c.swift",
        "app/(shop)/[slug]/page.tsx",
        "app/@modal/page.tsx",
    ] {
        assert!(project(name), "{name}");
    }
    for name in [
        "",
        "/a.js",
        "a//b.js",
        "../a.js",
        ".env",
        ".a.js",
        "a/.git/b.js",
        "secret/a.js",
        "node_modules/a.js",
        "yarn.lock",
        "a.exe",
        "a\n.js",
        "x.pem",
        "a\\b.js",
    ] {
        assert!(!project(name), "{name:?}");
    }
    assert!(deliverable("결과 보고서.pptx") && !project("결과 보고서.pptx"));
    assert!(!deliverable("Makefile"));
}

#[test]
fn secret_prefix_does_not_match_inside_words() {
    let key = ["s", "k-proj-", &"a1B2".repeat(8)].concat();
    for text in [
        key.clone(),
        format!("\"{key}\""),
        format!("키는{key}"),
        format!("KEY_{key}"),
        format!("x={key}"),
        format!("\\n{key}"),
        format!("%3D{key}"),
    ] {
        assert!(SECRET.is_match(&text) && SECRET_BYTES.is_match(text.as_bytes()));
    }
    for text in [
        ".task-list-item-checkbox-wrapper-large",
        "https://example.com/risk-management-dashboard-panel",
        "disk-usage-overview-container-card",
    ] {
        assert!(
            !SECRET.is_match(text) && !SECRET_BYTES.is_match(text.as_bytes()),
            "{text}"
        );
    }
}
