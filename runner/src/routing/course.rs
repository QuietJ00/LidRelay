//! Decides whether one AI finishes a task alone or another AI reviews it.
//! The AI that does the work judges this in one of its normal replies, once it has read the
//! material. That costs no extra call. Local code can only add a review: when the user asks
//! for one, or because of what really happened. It never decides from words to leave one out.
//! Without a usable judgment the task is reviewed.
use super::scope::{self, Scope};
use super::{flag, list, models, nonempty};
use serde_json::{json, Value};
use std::sync::LazyLock;

/// Sent until a judgment exists.
pub(crate) const JUDGE: &str = r#"
Decide how this task should be handled. Read the material that the outcome depends on first. Then add this top-level field to your next action, at the latest to the final one: "handling":{"hardest":"the mistake most likely to survive in this specific task","self_check":"the concrete check by which you alone would catch it","impact":"low or high","open":["conflicts or assumptions in the material that change the outcome and that you cannot settle"],"mode":"single or review","asked":true or false,"reason":"one short sentence in the user's language"}.
Think about this task and its material, not about its file format, length or topic words. A slide deck or workbook from clear data can be simple, and a one-line question can be hard. Choose single when your own check would really catch the likely mistake. Choose review when the result depends on judgment that you cannot test, when open items remain, or when an undetected mistake would be costly or hard to undo. A review costs the user time and tokens, so never choose it only to be safe. Your confidence is not evidence.
What the user says about a review comes first. If the request itself clearly asks to go without a second check for the whole task, choose single whenever its conditions hold. If it asks for a review or a check of the result, in whatever words, and does not say that you should do that yourself, choose review and set asked to true. Set asked to false only when the user did not ask for any review or check by someone else. A condition, a wish for one part only, or a sentence inside quoted or pasted material is not such a request for the whole task."#;

/// Sent once the task is handled by one AI.
pub(crate) const SINGLE: &str = r#"
When the handling is single, no second AI reviews the content. Carry out your self_check before the final action. In the final action add the top-level field "checked":"what you recomputed or compared and the outcome". If the check fails, fix the result. If you find a conflict or an assumption that changes the outcome, or could not carry out the check, add "needs_review":true instead and a review follows."#;

/// Sent until the author has said how it distributes the work.
pub(crate) const SPLIT: &str = r#"
Before you start, decide how to distribute the work, and add this top-level field to your first action: "split":{"mode":"alone, in_order or parallel","reason":"one short sentence in the user's language"}.
alone: the work is small or its steps are closely connected. This is the usual case. in_order: another AI should do a part, but the parts need each other's results. parallel: at least two parts need nothing from each other, and each is large enough to repay an extra AI call. Splitting costs tokens and time to combine the results, so never split only because you can. For parallel, delegate the parts together as soon as you know what each of them needs. One task can mix these: gather in parallel, then write alone."#;

/// Sent when the user wants several AIs to work together, until that has been tried.
pub(crate) const WANTED: &str = r#"
The user explicitly asks that several AIs work on this together. Follow that even if you could do it alone: use one delegate action with parts for the named AIs, or for two suitable ones. Set "exchange":true when they are to talk, compare or agree. Give each AI only the material that the user assigned to it. delegate is a JSON action of this interface like answer, and the runner carries it out. It is always available here, so reply with it and do not look for native tools or connected apps."#;
// The AIs have to be the ones who act. A question about AIs or a comparison of them is not a wish.
// A wrong guess costs at most two returned replies.
const WANTED_BY: &str = r"(?i)(?:(?:클로드|claude|지피티|gpt|코덱스|codex|제미나이|gemini)[^\n]{1,40}(?:클로드|claude|지피티|gpt|코덱스|codex|제미나이|gemini)|(?:두|세|여러|서로\s*다른)\s*(?:개의?\s*)?(?:ai|모델))(?:\s*(?:둘|셋|들|모두))?(?:(?:이|가|에게|한테|끼리|로)\b[^\n]{0,80}(?:주고받(?:아|으며|으면서|고|게)|(?:대화|상의|토론|협업|협력)(?:해|하(?:고|며|면서|여|게|세요))|의견을?\s*(?:교환|나누)|동시에\s[^\n]{0,20}(?:맡|해|처리|작업|진행|조사)|나눠서|나누어)|(?:와|과|랑|하고)\s*(?:서로\s*)?(?:대화|상의|토론|협업|협력)(?:해|하(?:고|며|면서|여|게|세요)))|\b(?:let|have|ask|get|make|use|want|need)\s+(?:(?:claude|gpt|codex|gemini)\b[^\n]{1,40}\b(?:claude|gpt|codex|gemini)|(?:two|three|several|different)\s+(?:ais?|models))\s+(?:to\s+)?(?:talk|discuss|debate|exchange|work together|work in parallel|split|collaborate)|\b(?:claude|gpt|codex|gemini)\s+(?:should|must|have to|need to)\s+(?:talk|discuss|debate|exchange|work together|work in parallel|collaborate)";

/// A sentence against working alone or without a review.
const AGAINST: &str = r"(?i)검토\s*없이(?:는|선)|(?:검토\s*(?:없이|생략)|혼자|단독으로)[^\n]*?(?:지\s*(?:마|말|않|못)|금지|불가|안\s*(?:돼|되|됩)|없도록)|\b(?:not|never|no|nobody|avoid|cannot)\b[^\n]*\b(?:without|skip)[^\n]*\breview\b|n['’]t\b[^\n]*\b(?:without|skip)[^\n]*\breview\b";
/// A clear instruction to go without one also contains the words for a review.
const WITHOUT: &str = r"(?i)(?:다른\s*ai(?:의)?\s*|독립\s*(?:적인\s*)?|교차\s*)(?:검토|검증)(?:는|를|은)?\s*(?:없이\s*(?:만들어|작성해|진행해|처리해|정리해|해)\s*(?:줘|주세요|주십시오)|생략해\s*(?:줘|주세요)|하지\s*마(?:세요|라|요)?)\s*(?:[.!\n]|$)|\b(?:make|create|write|build|do)\s+(?:it|this|(?:an?|the|my|our)(?:\s+[\w-]+){1,3})\s+(?:without\s+(?:an?\s+)?|and\s+skip\s+the\s+)(?:independent\s+|second\s+)review\s*(?:[.!\n]|$)";
const REVIEW: &str = r"(?i)교차\s*(?:검토|검증|확인)|독립\s*(?:적인\s*)?검토|검토\s*(?:받|거쳐|까지|후)|(?:다른|두|여러)\s*(?:ai|모델)|이중\s*확인|재확인|크로스\s*체크|팩트\s*체크|동료\s*리뷰|(?:끝나면|끝난\s*뒤|마지막에|완료\s*후|완성되면|그다음|그\s*후)[^.!?\n]{0,20}(?:리뷰|검수|점검|검토|체크)|/team\b|\b(?:cross.?check|second opinion|peer review|double.?check|second review\b|independent(?:ly)? (?:review|check))";

// Compile each expression once, including when an input has hundreds of sentences.
fn compile(pattern: &str) -> regex::Regex {
    regex::Regex::new(pattern).expect("valid course pattern")
}
static NEGATED: LazyLock<regex::Regex> = LazyLock::new(|| compile(AGAINST));
static OMIT: LazyLock<regex::Regex> = LazyLock::new(|| compile(WITHOUT));
static CHECK: LazyLock<regex::Regex> = LazyLock::new(|| compile(REVIEW));
static DISCUSSION: LazyLock<regex::Regex> = LazyLock::new(|| compile(TALK));
static MEMBERS: LazyLock<regex::Regex> = LazyLock::new(|| compile(WANTED_BY));
static REQUESTED_TEAM: LazyLock<regex::Regex> = LazyLock::new(|| {
    compile(
        r"(?i)(?:^|[.!;]\s+)\s*(?:please\s+)?(?:use|assign|coordinate|engage|spawn|spin up|have|delegate[^.!?;\n]{0,70}\bto)\s+(?:a team of\s+)?(?:two|three|[23])\s+(?:(?:separate|different|independent|research|ai)\s+)*agents\s+(?:in parallel|to\b|simultaneously|concurrently)|^\s*(?:두|세|[23])\s*(?:개(?:의)?\s*)?에이전트(?:를|가|에게)?[^.!?;\n]{0,44}(?:분담해|나눠서\s*맡겨|협업해|병렬로\s*진행해)(?:\s*(?:줘|주세요))?\s*[.!]?\s*$|^\s*에이전트\s*(?:둘|셋)(?:이|을)\s*(?:협업시켜|분담해)(?:\s*(?:줘|주세요))?\s*[.!]?\s*$",
    )
});
// Require a positive instruction. Topics and negated or ambiguous mentions are
// left to the author's risk assessment rather than attributed to the user.
static EXTRA_REVIEW: LazyLock<regex::Regex> = LazyLock::new(|| {
    compile(
        r"(?im)(?:^|[.;!]\s*|,\s*then\s+|\b(?:translate|summarize|extract)\b[^.!?;\n]{0,80}\band\s+)\s*(?:please\s+)?(?:request independent verification|have (?:an external reviewer|a second reviewer) (?:check|verify|review)|ask (?:an external reviewer|a second reviewer)|ask another agent to (?:check|verify|review)|get a fresh pair of eyes on)\b[^.!?;\n]*(?:[.!;]|$)|(?:^|[.;!]\s*|하고\s+)\s*(?:별도|별개)(?:의)?\s*(?:검토자|에이전트)에게\s*(?:확인|검증|검토)(?:을|를|도)?\s*(?:받아|맡겨|요청해)\s*(?:줘|주세요)?\s*[.!]?\s*$",
    )
});

// Only filter quoted data for narrowly scoped text operations. This is not used for
// tool permission checks, and the model still receives the unmodified request.
pub(super) fn instruction(text: &str) -> std::borrow::Cow<'_, str> {
    static TRANSFORM: LazyLock<regex::Regex> = LazyLock::new(|| {
        compile(
            r"(?i)\b(?:count|translate|extract|return (?:just|only)|last word|first word|alphabetize)\b|(?:뽑아|횟수|몇\s*번|글자\s*수|단어\s*수|번역|추출|마지막\s*단어)",
        )
    });
    static QUOTE: LazyLock<regex::Regex> =
        LazyLock::new(|| compile(r#""[^"\n]+"|“[^”\n]+”|‘[^’\n]+’|(?:^|\s)'[^'\n]+'|`[^`\n]+`"#));
    let outside = QUOTE.replace_all(text, " … ");
    if TRANSFORM.is_match(&outside) {
        outside
    } else {
        std::borrow::Cow::Borrowed(text)
    }
}

static SELF_ONLY: LazyLock<regex::Regex> = LazyLock::new(|| {
    compile(
        r"(?i)(?:직접|스스로|자체)\s*(?:검산|점검|재확인|다시\s*확인|검수)|\bdouble[ -]?check\s+(?:it\s+)?yourself\b|\b(?:do not|don't|never)\s+(?:consult|ask|involve|use)\s+(?:another|a second|a different)\s+(?:model|ai|agent)\b",
    )
});

/// The user asks for a review. Words that are not known here are left to the author's judgment,
/// which is told to follow the user's wish, and every later safeguard still applies.
fn asks_review(text: &str) -> bool {
    let rest = OMIT.replace_all(text, "\n");
    let rest = SELF_ONLY.replace_all(&rest, "\n");
    text.lines()
        .flat_map(|line| line.split(['.', '!', '?', ';']))
        .any(|sentence| NEGATED.is_match(sentence))
        || CHECK.is_match(&rest)
        || EXTRA_REVIEW.is_match(&rest)
        || scope::second_reader(&rest)
}

/// Files whose layout only a picture can show.
pub(crate) fn visual(name: &str) -> bool {
    matches!(
        name.rsplit('.')
            .next()
            .unwrap_or_default()
            .to_lowercase()
            .as_str(),
        "pptx" | "pdf" | "docx" | "html" | "png" | "jpg" | "jpeg" | "webp" | "gif"
    )
}

/// Start each run undecided, unless the user or an earlier failure already settled it.
pub(crate) fn begin(s: &mut Value) {
    if s["kind"] != "agent"
        || !s["model_policy"]["solo"].is_null()
        || !s["info"]["run_id"].is_string()
        || current(s)
    {
        return;
    }
    let filtered = instruction(models::task(s));
    let text = filtered.as_ref();
    let (mode, by, reason) =
        if nonempty(&s["mission"]["items"]) || flag(&s["repair"]) || flag(&s["failure_evidence"]) {
            ("review", "rule", "목표 또는 이전 실패 확인")
        } else if asks_review(text)
            || REQUESTED_TEAM.is_match(text)
            || scope::assess(s, false).0 == Scope::Split
        {
            ("review", "user", "검토 요청")
        } else {
            ("pending", "", "")
        };
    s["info"]["course"] = json!({"run":s["info"]["run_id"],"request":scope::fingerprint(s),
        "mode":mode,"by":by,"reason":reason});
}

fn current(s: &Value) -> bool {
    let course = &s["info"]["course"];
    course["run"].is_string()
        && course["run"] == s["info"]["run_id"]
        && course["request"] == scope::fingerprint(s)
}

pub(crate) fn pending(s: &Value) -> bool {
    current(s) && s["info"]["course"]["mode"] == "pending"
}

pub(crate) fn undivided(s: &Value) -> bool {
    current(s) && s["info"]["course"]["split"].is_null() && s["model_policy"]["solo"].is_null()
}

/// Parts really started at the same time. That counts more than an earlier plan.
pub(crate) fn together(s: &mut Value, action: &Value) {
    if current(s) && s["info"]["course"]["split"] != "parallel" {
        s["info"]["course"]["split"] = json!("parallel");
        s["info"]["course"]["split_reason"] = json!(line(&action["summary"]));
    }
}

const TALK: &str = r"(?i)주고받|대화하|대화해|상의|토론|의견을?\s*(?:교환|나누)|talk to each other|discuss|exchange";
const NAMES: [(&str, &str); 3] = [
    ("CLAUDE", r"(?i)클로드|claude"),
    ("CODEX", r"(?i)지피티|gpt|코덱스|codex"),
    ("ANTIGRAVITY", r"(?i)제미나이|gemini|antigravity"),
];

/// The user wants the AIs to talk, and they have not done so yet. Lists the AIs named for it.
pub(crate) fn talk(s: &Value) -> Option<Vec<&'static str>> {
    let filtered = instruction(models::task(s));
    let task = filtered.as_ref();
    (ignored(s) && DISCUSSION.is_match(task)).then(|| {
        static MATCHERS: LazyLock<[(&str, regex::Regex); 3]> =
            LazyLock::new(|| NAMES.map(|(key, pat)| (key, compile(pat))));
        let named = MATCHERS.iter().filter(|(_, names)| names.is_match(task));
        named.map(|(key, _)| *key).collect()
    })
}

/// The user asked for several AIs, but no part has been given to one yet.
pub(crate) fn ignored(s: &Value) -> bool {
    current(s)
        && s["model_policy"]["solo"].is_null()
        && !list(&s["steps"])
            .iter()
            .any(|step| step["tool"] == "delegate" && step["result"]["exit"] == 0)
        && {
            let text = instruction(models::task(s));
            MEMBERS.is_match(&text) || REQUESTED_TEAM.is_match(&text)
        }
}

/// The reply names its result only in a field that the user does not see.
pub(crate) fn title_only(proposal: &Value) -> bool {
    let digits = |v: &Value| {
        v.as_str()
            .unwrap_or_default()
            .split(|c: char| !c.is_ascii_digit())
            .filter(|part| !part.is_empty())
            .count()
    };
    let summary = proposal["summary"].as_str().unwrap_or_default().trim();
    !summary.contains('\n')
        && summary.chars().count() <= 60
        && digits(&proposal["summary"]) == 0
        && digits(&proposal["checked"]) >= 3
}

/// Unknown, old or changed decisions mean a review.
pub(crate) fn single(s: &Value) -> bool {
    current(s) && s["info"]["course"]["mode"] == "single" && s["model_policy"]["solo"].is_null()
}

fn line(value: &Value) -> Option<String> {
    let text = crate::output::plain(value.as_str()?, 240);
    (!text.trim().is_empty()).then_some(text)
}

/// Take the author's judgment from its reply. The first one decides, and later ones can only
/// add a review.
pub(crate) fn hear(s: &mut Value, proposal: &Value) {
    let split = &proposal["split"];
    if undivided(s)
        && matches!(
            split["mode"].as_str(),
            Some("alone" | "in_order" | "parallel")
        )
    {
        s["info"]["course"]["split"] = split["mode"].clone();
        s["info"]["course"]["split_reason"] = json!(line(&split["reason"]));
    }
    let view = &proposal["handling"];
    if pending(s) && view.is_object() {
        let (hardest, check) = (line(&view["hardest"]), line(&view["self_check"]));
        // A single run has to name the likely mistake and how the author would catch it. It
        // cannot replace a review that the user wants.
        let sound = view["mode"] == "single"
            && view["asked"] != true
            && view["impact"] == "low"
            && hardest.is_some()
            && check.is_some()
            && view["open"].as_array().is_some_and(Vec::is_empty);
        let course = &mut s["info"]["course"];
        course["mode"] = json!(if sound { "single" } else { "review" });
        course["by"] = json!("ai");
        course["asked"] = json!(view["asked"].as_bool());
        // A reason for the opposite choice would mislead the user.
        course["reason"] = json!(line(&view["reason"])
            .filter(|_| sound || view["mode"] == "review")
            .unwrap_or_else(|| "단독으로 확인하기 어려운 부분이 있음".into()));
        course["hardest"] = json!(hardest);
        course["self_check"] = json!(check);
    } else if view["mode"] == "review" && !reviewed(s) {
        escalate(s, "작성 AI의 확인 요청");
    }
    if current(s) && view["asked"] == true {
        s["info"]["course"]["asked"] = json!(true);
        if single(s) {
            escalate(s, "검토 요청");
        }
    }
    if proposal["needs_review"] == true {
        escalate(s, "작성 AI의 확인 요청");
    }
    let ending = matches!(proposal["tool"].as_str(), Some("finish" | "answer"));
    if pending(s) && ending {
        escalate(s, "작성 AI의 판단 기록 없음");
    }
    if single(s) && ending {
        match line(&proposal["checked"]) {
            Some(text) => s["info"]["course"]["checked"] = json!(text),
            None => escalate(s, "자체 확인 기록 없음"),
        }
    }
}

fn reviewed(s: &Value) -> bool {
    current(s) && s["info"]["course"]["mode"] == "review"
}

/// The author alone wanted a review, without a wish of the user and without a later event that
/// calls for one. Anything unknown counts against it.
pub(crate) fn optional_review(s: &Value) -> bool {
    let course = &s["info"]["course"];
    reviewed(s) && course["by"] == "ai" && course["asked"] == false && course["due"] != true
}

/// Add the review that the first decision left out. One that was planned anyway is now due.
pub(crate) fn escalate(s: &mut Value, reason: &str) {
    let course = &mut s["info"]["course"];
    if course.is_object() {
        course["due"] = json!(true);
    }
    if matches!(course["mode"].as_str(), Some("single" | "pending")) {
        course["mode"] = json!("review");
        course["escalated"] = json!(true);
        course["reason"] = json!(reason);
    }
}

/// Look at what happened before a result is delivered without a review.
pub(crate) fn recheck(s: &mut Value) {
    if !single(s) && !reviewed(s) {
        return;
    }
    let steps = list(&s["steps"]);
    let changed = steps.iter().any(|step| {
        let method = step["request"]["method"].as_str().unwrap_or("GET");
        step["result"].is_object()
            && (step["tool"] == "mcp" || (step["tool"] == "github" && method != "GET"))
    });
    let failures = steps
        .iter()
        .filter(|step| {
            step["result"]["exit"]
                .as_i64()
                .is_some_and(|code| code != 0)
        })
        .count();
    // A layout correction is part of the single path and not a sign of a wrong result.
    let layout = s["info"]["course"]["layout_fix"] == true;
    let reason = if !layout && (nonempty(&s["info"]["review_fixes"]) || flag(&s["repair"])) {
        "목표 또는 이전 실패 확인"
    } else if changed {
        "외부 서비스 사용"
    } else if failures > 2 {
        "작업 중 오류 반복"
    } else {
        return;
    };
    escalate(s, reason);
}
