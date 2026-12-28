//! Requests that start by themselves. Each one is sent like a queued request: with manual
//! approval, no new attachments and a receipt, so a crash never sends it twice.
use super::files::*;
use super::*;
use chrono::{DateTime, Datelike, Duration, Local, NaiveDateTime, NaiveTime, TimeZone};
use std::fs;
use std::process::{Command, Stdio};

const LIMIT: usize = 20;
/// A Mac that slept through the time still runs the request once, unless it is this late.
const LATE: i64 = 6 * 3600;
const FAILURES: u64 = 3;
const READ_ERROR: &str = "예약 목록을 읽을 수 없습니다. 실행 Mac의 저장 공간과 권한을 확인하세요.";
const STOPPED: &str = "세 번 연속 실패해 예약을 멈췄습니다. 원인을 확인한 뒤 다시 켜세요.";
const BUSY: &str = "이전 작업이 끝나지 않아 건너뛰었습니다.";

fn path(base: &Path) -> PathBuf {
    base.join("schedules.json")
}

fn read(base: &Path) -> Reply<Vec<Value>> {
    match optional_json(&path(base), json!([])).map_err(|_| READ_ERROR)? {
        Value::Array(rows) => Ok(rows),
        _ => Err(READ_ERROR.into()),
    }
}

fn edit<T>(base: &Path, f: impl FnOnce(&mut Vec<Value>) -> Reply<T>) -> Reply<T> {
    let _lock = lock(&base.join("schedules.lock"), false)
        .map_err(|_| READ_ERROR)?
        .ok_or(READ_ERROR)?;
    let mut rows = read(base)?;
    let before = rows.clone();
    let result = f(&mut rows)?;
    if rows != before {
        atomic_json(&path(base), &json!(rows)).map_err(|_| READ_ERROR)?;
    }
    Ok(result)
}

fn find<'a>(rows: &'a mut [Value], id: &str) -> Option<&'a mut Value> {
    rows.iter_mut().find(|row| row["id"] == id)
}

/// A wall-clock time. When clocks go forward over it, the first valid minute after it.
fn local<Z: TimeZone>(zone: &Z, mut wall: NaiveDateTime) -> Option<DateTime<Z>> {
    for _ in 0..=180 {
        if let Some(time) = zone.from_local_datetime(&wall).earliest() {
            return Some(time);
        }
        wall += Duration::minutes(1);
    }
    None
}

/// The first time after `after`, or none when a one-time request has passed.
fn next<Z: TimeZone>(rule: &Value, after: &DateTime<Z>) -> Option<i64> {
    let zone = after.timezone();
    match string(&rule["kind"]) {
        "once" => {
            let wall = NaiveDateTime::parse_from_str(string(&rule["at"]), "%Y-%m-%dT%H:%M").ok()?;
            local(&zone, wall)
                .map(|t| t.timestamp())
                .filter(|t| *t > after.timestamp())
        }
        "hours" => {
            let step = rule["every"].as_i64()? * 3600;
            let start = rule["start"].as_i64()?;
            let passed = (after.timestamp() - start).max(0) / step;
            Some(start + (passed + 1) * step)
        }
        "days" => {
            let time = NaiveTime::parse_from_str(string(&rule["time"]), "%H:%M").ok()?;
            (0..=8).find_map(|n| {
                let day = after.date_naive() + Duration::days(n);
                let wanted = array(&rule["days"])
                    .iter()
                    .any(|d| *d == day.weekday().number_from_monday());
                local(&zone, day.and_time(time))
                    .map(|t| t.timestamp())
                    .filter(|t| wanted && *t > after.timestamp())
            })
        }
        _ => None,
    }
}

/// Only known fields are stored. The app sends the rule as a JSON string.
fn checked<Z: TimeZone>(base: &Path, raw: &Value, now: &DateTime<Z>) -> Reply<Value> {
    const RULE: &str = "실행할 시각을 확인하세요.";
    let given: Value = raw
        .as_str()
        .and_then(|s| serde_json::from_str(s).ok())
        .ok_or(RULE)?;
    let request = string(&given["text"]).trim();
    if !(1..=12_000).contains(&request.len())
        || SECRET.is_match(request)
        || request.starts_with('-')
        || request.contains('\0')
    {
        return Err("예약할 요청은 1~12000바이트로 입력하세요. 인증정보는 제외하세요.".into());
    }
    let profile = string(&given["profile"]);
    if !matches!(profile, "smart" | "economy" | "balanced" | "deep") {
        return Err("프로필을 확인하세요.".into());
    }
    let kind = string(&given["kind"]);
    let mut row =
        json!({"text":request,"profile":profile,"kind":kind,"resume":given["resume"]==true});
    match kind {
        "once" => row["at"] = json!(string(&given["at"])),
        "hours" => {
            let every = given["every"]
                .as_i64()
                .filter(|n| (1..=24).contains(n))
                .ok_or(RULE)?;
            row["every"] = json!(every);
            row["start"] = json!(now.timestamp());
        }
        "days" => {
            let mut days: Vec<i64> = array(&given["days"])
                .iter()
                .filter_map(Value::as_i64)
                .filter(|d| (1..=7).contains(d))
                .collect();
            days.sort_unstable();
            days.dedup();
            if days.is_empty() {
                return Err("실행할 요일을 선택하세요.".into());
            }
            row["days"] = json!(days);
            row["time"] = json!(string(&given["time"]));
        }
        _ => return Err(RULE.into()),
    }
    row["next"] = json!(next(&row, now).ok_or("앞으로 올 시각을 선택하세요.")?);
    let db = projects::catalog(base)?;
    let folder = string(&given["folder"]);
    let thread = string(&given["thread"]);
    if !thread.is_empty() {
        let known = &db["threads"][thread];
        if known.is_null() || truth(&known["trashed_at"]) {
            return Err("이어서 실행할 대화를 찾지 못했습니다.".into());
        }
        row["thread"] = json!(thread);
    } else if !folder.is_empty() && db["folders"].get(folder).is_none() {
        return Err("프로젝트를 찾을 수 없습니다.".into());
    }
    row["folder"] = json!(folder);
    if !given["solo"].is_null() {
        crate::settings::models::solo_policy(&given["solo"])?;
        row["solo"] = given["solo"].clone();
    }
    Ok(row)
}

pub(super) fn api(base: &Path, req: &Value) -> Reply<Value> {
    let id = string(&req["item"]);
    let now = Local::now();
    const GONE: &str = "예약을 찾지 못했습니다. 새로고침해 주세요.";
    match string(&req["action"]) {
        "scheduleSave" => {
            let mut row = checked(base, &req["rule"], &now)?;
            edit(base, |rows| {
                row["enabled"] = json!(true);
                if id.is_empty() {
                    if rows.len() >= LIMIT {
                        return Err("예약은 20개까지 만들 수 있습니다.".into());
                    }
                    row["id"] = json!(random(8)?);
                    rows.push(row);
                } else {
                    let old = find(rows, id).ok_or(GONE)?;
                    // A corrected typo must not restart a paused request. A finished one-time
                    // request has no next time, so a new time starts it again.
                    row["enabled"] = json!(old["enabled"] == true || old["next"].is_null());
                    // Keep the record of a request that is being sent right now.
                    for key in ["id", "last", "pending", "now"] {
                        if !old[key].is_null() {
                            row[key] = old[key].clone();
                        }
                    }
                    *old = row;
                }
                Ok(())
            })?;
        }
        "scheduleRemove" => edit(base, |rows| {
            rows.retain(|row| row["id"] != id);
            Ok(())
        })?,
        "schedulePause" => edit(base, |rows| {
            let row = find(rows, id).ok_or(GONE)?;
            row["enabled"] = json!(false);
            if truth(&row["pending"]) {
                row["pending"]["held"] = json!(true);
            }
            Ok(())
        })?,
        "scheduleResume" => edit(base, |rows| {
            let row = find(rows, id).ok_or(GONE)?;
            row["next"] = json!(next(row, &now).ok_or("지난 예약입니다. 시각을 다시 선택하세요.")?);
            row["enabled"] = json!(true);
            row["failures"] = json!(0);
            Ok(())
        })?,
        "scheduleRun" => {
            edit(base, |rows| {
                find(rows, id).ok_or(GONE)?["now"] = json!(true);
                Ok(())
            })?;
            start(base)?;
        }
        _ => {}
    }
    let background = agent(base);
    let mut rows = read(base)?;
    // Clocks may change before the next run, so each time carries its own offset.
    for row in &mut rows {
        for (key, time) in [
            ("nextOffset", row["next"].as_i64()),
            ("lastOffset", row["last"]["at"].as_i64()),
        ] {
            if let Some(time) = time.and_then(|t| Local.timestamp_opt(t, 0).single()) {
                row[key] = json!(time.offset().local_minus_utc());
            }
        }
    }
    Ok(json!({"schedules":rows,"background":background,"offset":now.offset().local_minus_utc()}))
}

fn waiting(row: &Value, now: i64) -> bool {
    truth(&row["pending"])
        || row["now"] == true
        || row["enabled"] == true && row["next"].as_i64().is_some_and(|t| t <= now)
}

fn start(base: &Path) -> Reply<()> {
    review::launch(base, &["menu", "projects", "--schedule-tick"])
        .map_err(|_| "예약을 실행하지 못했습니다. 실행 Mac의 실행기를 확인하세요.".into())
}

/// An open app also starts due requests, for a Mac where the background item cannot run.
pub(super) fn nudge(base: &Path) {
    let now = Local::now().timestamp();
    // The background item goes first. Do not race it for a request that is due just now.
    if read(base).is_ok_and(|rows| rows.iter().any(|row| waiting(row, now - 90))) {
        let _ = start(base);
    }
}

pub(super) fn tick(base: &Path) -> Reply<()> {
    let Some(_only) = lock(&base.join("schedules.lock.tick"), true)? else {
        return Ok(());
    };
    let now = Local::now();
    for row in read(base)? {
        if waiting(&row, now.timestamp()) {
            fire(base, string(&row["id"]), &now)?;
        }
    }
    // The last request may just have ended. This can end the current process, so it goes last.
    if !read(base)?.iter().any(active) {
        agent(base);
    }
    Ok(())
}

fn active(row: &Value) -> bool {
    row["enabled"] == true || truth(&row["pending"]) || row["now"] == true
}

/// Whether an interrupted send ended before anything was handed over. Every send writes its
/// receipt first, so without one there is no job, and the same receipt key is still unused.
fn unsent(base: &Path, pending: &Value, now: i64) -> bool {
    let request = string(&pending["request"]);
    let receipts = base.join("receipts");
    let missing = |name: String| {
        fs::symlink_metadata(receipts.join(name))
            .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
    };
    pending["held"] != true
        && hex(request, 32)
        && pending["at"].as_i64().is_some_and(|at| now - at <= LATE)
        && missing(request.into())
        && missing(format!("{request}.run"))
}

enum Step {
    Send(Value, String, String, bool),
    Done,
}

fn fire<Z: TimeZone>(base: &Path, id: &str, now: &DateTime<Z>) -> Reply<()> {
    let stamp = now.timestamp();
    let step = edit(base, |rows| {
        let Some(row) = find(rows, id).filter(|row| waiting(row, stamp)) else {
            return Ok(Step::Done);
        };
        if truth(&row["pending"]) {
            // An earlier check ended while sending. Look it up. Send it only if it never got a receipt.
            let send = unsent(base, &row["pending"], stamp);
            return Ok(Step::Send(
                row.clone(),
                text(&row["pending"]["parent"]),
                text(&row["pending"]["folder"]),
                send,
            ));
        }
        let asked = row["now"] == true;
        let due = row["next"].as_i64().unwrap_or(stamp);
        row["now"] = Value::Null;
        if !asked {
            match next(row, now) {
                Some(time) => row["next"] = json!(time),
                None => {
                    row["next"] = Value::Null;
                    row["enabled"] = json!(false);
                }
            }
            if stamp - due > LATE {
                note(row, stamp, "missed", "Mac이 꺼져 있어 실행하지 못했습니다.");
                return Ok(Step::Done);
            }
        }
        match target(base, row, asked) {
            Ok((parent, folder)) => {
                let request = sha(format!("{id}:{due}:{asked}:{stamp}"))[..32].to_owned();
                row["pending"] =
                    json!({"request":request,"parent":parent,"folder":folder,"at":stamp});
                Ok(Step::Send(row.clone(), parent, folder, true))
            }
            Err(reason) => {
                note(row, stamp, "skipped", &reason);
                Ok(Step::Done)
            }
        }
    })?;
    let Step::Send(row, parent, folder, send) = step else {
        return Ok(());
    };
    let request = json!({"request":row["pending"]["request"],"text":row["text"],"profile":row["profile"],
        "resume":row["resume"],"solo":row["solo"]});
    let result = studio::submit(base, &parent, &folder, &request, send);
    edit(base, |rows| {
        // The request may have been changed or removed while it was being sent.
        let Some(row) =
            find(rows, id).filter(|r| r["pending"]["request"] == row["pending"]["request"])
        else {
            return Ok(());
        };
        row["pending"] = Value::Null;
        match result {
            Ok(run) => row["last"] = json!({"at":stamp,"state":"sent","run":run}),
            Err(error) => {
                note(row, stamp, "error", &clean_str(&error, 160));
                failed(row);
            }
        }
        Ok(())
    })
}

fn note(row: &mut Value, at: i64, state: &str, detail: &str) {
    // Keep the last run, so that the next check still knows whether it has ended.
    let run = row["last"]["run"].clone();
    row["last"] =
        json!({"at":at,"state":state,"detail":detail,"run":run,"counted":row["last"]["counted"]});
}

fn failed(row: &mut Value) {
    let count = row["failures"].as_u64().unwrap_or(0) + 1;
    row["failures"] = json!(count);
    if count >= FAILURES {
        row["enabled"] = json!(false);
    }
}

fn broken(s: &Value) -> bool {
    matches!(
        state::status(s),
        "failed" | "interrupted" | "tests_failed" | "agent_denied"
    )
}

/// Where the request goes, or why it must not be sent now.
/// `asked` is a click on Run Now, which also works for a paused request.
fn target(base: &Path, row: &mut Value, asked: bool) -> Reply<(String, String)> {
    let last = text(&row["last"]["run"]);
    let mut counted = false;
    if RUN_ID.is_match(&last) {
        // A purged conversation has no record and cannot block the next one.
        if let Ok(s) = state::snapshot(base, &last) {
            let result = if broken(&s) {
                "failed"
            } else if truth(&s["finished"]) {
                "done"
            } else {
                return Err(BUSY.into());
            };
            // Each result counts once. A later error must not find the old success again.
            if row["last"]["counted"] != result {
                row["last"]["counted"] = json!(result);
                if result == "failed" {
                    counted = true;
                    failed(row);
                } else {
                    row["failures"] = json!(0);
                }
            }
        }
    }
    let stop = |row: &mut Value| {
        let reached = !asked && row["failures"].as_u64().unwrap_or(0) >= FAILURES;
        if reached {
            row["enabled"] = json!(false);
        }
        reached
    };
    if stop(row) {
        return Err(STOPPED.into());
    }
    let db = projects::catalog(base)?;
    let thread = string(&row["thread"]);
    if thread.is_empty() {
        let folder = string(&row["folder"]);
        if !folder.is_empty() && db["folders"].get(folder).is_none() {
            row["enabled"] = json!(false);
            return Err("프로젝트가 없어 예약을 멈췄습니다.".into());
        }
        return Ok((String::new(), folder.into()));
    }
    let known = &db["threads"][thread];
    let Some(parent) = projects::members(&db, thread)
        .next_back()
        .filter(|_| !truth(&known["trashed_at"]))
    else {
        row["enabled"] = json!(false);
        return Err("이어서 실행할 대화가 없어 예약을 멈췄습니다.".into());
    };
    let s = state::snapshot(base, parent)?;
    if !truth(&s["finished"]) && broken(&s) {
        // It stays like this until someone looks at it, so it counts every time.
        if !counted && !asked {
            failed(row);
            if stop(row) {
                return Err(STOPPED.into());
            }
        }
        return Err("이어갈 대화의 마지막 작업이 실패해 실행하지 못했습니다.".into());
    }
    if !truth(&s["finished"]) || !studio::inbox(base, thread)?.is_empty() {
        return Err(BUSY.into());
    }
    Ok((parent.into(), text(&known["folder"])))
}

// MARK: Background item

fn label(base: &Path) -> String {
    let name = base
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("runner");
    format!("org.lidrelay.schedule.{name}")
}

fn plist(base: &Path) -> String {
    let xml = |s: &str| {
        s.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
    };
    let binary = xml(&base.join("lidrelay-runner").to_string_lossy());
    let label = xml(&label(base));
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>Label</key><string>{label}</string>
<key>ProgramArguments</key><array><string>{binary}</string><string>menu</string><string>projects</string><string>--schedule-tick</string></array>
<key>StartInterval</key><integer>60</integer>
<key>RunAtLoad</key><true/>
<key>AbandonProcessGroup</key><true/>
<key>ProcessType</key><string>Background</string>
</dict></plist>
"#
    )
}

/// The real home folder of this user. A test or a script may set HOME to another place,
/// and must never register a background item for it.
fn account_home() -> Option<PathBuf> {
    use std::os::unix::ffi::OsStrExt;
    // SAFETY: the record is copied before any other call can replace it.
    let home = unsafe {
        let user = libc::getpwuid(libc::getuid());
        if user.is_null() || (*user).pw_dir.is_null() {
            return None;
        }
        PathBuf::from(std::ffi::OsStr::from_bytes(
            std::ffi::CStr::from_ptr((*user).pw_dir).to_bytes(),
        ))
    };
    (std::env::var_os("HOME")? == home.as_os_str()).then_some(home)
}

fn launchctl(args: &[&str]) -> bool {
    Command::new("/bin/launchctl")
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// Exists only while a request is scheduled. Returns whether it is running.
fn agent(base: &Path) -> bool {
    let Some(home) = account_home()
        .filter(|home| !cfg!(test) && home.canonicalize().is_ok_and(|home| base.starts_with(home)))
    else {
        return false;
    };
    // Two open windows must not install and remove it at the same time.
    let Ok(Some(_lock)) = lock(&base.join("schedules.lock.agent"), false) else {
        return false;
    };
    let folder = home.join("Library/LaunchAgents");
    let file = folder.join(format!("{}.plist", label(base)));
    let domain = format!("gui/{}", unsafe { libc::getuid() });
    let service = format!("{domain}/{}", label(base));
    let present = fs::symlink_metadata(&file).is_ok();
    // Read under the lock, so that a request saved meanwhile is not left without it.
    let Ok(rows) = read(base) else {
        return present;
    };
    if !rows.iter().any(active) {
        // The file first: when the item itself runs this, bootout ends this process.
        if present {
            let _ = remove(&file, false);
        }
        if present || launchctl(&["print", &service]) {
            launchctl(&["bootout", &service]);
        }
        return false;
    }
    let content = plist(base);
    let same = regular(&file)
        .map_err(io_error)
        .and_then(|f| read_limit(f, 16_384))
        .is_ok_and(|bytes| bytes == content.as_bytes());
    if same && launchctl(&["print", &service]) {
        return true;
    }
    if present {
        launchctl(&["bootout", &service]);
    }
    fs::create_dir_all(&folder).is_ok()
        && atomic_write(&file, content.as_bytes()).is_ok()
        && (0..5).any(|n| {
            // An item that is just being removed cannot be added for a moment.
            std::thread::sleep(std::time::Duration::from_millis(n * 200));
            launchctl(&["bootstrap", &domain, &file.to_string_lossy()])
        })
}

#[cfg(test)]
mod tests;
