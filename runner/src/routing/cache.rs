use super::{list, models, workspace::open_regular, WEEK};
use chrono::{DateTime, Utc};
use serde_json::{json, Value};
use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

const MAX_BYTES: u64 = 1024 * 1024;
static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);

pub(super) fn read_json(path: &Path, limit: u64) -> io::Result<Value> {
    let mut raw = Vec::new();
    open_regular(path)?.take(limit + 1).read_to_end(&mut raw)?;
    if raw.len() as u64 > limit {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(serde_json::from_slice(&raw)?)
}

pub(super) fn read(base: &Path) -> Value {
    read_json(&base.join("routing.json"), MAX_BYTES)
        .ok()
        .filter(Value::is_object)
        .unwrap_or_else(|| json!({}))
}

// Atomic replacement gives readers a consistent snapshot. Writers lock the same
// inode as the Ruby runner, including the external quota refresh path.
fn update(base: &Path, key: &str, row: Value) -> io::Result<()> {
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(base.join("routing.json.lock"))?;
    if !lock.metadata()?.is_file() {
        return Err(io::ErrorKind::InvalidData.into());
    }
    loop {
        // The File keeps this descriptor alive through the atomic rename.
        if unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX) } == 0 {
            break;
        }
        let error = io::Error::last_os_error();
        if error.kind() != io::ErrorKind::Interrupted {
            return Err(error);
        }
    }

    let mut data = read(base);
    let rows = list(&data[key]);
    let mut next = rows[rows.len().saturating_sub(119)..].to_vec();
    if key == "ratings" {
        next.retain(|old| old[0] != row[0]);
    }
    if key != "ratings" || row[3] != 0 {
        next.push(row);
    }
    data[key] = Value::Array(next);
    let temp = loop {
        let id = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
        let path = base.join(format!(".routing-{}-{id}.tmp", std::process::id()));
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)
        {
            Ok(file) => break (path, file),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    };
    let (path, mut file) = temp;
    let result = (|| {
        file.write_all(data.to_string().as_bytes())?;
        file.sync_all()?;
        fs::rename(&path, base.join("routing.json"))
    })();
    if result.is_err() {
        let _ = fs::remove_file(path);
    }
    result
}

pub fn record(base: &Path, row: &Value, phase: usize) {
    let Some(model) = row["model_requested"]
        .as_str()
        .filter(|m| models::valid_model(m))
    else {
        return;
    };
    let timestamp = |key: &str| DateTime::parse_from_rfc3339(row[key].as_str()?).ok();
    let (Some(start), Some(end)) = (timestamp("started_utc"), timestamp("finished_utc")) else {
        return;
    };
    if end < start || phase > 4 {
        return;
    }
    let seconds = (end - start).num_milliseconds().saturating_add(500) / 1000;
    let _ = update(
        base,
        "samples",
        json!([
            model,
            phase,
            row["status"] == "ok",
            seconds,
            Utc::now().timestamp()
        ]),
    );
}

pub fn record_review(base: &Path, s: &Value, review: &Value) {
    let Some(ok) = review["review_ok"].as_bool() else {
        return;
    };
    let writer = list(&s["info"]["stages"]).iter().rev().find(|row| {
        (s["kind"] == "agent" || row["cycle"] == s["info"]["cycle"])
            && row["status"] == "ok"
            && matches!(
                row["stage"].as_str(),
                Some("claude-plan-code" | "codex-implement" | "명령 실행" | "답변")
            )
    });
    if let Some(model) = writer
        .and_then(|r| r["model_requested"].as_str())
        .filter(|m| models::valid_model(m))
    {
        let _ = update(
            base,
            "reviews",
            json!([model, ok, Utc::now().timestamp(), category(s)]),
        );
    }
}

pub(super) fn quota(data: &Value, key: &str, now: i64) -> Option<f64> {
    let quota = &data["quota"][key];
    let left = quota[0].as_f64()?;
    ((0.0..=100.0).contains(&left) && quota[1].as_i64()? > now).then_some(left)
}

pub(super) fn samples(
    data: &Value,
    model: &str,
    phase: Option<usize>,
    now: i64,
) -> Vec<(bool, u64)> {
    list(&data["samples"])
        .iter()
        .rev()
        .filter_map(|r| {
            let recorded = r[4].as_i64()?;
            (r[0] == model
                && phase.is_none_or(|p| r[1].as_u64() == Some(p as u64))
                && recorded > now - WEEK
                && recorded <= now)
                .then_some((r[2].as_bool()?, r[3].as_u64()?))
        })
        .take(12)
        .collect()
}

pub(super) fn reviews(data: &Value, s: &Value, model: &str, now: i64) -> Vec<bool> {
    let kind = category(s);
    list(&data["reviews"])
        .iter()
        .rev()
        .filter_map(|r| {
            let recorded = r[2].as_i64()?;
            (r[0] == model && r[3] == kind && recorded > now - WEEK && recorded <= now)
                .then_some(r[1].as_bool()?)
        })
        .take(12)
        .collect()
}

fn category(s: &Value) -> &'static str {
    if let Some(kind) = s["info"]["dispatch"]["kind"].as_str() {
        match kind {
            "code" => return "code",
            "document" => return "document",
            "research" => return "research",
            "analysis" => return "analysis",
            "text" if s["source_index"].is_null() => return "chat",
            _ => {}
        }
    }
    if crate::research::requested(models::task(s)) {
        "research"
    } else if s["kind"] == "document" {
        "document"
    } else if s["source_index"].is_object() || s["kind"] == "code" {
        "code"
    } else if s["refs_digest"].is_string() {
        "files"
    } else {
        "chat"
    }
}
pub fn ratings(base: &Path) -> Value {
    read(base)["ratings"].take()
}
pub fn rate(base: &Path, s: &Value, value: &str) -> Result<(), String> {
    let vote = match value {
        "up" => 1,
        "down" => -1,
        "clear" => 0,
        _ => return Err("Invalid rating".into()),
    };
    let id = s["info"]["run_id"]
        .as_str()
        .filter(|id| crate::valid_id(id))
        .ok_or("Invalid run")?;
    let row = list(&s["info"]["stages"])
        .iter()
        .rev()
        .find(|r| {
            r["status"] == "ok"
                && matches!(
                    r["stage"].as_str(),
                    Some(
                        "답변"
                            | "결과 정리"
                            | "최종 답변"
                            | "codex-implement"
                            | "명령 실행"
                            | "claude-plan-code"
                    )
                )
        })
        .ok_or("No completed answer")?;
    let key = row["actual"]
        .as_str()
        .filter(|k| super::PROVIDERS.contains(k))
        .ok_or("Missing provider")?;
    update(
        base,
        "ratings",
        json!([id, key, category(s), vote, Utc::now().timestamp()]),
    )
    .map_err(|e| e.to_string())
}
pub(super) fn preference(data: &Value, s: &Value, key: &str, now: i64) -> f64 {
    let kind = category(s);
    list(&data["ratings"])
        .iter()
        .rev()
        .filter(|r| {
            r[1] == key
                && r[2] == kind
                && r[4]
                    .as_i64()
                    .is_some_and(|t| (now - 4 * WEEK..=now).contains(&t))
        })
        .take(8)
        .filter_map(|r| r[3].as_i64())
        .map(|v| v.clamp(-1, 1) as f64 * 0.65)
        .sum::<f64>()
        .clamp(-3.5, 3.5)
}

#[test]
fn scoped_and_expiring_preferences() {
    let now = 7 * WEEK;
    let data = json!({"ratings":[["a","CLAUDE","chat",1,now],["b","CLAUDE","chat",-1,0],["c","CODEX","files",-1,now]]});
    let s = json!({"task":"hi"});
    assert!(preference(&data, &s, "CLAUDE", now) > 0.);
    assert_eq!(preference(&data, &s, "CODEX", now), 0.);
    assert_eq!(preference(&data, &s, "CLAUDE", now + 5 * WEEK), 0.);
}

#[test]
fn review_history_never_crosses_domains_or_uses_unscoped_samples() {
    let now = 9 * WEEK;
    let data = json!({"reviews":[["m",true,now,"code"],["m",false,now,"document"],["m",false,now],["m",false,now-2*WEEK,"code"],["m",false,now+1,"code"]]});
    let s = json!({"kind":"agent","info":{"dispatch":{"kind":"code"}}});
    assert_eq!(reviews(&data, &s, "m", now), vec![true]);
    assert_eq!(
        reviews(&data, &json!({"kind":"document"}), "m", now),
        vec![false]
    );
}
