use super::*;

const FORMATS: &str =
    "pdf|pptx?|docx|xlsx?|txt|md|csv|tsv|json|html|png|jpg|jpeg|webp|gif|wav|mp3|mp4|zip";
static CREATE: LazyLock<regex::Regex> = LazyLock::new(|| {
    re(
        r"(?i)만들|뽑|생성|작성|저장|출력|변환|내보내|그려|제작|바꿔|합쳐|\b(?:generate|create|make|export|convert|save|draw|produce|give|write|render|output|deliver|return)\b",
    )
});
static MENTION: LazyLock<regex::Regex> = LazyLock::new(|| {
    re(&format!(
        r"(?i)\b(?:[\p{{L}}\p{{N}}_.-]{{1,200}}\.)?({FORMATS}|power\s*point|(?:ms|microsoft)\s*word|excel|markdown|(?:plain\s+)?text\s+file|plain\s+text)s?(?-u:\b)|(피디에프|워드|파워\s*포인트|피피티|엑셀|마크다운|메모장)"
    ))
});
static BEFORE: LazyLock<regex::Regex> = LazyLock::new(|| {
    re(
        r#"(?i)(?:\b(?:save|export|convert|render|write|produce|output|create|generate|give|make|deliver|return)\b[^!?;\n]{0,120}?\b(?:as|to|into|named|called)\s+(?:an?\s+)?|\b(?:save|write|export|create|generate|produce|deliver|return|make|give)\s+(?:me\s+|it\s+)?(?:an?\s+)?(?:(?:exactly\s+)?(?:[0-9]+|two)\s+(?:separate\s+)?)?|(?:파일명|filename|결과물|output)\s*[:：]\s*[^\n,]{0,180})["'`]*\z"#,
    )
});
static AFTER: LazyLock<regex::Regex> = LazyLock::new(|| {
    re(
        r#"(?i)\A["'`]*\s*(?:파일|문서|형식)?\s*(?:으로|로|에|을|를)?도?\s*(?:(?:결과(?:물)?를?|이렇게)\s*)?(?:(?:(?:정확히|총)\s*)?(?:[0-9]+|한|두|세)\s*(?:개|장|쪽|페이지)(?:짜리)?(?:으로|로|를|을)?\s*)?(?:저장|내보내|변환해|만들어|합쳐|생성해|작성해|출력해|제작해|뽑아)"#,
    )
});
static INPUT: LazyLock<regex::Regex> = LazyLock::new(|| {
    re(
        r"(?i)\A\s*(?:파일|형식)?\s*(?:으로|로|을|를)?\s*(?:저장된|저장되어|제공된|분석해|검토해|확인해|설명해|(?:만들|저장하|생성하|작성하|출력하|변환하|내보내)지\s*(?:마|말|않))",
    )
});
static NEGATIVE: LazyLock<regex::Regex> = LazyLock::new(|| {
    re(
        r"(?i)\b(?:do not|don't|never)\s+(?:create|make|generate|produce|save|export|write)\b[^!?;\n]*\z",
    )
});
static WANT_IMAGE: LazyLock<regex::Regex> = LazyLock::new(|| {
    re(
        r"(?i)(?:사진|이미지|그림)(?:을|를)?\s*(?:한\s*장\s*)?(?:만들|생성|뽑|그려)|\b(?:generate|create|draw)\s+(?:an?\s+)?(?:photo|image|picture)\b",
    )
});
static WANT_INTERACTIVE: LazyLock<regex::Regex> = LazyLock::new(|| {
    re(
        r"(?i)(?:인터랙티브|상호작용|조작할 수 있|조절할 수 있|대화형|interactive).{0,42}(?:대시보드|그래프|차트|시뮬레|퀴즈|계산기|모형|프로토타입|dashboard|chart|graph|simulation|quiz|calculator|prototype)",
    )
});
static COUNT: LazyLock<regex::Regex> = LazyLock::new(|| {
    re(
        r"(?i)(?:pdf|docx|pptx|xlsx|결과물)\s*(?:파일|문서)?\s*정확히\s*([0-9]+)\s*개(?:야|입니다)?(?:[.!\n]|$)|(?:pdf|docx|pptx|xlsx|결과물)\s*(?:파일|문서)?\s*(?:정확히|총)?\s*([0-9]+)\s*개(?:를|로)?\s*(?:만들어|생성해|출력해|제작해|작성해|내보내)\s*(?:줘|주세요|주십시오|라)?(?:[.!?\n]|$)|([0-9]+)\s*개로\s*(?:만들|나눠|분리|저장|출력|생성)|\b(?:create|generate|make|export)\s+(?:exactly\s+)?([0-9]+)\s+(?:separate\s+)?(?:pdfs?|docx|pptx?|xlsx?|csv|html|png|jpe?g|gif|webp|txt|md|mp4|mp3|wav|tsv|json|zip|files?|documents?)\b",
    )
});
static EXPLICIT_NAME: LazyLock<regex::Regex> = LazyLock::new(|| {
    re(r"(?i)(?:파일명|filename)\s*[:：]\s*([\p{L}\p{N}_. -]+?\.(?:pdf|docx|pptx|xlsx|png|jpg))\b")
});

/// The files that a code request asks for besides what its program reads or writes.
pub(super) fn besides_program(text: &str) -> Result<Value> {
    static IMAGE: LazyLock<regex::Regex> =
        LazyLock::new(|| re(r"(?i)이미지|사진|그림|\b(?:photo|image|picture)s?\b"));
    // "CSV로 저장하는 기능", "CSV export button"
    static AFTER: LazyLock<regex::Regex> = LazyLock::new(|| {
        re(
            r"(?i)\A([^.,!?\n]{0,40}?)(?:기능|버튼|메뉴|옵션|함수|메서드|클래스|모듈|파서|엔드포인트|스크립트|프로그램|코드|지원|하도록|되도록|하게|되게)|\A(\s+(?:file\s+)?)(?:api|export|import|upload|download|parser|reader|writer|button|endpoint|support|option|feature|function|script)\b",
        )
    });
    // "a parser that converts to JSON"
    static BEFORE: LazyLock<regex::Regex> = LazyLock::new(|| {
        re(
            r"(?i)(?:\b(?:write|create|add|make|implement)\s+an?\s+(?:\w+\s+){0,2}(?:parser|reader|writer|function|method|class|module|feature|button|endpoint|script|command|option|program)\s+(?:that|which|to)|\badd\s+support\s+for)\b([^,!?;\n]{0,80})\z",
        )
    });
    // Another step or another result starts here, so the words after it say nothing about this file.
    static STEP: LazyLock<regex::Regex> = LazyLock::new(|| {
        re(
            r"(?i)하고|해서|하여|(?:^|\s|한)(?:뒤|다음|후)\s|면서|어서|만들|[해어]\s*(?:줘|주)|\.\s|\A\s*(?:파일|문서|보고서|발표\s*자료)?\s*(?:와|과|랑|이랑|및)\s|\b(?:and|then|also|plus|with|using)\b",
        )
    });
    static RUN: LazyLock<regex::Regex> =
        LazyLock::new(|| re(r"(?i)\A[^.!?\n]{0,40}\b(?:and|then)\s+(?:run|execute)\s+it\b"));
    static NEXT: LazyLock<regex::Regex> = LazyLock::new(|| {
        re(&format!(
            r"(?i)\A\s*(?:와|과|랑|이랑|및|,|/|and|or)\s*(?:{FORMATS}|엑셀|워드|이미지)(?-u:\b)?"
        ))
    });
    let mut kept = String::with_capacity(text.len());
    let mut end = 0;
    let mut hits: Vec<_> = MENTION
        .find_iter(text)
        .chain(IMAGE.find_iter(text))
        .map(|m| m.range())
        .collect();
    hits.sort_by_key(|r| r.start);
    let mut html = false;
    for hit in hits {
        if hit.start < end {
            continue;
        }
        let near = |pattern: &regex::Regex, part: &str| {
            pattern
                .captures(part)
                .and_then(|c| c.iter().skip(1).flatten().next())
                .is_some_and(|gap| !STEP.is_match(gap.as_str()))
        };
        // "CSV와 JSON으로 저장하는 기능": the last format of a list decides for all of them.
        let mut last = hit.end;
        // The limit keeps a pasted list fast.
        for _ in 0..10 {
            last += NEXT.find(&text[last..]).map_or(0, |joined| joined.end());
        }
        let mut from = hit.start.saturating_sub(300);
        while !text.is_char_boundary(from) {
            from += 1;
        }
        if near(&AFTER, &text[last..])
            || near(&BEFORE, &text[from..hit.start]) && !RUN.is_match(&text[hit.end..])
        {
            kept.push_str(&text[end..hit.start]);
            end = hit.end;
        } else {
            html |= text[hit.clone()].to_ascii_lowercase().contains("html");
        }
    }
    kept.push_str(&text[end..]);
    let req = requirements(&kept)?;
    // An interactive screen can be written in any source language of the project.
    Ok(if req["interactive"] == true && !html {
        json!({})
    } else {
        req
    })
}

/// The file extension behind the name of a format.
fn format_of(hit: &regex::Captures) -> String {
    let token = hit
        .get(1)
        .or_else(|| hit.get(2))
        .expect("format token")
        .as_str()
        .to_ascii_lowercase();
    let compact: String = token.chars().filter(|c| !c.is_whitespace()).collect();
    match compact.as_str() {
        "피디에프" => "pdf",
        "msword" | "microsoftword" | "워드" => "docx",
        "ppt" | "powerpoint" | "파워포인트" | "피피티" => "pptx",
        "xls" | "excel" | "엑셀" => "xlsx",
        "markdown" | "마크다운" => "md",
        "textfile" | "plaintextfile" | "plaintext" | "메모장" => "txt",
        _ => token.as_str(),
    }
    .to_owned()
}

/// Where the text names a file format.
pub fn mentions(text: &str) -> impl Iterator<Item = std::ops::Range<usize>> + '_ {
    MENTION.find_iter(text).map(|hit| hit.range())
}

/// The formats that the text names. False when its words clearly do not ask for such a file.
pub fn mentioned(text: &str) -> Vec<(String, bool)> {
    let mut found = Vec::<(String, bool)>::new();
    for hit in MENTION.captures_iter(text) {
        let format = format_of(&hit);
        if found.iter().any(|(name, open)| *open && *name == format) {
            continue;
        }
        let open = !crate::rules::talked(text, hit.get(0).expect("whole match").range());
        match found.iter_mut().find(|(name, _)| *name == format) {
            Some(row) => row.1 |= open,
            None => found.push((format, open)),
        }
    }
    // "Word" alone is also an ordinary word, so only its capital letter makes it a format.
    static WORD: LazyLock<regex::Regex> = LazyLock::new(|| re(r"\bWord\b"));
    if WORD.is_match(text) && !found.iter().any(|(name, _)| name == "docx") {
        found.push(("docx".into(), true));
    }
    found
}

/// Infer file requirements from the current turn when the caller has not classified it yet.
pub fn requirements(text: &str) -> Result<Value> {
    static ROUTE: LazyLock<regex::Regex> =
        LazyLock::new(|| re(r"(?i)/(?:codex|claude|antigravity):[\w-]+"));
    static TWO: LazyLock<regex::Regex> = LazyLock::new(|| {
        re(
            r"(?i)(?:pdf|docx|pptx|xlsx|html|파일|문서|결과물|보고서)(?:을|를|로|으로)?\s*(?:총\s*|각각\s*)?두\s*개로|두\s*개로\s*(?:만들|저장|생성|출력|작성|제작|뽑)|두\s*개(?:의)?\s*(?:파일|문서)로|두\s*파일로|\btwo\s+(?:separate\s+)?(?:pdfs?|docx|pptx?|xlsx?|csv|html|png|jpe?g|gif|webp|txt|md|mp4|mp3|wav|tsv|json|zip|files?|documents?)\b",
        )
    });
    static JOIN: LazyLock<regex::Regex> =
        LazyLock::new(|| re(r"(?i)\A\s*(?:[/,·+&]|and\b|또는|및|와|과|이랑|랑|하고)"));
    let turn = ROUTE.replace_all(text, "");
    let turn = turn.trim();
    let delivered = |hit: regex::Match| crate::rules::delivered(turn, hit.range());
    if !CREATE.is_match(turn) && !MENTION.find_iter(turn).any(delivered) {
        return Ok(json!({}));
    }
    let mut formats = Vec::<String>::new();
    let mut pending = Vec::<String>::new();
    let mut prior = 0;
    let mut wished = false;
    for hit in MENTION.captures_iter(turn) {
        let whole = hit.get(0).expect("whole match");
        let after = &turn[whole.end()..];
        let before = &turn[..whole.start()];
        let clause = before
            .rsplit(['.', '!', '?', ';', '\n'])
            .next()
            .unwrap_or("");
        let joined = JOIN.is_match(&turn[prior..whole.start()]);
        if !joined {
            pending.clear();
        }
        prior = whole.end();
        if INPUT.is_match(after)
            || NEGATIVE.is_match(clause)
            || crate::rules::talked(turn, whole.range())
        {
            pending.clear();
            wished = false;
            continue;
        }
        let format = format_of(&hit);
        // "both PDF and Word": the words before the first name count for the second one too.
        wished = delivered(whole) || (joined && wished);
        if BEFORE.is_match(before) || AFTER.is_match(after) || wished {
            pending.push(format);
            for format in pending.drain(..) {
                if !formats.contains(&format) {
                    formats.push(format);
                }
            }
        } else {
            pending.push(format);
        }
    }

    if crate::output::inline_json(turn) {
        formats.retain(|fmt| *fmt != "json");
    }
    if formats.is_empty()
        && WANT_IMAGE.is_match(turn)
        && !re(r"만들지|생성하지|그리지|(?i)do not|don't").is_match(turn)
    {
        formats.push("image".into());
    }
    let interactive = WANT_INTERACTIVE.is_match(turn)
        && !re(r"(?i)만들지|제작하지|생성하지|do not (?:create|make)|without (?:an? )?interactive")
            .is_match(turn)
        && (formats.is_empty() || formats.iter().any(|f| f == "html"));
    if interactive && formats.is_empty() {
        formats.push("html".into());
    }
    if formats.is_empty() {
        return Ok(json!({}));
    }
    let count = COUNT
        .captures(turn)
        .and_then(|c| c.iter().skip(1).flatten().next())
        .map(|m| m.as_str())
        .or_else(|| TWO.is_match(turn).then_some("2"));
    let n = count
        .map(|n| n.parse::<usize>().unwrap_or(usize::MAX))
        .unwrap_or(0);
    if n > MAX_FILES {
        return Err("한 요청에 결과 파일은 최대 20개입니다.".into());
    }
    let mut req = json!({"formats":formats,"count":n.max(formats.len())});
    if interactive {
        req["interactive"] = json!(true);
    }
    if count.is_some() && re("(?i)정확히|exactly").is_match(turn) {
        req["exact"] = json!(true);
    }
    let questions = re(
        r"(?:신규|예상|새로운|새)\s*(?:연습)?문제\s*(?:정확히|총)?\s*([0-9]+)\s*(?:문제|개|문항)",
    )
    .captures(turn)
    .and_then(|c| c[1].parse::<usize>().ok())
    .filter(|n| (1..=500).contains(n));
    if let Some(n) = questions.filter(|_| formats.iter().any(|f| f == "pdf")) {
        req["questions"] = json!(n);
        if re("해설|풀이").is_match(turn)
            && !re(r"(?:해설|풀이)\s*(?:없이|제외|생략)").is_match(turn)
        {
            req["solutions"] = json!(true);
        }
    }
    let mut names = Vec::new();
    for c in EXPLICIT_NAME.captures_iter(turn) {
        let name = c.get(1).expect("filename").as_str().trim();
        if !names.contains(&name) {
            names.push(name);
        }
    }
    if !names.is_empty() {
        req["names"] = json!(names);
    }
    Ok(req)
}
