// A single client owns this process via stdin. Never listen on a network port
// or replay a mutation. The client can always retry a read via the old CLI.
use super::*;
use sha2::{Digest, Sha256};
use std::collections::HashMap;

const MAX_FRAME: usize = 32 * 1024 * 1024;

#[derive(Default)]
struct Index {
    token: String,
    hashes: HashMap<String, [u8; 32]>,
}

impl Index {
    // Retain fingerprints only, never the content of a conversation.
    fn encode(&mut self, key: &str, token: &str, req: &Value, reply: &mut Value) {
        let Some(rows) = reply[key].as_array() else {
            return;
        };
        let Some(next) = reply[token].as_str() else {
            return;
        };
        let mut hashes = HashMap::new();
        let mut order = Vec::new();
        let mut updates = Vec::new();
        let delta = !self.token.is_empty() && req[token] == self.token;
        for row in rows {
            let Some(id) = row["id"].as_str() else { return };
            let hash = Sha256::digest(row.to_string()).into();
            if delta {
                order.push(id);
                if self.hashes.get(id) != Some(&hash) {
                    updates.push(row);
                }
            }
            hashes.insert(id.to_owned(), hash);
        }
        self.hashes = hashes;
        self.token = next.to_owned();
        if delta && updates.len() < order.len() {
            let patch = json!({"order":order,"changed":updates,"base":req[token]});
            reply.as_object_mut().unwrap().remove(key);
            reply[format!("{key}Patch")] = patch;
        }
    }
}

#[derive(Default)]
struct Session {
    jobs: Index,
    turns: Index,
    thread: String,
}

impl Session {
    fn read(&mut self, base: &Path, req: Value) -> Reply<Value> {
        match string(&req["op"]) {
            "jobs" => state::jobs(base),
            "detail" if crate::valid_id(string(&req["id"])) => {
                state::detail(base, string(&req["id"]))
            }
            "sync" => {
                let mut reply = projects::sync(base, &req)?;
                self.jobs.encode("jobs", "revision", &req, &mut reply);
                let thread = string(&req["thread"]);
                if !thread.is_empty() {
                    if self.thread != thread {
                        self.turns = Index::default();
                        self.thread = thread.to_owned();
                    }
                    self.turns.encode("turns", "stamp", &req, &mut reply);
                }
                Ok(reply)
            }
            _ => Err("Unsupported session request".into()),
        }
    }
}

pub(super) fn run(base: &Path) -> Reply<()> {
    let mut session = Session::default();
    let mut input = io::stdin().lock();
    let mut line = Vec::new();
    {
        // Never allow an early change notification to precede the greeting.
        let mut out = io::stdout().lock();
        let events = crate::events::listen();
        writeln!(out, "ready 1 {}", u8::from(events)).map_err(io_error)?;
    }
    loop {
        line.clear();
        if read_line_chunk(&mut input, &mut line, 65537).map_err(io_error)? == 0 {
            return Ok(());
        }
        if line.len() > 65536 || line.last() != Some(&b'\n') {
            return Err("Invalid session frame".into());
        }
        let result = serde_json::from_slice(&line)
            .map_err(|_| "Invalid request".to_owned())
            .and_then(|request| session.read(base, request));
        let data = serde_json::to_vec(&result.unwrap_or_else(|error| json!({"error":error})))
            .map_err(|e| e.to_string())?;
        if data.len() > MAX_FRAME {
            return Err("Use one-shot read".into());
        }
        let mut out = io::stdout().lock();
        writeln!(out, "data {}", data.len())
            .and_then(|_| out.write_all(&data))
            .and_then(|_| out.flush())
            .map_err(io_error)?;
    }
}
