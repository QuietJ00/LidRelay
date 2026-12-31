use super::files::*;
use super::*;
use regex::Regex;
use std::collections::HashMap;
use std::fs;
use std::sync::{LazyLock, Mutex};

pub(super) mod normalize;

const BACKUP: &str = "projects.json.bak";

pub(super) fn catalog(base: &Path) -> Reply<Value> {
    let path = base.join("projects.json");
    let missing =
        matches!(fs::symlink_metadata(&path), Err(e) if e.kind() == std::io::ErrorKind::NotFound);
    let main = read_json(&path).and_then(valid_catalog);
    // Project names, titles and pins exist nowhere else. Fall back to the last good
    // copy instead of blocking every conversation or starting empty.
    match main {
        Ok(value) => Ok(value),
        Err(_) => match read_json(&base.join(BACKUP)).and_then(valid_catalog) {
            Ok(value) => {
                restore(base, &value);
                Ok(value)
            }
            Err(_) if missing => Ok(json!({"folders":{},"threads":{},"runs":{}})),
            Err(_) => Err(PROJECT_ERROR.into()),
        },
    }
}

/// Other readers open the file directly, so put the good copy back at once. Skipped while
/// someone holds the lock, who will write the file anyway.
fn restore(base: &Path, good: &Value) {
    if let Ok(Some(_lock)) = lock(&base.join("projects.lock"), true) {
        if read_json(&base.join("projects.json"))
            .and_then(valid_catalog)
            .is_err()
        {
            let _ = save(base, good);
        }
    }
}

fn valid_catalog(value: Value) -> Reply<Value> {
    if ["folders", "threads"].into_iter().all(|key| {
        value[key]
            .as_object()
            .is_some_and(|rows| rows.values().all(Value::is_object))
    }) && value["runs"]
        .as_object()
        .is_some_and(|rows| rows.values().all(Value::is_string))
    {
        Ok(value)
    } else {
        Err(PROJECT_ERROR.into())
    }
}

fn home(base: &Path) -> Reply<PathBuf> {
    if let Some(share) = base.parent().filter(|p| p.ends_with(".local/share")) {
        return share
            .parent()
            .and_then(Path::parent)
            .map(Path::to_path_buf)
            .ok_or("Invalid installation directory".into());
    }
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .ok_or("Missing home directory".into())
}

fn results(base: &Path) -> Reply<PathBuf> {
    Ok(home(base)?.join(if base.ends_with("lidrelay-local") {
        "LidRelay-Local-Results"
    } else {
        "LidRelay-Results"
    }))
}

/// Characters that turn the reading direction or have no width can make one name look like another.
fn invisible(c: char) -> bool {
    matches!(c, '\u{200b}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}')
}

fn folder_label(name: &Value) -> Reply<String> {
    let name = normalize::nfc(text(name).trim());
    if !(1..=48).contains(&name.chars().count())
        || name.starts_with('.')
        || name
            .chars()
            .any(|c| matches!(c, '/' | '\\' | ':') || c.is_control() || invisible(c))
        || SECRET.is_match(&name)
    {
        return Err(
            "프로젝트 이름은 1~48자로 입력하세요. 경로 구분자는 사용할 수 없습니다.".into(),
        );
    }
    Ok(name)
}

fn folder_path(base: &Path, db: &Value, key: &str, create: bool) -> Reply<PathBuf> {
    let root = results(base)?;
    if create {
        directory(&root).map_err(|_| "Invalid results root")?;
    } else {
        validate_dir(&root).map_err(|_| "Invalid results root")?;
    }
    let name = if key.is_empty() {
        "일반".into()
    } else {
        let row = db["folders"].get(key).ok_or(PROJECT_ERROR)?;
        folder_label(&row["name"])?
    };
    let parent = root.join("프로젝트");
    let path = parent.join(name);
    for dir in [&parent, &path] {
        check_or_create_dir(dir, create).map_err(|_| "프로젝트 폴더 경로를 확인하세요.")?;
    }
    Ok(path)
}

fn conversation(base: &Path, db: &Value, root: &str) -> Reply<PathBuf> {
    if !RUN_ID.is_match(root) {
        return Err("Invalid conversation".into());
    }
    let folder = db["threads"][root]["folder"]
        .as_str()
        .ok_or(PROJECT_ERROR)?;
    let path = folder_path(base, db, folder, false)?.join(root);
    validate_dir(&path).map_err(|_| "Invalid thread folder")?;
    Ok(path)
}

pub(super) fn result_path(base: &Path, name: &str, db: &Value) -> Reply<PathBuf> {
    let id = name
        .get(..26)
        .filter(|id| RUN_ID.is_match(id))
        .ok_or("Invalid result")?;
    if !name
        .bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'_'))
    {
        return Err("Invalid result".into());
    }
    let parent = if let Some(root) = db["runs"].get(id) {
        conversation(base, db, root.as_str().ok_or("Invalid conversation")?)?
    } else {
        results(base)?
    };
    let path = parent.join(name);
    validate_dir(&path).map_err(|_| "Invalid result folder")?;
    Ok(path)
}

fn workspace_title(name: &Value) -> String {
    clean(name, 160)
        .replace(invisible, "")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(48)
        .collect()
}

pub(super) fn thread_for<'a>(db: &'a Value, id: &str) -> &'a Value {
    &db["threads"][string(&db["runs"][id])]
}

pub(super) fn members<'a>(
    db: &'a Value,
    root: &'a str,
) -> impl DoubleEndedIterator<Item = &'a str> {
    db["runs"]
        .as_object()
        .into_iter()
        .flatten()
        .filter(move |(_, r)| *r == root)
        .map(|(id, _)| id.as_str())
}

fn register(db: &mut Value, s: &Value) -> Reply<()> {
    let id = string(&s["info"]["run_id"]);
    if !RUN_ID.is_match(id) {
        return Err("Invalid job".into());
    }
    if db["runs"].get(id).is_some() {
        return Ok(());
    }
    let root = db["runs"][string(&s["parent_run"])]
        .as_str()
        .unwrap_or(id)
        .to_owned();
    if !RUN_ID.is_match(&root) {
        return Err("Invalid conversation".into());
    }
    if truth(&db["threads"][&root]["trashed_at"]) {
        return Err("휴지통에서 대화를 복원하세요.".into());
    }
    if root == id {
        let folder = string(&s["folder_id"]);
        if !folder.is_empty() && db["folders"].get(folder).is_none() {
            return Err("프로젝트를 찾을 수 없습니다.".into());
        }
        let title = if truth(&s["forked_from"]) {
            workspace_title(&json!(format!("↳ {}", text(&s["turn_text"]))))
        } else {
            workspace_title(&s["task"])
        };
        db["threads"][id] = json!({"folder":folder,"title":if title.is_empty() {"새 작업"} else {&title},"pinned":false});
    }
    db["runs"][id] = json!(root);
    Ok(())
}

pub(super) fn catalog_lock(base: &Path) -> Reply<fs::File> {
    let lock = lock(&base.join("projects.lock"), false)
        .map_err(|_| PROJECT_ERROR)?
        .ok_or(PROJECT_ERROR)?;
    recover_trash(base);
    Ok(lock)
}

pub(super) fn register_child(
    base: &Path,
    state: &Value,
    write_review: impl FnOnce() -> Reply<()>,
) -> Reply<()> {
    let _lock = catalog_lock(base)?;
    let previous = catalog(base)?;
    let mut db = previous.clone();
    register(&mut db, state)?;
    save(base, &db)?;
    if let Err(error) = write_review() {
        save(base, &previous)?;
        return Err(error);
    }
    Ok(())
}

fn save(base: &Path, db: &Value) -> Reply<()> {
    let path = base.join("projects.json");
    if let Ok(previous) = read_json(&path).and_then(valid_catalog) {
        let bytes = previous.to_string();
        atomic_write(&base.join(BACKUP), bytes.as_bytes()).map_err(|_| PROJECT_ERROR)?;
    } else if fs::symlink_metadata(&path).is_ok_and(|m| m.is_file()) {
        // Keep the damaged file for inspection. Never overwrite the good backup with it.
        let aside = base.join(format!("projects.json.damaged-{}", random(4)?));
        rename(&path, &aside).map_err(|_| PROJECT_ERROR)?;
    }
    atomic_json(&base.join("projects.json"), db).map_err(|_| PROJECT_ERROR.into())
}

fn discover(base: &Path, ids: &[String]) -> Reply<Value> {
    let db = catalog(base)?;
    if ids.iter().all(|id| db["runs"].get(id).is_some()) {
        return Ok(db);
    }
    let _lock = catalog_lock(base)?;
    let mut db = catalog(base)?;
    let mut changed = false;
    for id in ids {
        if db["runs"].get(id).is_none() {
            // A freshly created or damaged run is counted as skipped until
            // there is a valid checkpoint to register.
            if let Ok(state) = state::snapshot(base, id) {
                // One orphan must not hide every other conversation.
                changed |= register(&mut db, &state).is_ok() || adopt(&mut db, state);
            }
        }
    }
    if changed {
        save(base, &db)?;
    }
    Ok(db)
}

/// The project of an unregistered job is gone. Show the job without a project.
fn adopt(db: &mut Value, mut state: Value) -> bool {
    let folder = string(&state["folder_id"]).to_owned();
    if folder.is_empty() || db["folders"].get(&folder).is_some() {
        return false;
    }
    state["folder_id"] = json!("");
    register(db, &state).is_ok()
}

/// Rows of finished jobs do not change with time. A session keeps them, so that one
/// change does not read every checkpoint again.
type Cached = (String, Option<Value>);
static ROWS: LazyLock<Mutex<HashMap<PathBuf, Cached>>> = LazyLock::new(Default::default);
static STATUS: LazyLock<Mutex<HashMap<PathBuf, Cached>>> = LazyLock::new(Default::default);

fn cached(
    cache: &Mutex<HashMap<PathBuf, Cached>>,
    path: PathBuf,
    key: String,
    make: impl FnOnce() -> Option<Value>,
) -> Option<Value> {
    let mut rows = cache.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, value)) = rows.get(&path).filter(|(old, _)| *old == key) {
        return value.clone();
    }
    let value = make();
    rows.insert(path, (key, value.clone()));
    value
}

/// The state of a worker can change without any file changing: a killed process
/// leaves its last checkpoint behind.
fn liveness(base: &Path, id: &str, checkpoint: &Value) -> Value {
    let path = base.join("runs").join(id);
    let active = cached(&STATUS, path, checkpoint.to_string(), || {
        let raw = read_json(&base.join("runs").join(id).join("checkpoint.json")).ok()?;
        matches!(
            string(&raw["info"]["status"]),
            "running" | "waiting_reset" | "queued"
        )
        .then(|| json!(true))
    });
    if active.is_none() {
        return Value::Null;
    }
    state::snapshot(base, id).map_or(Value::Null, |s| s["info"]["status"].clone())
}

fn project_list(base: &Path, db: &Value, ids: &[String], stamps: &Object) -> Value {
    let folders: Vec<_> = db["folders"]
        .as_object()
        .into_iter()
        .flatten()
        .map(|(key, f)| json!({"id":key,"name":f["name"]}))
        .collect();
    let mut trash: Vec<_> = db["threads"]
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(_, t)| truth(&t["trashed_at"]))
        .collect();
    trash.sort_by(|a, b| string(&b.1["trashed_at"]).cmp(string(&a.1["trashed_at"])));
    let trash: Vec<_> = trash
        .into_iter()
        .map(|(key, t)| json!({"id":key,"title":t["title"]}))
        .collect();
    let mut jobs = Vec::new();
    let mut skipped = 0;
    for id in ids.iter().rev() {
        let root = &db["runs"][id];
        let t = thread_for(db, id);
        if truth(&t["trashed_at"]) {
            continue;
        }
        let key = json!([stamps.get(id), t, root]).to_string();
        let row = cached(&ROWS, base.join("runs").join(id), key, || {
            if t.is_null() {
                return None;
            }
            let s = state::snapshot(base, id).ok()?;
            let i = &s["info"];
            let m = review::record(base, id).ok()?;
            let st = state::status(&s);
            let mut label = state::delivery_label(&s, st).to_owned();
            let count = ruby_array(&i["review_fixes"]).len();
            if st == "review_incomplete"
                && count > 0
                && matches!(string(&i["delivery"]), "files" | "answer")
            {
                label.push_str(&format!(" · 검토 의견 {count}건"));
            }
            let finished = s["finished"] == true;
            let outputs: Vec<_> = available_info(base, id, &s)
                .into_iter()
                .map(|r| r["name"].clone())
                .collect();
            Some(
                json!({"outputs":outputs,"id":id,"thread":root,"folder":t["folder"],"title":t["title"],
                "solo":state::solo(&s),"pinned":t["pinned"],"archived":m["archived"]==true,"finished":finished,"attemptID":s["attempt_id"].as_str(),
                "resumable":state::resumable(&s),"phase":state::phase(&s,true),"provider":state::live_row(i)["provider_attempted"].as_str(),
                "status":st,"label":if truth(&m["approved_at"]) {"승인 완료"} else {&label},
                "profile":s["profile"].as_str().unwrap_or("balanced"),"time":state::run_time(&i["started_utc"]).ok()?.timestamp()}),
            )
        });
        match row {
            Some(row) => jobs.push(row),
            None => skipped += 1,
        }
    }
    json!({"trashStamp":trash_stamp(db),"trash":trash,"folders":folders,"jobs":jobs,"skipped":skipped})
}

fn stamps(base: &Path, db: &Value, ids: &[String]) -> Object {
    let mut stamps = Object::new();
    for id in ids {
        let dir = base.join("runs").join(id);
        let checkpoint = |name| stamp(&dir.join(name), false).unwrap_or(Value::Null);
        let published = result_path(base, id, db)
            .ok()
            .and_then(|path| stamp(&path.join("run.json"), false).ok());
        let saved = checkpoint("checkpoint.json");
        stamps.insert(
            id.clone(),
            json!([
                liveness(base, id, &saved),
                saved,
                checkpoint("human-review.json"),
                stamp(&dir, true).unwrap_or(Value::Null),
                published,
                // Messages between AIs arrive while the checkpoint stays the same.
                checkpoint("peers.jsonl")
            ]),
        );
    }
    stamps
}

pub(super) fn sync(base: &Path, req: &Value) -> Reply<Value> {
    schedule::nudge(base);
    let ids = state::run_ids(base).map_err(|_| PROJECT_ERROR)?;
    let db = discover(base, &ids)?;
    let stamps = stamps(base, &db, &ids);
    let revision = sha(json!(["6.3", stamps, db]).to_string());
    let mut data = Object::new();
    data.insert("revision".into(), json!(revision));
    if req["revision"] != revision {
        if let Value::Object(rows) = project_list(base, &db, &ids, &stamps) {
            data.extend(rows);
        }
    }
    let root = string(&req["thread"]);
    if RUN_ID.is_match(root)
        && db["threads"].get(root).is_some()
        && !truth(&db["threads"][root]["trashed_at"])
    {
        data.insert("queue".into(), json!(studio::inbox(base, root)?));
        studio::revive(base, root);
        let selected: Object = members(&db, root)
            .filter_map(|id| Some((id.into(), stamps.get(id)?.clone())))
            .collect();
        let stream = selected
            .keys()
            .next_back()
            .and_then(|head| state::snapshot(base, head).ok())
            .map(|latest| stream_stamp(base, &latest))
            .unwrap_or(Value::Null);
        let hash = sha(json!(["7.7", selected, stream]).to_string());
        data.insert("stamp".into(), json!(hash));
        if req["stamp"] != hash {
            data.insert("turns".into(), timeline::turns(base, &db, root)?);
        }
    }
    Ok(Value::Object(data))
}

pub(super) fn stream_stamp(base: &Path, s: &Value) -> Value {
    static TAG: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"\A(?:agent|closing)-[0-9]{1,10}(?:-promoted)?(?:-retry[0-9]{1,10})?(?:\.out)?\z",
        )
        .unwrap()
    });
    if s["kind"] != "agent" || truth(&s["finished"]) || s["info"]["status"] != "running" {
        return Value::Null;
    }
    let stages = array(&s["info"]["stages"]);
    let Some(row) = stages.last() else {
        return Value::Null;
    };
    let tag = if row["stream_tag"].is_null() {
        format!(
            "{}-{}",
            if row["stage"] == "최종 답변" {
                "closing"
            } else {
                "agent"
            },
            stages.len()
        )
    } else {
        string(&row["stream_tag"]).to_owned()
    };
    if !TAG.is_match(&tag) {
        return Value::Null;
    }
    let name = if tag.ends_with(".out") {
        tag
    } else {
        format!("{tag}.out")
    };
    job(base, string(&s["info"]["run_id"]))
        .ok()
        .and_then(|dir| stamp(&dir.join(name), false).ok())
        .unwrap_or(Value::Null)
}

fn trash_stamp(db: &Value) -> String {
    let entries: Vec<_> = db["threads"]
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(_, t)| truth(&t["trashed_at"]))
        .map(|(root, t)| json!([root, t["trashed_at"], members(db, root).collect::<Vec<_>>()]))
        .collect();
    sha(json!(entries).to_string())
}

fn trashable(s: &Value, purge: bool) -> bool {
    (truth(&s["finished"])
        || matches!(
            string(&s["info"]["status"]),
            "failed" | "interrupted" | "paused_quota"
        ))
        && !truth(&s["pending"])
        && !truth(&s["authorized"])
        && (!purge || !truth(&s["inflight"]))
}

fn change_trash(base: &Path, req: &Value) -> Reply<Value> {
    let root = string(&req["thread"]);
    if !RUN_ID.is_match(root) {
        return Err("잘못된 작업입니다.".into());
    }
    let _catalog = catalog_lock(base)?;
    let mut db = catalog(base)?;
    if db["threads"].get(root).is_none() {
        return Err(PROJECT_ERROR.into());
    }
    let mut locks = Vec::new();
    if req["action"] == "untrash" {
        db["threads"][root]
            .as_object_mut()
            .ok_or(PROJECT_ERROR)?
            .remove("trashed_at");
    } else {
        let ids: Vec<_> = members(&db, root).collect();
        if ids.last().copied() != req["head"].as_str() || ids.is_empty() {
            return Err("작업 목록을 새로고침하세요.".into());
        }
        for id in ids {
            let dir = job(base, id).map_err(|_| PROJECT_ERROR)?;
            locks.push(
                lock(&dir.join("run.lock"), true)
                    .map_err(|_| PROJECT_ERROR)?
                    .ok_or("작업이 실행 중입니다.")?,
            );
            if !trashable(
                &state::locked_snapshot(base, id, locks.last().ok_or(PROJECT_ERROR)?)
                    .map_err(|_| PROJECT_ERROR)?,
                false,
            ) {
                return Err("진행 중이거나 승인 대기 중인 작업은 삭제할 수 없습니다.".into());
            }
        }
        if !studio::inbox(base, root)?.is_empty() {
            return Err("대기 요청을 먼저 정리하세요.".into());
        }
        db["threads"][root]["trashed_at"] = json!(utc());
    }
    save(base, &db)?;
    Ok(json!({"ok":true}))
}

fn empty_trash(base: &Path, req: &Value) -> Reply<Value> {
    static SUFFIX: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\A(?:-[a-z_]+-[a-f0-9]+)?\z").unwrap());
    let _catalog = catalog_lock(base)?;
    let mut db = catalog(base)?;
    let roots: Vec<_> = db["threads"]
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(_, t)| truth(&t["trashed_at"]))
        .map(|(root, _)| root.clone())
        .collect();
    if roots.is_empty() || req["stamp"] != trash_stamp(&db) {
        return Err("휴지통이 변경됐습니다. 새로고침 후 다시 확인하세요.".into());
    }
    let mut locks = Vec::new();
    let mut paths = Vec::new();
    for root in roots {
        let ids: Vec<String> = members(&db, &root).map(str::to_owned).collect();
        if !ids.contains(&root) || !ids.iter().all(|id| RUN_ID.is_match(id)) {
            return Err("작업 목록 오류".into());
        }
        for id in &ids {
            let dir = job(base, id).map_err(|_| "작업 경로 오류")?;
            locks.push(
                lock(&dir.join("run.lock"), true)
                    .map_err(|_| PROJECT_ERROR)?
                    .ok_or("작업이 실행 중입니다.")?,
            );
            if !trashable(
                &state::locked_snapshot(base, id, locks.last().ok_or(PROJECT_ERROR)?)
                    .map_err(|_| PROJECT_ERROR)?,
                true,
            ) {
                return Err("진행 중인 작업은 비울 수 없습니다.".into());
            }
            paths.push(dir);
        }
        if !studio::inbox(base, &root)?.is_empty() {
            return Err("대기 요청을 확인하세요.".into());
        }
        let dir = conversation(base, &db, &root)?;
        if validate_dir(&dir).map_err(|_| "결과 경로 오류")? {
            for item in fs::read_dir(&dir).map_err(|_| PROJECT_ERROR)? {
                let item = item.map_err(|_| PROJECT_ERROR)?;
                let name = item.file_name();
                let safe = name.to_str().is_some_and(|name| {
                    name == ".DS_Store"
                        || (name
                            .get(..26)
                            .is_some_and(|id| ids.iter().any(|run| run == id))
                            && name.get(26..).is_some_and(|suffix| SUFFIX.is_match(suffix)))
                });
                if !safe || item.file_type().map_err(|_| PROJECT_ERROR)?.is_symlink() {
                    return Err("결과 폴더에 별도 파일이 있습니다. 먼저 확인하세요.".into());
                }
            }
            paths.push(dir);
        }
        db["threads"]
            .as_object_mut()
            .ok_or(PROJECT_ERROR)?
            .remove(&root);
        for id in ids {
            db["runs"].as_object_mut().ok_or(PROJECT_ERROR)?.remove(&id);
        }
    }
    let staging = base.join(format!(
        "empty-trash-{}",
        random(8).map_err(|_| PROJECT_ERROR)?
    ));
    mkdir(&staging).map_err(|_| PROJECT_ERROR)?;
    let mut moved = Vec::new();
    // Written first: a crash between the moves and the save can then be undone.
    if let Err(error) = atomic_json(&staging.join("journal.json"), &json!(paths)) {
        let _ = fs::remove_dir_all(&staging);
        return Err(error);
    }
    let commit = (|| {
        for (i, path) in paths.iter().enumerate() {
            let dest = staging.join(i.to_string());
            rename(path, &dest).map_err(|_| PROJECT_ERROR)?;
            moved.push((path, dest));
        }
        save(base, &db)
    })();
    if commit.is_err() {
        for (path, dest) in moved.into_iter().rev() {
            if rename(&dest, path).is_err() {
                return commit.map(|_| Value::Null);
            }
        }
        let _ = remove(&staging.join("journal.json"), false);
        let _ = remove(&staging, true);
        commit?;
    }
    // The catalogue no longer lists these jobs. A leftover folder is removed later.
    cleanup_staging(&staging, paths.len());
    Ok(json!({"ok":true}))
}

fn cleanup_staging(staging: &Path, count: usize) {
    for n in 0..count {
        if let Err(e) = fs::remove_dir_all(staging.join(n.to_string())) {
            if e.kind() != std::io::ErrorKind::NotFound {
                return;
            }
        }
    }
    let _ = remove(&staging.join("journal.json"), false);
    let _ = remove(staging, true);
}

/// Finish or undo an interrupted "empty trash". Requires the catalogue lock.
fn recover_trash(base: &Path) {
    static NAME: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\Aempty-trash-[a-f0-9]{16}\z").unwrap());
    let Ok(entries) = fs::read_dir(base) else {
        return;
    };
    for staging in entries.flatten().map(|e| e.path()) {
        let named = staging
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| NAME.is_match(n));
        if !named || !validate_dir(&staging).unwrap_or(false) {
            continue;
        }
        let (Ok(journal), Ok(db)) = (read_json(&staging.join("journal.json")), catalog(base))
        else {
            continue;
        };
        let mut kept = false;
        for (n, original) in array(&journal).iter().enumerate() {
            let original = PathBuf::from(string(original));
            let source = staging.join(n.to_string());
            let name = original.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if db["runs"].get(name).is_none() || !validate_dir(&source).unwrap_or(false) {
                continue;
            }
            let free = matches!(fs::symlink_metadata(&original), Err(e) if e.kind() == std::io::ErrorKind::NotFound);
            kept |= !free || rename(&source, &original).is_err();
        }
        if !kept {
            cleanup_staging(&staging, array(&journal).len());
        }
    }
}

fn result_index(base: &Path, db: &Value) -> Reply<()> {
    static ID: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"dev-[0-9]{8}-[0-9]{6}-[a-f0-9]{6}").unwrap());
    let results = results(base)?;
    let index = results.join("LATEST-lidrelay.txt");
    let Some(file) = optional_file(&index)? else {
        return Ok(());
    };
    let mut raw = Vec::new();
    file.take(2048).read_to_end(&mut raw).map_err(io_error)?;
    let decoded = String::from_utf8_lossy(&raw);
    let Some(id) = ID
        .find(&decoded)
        .map(|m| m.as_str())
        .filter(|id| db["runs"].get(*id).is_some())
    else {
        return Ok(());
    };
    let dest = result_path(base, id, db)?;
    let relative = dest
        .strip_prefix(results)
        .map_err(|_| "Invalid result path")?;
    atomic_write(
        &index,
        format!(
            "Latest verified run: {id}\nOpen {}/report.md\n",
            relative.display()
        )
        .as_bytes(),
    )
}

fn safe_folder_key(key: &str) -> bool {
    hex(key, 16)
}

enum FolderChange {
    Created(PathBuf),
    Moved(PathBuf, PathBuf),
    Removed(Option<PathBuf>, Option<(PathBuf, Vec<u8>)>),
}

impl FolderChange {
    fn rollback(self) {
        match self {
            Self::Created(path) => {
                let _ = remove(&path, true);
            }
            Self::Moved(old, new) => {
                let _ = rename(&new, &old);
            }
            Self::Removed(path, profile) => {
                if let Some(path) = path {
                    let _ = mkdir(&path);
                }
                if let Some((file, bytes)) = profile {
                    let _ = atomic_write(&file, &bytes);
                }
            }
        }
    }
}

fn mutate(base: &Path, req: &Value) -> Reply<Value> {
    let _lock = catalog_lock(base)?;
    let mut db = catalog(base)?;
    let mut key = string(&req["folder"]).to_owned();
    let root = string(&req["thread"]);
    let folder_exists = db["folders"].get(&key).is_some();
    let mut change = None;
    let action = string(&req["action"]);
    match action {
        "create" | "renameFolder" => {
            let name = folder_label(&req["name"])?;
            if name == "일반"
                || db["folders"]
                    .as_object()
                    .into_iter()
                    .flatten()
                    .any(|(_, f)| {
                        normalize::nfc(string(&f["name"])).to_lowercase() == name.to_lowercase()
                    })
            {
                return Err("같은 이름의 프로젝트가 있습니다.".into());
            }
            if action == "create" {
                key = random(8).map_err(|_| PROJECT_ERROR)?;
                db["folders"][&key] = json!({"name":name});
                let path = folder_path(base, &db, &key, false)?;
                if validate_dir(&path).map_err(|_| PROJECT_ERROR)? {
                    return Err("같은 폴더가 있습니다.".into());
                }
                folder_path(base, &db, &key, true)?;
                change = Some(FolderChange::Created(path));
            } else {
                if !folder_exists {
                    return Err(PROJECT_ERROR.into());
                }
                let old = folder_path(base, &db, &key, false)?;
                db["folders"][&key]["name"] = json!(name);
                let dest = folder_path(base, &db, &key, false)?;
                if validate_dir(&dest).map_err(|_| PROJECT_ERROR)? {
                    return Err("같은 폴더가 있습니다.".into());
                }
                if validate_dir(&old).map_err(|_| PROJECT_ERROR)? {
                    rename(&old, &dest).map_err(|_| PROJECT_ERROR)?;
                    change = Some(FolderChange::Moved(old, dest));
                }
            }
        }
        "rename" | "pin" | "move" => {
            if !RUN_ID.is_match(root) || db["threads"].get(root).is_none() {
                return Err(PROJECT_ERROR.into());
            }
            match action {
                "rename" => {
                    let title = workspace_title(&req["name"]);
                    if title.is_empty() || SECRET.is_match(&title) {
                        return Err("작업 이름을 확인하세요.".into());
                    }
                    db["threads"][root]["title"] = json!(title);
                }
                "pin" => {
                    db["threads"][root]["pinned"] = json!(!truth(&db["threads"][root]["pinned"]))
                }
                _ => {
                    let old = conversation(base, &db, root)?;
                    folder_path(base, &db, &key, true)?;
                    db["threads"][root]["folder"] = json!(key);
                    let dest = conversation(base, &db, root)?;
                    if old != dest && validate_dir(&old).map_err(|_| PROJECT_ERROR)? {
                        if validate_dir(&dest).map_err(|_| PROJECT_ERROR)? {
                            return Err("작업 폴더가 이미 존재합니다.".into());
                        }
                        rename(&old, &dest).map_err(|_| PROJECT_ERROR)?;
                        change = Some(FolderChange::Moved(old, dest));
                    }
                }
            }
        }
        "removeFolder" => {
            if db["threads"]
                .as_object()
                .into_iter()
                .flatten()
                .any(|(_, t)| t["folder"] == key)
            {
                return Err("작업을 먼저 다른 프로젝트로 옮겨 주세요.".into());
            }
            if !folder_exists || !safe_folder_key(&key) {
                return Err(PROJECT_ERROR.into());
            }
            let path = folder_path(base, &db, &key, false)?;
            let profile = base.join("studio-library").join(&key).join("profile.json");
            let stored = if let Some(file) = optional_file(&profile).map_err(|_| PROJECT_ERROR)? {
                let bytes = read_limit(file, 4 * 1024 * 1024).map_err(|_| PROJECT_ERROR)?;
                let value: Value = serde_json::from_slice(&bytes).map_err(|_| PROJECT_ERROR)?;
                if ["instructions", "memory", "assets"]
                    .iter()
                    .any(|k| match &value[k] {
                        Value::String(s) => !s.is_empty(),
                        Value::Array(a) => !a.is_empty(),
                        Value::Object(o) => !o.is_empty(),
                        _ => true,
                    })
                {
                    return Err("공용 자료, 지침, 기억을 먼저 비워 주세요.".into());
                }
                Some((profile, bytes))
            } else {
                None
            };
            let existed = validate_dir(&path).map_err(|_| PROJECT_ERROR)?;
            if existed {
                remove(&path, true).map_err(|_| PROJECT_ERROR)?;
            }
            if let Some((file, _)) = &stored {
                if remove(file, false).is_err() {
                    if existed {
                        let _ = mkdir(&path);
                    }
                    return Err(PROJECT_ERROR.into());
                }
            }
            change = Some(FolderChange::Removed(existed.then_some(path), stored));
            db["folders"]
                .as_object_mut()
                .ok_or(PROJECT_ERROR)?
                .remove(&key);
        }
        _ => return Err("알 수 없는 요청입니다.".into()),
    }
    if let Err(error) = save(base, &db) {
        if let Some(change) = change {
            change.rollback();
        }
        return Err(error);
    }
    // The catalogue is authoritative. A missing or unusable public shortcut
    // cannot roll back a committed private catalogue mutation.
    let _ = result_index(base, &db);
    Ok(json!({"ok":true,"folder":key}))
}

fn run_control(base: &Path, req: &Value) -> Reply<Value> {
    let id = string(&req["thread"]);
    let token = string(&req["name"]);
    let s = state::snapshot(base, id).map_err(|_| PROJECT_ERROR)?;
    if !hex(token, 32) || s["attempt_id"] != token {
        return Err("작업 상태가 변경됐습니다.".into());
    }
    if req["action"] == "stopRun" {
        if truth(&s["finished"])
            || !matches!(string(&s["info"]["status"]), "running" | "waiting_reset")
        {
            return Err("실행 중인 작업이 없습니다.".into());
        }
        marker(&job(base, id)?.join(format!("stop-{token}")), false, &[])
            .map_err(|_| PROJECT_ERROR)?;
    } else {
        if !state::resumable(&s) {
            return Err("중단된 작업 상태를 확인하세요.".into());
        }
        review::launch(base, &["resume", id, "--attempt", token]).map_err(|_| "재개 실패")?;
    }
    Ok(json!({}))
}

fn revoke(base: &Path, req: &Value) -> Reply<Value> {
    let id = string(&req["thread"]);
    if !RUN_ID.is_match(id) {
        return Err("작업 ID 오류".into());
    }
    let s = state::snapshot(base, id).map_err(|_| PROJECT_ERROR)?;
    if truth(&s["finished"]) || state::permission(base, &s) == "manual" {
        return Err("권한 상태가 변경되었습니다.".into());
    }
    let grant = string(&s["permission"]["id"]);
    marker(
        &job(base, id)?.join(format!("revoked-{grant}")),
        true,
        utc().as_bytes(),
    )
    .map_err(|_| PROJECT_ERROR)?;
    Ok(json!({"ok":true}))
}

pub(super) fn dispatch(base: &Path, req: &Value) -> Reply<Value> {
    match string(&req["action"]) {
        "enqueue" | "enqueueSolo" | "cancel" => studio::manage_queue(base, req),
        "schedules" | "scheduleSave" | "scheduleRemove" | "schedulePause" | "scheduleResume"
        | "scheduleRun" => schedule::api(base, req),
        "rate" => {
            let s = state::snapshot(base, string(&req["run"]))?;
            crate::routing::rate(base, &s, string(&req["vote"]))?;
            Ok(json!({"ok":true}))
        }
        "extract" => evidence::api(base, req),
        "search" => Ok(json!({"hits":evidence::search(base,&catalog(base)?,&req["query"])})),
        "suggest" => Ok(
            json!({"suggestions":evidence::suggest(base,&catalog(base)?,string(&req["folder"]))?}),
        ),
        "history" => history::report(base, chrono::Utc::now()),
        "sync" => sync(base, req),
        "list" => {
            let ids = state::run_ids(base).map_err(|_| PROJECT_ERROR)?;
            let db = discover(base, &ids)?;
            Ok(project_list(base, &db, &ids, &stamps(base, &db, &ids)))
        }
        "timeline" => {
            Ok(json!({"turns":timeline::turns(base,&catalog(base)?,string(&req["thread"]))?}))
        }
        "trash" | "untrash" => change_trash(base, req),
        "emptyTrash" => empty_trash(base, req),
        "stopRun" | "resumeRun" => run_control(base, req),
        "revoke" => revoke(base, req),
        _ => mutate(base, req),
    }
}

#[test]
fn names_cannot_hide_or_turn_characters() {
    assert_eq!(
        workspace_title(&json!("\u{202e}거꾸로\u{200b} 제목")),
        "거꾸로 제목"
    );
    // Joined emoji need their own invisible character.
    assert_eq!(
        workspace_title(&json!("👩\u{200d}💻 작업")),
        "👩\u{200d}💻 작업"
    );
    assert!(folder_label(&json!("보고\u{202e}서")).is_err());
    assert!(folder_label(&json!("\u{200b}")).is_err());
    assert!(folder_label(&json!("👩\u{200d}💻")).is_ok());
}
