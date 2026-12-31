use super::common::*;
use serde_json::{json, Value};
use std::path::Path;

const DOCS: &[&str] = &["pdf", "docx", "pptx", "xlsx", "md", "txt"];

pub(super) fn analysis(text: &str) -> bool {
    re!(r"(?i)검토|분석|대조|비교|확인|점검|요약|검증|읽어|읽고|피드백|평가|\b(?:review|inspect|read|check|compar(?:e|ing|ison)|feedback|errors?|issues?|findings?|analy[sz]e|analysis|audit|summari[sz]e|summary|evaluate)\b").is_match(text)
}

fn code(text: &str) -> bool {
    re!(r"(?i)구현\s*해|코딩\s*해|리팩[터토]링|디버깅|버그\s*(?:를\s*)?(?:수정|고쳐)|\b(?:implement|refactor|debug|fix\s+(?:(?:the|a|this)\s+)?bugs?)\b").is_match(text)
        || re!(r"(?i)(?:앱|어플(?:리케이션)?|애플리케이션|프로그램|스크립트|코드|함수|클래스|모듈|라이브러리|패키지|툴|챗봇|봇|웹\s*사이트|웹\s*앱|홈페이지|서버|플러그인|매크로|크롤러|게임|\b(?:app|cli|api|sdk|gui)\b)(?:\s*(?:을|를|이|가|도|좀|하나|한\s*개))*\s*(?:만들|개발|구현|짜|코딩|작성)").find_iter(text).any(|m| {
            !text[..m.start()].trim_end().ends_with("발표")
                && !re!(r"\A\s*(?:계획|일정|보고서|문서|기획서|제안서)").is_match(&text[m.end()..])
        })
        || re!(r"(?i)\b(?:build|develop|code|program|write|create|make)\s+((?:[a-z0-9+#.-]+\s+){0,3})(?:apps?|applications?|scripts?|programs?|websites?|web\s*apps?|cli|api|bots?|plugins?|extensions?|library|tools?|crawlers?|scrapers?|servers?|games?)\b").captures_iter(text).any(|m| {
            !m[1].split_whitespace().any(|w| ["about", "on", "for", "of", "from", "with", "in", "and", "or"].contains(&w))
                && !re!(r"(?i)\A\s+(?:(?:development|implementation)\s+)?(?:plans?|reports?|proposals?|documents?|documentation)\b").is_match(&text[m.get(0).unwrap().end()..])
        })
}

#[derive(Clone, Copy, PartialEq)]
enum Role {
    Output,
    Input,
    Ambiguous,
}

struct Mention<'a> {
    format: &'a str,
    start: usize,
    end: usize,
    strict: bool,
    role: Role,
}

fn role(before: &str, after: &str, review: bool, media: bool) -> Role {
    if re!(r"\A\s*(?:파일)?\s*(?:으로|로|을|를)?\s*(?:만들|생성|저장|작성|출력|제작)지\s*마|\A\s*(?:파일)?\s*(?:으로|로)\s*(?:검토|분석|확인|비교|대조|검증|제공된|저장된|저장되어)").is_match(after)
        || (review && re!(r"\b(?:formulas?|errors?|issues?|data|find|found|changes?|values?|content|feedback|differences?)\s+(?:in|to)\s+(?:the\s+)?\z").is_match(before))
    {
        return Role::Input;
    }
    if re!(r#"\b(?:save|export|convert|render)\b[^!?;\n]{0,120}?\b(?:as|to|into|named|called)\s+(?:an?\s+)?["'`]*\z|\b(?:write|produce|output|create|generate|give|make|deliver|return)\b[^!?;\n]{0,120}?\b(?:as|named|called)\s+(?:an?\s+)?["'`]*\z|\b(?:write|output)\s+(?:(?:the|my|your)\s+)?(?:results?|summary|conclusions?|findings?|data|report|answer|output|it)\s+(?:to|into)\s+["'`]*\z"#).is_match(before)
        || re!(r#"\b(?:make|create|generate|write|produce|export|save|build|prepare|draft|output|give|render|deliver|return)(?:\s+(?:me|us|it|them|an?|the|one|[0-9]+|short|simple|brief|new|clean|separate))*\s+["'`]*\z"#).is_match(before)
        || re!(r#"\A["'`]*\s*(?:파일|문서|형식|형태|포맷|버전|format|file)?\s*(?:으로|로|에|을|를)?\s*(?:결과(?:물)?를?\s*)?(?:만들|작성|생성|제작|출력|저장해|뽑아|내보내|써|바꿔|변환|합쳐)"#).is_match(after)
        || re!(r"(?:파일명|filename|결과물|output)\s*[:：]\s*[^\n,]*\z").is_match(before)
        || re!(r"\A\s*(?:이렇게\s*)?(?:파일|문서)?\s*(?:정확히|총)?\s*(?:(?:두|한|세|[0-9]+)\s*개|하나)(?:야|입니다|로|를)?\s*(?:만들|생성|작성|제작|출력|내보내|[.!\n]|\z)").is_match(after)
    {
        return Role::Output;
    }
    if review && before.ends_with('.') {
        return Role::Input;
    }
    if !media
        && (re!(r"\A\s*(?:파일|문서|형식|형태|포맷|버전|format|file)?\s*(?:으로|로)")
            .is_match(after)
            || re!(r"\b(?:to|as|into)(?:\s+(?:an?|the))?\s*\z").is_match(before)
            || (!review && re!(r"\bin\s*\z").is_match(before)))
    {
        return Role::Output;
    }
    if let Some(count) =
        re!(r"\A\s*[0-9]+\s*(?:장|페이지|쪽|매|슬라이드|pages?|slides?)").find(after)
    {
        return if re!(
            r"\A\s*(?:을|를)?\s*(?:분석|요약|번역|검토|읽|해석|정리|참고|비교|추출|파싱|확인)"
        )
        .is_match(&after[count.end()..])
        {
            Role::Input
        } else {
            Role::Output
        };
    }
    if re!(r"\A\s*(?:파일|문서|논문|데이터|내용|표|시트|원본|첨부)?\s*(?:을|를|에서|의|에\s*있는|안의|속의|분석|요약|번역|검토|읽|해석|정리|참고|비교|추출|파싱|확인|로\s*저장된)").is_match(after)
        || re!(r"\b(?:from|of|read|analy[sz]e|summari[sz]e|convert|translate|review|parse|open|extract|in\s+the)(?:\s+(?:an?|the|this|that|my|our|your|attached|these|those))*\s*\z").is_match(before)
    {
        return Role::Input;
    }
    Role::Ambiguous
}

fn formats(text: &str, include_media: bool) -> Vec<&'static str> {
    let mut mentions = Vec::new();
    let review = analysis(text);
    for m in re!(r"pdf|피디에프|docx|(?:ms|microsoft)\s*word|워드|word|pptx?|power\s*point|파워\s*포인트|피피티|xlsx?|excel|엑셀|markdown|마크다운|md|txt|(?:plain\s+)?text\s+file|plain\s+text|메모장|텍스트(?:\s*파일)?|png|jpe?g|webp|csv|tsv|json|html|gif|wav|mp3|mp4|zip").find_iter(text) {
        let before = &text[..m.start()];
        let after = &text[m.end()..];
        let word = m.as_str();
        if (word.starts_with(|c: char| c.is_ascii_alphanumeric()) && before.ends_with(|c: char| c.is_ascii_alphanumeric()))
            || (word.ends_with(|c: char| c.is_ascii_alphanumeric()) && after.starts_with(|c: char| c.is_ascii_alphanumeric()))
            || (word == "워드" && after.starts_with("프레스"))
            || (matches!(word, "워드" | "텍스트") && before.ends_with(|c| ('가'..='힣').contains(&c)))
        {
            continue;
        }
        let format = if word.contains("word") || word == "워드" || word == "docx" {
            "docx"
        } else if word.starts_with("power") || word.starts_with("파워") || matches!(word, "ppt" | "pptx" | "피피티") {
            "pptx"
        } else if matches!(word, "xlsx" | "xls" | "excel" | "엑셀") {
            "xlsx"
        } else {
            match word {
                "pdf" | "피디에프" => "pdf",
                "md" | "markdown" | "마크다운" => "md",
                "png" => "png", "jpg" => "jpg", "jpeg" => "jpeg", "webp" => "webp", "csv" => "csv", "tsv" => "tsv",
                "json" => "json", "html" => "html", "gif" => "gif", "wav" => "wav", "mp3" => "mp3", "mp4" => "mp4", "zip" => "zip",
                _ => "txt",
            }
        };
        let media = !DOCS.contains(&format);
        if media && !include_media {
            continue;
        }
        let context = if let Some(file) = re!(r#"[\p{L}\p{N}_.-]{1,200}\.\z"#).find(before) {
            &before[..file.start()]
        } else {
            before
        };
        let wish = crate::rules::wish(text, m.range());
        let mut tag = match wish {
            Some(true) => Role::Output,
            Some(false) => Role::Input,
            None => role(before, after, review, media),
        };
        if wish.is_none() && tag != Role::Output && context != before && role(context, after, review, media) == Role::Output {
            tag = Role::Output;
        }
        mentions.push(Mention {
            format, start: m.start(), end: m.end(),
            strict: media || word == "word" || word.starts_with("텍스트"), role: tag,
        });
    }
    // A Korean list can put the creation verb only after the last named file.
    // Do not carry it across an input verb or into an earlier sentence.
    for i in (1..mentions.len()).rev() {
        let left = &mentions[i - 1];
        let right = &mentions[i];
        let gap = &text[left.end..right.start];
        if left.role==Role::Ambiguous && right.role==Role::Output
            && text[..left.start].ends_with('.')
            && re!(r"\A\s*(?:,|및|와|과)\s*[^,.;!?\n]{0,80}[\p{L}\p{N}_-]+\.\z").is_match(gap)
            && !re!(r"첨부|참조|참고|입력|원본|읽|분석|대조|비교|제외|검토|변환|기반|사용|에서|(?:from|input|read|using|based|compare|except)\b").is_match(gap)
            && !re!(r"(?:첨부|참조|참고|입력|원본|읽|분석|검토|기반|변환|사용)[^.,!?;\n]{0,48}\z").is_match(&text[..left.start]){
            mentions[i-1].role=Role::Output;
        }
    }
    let mut groups = mentions.as_mut_slice();
    while !groups.is_empty() {
        let len = groups.windows(2).take_while(|pair| {
            re!(r"\A\s*(?:파일|문서|형식|files?|documents?|reports?|decks?|slides?|spreadsheets?)?(?:\s*(?:와|과|이랑|랑|및|하고|그리고|또는|혹은|이나|나|,|/|&|\+|\b(?:and|or)\b)\s*)+(?:an?\s+|the\s+)?\z").is_match(&text[pair[0].end..pair[1].start])
        }).count() + 1;
        let (group, rest) = groups.split_at_mut(len);
        let shared = if group.iter().any(|m| m.role == Role::Output) {
            Role::Output
        } else if group.iter().any(|m| m.role == Role::Input) {
            Role::Input
        } else {
            Role::Ambiguous
        };
        for m in group {
            m.role = shared;
        }
        groups = rest;
    }
    let explicit = mentions.iter().any(|m| m.role == Role::Output);
    let mut chosen = Vec::new();
    for m in mentions {
        if (m.role == Role::Output
            || (!explicit && !review && !m.strict && m.role == Role::Ambiguous))
            && !chosen.contains(&m.format)
        {
            chosen.push(m.format);
        }
    }
    chosen
}

pub(super) fn requirements(task: &str) -> Result<Value, String> {
    let lowered = task.to_lowercase();
    let text = re!(r"/(?:codex|claude|antigravity):[\w-]+").replace_all(&lowered, "");
    if !re!(r"만들|뽑|생성|작성|저장|출력|변환|내보내|그려|제작|바꿔|합쳐|\b(?:generate|create|make|export|convert|save|draw|produce|give|write|render|output|deliver|return)\b").is_match(&text)
        && !crate::output::mentions(&text).any(|name| crate::rules::delivered(&text, name))
        || code(&text)
    {
        return Ok(json!({}));
    }
    let mut formats = formats(&text, true);
    if crate::output::inline_json(task) {
        formats.retain(|fmt| *fmt != "json");
    }

    if formats.is_empty() && re!(r"(?:사진|이미지|그림)(?:을|를)?\s*(?:한\s*장\s*)?(?:만들|생성|뽑|그려)|\b(?:generate|create|draw)\s+(?:an?\s+)?(?:photo|image|picture)\b").is_match(&text) {
        formats.push("image");
    }
    let interactive = (formats.is_empty() || formats.contains(&"html"))
        && !re!(r"만들지|제작하지|생성하지|do not (?:create|make)|without (?:an? )?interactive").is_match(&text)
        && re!(r"(?:인터랙티브|상호작용|조작할 수 있|조절할 수 있|대화형|interactive).{0,42}(?:html|대시보드|그래프|차트|시뮬레|퀴즈|계산기|모형|프로토타입|dashboard|chart|graph|simulation|quiz|calculator|prototype)").is_match(&text);
    if interactive && formats.is_empty() {
        formats.push("html");
    }
    if formats.is_empty() {
        return Ok(json!({}));
    }
    let count = [
        re!(r"(?:pdf|docx|pptx|xlsx|결과물)\s*(?:파일|문서)?\s*정확히\s*([0-9]+)\s*개(?:야|입니다)?(?:[.!\n]|\z)"),
        re!(r"(?:pdf|docx|pptx|xlsx|결과물)\s*(?:파일|문서)?\s*(?:정확히|총)?\s*([0-9]+)\s*개(?:를|로)?\s*(?:만들어|생성해|출력해|제작해|작성해|내보내)\s*(?:줘|주세요|주십시오|라)?(?:[.!?\n]|\z)"),
        re!(r"([0-9]+)\s*개로\s*(?:만들|나눠|분리|저장|출력|생성)"),
        re!(r"\b(?:create|generate|make|export)\s+(?:exactly\s+)?([0-9]+)\s+(?:separate\s+)?(?:pdfs?|files?|documents?)\b"),
    ].iter().find_map(|re| re.captures(&text).map(|m| m[1].parse::<usize>().unwrap_or(usize::MAX)))
        .or_else(|| re!(r"(?:pdf|docx|pptx|xlsx|html|파일|문서|결과물|보고서)(?:을|를|로|으로)?\s*(?:총\s*|각각\s*)?두\s*개로|두\s*개로\s*(?:만들|저장|생성|출력|작성|제작|뽑)|두\s*개(?:의)?\s*(?:파일|문서)로|두\s*파일로|\btwo\s+(?:separate\s+)?(?:pdfs?|files?|documents?)\b").is_match(&text).then_some(2));
    if count.unwrap_or_default() > 20 {
        return Err("한 요청에 결과 파일은 최대 20개입니다.".into());
    }
    let mut req =
        json!({"formats": formats, "count": count.unwrap_or_default().max(formats.len())});
    if interactive {
        req["interactive"] = json!(true);
    }
    if let Some(n) = re!(
        r"(?:신규|예상|새로운|새)\s*(?:연습)?문제\s*(?:정확히|총)?\s*([0-9]+)\s*(?:문제|개|문항)"
    )
    .captures(&text)
    .and_then(|m| m[1].parse::<usize>().ok())
    .filter(|n| (1..=500).contains(n) && formats.contains(&"pdf"))
    {
        req["questions"] = json!(n);
        if re!(r"해설|풀이").is_match(&text)
            && !re!(r"(?:해설|풀이)\s*(?:없이|제외|생략)").is_match(&text)
        {
            req["solutions"] = json!(true);
        }
    }
    if count.is_some() && re!(r"정확히|exactly").is_match(&text) {
        req["exact"] = json!(true);
    }
    let mut names = Vec::new();
    for m in re!(r"(?i)(?:파일명|filename)\s*[:：]\s*([\p{L}\p{N}_. -]+\.(?:pdf|docx|pptx|xlsx|png|jpg))(?:\s|\z)").captures_iter(task) {
        let name = m.get(1).unwrap().as_str();
        if !names.contains(&name) {
            names.push(name);
        }
    }
    if !names.is_empty() {
        req["names"] = json!(names);
    }
    Ok(req)
}

pub(super) fn has_contract(s: &Value) -> bool {
    s["deliverables"].as_object().is_some_and(|r| !r.is_empty())
}

fn separate(req: &Value) -> bool {
    let formats = list(&req["formats"]);
    enabled(&req["questions"])
        || enabled(&req["names"])
        || req["count"].as_u64().unwrap_or_default() > formats.len() as u64
        || formats.iter().any(|f| !DOCS.contains(&text(f)))
}

pub(super) fn validate_files(s: &Value, files: &Value) -> Result<(), String> {
    if !files.is_array() || list(files).len() > 20 {
        return Err("결과 파일은 최대 20개입니다.".into());
    }
    let mut names = Vec::new();
    for name in list(files).iter().map(text) {
        if !output_path(name)
            || matches!(name, "references.json" | "previous-document.json")
            || (enabled(&s["indexed_refs"]) && re!(r"\AR[0-9]+\.txt\z").is_match(name))
        {
            return Err("결과 파일 경로를 확인하세요.".into());
        }
        if !names.contains(&name) {
            names.push(name);
        }
    }
    if !has_contract(s) {
        return Ok(());
    }
    let req = &s["deliverables"];
    let count = req["count"].as_u64().unwrap_or_default() as usize;
    if req["exact"] == true && names.len() != count {
        return Err("정확한 파일 개수를 확인하세요.".into());
    }
    if list(&req["names"]).iter().any(|name| {
        !names
            .iter()
            .any(|n| Path::new(n).file_name().and_then(|n| n.to_str()) == name.as_str())
    }) {
        return Err("지정한 파일명을 사용하세요.".into());
    }
    let extensions: Vec<_> = names.iter().map(|name| extension(name)).collect();
    let wanted: Vec<_> = list(&req["formats"]).iter().map(text).collect();
    let matches = |fmt: &str, ext: &str| {
        fmt == ext
            || (fmt == "image" && ["png", "jpg", "jpeg", "webp", "gif"].contains(&ext))
            || (["jpg", "jpeg"].contains(&fmt) && ["jpg", "jpeg"].contains(&ext))
    };
    if wanted
        .iter()
        .any(|fmt| !extensions.iter().any(|ext| matches(fmt, ext)))
        || extensions
            .iter()
            .filter(|ext| wanted.iter().any(|fmt| matches(fmt, ext)))
            .count()
            < count
    {
        return Err(format!(
            "요청한 결과 파일이 부족합니다. {} · {count}개",
            wanted.join(", ")
        ));
    }
    Ok(())
}

pub(super) fn directives(s: &Value, direct: bool) -> String {
    let task = request(s).to_lowercase();
    let hint = if analysis(&task) {
        json!(list(&s["deliverables"]["formats"]))
    } else if code(&task) {
        json!(["code"])
    } else {
        let named = formats(&task, false);
        if !named.is_empty() {
            json!(named)
        } else if re!(r"발표\s*자료|슬라이드|프레젠테이션|\b(?:presentations?|slides?|decks?)\b").is_match(&task) {
            json!(["pptx"])
        } else if re!(r"가계부|스프레드\s*시트|\bspreadsheets?\b").is_match(&task) {
            json!(["xlsx"])
        } else if re!(r"보고서|리포트|레포트|문서|시나리오|기획서|계획서|제안서|\b(?:reports?|documents?|scenarios?|screenplays?)\b").is_match(&task) {
            json!(["docx"])
        } else {
            json!(["md"])
        }
    };
    let answer = if direct {
        r#"For a conversational question requiring no actions, files, tests or live data use {"tool":"answer","summary":"answer in the user language"}. Never claim work was performed in an answer."#
    } else {
        "Inspect relevant inputs before answering. The direct answer tool is unavailable."
    };
    let interactive = if s["deliverables"]["interactive"] == true {
        "Use shell to build self-contained HTML under 2 MiB with inline CSS, JS and data. No external assets, requests or imports. Include accessible controls, meaningful initial state without scripts, reset and responsive light/dark layouts. Verify calculations separately. Use the approved local browser if available. Finish with the HTML."
    } else {
        ""
    };
    format!(
        r#"
Automatic routing is enabled. Choose a workflow from the user's intent and attachment index.
A local heuristic suggested {hint}. Source formats are not requested outputs. The actual user request overrides this heuristic. For review without a file request use finish with files=[] and the complete answer inline.
Requested deliverables: {}. For separate files or media create the actual files, reopen and check each, then finish with all paths. Use blocked if the requested media cannot be produced.
{interactive}
Existing editable PowerPoint available: {}.
You may use {{"tool":"handoff","target":"document","formats":["pdf"],"summary":"short routing reason"}}.
- {answer} For writing deliverables use document with md or txt. Use docx for reports, pptx for slides, xlsx for spreadsheets, pdf for PDF.
- For edits to text in a supplied PPTX use target edit with formats ["pptx"]. For conversion, summary or redesign use document with the requested format.
- For an application or code project choose target code with formats [].
- Use shell for computing, testing, data analysis and file processing. Use GitHub for GitHub operations and web for live public sources. Collect explicitly requested research before handoff.
- For multi-step work collect tool evidence before handoff. The next workflow receives attachments and observations. Use finish if a shell-generated file is the requested deliverable. Never execute external changes by handoff.
"#,
        s["deliverables"],
        enabled(&s["deck_digest"])
    )
}

pub(super) fn handoff(s: &mut Value, action: &Value) -> Result<(), String> {
    if !enabled(&s["automatic"]) {
        return Err("Automatic routing only".into());
    }
    let target = text(&action["target"]);
    let req = &s["deliverables"];
    let selected = if has_contract(s) {
        if separate(req) {
            return Err(
                "Use shell and finish to publish the requested separate files or media.".into(),
            );
        }
        if target == "code" {
            return Err("Choose the requested document workflow.".into());
        }
        &req["formats"]
    } else {
        &action["formats"]
    };
    match target {
        "code" => {
            if !selected.is_array() || !list(selected).is_empty() {
                return Err("Choose code with formats=[]".into());
            }
            let id = text(&s["info"]["run_id"]);
            let name = format!("Project-{}", id.strip_prefix("dev-").unwrap_or(id));
            let files = json!({"README.md": format!("# {name}\n")});
            // The receiving run owns checkout creation. Supply the initial source tree.
            s["kind"] = json!("run");
            s["project"] = json!(name);
            s["original"] = files.clone();
            s["files"] = files;
            s["scopes"] = json!([]);
        }
        "document" | "edit" => {
            let mut formats = Vec::new();
            for f in list(selected).iter().map(text) {
                if !DOCS.contains(&f) {
                    return Err("Choose supported document formats".into());
                }
                if !formats.contains(&f) {
                    formats.push(f);
                }
            }
            if formats.is_empty() {
                return Err("Choose supported document formats".into());
            }
            let project = if target == "edit" {
                if !enabled(&s["deck_digest"]) || !s["deck_runs"].is_object() || formats != ["pptx"]
                {
                    return Err("Editing requires one original PPTX".into());
                }
                "PPTX · 텍스트 편집".to_owned()
            } else {
                format!("문서 · {}", formats.join("/").to_ascii_uppercase())
            };
            let formats = json!(formats);
            if target == "edit" {
                s["slide_source"] = s["deck_digest"].clone();
                s["slide_runs"] = s["deck_runs"].clone();
            }
            s["kind"] = json!("document");
            s["project"] = json!(project);
            s["document_formats"] = formats.clone();
            s["info"]["document_formats"] = formats;
            s["scopes"] = json!(["document.json"]);
        }
        _ => return Err("Select document, edit or code".into()),
    }

    let mut evidence: Vec<_> = list(&s["steps"])
        .iter()
        .rev()
        .filter(|step| step["result"].is_object())
        .take(5)
        .map(|step| {
            json!({
                "tool": step["tool"],
                "source": step["request"]["url"].as_str().or(step["request"]["path"].as_str()),
                "exit": step["result"]["exit"],
                "output": clean(text(&step["result"]["output"]), 2200),
            })
        })
        .collect();
    evidence.reverse();
    if !evidence.is_empty() {
        s["tool_evidence"] =
            json!({"notes": clean(text(&action["summary"]),1800), "observations": evidence});
    }
    s["next"] = json!(0);
    for key in ["deck_digest", "deck_runs", "automatic"] {
        remove(s, key);
    }
    let mode = s["kind"].clone();
    let limit = match text(&s["profile"]) {
        "economy" => 2,
        "deep" => 5,
        _ => 3,
    };
    let info = &mut s["info"];
    remove(info, "phase");
    remove(info, "agent_summary");
    info["mode"] = mode;
    info["cycle"] = json!(1);
    info["max_cycles"] = json!(limit);
    info["status"] = json!("queued");
    Ok(())
}
