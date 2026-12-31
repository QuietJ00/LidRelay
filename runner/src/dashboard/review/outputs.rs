use super::*;
use regex::Regex;
use std::sync::LazyLock;

const DOC: &[&str] = &["pdf", "docx", "pptx", "xlsx", "md", "txt"];
static SLASH: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)/(?:codex|claude|antigravity):[\w-]+").unwrap());
static CREATE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)만들|뽑|생성|작성|저장|출력|변환|내보내|그려|제작|바꿔|합쳐|\b(?:generate|create|make|export|convert|save|draw|produce|give|write|render|output|deliver|return)\b").unwrap()
});
static CODE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(?:implement|refactor|debug)\b|\b(?:build|develop|code|program|write|create|make)\s+(?:[a-z0-9+#.-]+\s+){0,3}(?:apps?|applications?|scripts?|programs?|websites?|web\s*apps?|cli|api|bots?|plugins?|extensions?|tools?|servers?|games?)\b|(?:앱|프로그램|함수|스크립트|코드|모듈|클래스|서버|게임)(?:을|를)?\s*(?:만들|개발|구현|짜|코딩|작성)|구현\s*해|리팩토링|디버깅").unwrap()
});
static FORMATS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)피디에프|pdf|docx|(?:ms|microsoft)\s*word|word|워드|pptx?|power\s*point|파워\s*포인트|피피티|xlsx?|excel|엑셀|markdown|마크다운|md|txt|plain\s+text|text\s+file|텍스트|메모장|png|jpe?g|webp|csv|tsv|json|html|gif|wav|mp3|mp4|zip").unwrap()
});
static OUTPUT_BEFORE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)(?:\b(?:as|to|into|named|called)\s*(?:an?\s+|the\s+)?|\b(?:make|create|generate|write|produce|export|save|render|output|give|deliver|return)(?:\s+(?:me|us|it|them|an?|the|one|\d+|separate|short|brief|new|clean))*)\s*[\"'`]*\z"#).unwrap()
});
static OUTPUT_AFTER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)\A[\"'`]*\s*(?:파일|문서|형식|형태|포맷)?\s*(?:(?:으로|로)|(?:을|를)?\s*(?:만들|작성|생성|제작|출력|저장|뽑|내보내|변환)|\d+\s*(?:장|페이지|쪽|매|슬라이드|pages?|slides?))"#).unwrap()
});
static INPUT_BEFORE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(?:from|of|read|analy[sz]e|summari[sz]e|convert|translate|review|parse|open|extract|in\s+the)(?:\s+(?:an?|the|this|that|my|our|your|attached|these|those))*\s*\z").unwrap()
});
static INPUT_AFTER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\A\s*(?:파일|문서|논문|데이터|내용|표|시트|원본|첨부)?\s*(?:을|를|에서|의|에\s*있는|안의|속의|분석|요약|번역|검토|읽|정리|참고|비교|추출|확인)").unwrap()
});
static ANALYSIS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)검토|분석|대조|비교|확인|점검|요약|검증|읽어|읽고|피드백|평가|\b(?:review|inspect|read|check|compare|feedback|errors?|issues?|findings?|analy[sz]e|analysis|audit|summari[sz]e|summary|evaluate)\b").unwrap()
});
static JOIN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\A\s*(?:파일|문서|형식|files?|documents?)?\s*(?:(?:와|과|이랑|랑|하고|및|그리고|또는|,|/|&|\+|and|or)\s*)+(?:an?\s+|the\s+)?\z").unwrap()
});
static NO_OUTPUT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\A\s*(?:파일)?\s*(?:으로|로|을|를)?\s*(?:만들|생성|저장|작성|출력|제작)지\s*마")
        .unwrap()
});
static SOURCE_AFTER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"\A\s*(?:파일)?\s*(?:으로|로)\s*(?:검토|분석|확인|비교|대조|검증|제공된|저장된|저장되어)",
    )
    .unwrap()
});
static COUNT_AFTER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\A\s*(?:이렇게\s*)?(?:두|한|세|\d+)\s*개로\s*(?:만들|제작|출력|저장|생성)")
        .unwrap()
});
static NAME_BEFORE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(?:파일명|filename|결과물|output)\s*[:：]\s*[^\n,]*\z|\b(?:save|export|convert|render|write|create|generate|make)\s+[^!?;\n]{0,120}?(?:\b(?:as|to|into|named|called)\s+)?[\pL\pN_.-]+\.\z").unwrap()
});
static COUNT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(?:pdf|docx|pptx|xlsx|결과물)\s*(?:파일|문서)?\s*(?:정확히|총)?\s*([0-9]+)\s*개(?:야|입니다|(?:를|로)?\s*(?:만들어|생성해|출력해|제작해|작성해|내보내))|([0-9]+)\s*개로\s*(?:만들|나눠|분리|저장|출력|생성)|\b(?:create|generate|make|export)\s+([0-9]+)\s+(?:separate\s+)?(?:pdfs?|files?|documents?)\b").unwrap()
});
static TWO: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)두\s*개로|두\s*파일로|\btwo\s+(?:separate\s+)?(?:pdfs?|files?|documents?)\b")
        .unwrap()
});
static QUESTIONS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?:신규|예상|새로운|새)\s*(?:연습)?문제\s*(?:정확히|총)?\s*([0-9]+)\s*(?:문제|개|문항)",
    )
    .unwrap()
});
static NAMES: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(?:파일명|filename)\s*[:：]\s*([\pL\pN_. -]+\.(?:pdf|docx|pptx|xlsx|png|jpg))(?:\s|\z)").unwrap()
});
static INTERACTIVE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(?:인터랙티브|상호작용|조작할 수 있|조절할 수 있|대화형|interactive).{0,42}(?:대시보드|그래프|차트|시뮬레|퀴즈|계산기|모형|프로토타입|dashboard|chart|graph|simulation|quiz|calculator|prototype)").unwrap()
});
static NO_INTERACTIVE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)만들지|제작하지|생성하지|do not (?:create|make)|without (?:an? )?interactive")
        .unwrap()
});
static IMAGE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(?:사진|이미지|그림)(?:을|를)?\s*(?:한\s*장\s*)?(?:만들|생성|뽑|그려)|(?:generate|create|draw)\s+(?:an?\s+)?(?:photo|image|picture)\b").unwrap()
});

fn format(word: &str) -> &str {
    match word {
        "피디에프" => "pdf",
        "word" | "워드" => "docx",
        "ppt" | "피피티" => "pptx",
        "xls" | "excel" | "엑셀" => "xlsx",
        "markdown" | "마크다운" => "md",
        "텍스트" | "메모장" => "txt",
        _ if word.ends_with("word") => "docx",
        _ if word.starts_with("power") || word.starts_with("파워") => "pptx",
        _ if word.starts_with("plain") || word.starts_with("text") => "txt",
        _ => word,
    }
}

pub(super) fn requirements(turn: &str) -> Reply<Value> {
    let cleaned = SLASH.replace_all(turn, "").to_lowercase();
    let delivered = |hit: regex::Match| crate::rules::delivered(&cleaned, hit.range());
    if !(CREATE.is_match(&cleaned) || FORMATS.find_iter(&cleaned).any(delivered))
        || CODE.is_match(&cleaned)
    {
        return Ok(json!({}));
    }
    let mut matches = Vec::new();
    let analysis = ANALYSIS.is_match(&cleaned);
    for item in FORMATS.find_iter(&cleaned) {
        let before = &cleaned[..item.start()];
        let after = &cleaned[item.end()..];
        if before
            .bytes()
            .last()
            .is_some_and(|b| b.is_ascii_alphanumeric())
            || after
                .bytes()
                .next()
                .is_some_and(|b| b.is_ascii_alphanumeric())
        {
            continue;
        }
        let excluded = NO_OUTPUT.is_match(after)
            || SOURCE_AFTER.is_match(after)
            || crate::rules::talked(&cleaned, item.range());
        let positive = !excluded
            && (OUTPUT_BEFORE.is_match(before)
                || OUTPUT_AFTER.is_match(after)
                || delivered(item)
                || COUNT_AFTER.is_match(after)
                || NAME_BEFORE.is_match(before));
        let input =
            excluded || (INPUT_BEFORE.is_match(before) || INPUT_AFTER.is_match(after)) && !positive;
        matches.push((item, positive, input));
    }
    let mut formats = Vec::new();
    let mut ambiguous = Vec::new();
    let mut start = 0;
    while start < matches.len() {
        let mut end = start + 1;
        while end < matches.len()
            && JOIN.is_match(&cleaned[matches[end - 1].0.end()..matches[end].0.start()])
        {
            end += 1;
        }
        let group = &matches[start..end];
        let positive = group.iter().any(|(_, positive, _)| *positive);
        let input = group.iter().any(|(_, _, input)| *input);
        for (item, _, _) in group {
            let mapped = format(item.as_str());
            if positive && !formats.contains(&mapped) {
                formats.push(mapped);
            } else if !input
                && !analysis
                && DOC.contains(&mapped)
                && !matches!(item.as_str(), "word" | "텍스트")
                && !ambiguous.contains(&mapped)
            {
                ambiguous.push(mapped);
            }
        }
        start = end;
    }
    if formats.is_empty() {
        formats = ambiguous;
    }
    if formats.is_empty() && IMAGE.is_match(&cleaned) {
        formats.push("image");
    }
    let interactive = (formats.is_empty() || formats.contains(&"html"))
        && INTERACTIVE.is_match(&cleaned)
        && !NO_INTERACTIVE.is_match(&cleaned);
    if interactive && formats.is_empty() {
        formats.push("html");
    }
    if formats.is_empty() {
        return Ok(json!({}));
    }
    let declared = COUNT
        .captures(&cleaned)
        .and_then(|m| m.iter().skip(1).flatten().next())
        .map(|m| m.as_str().parse::<usize>().unwrap_or(usize::MAX))
        .or_else(|| TWO.is_match(&cleaned).then_some(2));
    let count = declared.unwrap_or(0).max(formats.len());
    if count > 20 {
        return Err("한 요청에 결과 파일은 최대 20개입니다.".into());
    }
    let mut value = json!({"formats":formats,"count":count});
    if interactive {
        value["interactive"] = json!(true);
    }
    if declared.is_some() && (cleaned.contains("정확히") || cleaned.contains("exactly")) {
        value["exact"] = json!(true);
    }
    if formats.contains(&"pdf") {
        if let Some(n) = QUESTIONS
            .captures(&cleaned)
            .and_then(|m| m[1].parse::<u64>().ok())
            .filter(|n| (1..=500).contains(n))
        {
            value["questions"] = json!(n);
            if (cleaned.contains("해설") || cleaned.contains("풀이"))
                && !["없이", "제외", "생략"].iter().any(|x| cleaned.contains(x))
            {
                value["solutions"] = json!(true);
            }
        }
    }
    let mut names = Vec::new();
    for name in NAMES
        .captures_iter(turn)
        .filter_map(|m| m.get(1))
        .map(|m| m.as_str())
    {
        if !names.contains(&name) {
            names.push(name);
        }
    }
    if !names.is_empty() {
        value["names"] = json!(names);
    }
    Ok(value)
}

pub(super) fn separate(req: &Value) -> bool {
    let formats = array(&req["formats"]);
    truth(&req["questions"])
        || truth(&req["names"])
        || req["count"].as_u64().unwrap_or(0) > formats.len() as u64
        || formats.iter().any(|v| !DOC.contains(&string(v)))
}

#[cfg(test)]
#[test]
fn requested_output_fixtures() {
    for (request, expected) in [
        ("이 png로 뭐가 보이는지 설명해줘", json!({})),
        ("csv 파일로 저장된 데이터 분석해줘", json!({})),
        (
            "10개 파일을 하나의 pdf로 합쳐줘",
            json!({"formats":["pdf"],"count":1}),
        ),
        (
            "완벽 요약정리 PDF/ 기출 풀이 PDF 이렇게 두개로 만들어줘",
            json!({"formats":["pdf"],"count":2}),
        ),
        ("CSV로 저장해줘", json!({"formats":["csv"],"count":1})),
        (
            "Export the figure as chart.png",
            json!({"formats":["png"],"count":1}),
        ),
    ] {
        assert_eq!(requirements(request).unwrap(), expected, "{request}");
    }
    assert!(requirements("PDF 21개로 만들어줘").is_err());
}

#[cfg(test)]
#[test]
fn a_format_asked_for_without_a_making_word_is_required() {
    for (turn, formats) in [
        ("회의록을 분석해서 PDF로 줘", json!(["pdf"])),
        ("PDF로 주지 말고 워드로 줘", json!(["docx"])),
        ("회의록을 워드로 정리해줘", json!(["docx"])),
        ("보고서를 PDF로 해줘", json!(["pdf"])),
        ("회의록을 워드로 써줘", json!(["docx"])),
        ("매출 표를 분석해서 엑셀로 받고 싶어", json!(["xlsx"])),
        ("회의록 요약해서 PDF 파일 하나 줘", json!(["pdf"])),
        ("이 데이터를 엑셀로 옮겨줘", json!(["xlsx"])),
        ("설문 응답을 엑셀로 정리해줘", json!(["xlsx"])),
        ("자료를 엑셀로 정리해 주세요", json!(["xlsx"])),
        ("이 내용을 CSV 파일로 보내줘", json!(["csv"])),
        ("PDF로 요리하는 법 만들어줘", json!(["pdf"])),
        ("보고서를 PDF로 번역해줘", json!(["pdf"])),
        ("결과는 PDF와 DOCX로 부탁해", json!(["pdf", "docx"])),
    ] {
        assert_eq!(requirements(turn).unwrap()["formats"], formats, "{turn}");
    }
    for turn in [
        "이 PDF로 정리해줘",
        "PDF로 해석해줘",
        "이 PDF 파일 좀 봐줘",
        "합치려면 PDF 파일 필요해?",
        "합치려면 PDF 파일 필요해요?",
        "PDF로 하면 용량이 얼마나 줄 수 있어?",
        "PDF로 저장하는 법",
        "PDF로 주신 자료를 설명해줘",
        "첨부한 엑셀로 정리해줘",
        "보고서 PDF로 요약해줘",
        "PDF로 된 자료를 검토해줘",
        "CSV로 준 데이터를 분석해줘",
    ] {
        assert_eq!(requirements(turn).unwrap(), json!({}), "{turn}");
    }
}
