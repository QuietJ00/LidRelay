use super::{models::PROVIDERS, process, storage, Result, Settings};
use chrono::{DateTime, Datelike, FixedOffset, Local, TimeZone};
use regex::Regex;
use serde_json::{json, Value};
use std::fs;
use std::path::Path;
use std::process::Stdio;
use std::sync::LazyLock;
use std::time::{Duration, Instant};

const NAMES: [&str; 3] = ["Claude Code", "Codex", "Antigravity"];
const CLAUDE_ARGS: [&str; 7] = [
    "--tools",
    "",
    "--strict-mcp-config",
    "--no-chrome",
    "--settings",
    r#"{"disableAllHooks":true}"#,
    "/usage",
];

#[derive(Debug, Clone, PartialEq)]
struct Row {
    group: String,
    window: String,
    remaining: f64,
    reset: Option<i64>,
    text: Option<String>,
}

impl Row {
    fn new(group: &str, window: &str, remaining: f64, reset: &Value, now: i64) -> Option<Self> {
        let reset = reset
            .as_f64()
            .map(|n| n as i64)
            .or_else(|| {
                DateTime::parse_from_rfc3339(reset.as_str()?)
                    .ok()
                    .map(|t| t.timestamp())
            })
            .filter(|n| *n > 0);
        // A plan reported above 100% is exhausted, not unknown.
        let remaining = remaining
            .min(100.)
            .max(if remaining >= -100. { 0. } else { remaining });
        ((0. ..=100.).contains(&remaining) && reset.is_none_or(|n| n > now)).then(|| Self {
            group: group.into(),
            window: window.into(),
            remaining,
            reset,
            text: None,
        })
    }
}

static CODEX_GROUP: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\A[A-Za-z0-9_. -]{1,60}\z").unwrap());
static AGY_GROUP: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\A[A-Za-z0-9_ .()+-]{1,80}\z").unwrap());

fn codex_windows(doc: &Value, now: i64) -> Vec<Row> {
    let fallback = json!({"codex":doc["rateLimits"]});
    let mut pools = &doc["rateLimitsByLimitId"];
    if pools["codex"].is_null() {
        pools = &fallback;
    }
    pools
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(name, _)| CODEX_GROUP.is_match(name))
        .flat_map(|(name, pool)| {
            ["primary", "secondary"].into_iter().filter_map(move |key| {
                let v = &pool[key];
                let window = match v["windowDurationMins"].as_f64() {
                    Some(300.) => "5시간".into(),
                    Some(10080.) => "주간".into(),
                    Some(_) => format!("{}분", v["windowDurationMins"]),
                    None => key.into(),
                };
                Row::new(
                    name,
                    &window,
                    100. - v["usedPercent"].as_f64()?,
                    &v["resetsAt"],
                    now,
                )
            })
        })
        .collect()
}

fn agy_windows(doc: &Value, now: i64) -> Vec<Row> {
    if !doc.is_object() || (!doc["status"].is_null() && doc["status"] != "SUCCESS") {
        return vec![];
    }
    doc.pointer("/command/data/groups")
        .filter(|v| !v.is_null())
        .unwrap_or(&doc["groups"])
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|g| {
            Some((
                g["name"].as_str().filter(|name| AGY_GROUP.is_match(name))?,
                g["buckets"].as_array()?,
            ))
        })
        .flat_map(|(name, buckets)| {
            buckets.iter().filter_map(move |v| {
                let window = match v["window"].as_str()? {
                    "weekly" => "주간",
                    "5h" => "5시간",
                    _ => return None,
                };
                Row::new(
                    name,
                    window,
                    v["remaining_fraction"].as_f64()? * 100.,
                    &v["reset_time"],
                    now,
                )
            })
        })
        .collect()
}

static RESET: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
    r"(?i)\A(?:(Jan|Feb|Mar|Apr|May|Jun|Jul|Aug|Sep|Oct|Nov|Dec) ([0-9]{1,2}) at )?([0-9]{1,2})(?::([0-9]{2}))?\s*(am|pm)?\s+(KST|\(UTC\)|UTC|\([A-Za-z_]+(?:/[A-Za-z0-9_+-]+)+\))\z"
).unwrap()
});
static HEADING: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\bCurrent (session|week(?:ly)?)(?:\s*\(([^)]*)\))?").unwrap()
});
static OTHER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(?:Extra usage|Additional usage|Usage credits|Overage|Daily limit|Monthly|Pay as you go|Current day|Current month)").unwrap()
});
static PERCENT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)([0-9]{1,3}(?:\.[0-9]+)?)\s*%\s*(used|remaining|left|consumed)\b").unwrap()
});
static RESET_LINE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\bresets?\s+(.+)").unwrap());
static CLAUDE_GROUP: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\A[A-Za-z0-9_ .+-]{1,35}\z").unwrap());
static RESET_LABEL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\A[A-Za-z0-9_:, .()/+\-]{1,54}\z").unwrap());

/// Claude Code names the zone of this Mac. Any other zone stays unknown instead of guessed.
fn local_zone(name: &str, now: i64) -> Option<FixedOffset> {
    let link = std::fs::read_link("/etc/localtime").ok()?;
    let local = link.to_str()?.split_once("zoneinfo/")?.1;
    (local == name).then(|| {
        use chrono::Offset;
        chrono::Local
            .timestamp_opt(now, 0)
            .single()
            .map(|t| t.offset().fix())
    })?
}

fn claude_reset(label: &str, now: i64) -> Option<i64> {
    let m = RESET.captures(label)?;
    let zone = match &m[6] {
        "UTC" | "(UTC)" | "utc" | "(utc)" => FixedOffset::east_opt(0)?,
        name if name.eq_ignore_ascii_case("KST") => FixedOffset::east_opt(9 * 3600)?,
        name => local_zone(name.trim_matches(['(', ')']), now)?,
    };
    let t = zone.timestamp_opt(now, 0).single()?;
    let hour: u32 = m[3].parse().ok()?;
    let hour = match m.get(5) {
        Some(v) if (1..=12).contains(&hour) => {
            hour % 12
                + if v.as_str().eq_ignore_ascii_case("pm") {
                    12
                } else {
                    0
                }
        }
        Some(_) => return None,
        None => hour,
    };
    let minute = m.get(4).map_or(Some(0), |x| x.as_str().parse().ok())?;
    let dated = m.get(1).is_some();
    let month = if dated {
        1 + [
            "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
        ]
        .iter()
        .position(|month| month.eq_ignore_ascii_case(&m[1]))? as u32
    } else {
        t.month()
    };
    let day = if dated { m[2].parse().ok()? } else { t.day() };
    let year = t.year() + i32::from(t.month() == 12 && month == 1);
    let mut target = zone
        .with_ymd_and_hms(year, month, day, hour, minute, 0)
        .single()?
        .timestamp();
    if !dated && target < now - 60 {
        target += 86400;
    }
    (target >= now - 60 && target <= now + if dated { 8 * 86400 } else { 6 * 3600 })
        .then_some(target + 60)
}

fn claude_windows(screen: &str, now: i64) -> Vec<Row> {
    let mut rows = Vec::<Row>::new();
    let mut current: Option<Row> = None;
    let save = |current: &mut Option<Row>, rows: &mut Vec<Row>| {
        if let Some(row) = current.take().filter(|r| r.remaining.is_finite()) {
            if !rows
                .iter()
                .any(|r| r.group == row.group && r.window == row.window)
            {
                rows.push(row);
            }
        }
    };
    for line in screen.lines() {
        let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
        if let Some(m) = HEADING.captures(&line) {
            save(&mut current, &mut rows);
            let name = m.get(2).map(|v| v.as_str().trim()).unwrap_or_default();
            let group = if name.eq_ignore_ascii_case("all")
                || name.eq_ignore_ascii_case("all models")
                || !CLAUDE_GROUP.is_match(name)
            {
                NAMES[0].into()
            } else {
                format!("Claude Code · {name}")
            };
            let window = if m[1].eq_ignore_ascii_case("session") {
                "5시간"
            } else {
                "주간"
            };
            current = Some(Row {
                group,
                window: window.into(),
                remaining: f64::NAN,
                reset: None,
                text: None,
            });
        } else if OTHER.is_match(&line) {
            save(&mut current, &mut rows);
        }
        let Some(row) = &mut current else {
            continue;
        };
        if row.remaining.is_nan() {
            if let Some(m) = PERCENT.captures(&line) {
                let used =
                    m[2].eq_ignore_ascii_case("used") || m[2].eq_ignore_ascii_case("consumed");
                if let Ok(p) = m[1].parse::<f64>() {
                    if (0. ..=100.).contains(&p) {
                        row.remaining = if used { 100. - p } else { p };
                    }
                }
            }
        }
        if let Some(m) = RESET_LINE.captures(&line) {
            let label = m[1].split('·').next().unwrap_or_default().trim();
            let label = label
                .strip_suffix("(Asia/Seoul)")
                .map_or_else(|| label.into(), |v| format!("{} KST", v.trim_end()));
            row.reset = claude_reset(&label, now);
            row.text = RESET_LABEL.is_match(&label).then_some(label);
        }
    }
    save(&mut current, &mut rows);
    rows
}

fn claude_room(s: &Settings) -> Result<std::path::PathBuf> {
    let room = s.base.join("usage-room");
    storage::private_dir(&room)?;
    let mut entries = fs::read_dir(&room).map_err(|_| "Unexpected usage directory")?;
    if entries.any(|e| !e.is_ok_and(|e| e.file_name() == ".DS_Store")) {
        return Err("Unexpected usage directory".into());
    }
    Ok(room)
}

fn claude_usage(s: &Settings, now: i64) -> Result<Vec<Row>> {
    let tmux = process::host(s, "tmux").ok_or("tmux is unavailable")?;
    let claude = process::host(s, "claude").ok_or("Claude Code is unavailable")?;
    let room = claude_room(s)?;
    // The socket lives in a private directory and never attaches to an existing server.
    let dir = storage::TempDir::new(&s.base, "usage")?;
    let socket = dir.path().join("s");
    let make = || {
        let mut cmd = process::command(s, &tmux, &room);
        cmd.args(["-f", "/dev/null", "-S"]).arg(&socket);
        cmd
    };
    let result = (|| {
        let mut cmd = make();
        cmd.args([
            "new-session",
            "-d",
            "-s",
            "usage",
            "-x",
            "150",
            "-y",
            "64",
            "-c",
        ])
        .arg(&room)
        .arg(claude)
        .args(CLAUDE_ARGS);
        process::capture(cmd, 4, 4096)?;
        let deadline = Instant::now() + Duration::from_secs(16);
        let mut rows = Vec::new();
        while Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(350));
            let mut cmd = make();
            cmd.args(["capture-pane", "-p", "-t", "usage:0.0"]);
            let Ok(bytes) = process::capture(cmd, 2, 128 * 1024) else {
                break;
            };
            let screen = String::from_utf8_lossy(&bytes);
            let lower = screen.to_lowercase();
            if [
                "trust this folder",
                "quick safety check",
                "please run /login",
                "authentication required",
            ]
            .iter()
            .any(|v| lower.contains(v))
            {
                return Ok(Vec::new());
            }
            let parsed = claude_windows(&screen, now);
            if !parsed.is_empty() {
                if parsed == rows && rows.len() >= 2 {
                    break;
                }
                rows = parsed;
            }
        }
        Ok(rows)
    })();
    let mut cmd = make();
    cmd.arg("kill-server");
    let _ = process::capture(cmd, 2, 4096);
    result
}

fn collect(s: &Settings, requested: &[&str], now: i64) -> Vec<(&'static str, Vec<Row>)> {
    std::thread::scope(|scope| {
        let tasks: Vec<_> = PROVIDERS
            .into_iter()
            .filter(|p| requested.contains(p))
            .map(|p| {
                (
                    p,
                    scope.spawn(move || match p {
                        "CLAUDE" => claude_usage(s, now).unwrap_or_default(),
                        "CODEX" => codex_windows(
                            &process::codex(s, "account/rateLimits/read", Value::Null)
                                .unwrap_or_default(),
                            now,
                        ),
                        _ => {
                            let Some(agy) = process::host(s, "agy") else {
                                return vec![];
                            };
                            let mut cmd = process::command(s, &agy, Path::new("/"));
                            cmd.args(["usage", "--json"]);
                            process::capture(cmd, 22, 1024 * 1024)
                                .ok()
                                .and_then(|v| serde_json::from_slice(&v).ok())
                                .map_or_else(Vec::new, |doc| agy_windows(&doc, now))
                        }
                    }),
                )
            })
            .collect();
        tasks
            .into_iter()
            .map(|(p, t)| (p, t.join().unwrap_or_default()))
            .collect()
    })
}

fn group_rows(rows: &[Row]) -> Vec<(&str, Vec<&Row>)> {
    let mut result: Vec<(&str, Vec<&Row>)> = Vec::new();
    for row in rows {
        if let Some((_, entries)) = result.iter_mut().find(|(g, _)| *g == row.group) {
            entries.push(row);
        } else {
            result.push((&row.group, vec![row]));
        }
    }
    result
}

fn title(provider: &str, group: &str, cli: bool) -> String {
    match (provider, group) {
        ("CODEX", g) if g.eq_ignore_ascii_case("codex") => "Codex".into(),
        ("CODEX", g) => format!("Codex · {g}"),
        ("ANTIGRAVITY", "Gemini Models") if cli => "Antigravity · Gemini 공용".into(),
        ("ANTIGRAVITY", "Gemini Models") => "Antigravity · Gemini".into(),
        ("ANTIGRAVITY", "Claude and GPT models") if !cli => "Antigravity · Claude / GPT".into(),
        ("ANTIGRAVITY", "ANTIGRAVITY" | "Antigravity") => "Antigravity".into(),
        ("ANTIGRAVITY", g) => format!("Antigravity · {g}"),
        ("CLAUDE", "CLAUDE") => "Claude Code".into(),
        (_, g) => g.into(),
    }
}

fn menu_groups(rows: &[(&str, Vec<Row>)]) -> Vec<Value> {
    let mut groups = Vec::new();
    for (p, entries) in rows {
        let mut grouped = group_rows(entries);
        if grouped.is_empty() {
            grouped.push((p, Vec::new()));
        }
        for (g, windows) in grouped {
            let rows: Vec<_> = windows
                .into_iter()
                .map(|r| {
                    json!({
                        "window":r.window,"remaining":r.remaining,
                        "reset":r.reset.map(|t| if r.text.is_some() { t-60 } else { t }),
                        "text":r.text
                    })
                })
                .collect();
            // An empty reply is a failed lookup. The app keeps the last reading and says so.
            let failed = rows.is_empty();
            groups.push(json!({"key":p,"title":title(p,g,false),"rows":rows,"stale":failed}));
        }
    }
    groups
}

fn cache(s: &Settings, groups: &[Value], requested: &[&str], now: i64) -> Result<()> {
    let path = s.base.join("routing.json");
    let _lock = storage::lock(&s.base.join("routing.json.lock"), libc::LOCK_EX)
        .map_err(|_| "routing cache")?;
    let mut data = storage::json(&path, 1024 * 1024)?.unwrap_or_else(|| json!({}));
    let root = data.as_object_mut().ok_or("routing cache")?;
    let quota = root.entry("quota").or_insert(Value::Null);
    if quota.is_null() {
        *quota = json!({});
    }
    let q = quota.as_object_mut().ok_or("routing cache")?;
    for p in requested {
        q.remove(*p);
    }
    for group in groups {
        if !["Claude Code", "Codex", "Antigravity · Gemini"]
            .iter()
            .any(|t| group["title"] == *t)
        {
            continue;
        }
        let mut minimum: Option<f64> = None;
        let mut expiry = now + 600;
        let mut exhausted_until = Some(0);
        for r in group["rows"].as_array().into_iter().flatten() {
            let reset = r["reset"].as_i64();
            if let Some(p) = r["remaining"]
                .as_f64()
                .filter(|p| (0. ..=100.).contains(p) && reset.is_none_or(|t| t > now))
            {
                minimum = Some(minimum.map_or(p, |v| v.min(p)));
                expiry = expiry.min(reset.unwrap_or(expiry));
                if p == 0. {
                    exhausted_until = exhausted_until.zip(reset).map(|(latest, reset)| {
                        latest.max(if r["text"].is_string() {
                            reset + 60
                        } else {
                            reset
                        })
                    });
                }
            }
        }
        if let (Some(p), Some(key)) = (minimum, group["key"].as_str()) {
            let entry = if p == 0. {
                json!([p, expiry, exhausted_until])
            } else {
                json!([p, expiry])
            };
            q.insert(key.into(), entry);
        }
    }
    storage::write(
        &path,
        &serde_json::to_vec(&data).map_err(|_| "routing cache")?,
    )
}

pub(super) fn menu(s: &Settings, args: &[String]) -> Result<Value> {
    let requested: Vec<_> = match args {
        [] => PROVIDERS.to_vec(),
        [arg] => arg.split(',').collect(),
        _ => return Err("Invalid provider selection".into()),
    };
    if !requested.iter().all(|p| PROVIDERS.contains(p)) {
        return Err("Invalid provider selection".into());
    }
    let now = chrono::Utc::now().timestamp();
    let groups = menu_groups(&collect(s, &requested, now));
    let _ = cache(s, &groups, &requested, chrono::Utc::now().timestamp());
    Ok(json!({"groups":groups}))
}

fn bar(label: &str, row: Option<&Row>) -> String {
    let title = if label == "주간" { "주간 " } else { label };
    let Some(r) = row else {
        return format!("  {title}  {}  UNKNOWN\n", "·".repeat(16));
    };
    let p = r.remaining;
    let n = if p == 0. {
        0
    } else if p == 100. {
        16
    } else {
        ((p * 16. / 100.).round() as usize).clamp(1, 15)
    };
    let pct = if p > 0. && p < 0.1 {
        "<0.1".into()
    } else if p < 100. && p > 99.9 {
        ">99.9".into()
    } else {
        format!("{p:.1}").trim_end_matches(".0").to_owned()
    };
    let reset = r
        .text
        .clone()
        .or_else(|| {
            Local
                .timestamp_opt(r.reset?, 0)
                .single()
                .map(|t| t.format("%m-%d %H:%M %Z").to_string())
        })
        .unwrap_or_else(|| "UNKNOWN".into());
    format!(
        "  {title}  {}{}  {:>6} 남음  ·  초기화 {reset}\n",
        "█".repeat(n),
        "░".repeat(16 - n),
        format!("{pct}%")
    )
}

pub(super) fn report(s: &Settings, args: &[String]) -> Result<String> {
    if args == ["--setup-claude"] {
        let claude = process::host(s, "claude").ok_or("Claude Code is unavailable")?;
        let mut cmd = process::command(s, &claude, &claude_room(s)?);
        let status = cmd
            .args(CLAUDE_ARGS)
            .stdin(Stdio::inherit())
            .stdout(Stdio::inherit())
            .status()
            .map_err(|_| "Claude Code is unavailable")?;
        return if status.success() {
            Ok(String::new())
        } else {
            Err("Claude Code setup failed".into())
        };
    }
    if !args.is_empty() {
        return Err("Usage: lidrelay quota [--setup-claude]".into());
    }
    let now = Local::now();
    let mut report = format!("AI 사용량 · 잔여 기준 · {}\n", now.format("%m-%d %H:%M %Z"));
    for ((p, rows), name) in collect(s, &PROVIDERS, now.timestamp())
        .into_iter()
        .zip(NAMES)
    {
        let mut groups = group_rows(&rows);
        if groups.is_empty() {
            groups.push((name, vec![]));
        }
        for (g, windows) in groups {
            report.push_str(&format!("\n{}\n", title(p, g, true)));
            let mut keys = if g.starts_with("Claude Code · ") {
                Vec::new()
            } else {
                vec!["5시간", "주간"]
            };
            for row in &windows {
                if !keys.contains(&row.window.as_str()) {
                    keys.push(&row.window);
                }
            }
            for k in keys {
                report.push_str(&bar(k, windows.iter().copied().find(|r| r.window == k)));
            }
            if windows.is_empty() {
                if p == "CLAUDE" {
                    let instance = if s.base.ends_with("lidrelay-local") {
                        "lidrelay-local"
                    } else {
                        "lidrelay"
                    };
                    report.push_str(&format!(
                        "  조회 불가 · {instance} quota --setup-claude 에서 로그인 및 폴더 확인\n"
                    ));
                } else {
                    report.push_str("  조회 불가 · CLI 로그인과 버전 확인\n");
                }
            }
        }
    }
    Ok(report)
}

pub(super) fn exhausted_until(s: &Settings, provider: &str) -> Option<i64> {
    let now = chrono::Utc::now().timestamp();
    let (_, rows) = collect(s, &[provider], now).pop()?;
    reset_for(provider, &rows)
}

fn reset_for(provider: &str, rows: &[Row]) -> Option<i64> {
    let group = match provider {
        "CLAUDE" => "Claude Code",
        "CODEX" => "codex",
        "ANTIGRAVITY" => "Gemini Models",
        _ => return None,
    };
    rows.iter()
        .filter(|r| r.group.eq_ignore_ascii_case(group) && r.remaining == 0.)
        .map(|r| r.reset)
        .collect::<Option<Vec<_>>>()?
        .into_iter()
        .max()
}

pub(super) fn after_quota(
    state: &mut Value,
    eligible: &[&str],
    clock: impl Fn() -> i64,
    exhausted: impl Fn(&str) -> Option<i64>,
    checkpoint: impl FnOnce(&Value) -> Result<()>,
    wait: impl FnOnce(u64) -> Result<()>,
) -> Result<()> {
    if !state["info"].is_object() || !(state["resets"].is_object() || state["resets"].is_null()) {
        return Err("Invalid run checkpoint".into());
    }
    let now = clock();
    let deadline = state["info"]["wait_deadline"]
        .as_i64()
        .or_else(|| now.checked_add(state["auto_wait"].as_i64()?))
        .ok_or("No automatic wait configured")?;
    state["info"]["wait_deadline"] = json!(deadline);
    if state["resets"].is_null() {
        state["resets"] = json!({});
    }
    let mut scheduled = Vec::new();
    for &provider in eligible {
        let prior = state["resets"][provider].as_i64();
        let reset = prior
            .filter(|&reset| reset > now)
            .or_else(|| exhausted(provider))
            .or(prior);
        if let Some(reset) = reset {
            state["resets"][provider] = json!(reset);
            if reset > 0 {
                scheduled.push((provider, reset));
            }
        }
    }
    let now = clock();
    let target = scheduled
        .iter()
        .map(|(_, reset)| reset.saturating_add(2))
        .min()
        .ok_or("No reliable reset time; manual resume required")?
        .max(now.saturating_add(1));
    if state["mission"]["deadline"]
        .as_i64()
        .is_some_and(|deadline| target >= deadline)
    {
        return Err("사용량 초기화가 목표 시간 한도를 넘습니다.".into());
    }
    if target > deadline {
        return Err("Next reset exceeds maximum wait; resume manually".into());
    }
    let wakes = state["info"]["auto_wakes"].as_u64().unwrap_or(0);
    if wakes >= 6 {
        return Err("Automatic wake limit reached; resume manually".into());
    }
    state["info"]["status"] = json!("waiting_reset");
    state["info"]["wake_at"] = json!(target);
    checkpoint(state)?;
    wait(target.saturating_sub(clock()).max(0) as u64)?;
    let now = clock();
    if now > deadline {
        return Err("Maximum wait reached".into());
    }
    state["info"]["auto_wakes"] = json!(wakes + 1);
    for (provider, reset) in scheduled {
        if reset > now {
            continue;
        }
        if let Some(later) = exhausted(provider).filter(|later| *later > now) {
            state["resets"][provider] = json!(later);
        } else {
            state["resets"]
                .as_object_mut()
                .ok_or("Invalid quota resets")?
                .remove(provider);
            if let Some(quota) = state["quota"].as_object_mut() {
                quota.remove(provider);
            }
        }
    }
    state["info"]
        .as_object_mut()
        .ok_or("Invalid run checkpoint")?
        .remove("wake_at");
    state["info"]["status"] = json!("running");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn parse_quota_and_expire_routing_entries() {
        let (_root, s) = super::super::tests::fixture();
        let now = DateTime::parse_from_rfc3339("2025-12-31T20:00:00Z")
            .unwrap()
            .timestamp();
        let claude = claude_windows("Current session\n100% used\nResets 6am (Asia/Seoul) · x\nCurrent week (all models)\n100% used\nResets Jan 2 at 6am KST\nMonthly\n10% used",now);
        assert_eq!(claude.len(), 2);
        assert_eq!(
            reset_for("CLAUDE", &claude),
            claude_reset("Jan 2 at 6am KST", now)
        );
        assert_eq!(claude_reset("Jan 2 at 6am PST", now), None);
        assert_eq!(claude_reset("Jan 2 at 6am (Mars/Base_1)", now), None);
        if let Some(local) = std::fs::read_link("/etc/localtime")
            .ok()
            .and_then(|p| Some(p.to_str()?.split_once("zoneinfo/")?.1.to_owned()))
            .filter(|name| name.contains('/'))
        {
            use chrono::Offset;
            let offset = chrono::Local.timestamp_opt(now, 0).unwrap().offset().fix();
            let expected = offset.with_ymd_and_hms(
                offset.timestamp_opt(now, 0).unwrap().year() + 1,
                1,
                2,
                6,
                0,
                0,
            );
            let found = claude_reset(&format!("Jan 2 at 6am ({local})"), now);
            assert!(
                found
                    .is_some_and(|t| (t - 60 - expected.unwrap().timestamp()) % (365 * 86400) == 0),
                "{local}"
            );
        }
        let codex = codex_windows(
            &json!({"rateLimits":{"primary":{"usedPercent":50,"windowDurationMins":300,"resetsAt":now+120},
            "secondary":{"usedPercent":100,"resetsAt":now-1}}}),
            now,
        );
        assert_eq!(codex.len(), 1);
        let agy = agy_windows(
            &json!({"command":{"data":{"groups":[{"name":"Gemini Models","buckets":[
                {"window":"weekly","remaining_fraction":0.25},{"window":"5h","remaining_fraction":2}
            ]}]}}}),
            now,
        );
        let groups = menu_groups(&[("CLAUDE", claude), ("CODEX", codex), ("ANTIGRAVITY", agy)]);
        assert_eq!(groups[0]["rows"][0]["reset"], now + 3600);
        assert!(groups.iter().all(|g| g["stale"] == false));
        let failed = menu_groups(&[("CODEX", vec![])]);
        assert_eq!(failed[0]["stale"], true);
        assert_eq!(failed[0]["rows"], json!([]));
        storage::write(
            &s.base.join("routing.json"),
            br#"{"samples":[1],"quota":{"CODEX":[0,1],"OTHER":[1,2]}}"#,
        )
        .unwrap();
        cache(&s, &groups, &PROVIDERS, now).unwrap();
        let saved = storage::json(&s.base.join("routing.json"), 65536)
            .unwrap()
            .unwrap();
        assert_eq!(saved["samples"], json!([1]));
        assert_eq!(saved["quota"]["CODEX"], json!([50., now + 120]));
        cache(&s, &[], &["CODEX"], now).unwrap();
        assert!(storage::json(&s.base.join("routing.json"), 65536)
            .unwrap()
            .unwrap()["quota"]["CODEX"]
            .is_null());
    }

    #[test]
    fn cached_reset_covers_all_exhausted_windows_beyond_cache_expiry() {
        let (_root, s) = super::super::tests::fixture();
        let now = 1_800_000_000;
        let windows = codex_windows(
            &json!({"rateLimits": {
                "primary":{"usedPercent":100,"windowDurationMins":300,"resetsAt":now+900},
                "secondary":{"usedPercent":100,"windowDurationMins":10080,"resetsAt":now+3600}
            }}),
            now,
        );
        let groups = menu_groups(&[("CODEX", windows)]);
        cache(&s, &groups, &["CODEX"], now).unwrap();
        let saved = storage::json(&s.base.join("routing.json"), 65536)
            .unwrap()
            .unwrap();
        assert_eq!(saved["quota"]["CODEX"], json!([0., now + 600, now + 3600]));
    }

    #[test]
    fn reset_wait_checkpoints_and_rechecks_eligibility() {
        let clock = Cell::new(100);
        let mut state = json!({"info":{"run_id":"fixture"},"auto_wait":100,
            "quota":{"CLAUDE":"limit","CODEX":"limit","ANTIGRAVITY":"limit"},
            "resets":{"CODEX":115,"ANTIGRAVITY":140}});
        after_quota(
            &mut state,
            &["CLAUDE", "CODEX"],
            || clock.get(),
            |provider| match (provider, clock.get()) {
                ("CLAUDE", 100) => Some(115),
                ("CLAUDE", _) => Some(170),
                _ => None,
            },
            |saved| {
                assert_eq!(saved["info"]["status"], "waiting_reset");
                assert_eq!(saved["info"]["wake_at"], 117);
                Ok(())
            },
            |seconds| {
                assert_eq!(seconds, 17);
                clock.set(117);
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(state["info"]["status"], "running");
        assert!(state["info"].get("wake_at").is_none());
        assert_eq!(state["resets"]["CLAUDE"], 170);
        assert!(state["quota"].get("CODEX").is_none());
        assert_eq!(state["resets"]["ANTIGRAVITY"], 140);
    }
}
