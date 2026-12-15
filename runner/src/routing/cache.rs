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
    next.push(row);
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
        let _ = update(base, "reviews", json!([model, ok, Utc::now().timestamp()]));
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

pub(super) fn reviews(data: &Value, model: &str, now: i64) -> Vec<bool> {
    list(&data["reviews"])
        .iter()
        .rev()
        .filter_map(|r| {
            let recorded = r[2].as_i64()?;
            (r[0] == model && recorded > now - WEEK && recorded <= now).then_some(r[1].as_bool()?)
        })
        .take(12)
        .collect()
}
