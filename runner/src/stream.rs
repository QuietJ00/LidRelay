// Convert only user-facing deltas. Never interpret tool arguments, reasoning,
// reviewer output or a truncated JSON fragment as a completed response.
mod roster;
mod work;
use regex::Regex;
pub use roster::{agents, Roster};
use serde_json::{json, Value};
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::LazyLock,
    time::{Duration, Instant},
};

static PREFIX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"^\s*\{\s*"tool"\s*:\s*"(answer|finish)"\s*,\s*"summary"\s*:\s*""#).unwrap()
});
static CLOSING: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"^\s*\{\s*"summary"\s*:\s*""#).unwrap());
static TAG: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(agent|closing)-[1-9][0-9]{0,5}(-promoted)?(-retry[1-9])?$").unwrap()
});
static SECRET: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"-----BEGIN [A-Z ]*PRIVATE KEY-----|(?:(?:(?:(?-u:\b)|_|\\[nrt]|\\u[0-9a-fA-F]{4}|%[0-9a-fA-F]{2})sk-|sk-(?:proj-|ant-))[A-Za-z0-9_-]{12,}|github_pat_[A-Za-z0-9_]+|gh[pousr]_[A-Za-z0-9]+|AIza[A-Za-z0-9_-]{20,})").unwrap()
});

fn preview(raw: &str, closing: bool) -> Option<String> {
    let start = if closing { &CLOSING } else { &PREFIX }.find(raw)?.end();
    let mut escaped = false;
    let mut end = start;
    for (i, c) in raw[start..].char_indices() {
        if !escaped && c == '"' {
            break;
        }
        if !escaped && c == '\\' {
            escaped = true;
            continue;
        }
        escaped = false;
        end = start + i + c.len_utf8();
    }
    // A buffer boundary can split a JSON escape or UTF-16 surrogate pair.
    let mut portion = &raw[start..end];
    for _ in 0..3 {
        if let Ok(text) = serde_json::from_str::<String>(&format!("\"{portion}\"")) {
            if text.trim().is_empty() || SECRET.is_match(&text) {
                return None;
            }
            return Some(
                text.chars()
                    .filter(|c| !c.is_control() || "\n\t".contains(*c))
                    .take(48000)
                    .collect(),
            );
        }
        let slash = portion.rfind("\\u")?;
        if portion.len() - slash > 6 {
            return None;
        }
        portion = &portion[..slash];
    }
    None
}

pub fn current(base: &Path, s: &Value) -> Option<String> {
    let i = &s["info"];
    let row = i["stages"].as_array()?.last()?;
    if s["kind"] != "agent"
        || s["finished"] == true
        || i["status"] != "running"
        || row["status"] != "running"
        || !matches!(row["stage"].as_str()?, "도구 선택" | "최종 답변")
    {
        return None;
    }
    let tag = row["stream_tag"].as_str()?;
    if !TAG.is_match(tag) {
        return None;
    }
    let id = i["run_id"].as_str()?;
    if !crate::valid_id(id) {
        return None;
    }
    let path = base.join("runs").join(id).join(format!("{tag}.out"));
    if path.canonicalize().ok()? != path || path.metadata().ok()?.len() > 200_000 {
        return None;
    }
    let data: Value = serde_json::from_slice(&fs::read(path).ok()?).ok()?;
    if data["attempt"] != s["attempt_id"] || !data["attempt"].is_string() {
        return None;
    }
    Some(data["text"].as_str()?.to_owned())
}

pub struct Preview {
    path: PathBuf,
    attempt: String,
    work: bool,
    base_files: Value,
    rendered: Value,
    closing: bool,
    raw: String,
    overflowed: bool,
    last: Option<Instant>,
    dirty: bool,
}
impl Preview {
    pub fn new(job: &Path, tag: &str, s: &Value) -> Option<Self> {
        let work = work::producing(tag, s);
        if !work && !TAG.is_match(tag) {
            return None;
        }
        Some(Self {
            work,
            base_files: if work {
                s["files"].clone()
            } else {
                Value::Null
            },
            rendered: Value::Null,
            path: job.join(format!("{tag}.{}", if work { "work" } else { "out" })),
            attempt: s["attempt_id"].as_str()?.into(),
            closing: tag.starts_with("closing-"),
            raw: String::new(),
            overflowed: false,
            last: None,
            dirty: false,
        })
    }
    pub fn append(&mut self, delta: &str, reset: bool) {
        if reset {
            self.raw.clear();
            self.overflowed = false;
            self.rendered = Value::Null;
            let _ = fs::remove_file(&self.path);
            self.last = None;
        }
        // A preview must be a contiguous prefix. Once a delta is lost, later
        // fragments cannot be appended until the provider resets the message.
        if self.overflowed || self.raw.len().saturating_add(delta.len()) > 300_000 {
            self.overflowed = true;
            return;
        }
        if delta.is_empty() {
            return;
        }
        self.dirty = true;
        self.raw.push_str(delta);
        if self
            .last
            .is_some_and(|t| t.elapsed() < Duration::from_millis(if self.work { 650 } else { 120 }))
        {
            return;
        }
        self.flush();
    }
    pub fn flush(&mut self) {
        if !self.dirty {
            return;
        }
        self.dirty = false;
        self.last = Some(Instant::now());
        if self.work {
            work::write(
                &self.path,
                &self.attempt,
                &self.raw,
                &self.base_files,
                &mut self.rendered,
            );
        } else if let Some(text) = preview(&self.raw, self.closing) {
            let _ = crate::atomic(&self.path, &json!({"attempt":self.attempt,"text":text}));
        }
    }
}
impl Drop for Preview {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

/// Codex can write remarks before its reply. More than this is not a remark any more.
const REMARKS: usize = 20_000;

/// A reply that only repeats itself for this many bytes will not end by itself.
const ENDLESS: usize = 6000;

fn repeats(text: &[u8]) -> bool {
    (1..=2000).any(|n| text[n..] == text[..text.len() - n])
}

#[derive(Default)]
pub struct Decoder {
    thread: String,
    turn: String,
    item: String,
    message: Option<String>,
    pub done: Option<String>,
    pub failure: Option<String>,
    tail: String,
    remarks: usize,
}
impl Decoder {
    pub fn begin(&mut self, out: &mut impl Write) -> io::Result<()> {
        writeln!(
            out,
            "{}",
            json!({"id":1,"method":"initialize","params":{"clientInfo":{"name":"lidrelay","version":env!("CARGO_PKG_VERSION")}}})
        )
    }
    /// Continue a conversation that an earlier decoder opened.
    pub fn resumed(thread: String) -> Self {
        Self {
            thread,
            ..Self::default()
        }
    }
    pub fn thread(&self) -> &str {
        &self.thread
    }
    pub fn turn(
        &self,
        out: &mut impl Write,
        effort: &str,
        input: &Value,
        schema: Option<&Value>,
    ) -> Result<(), String> {
        let mut p = json!({"threadId":self.thread,"input":input});
        if effort != "default" {
            p["effort"] = effort.into()
        }
        if let Some(schema) = schema {
            p["outputSchema"] = schema.clone()
        }
        writeln!(out, "{}", json!({"id":3,"method":"turn/start","params":p}))
            .map_err(|e| e.to_string())
    }
    #[allow(clippy::too_many_arguments)]
    pub fn rpc(
        &mut self,
        event: &Value,
        out: &mut impl Write,
        model: &str,
        effort: &str,
        input: &Value,
        cwd: &Path,
        options: crate::provider::Options,
    ) -> Result<(), String> {
        let send = |out: &mut dyn Write, v: Value| writeln!(out, "{v}").map_err(|e| e.to_string());
        if let Some(id) = event.get("id") {
            if event.get("method").is_some() {
                return send(
                    out,
                    json!({"id":id,"error":{"code":-32601,"message":"Unavailable"}}),
                );
            }
            if let Some(error) = event.get("error") {
                return Err(error["message"]
                    .as_str()
                    .unwrap_or("Codex error")
                    .to_owned());
            }
            let result = &event["result"];
            match id.as_u64() {
                Some(1) => {
                    send(out, json!({"method":"initialized","params":{}}))?;
                    let mut p = json!({"cwd":cwd,"sandbox":"read-only","approvalPolicy":"never","ephemeral":true});
                    if model != "default" {
                        p["model"] = model.into()
                    }
                    if options.plain() {
                        p["baseInstructions"] = crate::provider::CODEX_ROLE.into()
                    }
                    if options.fast {
                        p["serviceTier"] = "priority".into()
                    }
                    send(out, json!({"id":2,"method":"thread/start","params":p}))?
                }
                Some(2) if self.thread.is_empty() => {
                    if result["sandbox"]["type"] != "readOnly"
                        || result["sandbox"]["networkAccess"] != false
                        || result["approvalPolicy"] != "never"
                    {
                        return Err("Codex sandbox mismatch".into());
                    }
                    self.thread = result["thread"]["id"]
                        .as_str()
                        .filter(|s| !s.is_empty())
                        .ok_or("Missing thread")?
                        .to_owned();
                    self.turn(out, effort, input, options.schema)?
                }
                Some(3) => {
                    self.turn = result["turn"]["id"]
                        .as_str()
                        .ok_or("Missing turn")?
                        .to_owned()
                }
                _ => return Err("Unexpected Codex reply".into()),
            }
        }
        Ok(())
    }
    pub fn feed<'a>(&mut self, provider: &str, e: &'a Value) -> Option<(&'a str, bool)> {
        let part = self.read(provider, e);
        if part.is_none() && provider == "CODEX" && e["method"] == "item/agentMessage/delta" {
            self.remarks += e["params"]["delta"].as_str().map_or(0, str::len);
            if self.remarks > REMARKS {
                self.failure = Some("error: endless remarks".into());
            }
        }
        if let Some((delta, reset)) = part {
            if reset {
                self.tail.clear();
            }
            self.tail.push_str(delta);
            if self.tail.len() >= ENDLESS {
                if repeats(self.tail.as_bytes()) {
                    self.failure = Some("error: endless reply".into());
                }
                self.tail.clear();
            }
        }
        part
    }
    fn read<'a>(&mut self, provider: &str, e: &'a Value) -> Option<(&'a str, bool)> {
        match provider {
            // A sub-agent speaks to its parent, not to the user.
            "CLAUDE" if !e["parent_tool_use_id"].is_null() => None,
            "CLAUDE" => match e["type"].as_str()? {
                "stream_event" if e["event"]["delta"]["type"] == "text_delta" => {
                    Some((e["event"]["delta"]["text"].as_str()?, false))
                }
                // With a schema, Claude writes the reply as the input of its only tool.
                "stream_event" if e["event"]["content_block"]["name"] == "StructuredOutput" => {
                    Some(("", true))
                }
                "stream_event" if e["event"]["delta"]["type"] == "input_json_delta" => {
                    Some((e["event"]["delta"]["partial_json"].as_str()?, false))
                }
                "result" => {
                    if e["is_error"] == true {
                        self.failure = Some(e["result"].to_string())
                    } else if e["structured_output"].is_object() {
                        self.done = Some(e["structured_output"].to_string())
                    } else {
                        self.done = e["result"].as_str().map(str::to_owned)
                    }
                    None
                }
                _ => None,
            },
            "ANTIGRAVITY" => match e["event"].as_str()? {
                "step_update" => {
                    let u = &e["step_update"];
                    if u["step_type"] != "agent_response"
                        || !matches!(u["state"].as_str()?, "ACTIVE" | "DONE")
                    {
                        return None;
                    }
                    let key = u["step_index"].as_u64()?.to_string();
                    let reset = self.item != key;
                    self.item = key;
                    Some((u["text_delta"].as_str()?, reset))
                }
                "error" => {
                    self.failure = Some(e["error"].to_string());
                    None
                }
                "result" => {
                    let r = &e["result"];
                    if r["status"] != "SUCCESS" || self.done.is_some() {
                        self.failure = Some(r["error"].to_string())
                    } else {
                        self.done = r["response"].as_str().map(str::to_owned)
                    }
                    None
                }
                _ => None,
            },
            "CODEX" => {
                let p = &e["params"];
                if self.thread.is_empty() || self.turn.is_empty() || p["threadId"] != self.thread {
                    return None;
                }
                let m = e["method"].as_str()?;
                if m == "turn/completed" && p["turn"]["id"] == self.turn {
                    if p["turn"]["status"] == "completed" {
                        self.done = self.message.take();
                        if self.done.is_none() {
                            // The server stays open, so waiting longer cannot help.
                            self.failure = Some("error: finished without an answer".into())
                        }
                    } else {
                        self.failure = Some(p["turn"]["error"]["message"].to_string())
                    }
                    return None;
                }
                if p["turnId"] != self.turn {
                    return None;
                }
                match m {
                    "item/started" if p["item"]["type"] == "agentMessage" => {
                        self.item = if p["item"]["phase"] == "commentary" {
                            String::new()
                        } else {
                            p["item"]["id"].as_str()?.into()
                        };
                        self.message = None;
                        Some(("", true))
                    }
                    "item/agentMessage/delta"
                        if !self.item.is_empty() && p["itemId"] == self.item =>
                    {
                        Some((p["delta"].as_str()?, false))
                    }
                    "item/completed"
                        if p["item"]["type"] == "agentMessage"
                            && p["item"]["phase"] != "commentary" =>
                    {
                        self.message = p["item"]["text"].as_str().map(str::to_owned);
                        None
                    }
                    _ => None,
                }
            }
            _ => None,
        }
    }
}

// A single read-only connection follows the visible turn. Read large checkpoints
// only on replacement, and send deltas instead of resending the whole timeline.
pub fn watch(base: &Path, id: &str, live: bool) -> Result<(), String> {
    use std::os::unix::fs::MetadataExt;
    if !crate::valid_id(id) {
        return Err("작업 ID 오류".into());
    }
    let path = base.join("runs").join(id).join("checkpoint.json");
    if path.canonicalize().ok().as_ref() != Some(&path) {
        return Err("경로 오류".into());
    }
    let mut last = None;
    let mut state = Value::Null;
    let mut previous = None::<String>;
    let mut last_canvas = Value::Null;
    let mut slide = Value::Null;
    let mut sent = Value::Null;
    let mut saved = Value::Null;
    let mut sampled = None::<Instant>;
    let stdout = io::stdout();
    let mut out = stdout.lock();
    let start = Instant::now();
    let mut heartbeat = start;
    while start.elapsed() < Duration::from_secs(600) {
        let meta = fs::symlink_metadata(&path).map_err(|e| e.to_string())?;
        if !meta.is_file() {
            break;
        }
        let rev = (meta.ino(), meta.len(), meta.mtime(), meta.mtime_nsec());
        if last != Some(rev) {
            state = serde_json::from_slice(&fs::read(&path).map_err(|e| e.to_string())?)
                .map_err(|e| e.to_string())?;
            if state["info"]["run_id"] != id {
                break;
            }
            if state["info"]["status"] != "running"
                || state["finished"] == true
                || crate::liveness::worker_exited(&state, &path)
            {
                // The app asks once more when a job ends, so its last screens are not missed.
                let last = work::frame(base, &state);
                if live && sent != last {
                    let _ = writeln!(out, "{}", json!({"workspace":last}));
                    let _ = out.flush();
                }
                break;
            }
            if live {
                saved = work::frame(base, &state);
                sampled = None;
            }
            last = Some(rev);
        }
        if live && sampled.is_none_or(|t| t.elapsed() >= Duration::from_millis(500)) {
            sampled = Some(Instant::now());
            let mut visible = saved.clone();
            let job = path.parent().ok_or("Missing job")?;
            if let Some(packet) = work::packet(job, &state) {
                if last_canvas != packet {
                    slide = if packet["canvas"].is_object() {
                        json!(
                            crate::pipeline::slide_preview(base, job, &state, &packet["canvas"])
                                .ok()
                        )
                    } else {
                        Value::Null
                    };
                    last_canvas = packet.clone();
                    if work::packet(job, &state).is_none() {
                        continue;
                    }
                }
                visible["slide"] = slide.clone();
                visible["pages"] = packet["pages"].clone();
                visible["proofs"] = json!([]);
                visible["writing"] = true.into();
            }
            if sent != visible {
                let frame = json!({"workspace":visible});
                if writeln!(out, "{frame}").and_then(|_| out.flush()).is_err() {
                    break;
                }
                sent = visible;
            }
        }
        let next = current(base, &state);
        let now = Instant::now();
        if previous != next || heartbeat.elapsed() > Duration::from_secs(5) || heartbeat == start {
            let frame = match (&previous, &next) {
                (Some(a), Some(b)) if b.starts_with(a) && b != a => json!({"append":&b[a.len()..]}),
                _ if previous == next && heartbeat != start => json!({}),
                _ => json!({"replace":next.as_deref().unwrap_or("")}),
            };
            if writeln!(out, "{frame}").and_then(|_| out.flush()).is_err() {
                break;
            }
            previous = next;
            heartbeat = now;
        }
        std::thread::sleep(Duration::from_millis(160));
    }
    Ok(())
}
pub fn sensitive(text: &str) -> bool {
    SECRET.is_match(text)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preview_never_splices_fragments_after_overflow() {
        let dir = std::env::temp_dir().join(format!("lr-preview-gap-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        {
            let mut p = Preview::new(&dir, "agent-1", &json!({"attempt_id":"a"})).unwrap();
            let prefix = r#"{"tool":"answer","summary":"start"#;
            p.append(prefix, false);
            p.append(&"가".repeat(100000), false);
            p.append("end", false);
            p.flush();
            assert_eq!(p.raw, prefix);
            p.append(prefix, true);
            p.append("again", false);
            p.flush();
            assert_eq!(preview(&p.raw, false).as_deref(), Some("startagain"));
        }
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn streams() {
        let cases: Vec<Value> =
            serde_json::from_str(include_str!("../tests/streams.json")).unwrap();
        for case in cases {
            let mut d = Decoder {
                thread: "t".into(),
                turn: "u".into(),
                ..Default::default()
            };
            let mut raw = String::new();
            let mut samples = Vec::new();
            for event in case["events"].as_array().unwrap() {
                if let Some((text, reset)) = d.feed(case["provider"].as_str().unwrap(), event) {
                    if reset {
                        raw.clear()
                    }
                    raw.push_str(text);
                    if let Some(v) = preview(&raw, false) {
                        samples.push(v);
                    }
                    assert!(d.done.is_none());
                }
            }
            assert_eq!(samples, ["완", "완료"]);
            assert_eq!(raw, d.done.unwrap());
        }
    }
    #[test]
    fn codex_receives_the_schema_and_tier_only_when_asked() {
        let shape = json!({"type":"object"});
        for on in [false, true] {
            let options = crate::provider::Options {
                schema: on.then_some(&shape),
                fast: on,
                features: crate::delegate::Features::read(&if on {
                    json!(["files"])
                } else {
                    json!([])
                }),
                ..Default::default()
            };
            let mut d = Decoder::default();
            let mut out = Vec::new();
            let ready = json!({"id":2,"result":{"sandbox":{"type":"readOnly","networkAccess":false},
                "approvalPolicy":"never","thread":{"id":"t"}}});
            for e in [json!({"id":1,"result":{}}), ready] {
                d.rpc(
                    &e,
                    &mut out,
                    "default",
                    "low",
                    &json!([]),
                    Path::new("/"),
                    options,
                )
                .unwrap();
            }
            let sent: Vec<Value> = std::str::from_utf8(&out)
                .unwrap()
                .lines()
                .map(|l| serde_json::from_str(l).unwrap())
                .collect();
            assert_eq!(sent[1]["params"].get("serviceTier").is_some(), on);
            assert_eq!(sent[1]["params"]["sandbox"], "read-only");
            // A call with open features needs the usual instructions for them.
            assert_eq!(sent[1]["params"].get("baseInstructions").is_none(), on);
            assert_eq!(sent[2]["params"].get("outputSchema").is_some(), on);
            assert_eq!(sent[2]["params"]["effort"], "low");
        }
    }
    #[test]
    fn a_reply_that_only_repeats_itself_is_stopped() {
        let feed = |parts: &mut dyn Iterator<Item = String>| {
            let mut d = Decoder::default();
            for text in parts {
                let e = json!({"type":"stream_event","event":{"delta":{"type":"text_delta","text":text}}});
                d.feed("CLAUDE", &e);
            }
            d.failure
        };
        for same in [
            "\n",
            "  ",
            "\"next_load\":\"light\",",
            "같은 문장을 반복합니다. ",
        ] {
            assert!(
                feed(&mut (0..9000).map(|_| same.into())).is_some(),
                "{same}"
            );
        }
        // A longer block that comes again and again counts as well.
        let block: String = (0..150).map(|n| format!("{n} 확인, ")).collect();
        assert!(block.len() > 1500 && block.len() < 2000, "{}", block.len());
        assert!(feed(&mut (0..20).map(|_| block.clone())).is_some());
        // Remarks are not shown, so nobody would notice that they never end.
        let mut d = Decoder::default();
        let remark = json!({"method":"item/agentMessage/delta","params":{"delta":"생각 중 "}});
        for _ in 0..500 {
            d.feed("CODEX", &remark);
        }
        assert!(d.failure.is_none());
        for _ in 0..3000 {
            d.feed("CODEX", &remark);
        }
        assert!(d.failure.is_some());
        // Long tables, code and separators are normal replies.
        assert!(feed(&mut (0..9000).map(|n| format!("row {n},42\n"))).is_none());
        assert!(feed(&mut (0..90).map(|n| format!("{}\n{n}\n", "-".repeat(900)))).is_none());
    }
    #[test]
    fn claude_structured_output_streams_like_text() {
        let mut d = Decoder::default();
        let start = json!({"type":"stream_event","event":{"type":"content_block_start","content_block":{"type":"tool_use","name":"StructuredOutput"}}});
        let part = json!({"type":"stream_event","event":{"delta":{"type":"input_json_delta","partial_json":"{\"summary\":\"안"}}});
        assert_eq!(d.feed("CLAUDE", &start), Some(("", true)));
        assert_eq!(d.feed("CLAUDE", &part), Some(("{\"summary\":\"안", false)));
    }
    #[test]
    fn work_units_from_three_cli_streams() {
        let cases: Vec<Value> =
            serde_json::from_str(include_str!("../tests/streams.json")).unwrap();
        for case in cases {
            let mut decoder = Decoder {
                thread: "t".into(),
                turn: "u".into(),
                ..Default::default()
            };
            let mut raw = String::new();
            let mut emitted = false;
            for mut e in case["events"].as_array().unwrap().clone() {
                for path in [
                    "/params/delta",
                    "/step_update/text_delta",
                    "/event/delta/text",
                ] {
                    if let Some(v) = e.pointer_mut(path) {
                        if v.as_str().is_some_and(|t| t.ends_with('완')) {
                            *v = json!(
                                r#"{"files":{"document.json":{"slides":[{"title":"Page 1","notes":"hidden"},{"title":"unfinished"#
                            );
                        }
                    }
                }
                if let Some((delta, reset)) = decoder.feed(case["provider"].as_str().unwrap(), &e) {
                    if reset {
                        raw.clear()
                    }
                    raw.push_str(delta);
                    if raw.ends_with("unfinished") {
                        let root = std::env::temp_dir()
                            .join(format!("lr-unit-{}", crate::nonce().unwrap()));
                        fs::create_dir(&root).unwrap();
                        let mut s = json!({"kind":"document","attempt_id":"one","info":{"stages":[{"stage":"codex-implement","status":"running","work_tag":"phase-2"}]}});
                        let mut p = Preview::new(&root, "phase-2", &s).unwrap();
                        p.append(&raw, false);
                        let data = work::live(&root, &s).unwrap();
                        assert_eq!(data.as_array().unwrap().len(), 1);
                        assert_eq!(data[0]["name"], "Page 1");
                        assert!(!data.to_string().contains("hidden"));
                        s["attempt_id"] = json!("two");
                        assert!(work::live(&root, &s).is_none());
                        s["info"]["stages"][0]["stage"] = json!("independent-recheck");
                        assert!(Preview::new(&root, "phase-2", &s).is_none());
                        drop(p);
                        fs::remove_dir(root).unwrap();
                        emitted = true;
                        break;
                    }
                }
            }
            assert!(emitted, "{}", case["provider"]);
        }
    }
    #[test]
    fn escaped_boundary() {
        let raw = r#"{"tool":"finish","summary":"안녕\n\"🌎\" \ud83d\ude04","files":["private"]}"#;
        let expected = "안녕\n\"🌎\" 😄";
        for (i, _) in raw.char_indices() {
            if let Some(s) = preview(&raw[..i], false) {
                assert!(expected.starts_with(&s), "{s}")
            }
        }
        assert_eq!(preview(raw, false).unwrap(), expected);
        assert_eq!(preview(r#"{"summary":"최종"#, true).unwrap(), "최종");
        for v in [
            r#"{"summary":"tool data"}"#,
            r#"{"tool":"shell","summary":"abc"#,
            r#"{"tool":"answer","summary":"ghp_abcd"#,
        ] {
            assert!(preview(v, false).is_none())
        }
    }
    #[test]
    fn no_untrusted_sandbox() {
        let mut out = vec![];
        let result = Decoder::default().rpc(
            &json!({"id":2,"result":{"sandbox":{"type":"dangerFullAccess"}}}),
            &mut out,
            "default",
            "medium",
            &json!([]),
            Path::new("/"),
            Default::default(),
        );
        assert!(result.is_err() && out.is_empty());
    }
}
