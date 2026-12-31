use regex::Regex;
use serde_json::{json, Value};

pub(super) const DOC_TYPES: &[&str] = &["pdf", "docx", "pptx", "xlsx", "md", "txt"];

macro_rules! re {
    ($pattern:literal) => {{
        static PATTERN: std::sync::LazyLock<::regex::Regex> =
            std::sync::LazyLock::new(|| ::regex::Regex::new($pattern).expect("intake regex"));
        &*PATTERN
    }};
}
pub(super) use re;

pub(super) fn explicit(value: &str) -> Result<Vec<&str>, String> {
    let mut formats = Vec::new();
    let mut invalid = Vec::new();
    for item in value.split(',') {
        let item = item.trim().to_ascii_lowercase();
        if item.is_empty() {
            return Err("--format has an empty value".into());
        }
        if let Some(&format) = DOC_TYPES
            .iter()
            .chain([&"code"])
            .find(|&&format| format == item)
        {
            push_unique(&mut formats, format);
        } else {
            push_unique(&mut invalid, item);
        }
    }
    if !invalid.is_empty() {
        return Err(format!(
            "unsupported --format: {} (allowed: pdf,docx,pptx,xlsx,md,txt,code)",
            invalid.join(", ")
        ));
    }
    if formats.contains(&"code") && formats.len() > 1 {
        return Err("Separate code and document requests".into());
    }
    Ok(formats)
}

fn push_unique<T: PartialEq>(values: &mut Vec<T>, value: T) {
    if !values.contains(&value) {
        values.push(value);
    }
}

fn code(text: &str) -> bool {
    if re!(r"구현\s*해|코딩\s*해|리팩[터토]링|디버깅|버그\s*(?:를\s*)?(?:수정|고쳐)|\b(?:implement|refactor|debug)\b|\bfix\s+(?:(?:the|a|this)\s+)?bugs?\b").is_match(text) {
        return true;
    }
    for found in re!(r"(?:앱|어플(?:리케이션)?|애플리케이션|프로그램|스크립트|코드|함수|클래스|모듈|라이브러리|패키지|툴|챗봇|봇|웹\s*사이트|웹\s*앱|홈페이지|서버|플러그인|매크로|크롤러|게임|(?-u:\b)(?:app|cli|api|sdk|gui)(?-u:\b))(?:\s*(?:을|를|이|가|도|좀|하나|한\s*개))*\s*(?:만들|개발|구현|짜|코딩|작성)").find_iter(text) {
        let before = &text[..found.start()];
        let after = &text[found.end()..];
        if found.as_str().starts_with("스크립트") && before.trim_end().ends_with("발표") ||
            found.as_str().starts_with("봇") && before.ends_with(|c| ('가'..='힣').contains(&c)) ||
            found.as_str().ends_with("개발") && re!(r"^\s*(?:계획|일정|보고서|문서|기획서|제안서)").is_match(after) {
            continue;
        }
        return true;
    }
    re!(r"\b(?:build|develop|code|program|write|create|make)\s+((?:[a-z0-9+#.\-]+\s+){0,3}?)(?:apps?|applications?|scripts?|programs?|websites?|web\s*apps?|cli|api|bots?|plugins?|extensions?|library|tools?|crawlers?|scrapers?|servers?|games?)\b")
        .captures_iter(text).any(|m| {
            !m[1].split_whitespace().any(|word| ["about","on","for","of","from","with","in","and","or"].contains(&word)) &&
                !re!(r"^\s+(?:(?:development|implementation)\s+)?(?:plans?|reports?|proposals?|documents?|documentation)\b").is_match(&text[m.get(0).unwrap().end()..])
        })
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Role {
    Ambiguous,
    Input,
    Output,
}

struct Mention<'a> {
    start: usize,
    end: usize,
    format: &'a str,
    strict: bool,
    role: Role,
}

fn mentions<'a>(text: &str, words: &[(&'a str, &Regex, bool)]) -> Vec<Mention<'a>> {
    let mut found = Vec::new();
    for &(format, pattern, strict) in words {
        for hit in pattern.find_iter(text) {
            let before = &text[..hit.start()];
            let after = &text[hit.end()..];
            let word = hit.as_str();
            let alnum = |c: char| c.is_ascii_alphanumeric();
            let korean = |c: char| ('가'..='힣').contains(&c);
            if (word.starts_with(alnum) && before.ends_with(alnum))
                || (word.ends_with(alnum) && after.starts_with(alnum))
                || (matches!(word, "워드" | "텍스트" | "텍스트 파일") && before.ends_with(korean))
                || (word == "워드" && after.starts_with("프레스"))
            {
                continue;
            }
            found.push(Mention {
                start: hit.start(),
                end: hit.end(),
                format,
                strict,
                role: Role::Ambiguous,
            });
        }
    }
    found.sort_by_key(|m| (m.start, std::cmp::Reverse(m.end)));
    let mut end = 0;
    found.retain(|m| {
        if m.start < end {
            return false;
        }
        end = m.end;
        true
    });
    found
}

fn input_before(text: &str) -> bool {
    re!(r"(?-u:\b)(?:from|of|read|analy[sz]e|summari[sz]e|convert|translate|review|parse|open|extract|in\s+the)(?:\s+(?:an?|the|this|that|my|our|your|attached|these|those))*\s*$").is_match(text)
}

fn analysis_after(text: &str) -> bool {
    re!(r"^\s*(?:[가-힣a-z0-9]+\s+)?(?:을|를)?\s*(?:분석|요약|번역|검토|읽|해석|정리|참고|비교|추출|파싱|확인)").is_match(text)
}

fn role(before: &str, after: &str) -> Role {
    // "PDF로 주지 말고" refuses the format, and "엑셀로 준 표" names the material.
    if re!(r"^\s*(?:파일|문서|형식)?\s*(?:(?:으로|로|은|는|을|를)\s*)?(?:(?:주|보내|만들|하|저장하|작성하|출력하|생성하|제작하|변환하|바꾸)지\s*(?:는\s*)?(?:마|말|않)|(?:주|보내|만들|하|저장하|작성하)면\s*안)").is_match(after)
        || re!(r"^\s*(?:파일|문서|형식)?\s*(?:으로|로)\s*(?:준|주신|받은|보낸|보내\s*준|보내주신|올린|저장된|저장한|저장해\s*둔|제공된|작성된|첨부된)\s").is_match(after)
    {
        return Role::Input;
    }
    if re!(r"^\s*(?:파일|문서|형식|형태|포맷|버전|format|file)?\s*(?:으로|로)").is_match(after)
        || (re!(r"^\s*(?:[가-힣a-z0-9]*?[가-힣a-z0-9&&[^로]](?:을|를)?\s+)?(?:만들|작성|생성|제작|출력|저장|뽑아|내보내|써)").is_match(after)
            && !re!(r"^\s*[가-힣a-z0-9]*(?:에서|의)(?:\s|$)").is_match(after))
        || re!(r"(?-u:\b)(?:(?:to|as|into)(?:\s+(?:an?|the))?|in|(?:make|create|generate|write|produce|export|save|build|prepare|draft|output|give)(?:\s+(?:me|us|it|them|an?|the|one|\d+|short|simple|brief|new|clean))*)\s*$").is_match(before) {
        return Role::Output;
    }
    if let Some(count) = re!(r"^\s*\d+\s*(?:장|페이지|쪽|매|슬라이드|pages?|slides?)").find(after)
    {
        return if analysis_after(&after[count.end()..]) || input_before(before) {
            Role::Input
        } else {
            Role::Output
        };
    }
    if re!(r"^\s*(?:(?:파일|문서|논문|데이터|내용|표|시트|원본|첨부)?\s*(?:을|를|에서|의|에\s*있는|안의|속의)|(?:논문|데이터|내용|원본|첨부|표|시트)\s*(?:으로|로))").is_match(after)
        || analysis_after(after) || input_before(before) {
        return Role::Input;
    }
    Role::Ambiguous
}

fn named(text: &str) -> Vec<&'static str> {
    let analysis = re!(r"검토|분석|대조|비교|확인|점검|요약|검증|읽어|읽고|피드백|평가|\b(?:review|inspect|read|check|compare|comparing|comparison|feedback|errors?|issues?|findings?|analyse|analyze|analysis|audit|summari[sz]e|summary|evaluate)\b").is_match(text);
    let mut found = mentions(
        text,
        &[
            ("pdf", re!(r"pdf|피디에프"), false),
            ("docx", re!(r"docx|(?:ms|microsoft)\s*word|워드"), false),
            ("docx", re!(r"word"), true),
            (
                "pptx",
                re!(r"pptx?|power\s*point|파워\s*포인트|피피티"),
                false,
            ),
            ("xlsx", re!(r"xlsx?|excel|엑셀"), false),
            ("md", re!(r"markdown|md|마크다운"), false),
            (
                "txt",
                re!(r"txt|(?:plain\s+)?text\s+file|plain\s+text|메모장"),
                false,
            ),
            ("txt", re!(r"텍스트(?:\s*파일)?"), true),
        ],
    );
    for hit in &mut found {
        let before = &text[..hit.start];
        let after = &text[hit.end..];
        hit.role = if crate::rules::delivered(text, hit.start..hit.end) {
            Role::Output
        } else {
            role(before, after)
        };
        if !analysis {
            continue;
        }
        if re!(r"\b(?:formulas?|errors?|issues?|data|find|found|changes?|values?|content|feedback|differences?)\s+(?:in|to)\s+(?:the\s+)?$").is_match(before)
            || re!(r"^\s*(?:파일)?\s*(?:으로|로|을|를)?\s*(?:만들|생성|저장|작성|출력|제작)지\s*마").is_match(after) {
            hit.role = Role::Input;
        } else if re!(r"^\s*(?:(?:이렇게\s*)?(?:두|한|세|\d+)\s*개로\s*(?:만들|제작|출력|저장|생성)|(?:파일|문서)?\s*(?:정확히|총)?\s*\d+\s*개(?:로|를)?\s*(?:만들|생성|작성|제작|출력|내보내))").is_match(after)
            || re!(r"(?:파일명|filename|결과물|output)\s*[:：]\s*[^\n,]*$").is_match(before) {
            hit.role = Role::Output;
        } else if before.ends_with('.') && !re!(r"^\s*(?:으로|로|을|를)?\s*(?:저장|출력|작성|제작|생성|내보내|변환|만들)").is_match(after) {
            hit.role = if re!(r"\b(?:export|save|write|create|generate|make)\s+(?:(?:as|to)\s+)?[\w.\-]+\.$").is_match(before) { Role::Output } else { Role::Input };
        } else if re!(r"^\s*(?:파일)?\s*(?:으로|로)\s*(?:검토|분석|확인|비교|대조|검증|제공된|저장된)").is_match(after) {
            hit.role = Role::Input;
        }
    }
    let mut groups = found.as_mut_slice();
    while !groups.is_empty() {
        let count = 1 + groups.windows(2).take_while(|pair| re!(r"^\s*(?:파일|문서|형식|files?|documents?|reports?|decks?|slides?|spreadsheets?)?(?:\s*(?:와|과|이랑|랑|및|하고|그리고|또는|혹은|이나|나|,|/|&|\+|\band\b|\bor\b)\s*)+(?:an?\s+|the\s+)?$").is_match(&text[pair[0].end..pair[1].start])).count();
        let (group, rest) = groups.split_at_mut(count);
        let shared = group.iter().map(|m| m.role).max().unwrap();
        group.iter_mut().for_each(|m| m.role = shared);
        groups = rest;
    }
    let outputs = found.iter().any(|m| m.role == Role::Output);
    let mut selected = Vec::new();
    for hit in found {
        if hit.role == Role::Output
            || (!outputs && !analysis && hit.role == Role::Ambiguous && !hit.strict)
        {
            push_unique(&mut selected, hit.format);
        }
    }
    selected
}

pub(super) fn infer(task: &str) -> Vec<&'static str> {
    let text = task.to_lowercase();
    if code(&text) {
        return vec!["code"];
    }
    let mut formats = named(&text);
    if !formats.is_empty() {
        return formats;
    }
    for hit in mentions(
        &text,
        &[
            (
                "pptx",
                re!(
                    r"발표\s*자료|슬라이드|프레젠테이션|프리젠테이션|presentations?|slide\s*decks?|slides?|decks?"
                ),
                false,
            ),
            ("xlsx", re!(r"가계부|스프레드\s*시트|spreadsheets?"), false),
            (
                "docx",
                re!(
                    r"보고서|리포트|레포트|문서|시나리오|기획서|계획서|제안서|reports?|documents?|scenarios?|screenplays?"
                ),
                false,
            ),
        ],
    ) {
        let after = &text[hit.end..];
        if input_before(&text[..hit.start])
            || re!(r"^\s*(?:분석|요약|번역|검토|해석|첨삭)").is_match(after)
        {
            continue;
        }
        if let Some(particle) = re!(r"^\s*(?:을|를|에서|의|에\s*대해|내용을?)").find(after)
        {
            let tail: String = after[particle.end()..].chars().take(24).collect();
            if re!(r"^[^.!?\n]{0,15}?(?:분석|요약|번역|검토|읽|해석|설명|참고|비교|추출|확인|피드백|첨삭)").find(&tail)
                .is_some_and(|matched| !re!(r"만들|작성|생성|제작|써|그려").is_match(matched.as_str())) {
                continue;
            }
        }
        push_unique(&mut formats, hit.format);
    }
    if formats.is_empty() {
        formats.push("md");
    }
    formats
}

pub(super) fn requirements(task: &str) -> Result<Value, String> {
    let text = re!(r"(?i)/(?:codex|claude|antigravity):[\w-]+")
        .replace_all(task, "")
        .to_lowercase();
    let positive = re!(
        r"만들|뽑|생성|작성|저장|출력|변환|내보내|그려|제작|바꿔|합쳐|\b(?:generate|create|make|export|convert|save|draw|produce|give|write|render|output|deliver|return)\b"
    );
    let token = re!(
        r"(?:[\p{L}\p{N}_.-]{1,200}\.)?(pdf|pptx|docx|xlsx|txt|md|csv|tsv|json|html|png|jpg|jpeg|webp|gif|wav|mp3|mp4|zip)"
    );
    let given = token.find_iter(&text).chain(
        re!(r"pptx?|power\s*point|xlsx?|excel|markdown|피디에프|워드|파워\s*포인트|피피티|엑셀|마크다운|메모장").find_iter(&text),
    );
    if !positive
        .find_iter(&text)
        .any(|m| m.as_str() != "저장" || !re!(r"^(?:된|되어)").is_match(&text[m.end()..]))
        && !given
            .into_iter()
            .any(|m| crate::rules::delivered(&text, m.range()))
        || code(&text)
    {
        return Ok(json!({}));
    }
    let mut formats = named(&text);
    for hit in token.captures_iter(&text) {
        let token = hit.get(0).unwrap();
        let before = &text[..token.start()];
        let after = &text[token.end()..];
        if before.ends_with(|c: char| c.is_ascii_alphanumeric()) || after.starts_with(|c: char| c.is_ascii_alphanumeric())
            || re!(r"^\s*(?:파일)?\s*(?:으로|로|을|를)?\s*(?:만들|(?:저장|작성|생성|제작|출력|변환)하?|내보내)지\s*(?:마|말|않)").is_match(after) {
            continue;
        }
        let dest = re!(r#"\b(?:(?:save|export|convert|render)\b[^!?;\n]{0,120}?\b(?:as|to|into|named|called)|(?:write|produce|output|create|generate|give|make|deliver|return)\b[^!?;\n]{0,120}?\b(?:as|named|called)|(?:write|output)\s+(?:(?:the|my|your)\s+)?(?:results?|summary|conclusions?|findings?|data|report|answer|output|it)\s+(?:to|into)|(?:save|write|export|create|generate|produce|deliver|return|make|give)(?:\s+me)?)\s+(?:an?\s+)?["'`]*$"#).is_match(before);
        let action = re!(r#"^["'`]*\s*(?:파일|형식)?\s*(?:으로|로|에|을|를)?\s*(?:결과(?:물)?를?\s*)?(저장|내보내|변환해|만들어|생성해|작성해|출력해|제작해)"#).find(after)
            .is_some_and(|m| !m.as_str().ends_with("저장") || !re!(r"^(?:된|되어)").is_match(&after[m.end()..]));
        if dest || action || crate::rules::delivered(&text, token.range()) || (!DOC_TYPES.contains(&&hit[1]) &&
            !(crate::rules::code_value(before) && re!(r"^\s*(?:파일|형식)?\s*(?:으로|로)?\s*(?:바꿔|변환)").is_match(after)) &&
            re!(r"^\s*(?:파일|형식)?\s*(?:으로|로|를|을)?\s*(?:만들|생성|뽑|저장|출력|내보내|바꿔|변환)").find(after).is_some_and(|m| !m.as_str().ends_with("저장") || !re!(r"^(?:된|되어)").is_match(&after[m.end()..]))) {
            push_unique(&mut formats, hit.get(1).unwrap().as_str());
        }
    }
    if formats.is_empty() && re!(r"(?:사진|이미지|그림)(?:을|를)?\s*(?:한\s*장\s*)?(?:만들|생성|뽑|그려)|\b(?:generate|create|draw)\s+(?:an?\s+)?(?:photo|image|picture)\b").is_match(&text) {
        formats.push("image");
    }
    let interactive = (formats.is_empty() || formats.contains(&"html"))
        && !re!(r"만들지|제작하지|생성하지|do not (?:create|make)|without (?:an? )?interactive").is_match(&text)
        && re!(r"(?:인터랙티브|상호작용|조작할 수 있|조절할 수 있|대화형|interactive).{0,42}(?:대시보드|그래프|차트|시뮬레|퀴즈|계산기|모형|프로토타입|dashboard|chart|graph|simulation|quiz|calculator|prototype)").is_match(&text);
    if interactive && formats.is_empty() {
        formats.push("html");
    }
    if formats.is_empty() {
        return Ok(json!({}));
    }
    let number = [
        re!(r"(?:pdf|docx|pptx|xlsx|결과물)\s*(?:파일|문서)?\s*정확히\s*(\d+)\s*개(?:야|입니다)?(?:[.!\n]|$)"),
        re!(r"(?:pdf|docx|pptx|xlsx|결과물)\s*(?:파일|문서)?\s*(?:정확히|총)?\s*(\d+)\s*개(?:를|로)?\s*(?:만들어|생성해|출력해|제작해|작성해|내보내)\s*(?:줘|주세요|주십시오|라)?(?:[.!?\n]|$)"),
        re!(r"(\d+)\s*개로\s*(?:만들|나눠|분리|저장|출력|생성)"),
        re!(r"\b(?:create|generate|make|export)\s+(\d+)\s+(?:separate\s+)?(?:pdfs?|files?|documents?)\b"),
    ].iter().find_map(|pattern| pattern.captures(&text).map(|m| m[1].parse::<usize>().unwrap_or(usize::MAX)))
        .or_else(|| re!(r"(?:pdf|docx|pptx|xlsx|html|파일|문서|결과물|보고서)(?:을|를|로|으로)?\s*(?:총\s*|각각\s*)?두\s*개로|두\s*개로\s*(?:만들|저장|생성|출력|작성|제작|뽑)|두\s*개(?:의)?\s*(?:파일|문서)로|두\s*파일로|\btwo\s+(?:separate\s+)?(?:pdfs?|files?|documents?)\b").is_match(&text).then_some(2));
    if number.is_some_and(|n| n > 20) {
        return Err("한 요청에 결과 파일은 최대 20개입니다.".into());
    }
    let mut result = json!({"formats":formats, "count":number.unwrap_or(0).max(formats.len())});
    if interactive {
        result["interactive"] = json!(true);
    }
    if let Some(n) =
        re!(r"(?:신규|예상|새로운|새)\s*(?:연습)?문제\s*(?:정확히|총)?\s*(\d+)\s*(?:문제|개|문항)")
            .captures(&text)
            .and_then(|m| m[1].parse::<usize>().ok())
            .filter(|n| (1..=500).contains(n) && formats.contains(&"pdf"))
    {
        result["questions"] = json!(n);
        if re!(r"해설|풀이").is_match(&text)
            && !re!(r"(?:해설|풀이)\s*(?:없이|제외|생략)").is_match(&text)
        {
            result["solutions"] = json!(true);
        }
    }
    if number.is_some() && re!(r"정확히|exactly").is_match(&text) {
        result["exact"] = json!(true);
    }
    let mut names = Vec::new();
    for hit in re!(r"(?i)(?:파일명|filename)\s*[:：]\s*([\p{L}\p{N}_. -]+\.(?:pdf|docx|pptx|xlsx|png|jpg))(?:\s|$)").captures_iter(task) {
        push_unique(&mut names, hit.get(1).unwrap().as_str());
    }
    if !names.is_empty() {
        result["names"] = json!(names);
    }
    Ok(result)
}

pub(super) fn separate(requirements: &Value) -> bool {
    requirements["questions"].is_number()
        || requirements["names"].is_array()
        || requirements["formats"].as_array().is_some_and(|formats| {
            requirements["count"].as_u64().unwrap_or(0) > formats.len() as u64
                || formats
                    .iter()
                    .any(|format| !DOC_TYPES.contains(&format.as_str().unwrap_or("")))
        })
}
