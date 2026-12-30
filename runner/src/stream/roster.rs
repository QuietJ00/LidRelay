//! The agents that a CLI starts inside one call. Only what the CLI reports is recorded.
//! Codex names them in its conversation events and Claude in its tool calls. Antigravity documents
//! no such event, so nothing is shown for it.
use serde_json::{json, Value};
use std::{
    fs,
    path::{Path, PathBuf},
};

const LIMIT: usize = 24;

pub struct Roster {
    path: PathBuf,
    provider: String,
    attempt: Value,
    rows: Vec<Value>,
}

impl Roster {
    pub fn new(job: &Path, tag: &str, provider: &str, s: &Value) -> Self {
        Self {
            path: job.join(format!("{tag}.agents")),
            provider: provider.into(),
            attempt: s["attempt_id"].clone(),
            rows: Vec::new(),
        }
    }

    fn row(&mut self, id: &str) -> Option<&mut Value> {
        if id.is_empty() || id.len() > 128 {
            return None;
        }
        let at = match self.rows.iter().position(|r| r["id"] == id) {
            Some(at) => at,
            None if self.rows.len() < LIMIT => {
                self.rows
                    .push(json!({"id":id,"provider":self.provider,"state":"running"}));
                self.rows.len() - 1
            }
            None => return None,
        };
        self.rows.get_mut(at)
    }

    pub fn observe(&mut self, thread: &str, e: &Value) {
        if self.provider == "CLAUDE" {
            let before = self.rows.clone();
            self.claude(e);
            if self.rows != before {
                self.write();
            }
            return;
        }
        let p = &e["params"];
        if self.provider != "CODEX"
            || thread.is_empty()
            || p["threadId"] != thread
            || !matches!(
                e["method"].as_str(),
                Some("item/started" | "item/completed")
            )
        {
            return;
        }
        let before = self.rows.clone();
        let item = &p["item"];
        match item["type"].as_str() {
            Some("collabAgentToolCall") => self.call(item),
            Some("subAgentActivity") => {
                let name = item["agentPath"]
                    .as_str()
                    .and_then(|path| path.rsplit('/').next())
                    .map(|name| crate::output::plain(name, 40));
                if let Some(row) = item["agentThreadId"].as_str().and_then(|id| self.row(id)) {
                    if let Some(name) = name.filter(|name| !name.is_empty()) {
                        row["name"] = json!(name);
                    }
                    if item["model"].is_string() {
                        row["model"] = item["model"].clone();
                    }
                    match item["kind"].as_str() {
                        Some("started" | "interacted") => row["state"] = json!("running"),
                        Some("completed") => row["state"] = json!("ok"),
                        Some("interrupted") => row["state"] = json!("interrupted"),
                        _ => (),
                    }
                }
            }
            _ => return,
        }
        if self.rows != before {
            self.write();
        }
    }

    fn claude(&mut self, e: &Value) {
        if !e["parent_tool_use_id"].is_null() {
            return;
        }
        for part in e["message"]["content"].as_array().into_iter().flatten() {
            if e["type"] == "assistant"
                && part["type"] == "tool_use"
                && matches!(part["name"].as_str(), Some("Agent" | "Task"))
            {
                let input = &part["input"];
                let line = |v: &Value, n| crate::output::plain(v.as_str().unwrap_or(""), n);
                let (name, task) = (
                    line(&input["subagent_type"], 40),
                    line(&input["description"], 160),
                );
                if let Some(row) = part["id"].as_str().and_then(|id| self.row(id)) {
                    if !name.is_empty() {
                        row["name"] = json!(name);
                    }
                    if !task.is_empty() {
                        row["task"] = json!(task);
                    }
                }
            } else if e["type"] == "user" && part["type"] == "tool_result" {
                let state = if part["is_error"] == true {
                    "failed"
                } else {
                    "ok"
                };
                if let Some(row) = self
                    .rows
                    .iter_mut()
                    .find(|r| r["id"] == part["tool_use_id"])
                {
                    row["state"] = json!(state);
                }
            }
        }
    }

    fn call(&mut self, item: &Value) {
        let targets = item["receiverThreadIds"].as_array();
        let ids = targets.into_iter().flatten().filter_map(Value::as_str);
        if item["status"] != "failed" {
            for id in ids {
                match item["tool"].as_str() {
                    Some("spawnAgent") => {
                        let task = crate::output::plain(item["prompt"].as_str().unwrap_or(""), 160);
                        if let Some(row) = self.row(id) {
                            if !task.is_empty() {
                                row["task"] = json!(task);
                            }
                            if item["model"].is_string() {
                                row["model"] = item["model"].clone();
                            }
                        }
                    }
                    Some("sendInput" | "resumeAgent" | "followupTask") => {
                        if let Some(row) = self.row(id) {
                            row["state"] = json!("running");
                        }
                    }
                    _ => (),
                }
            }
        }
        for (id, agent) in item["agentsStates"].as_object().into_iter().flatten() {
            let Some(row) = self.rows.iter_mut().find(|r| r["id"] == id.as_str()) else {
                continue;
            };
            match agent["status"].as_str() {
                Some("pendingInit" | "running") => row["state"] = json!("running"),
                Some("completed") => row["state"] = json!("ok"),
                Some("errored" | "notFound") => row["state"] = json!("failed"),
                Some("interrupted") => row["state"] = json!("interrupted"),
                // Closing a finished agent does not change its outcome.
                Some("shutdown") if row["state"] == "running" => row["state"] = json!("ended"),
                _ => (),
            }
        }
    }

    fn write(&self) {
        let _ = crate::atomic(
            &self.path,
            &json!({"attempt":self.attempt,"agents":self.rows}),
        );
    }
}

impl Drop for Roster {
    /// The call is over. An agent without a reported end is neither running nor done.
    fn drop(&mut self) {
        let mut open = false;
        for row in &mut self.rows {
            if row["state"] == "running" {
                row["state"] = json!("ended");
                open = true;
            }
        }
        if open {
            self.write();
        }
    }
}

/// Every agent of one job, oldest call first.
pub fn agents(job: &Path) -> Vec<Value> {
    let mut files: Vec<_> = fs::read_dir(job)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|f| f.path().extension().is_some_and(|x| x == "agents"))
        .filter_map(|f| {
            let meta = fs::symlink_metadata(f.path()).ok()?;
            (meta.is_file() && meta.len() < 100_000).then(|| (meta.modified().ok(), f.path()))
        })
        .collect();
    files.sort();
    let rows: Vec<_> = files
        .into_iter()
        .filter_map(|(_, path)| serde_json::from_slice::<Value>(&fs::read(path).ok()?).ok())
        .filter_map(|v| v["agents"].as_array().cloned())
        .flatten()
        .collect();
    rows[rows.len().saturating_sub(LIMIT)..].to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agents_come_only_from_codex_reports() {
        let job = std::env::temp_dir().join(format!("lr-roster-{}", std::process::id()));
        fs::create_dir_all(&job).unwrap();
        let item = |method: &str, thread: &str, item: Value| json!({"method":method,"params":{"threadId":thread,"turnId":"t","item":item}});
        let spawn = |id: &str, task: &str| {
            item(
                "item/completed",
                "main",
                json!({"type":"collabAgentToolCall","tool":"spawnAgent","status":"completed",
                "receiverThreadIds":[id],"prompt":task,"model":"m","agentsStates":{id:{"status":"running"}}}),
            )
        };
        let states = |job: &Path| -> Vec<String> {
            agents(job)
                .iter()
                .map(|r| r["state"].as_str().unwrap().to_owned())
                .collect()
        };
        let s = json!({"attempt_id":"a"});
        {
            let mut roster = Roster::new(&job, "agent-1", "CODEX", &s);
            // A call that has not named its agent, another conversation and a failed call.
            roster.observe(
                "main",
                &item(
                    "item/started",
                    "main",
                    json!({"type":"collabAgentToolCall","tool":"spawnAgent",
                "status":"inProgress","receiverThreadIds":[],"agentsStates":{}}),
                ),
            );
            roster.observe("other", &spawn("x", "x"));
            assert!(agents(&job).is_empty());
            roster.observe("main", &spawn("a", "합계를 검산해"));
            roster.observe(
                "main",
                &spawn("b", &format!("sk-{}{}", "ant-", "a".repeat(30))),
            );
            roster.observe(
                "main",
                &item(
                    "item/started",
                    "main",
                    json!({"type":"subAgentActivity","kind":"started",
                "agentThreadId":"c","agentPath":"/root/checker"}),
                ),
            );
            assert_eq!(states(&job), ["running"; 3]);
            let rows = agents(&job);
            assert_eq!(rows[0]["task"], "합계를 검산해");
            assert!(rows[1]["task"].is_null(), "a secret is not shown");
            assert_eq!(rows[2]["name"], "checker");
            roster.observe(
                "main",
                &item(
                    "item/completed",
                    "main",
                    json!({"type":"collabAgentToolCall","tool":"wait",
                "status":"completed","receiverThreadIds":["a","b"],
                "agentsStates":{"a":{"status":"completed"},"b":{"status":"errored"}}}),
                ),
            );
            assert_eq!(states(&job), ["ok", "failed", "running"]);
        }
        assert_eq!(states(&job), ["ok", "failed", "ended"]);
        let mut agy = Roster::new(&job, "agent-2", "ANTIGRAVITY", &s);
        agy.observe("main", &spawn("z", "z"));
        assert_eq!(agents(&job).len(), 3);
        let mut claude = Roster::new(&job, "part-3", "CLAUDE", &s);
        let start = |id: &str, parent: Value| {
            json!({"type":"assistant","parent_tool_use_id":parent,"message":{"content":[
            {"type":"tool_use","id":id,"name":"Agent","input":{"subagent_type":"Explore","description":"표 대조"}}]}})
        };
        claude.observe("", &start("t1", Value::Null));
        claude.observe("", &start("t2", json!("t1")));
        claude.observe("", &json!({"type":"assistant","parent_tool_use_id":null,"message":{"content":[{"type":"tool_use","id":"t3","name":"Read","input":{}}]}}));
        let last = agents(&job).pop().unwrap();
        assert_eq!(
            (&last["name"], &last["state"]),
            (&json!("Explore"), &json!("running"))
        );
        claude.observe("", &json!({"type":"user","parent_tool_use_id":null,"message":{"content":[{"type":"tool_result","tool_use_id":"t1"}]}}));
        assert_eq!(states(&job), ["ok", "failed", "ended", "ok"]);
        fs::remove_dir_all(&job).unwrap();
    }
}
