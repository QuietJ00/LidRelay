use super::{process, storage, Result, Settings};
use regex::Regex;
use serde_json::{json, Map, Value};
use std::path::Path;
use std::sync::LazyLock;

pub(super) const PROVIDERS: [&str; 3] = ["CLAUDE", "CODEX", "ANTIGRAVITY"];
const PROFILES: [(&str, &str); 3] = [("economy", "low"), ("balanced", "medium"), ("deep", "high")];
const EFFORTS: [&str; 6] = ["minimal", "low", "medium", "high", "xhigh", "max"];
pub(super) const ERROR: &str = "담당 AI, 모델 ID, 추론 강도와 설정 파일 권한을 확인하세요.";
const LIMIT: usize = 65536;

static ID: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\A[A-Za-z0-9][A-Za-z0-9._-]{0,63}\z").unwrap());
static CLAUDE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\Aclaude-(opus|sonnet|haiku|fable)-[0-9]+(?:-[0-9]+)*\z").unwrap()
});
static CODEX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\Agpt-([0-9]+(?:\.[0-9]+)*)(-[a-z][a-z0-9]*)\z").unwrap());
static AGY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\Agemini-([0-9]+(?:\.[0-9]+)*)(-[a-z][a-z0-9]*-(?:low|medium|high|xhigh|max))\z")
        .unwrap()
});

fn effort(v: &Value) -> Option<usize> {
    EFFORTS.iter().position(|&e| v == e)
}

fn defaults() -> Value {
    let mut result = json!({});
    for (name, level) in PROFILES {
        for provider in PROVIDERS {
            result[name][provider] = json!(vec![["default", level]; 4]);
        }
        result[name]["providers"] = json!(vec!["AUTO"; 4]);
    }
    result
}

fn validate(value: &Value) -> Option<Value> {
    let mut settings = defaults();
    for (profile, agents) in value.as_object().filter(|m| !m.is_empty())? {
        let policy = settings.get_mut(profile)?;
        for (provider, entry) in agents.as_object().filter(|m| !m.is_empty())? {
            let stages = entry.as_array()?;
            if provider == "providers" {
                if stages.len() != 4
                    || !stages
                        .iter()
                        .all(|v| v == "AUTO" || PROVIDERS.iter().any(|&p| v == p))
                {
                    return None;
                }
                policy[provider] = entry.clone();
            } else if PROVIDERS.contains(&provider.as_str()) {
                let pairs = match stages.len() {
                    2 => vec![entry.clone(); 4],
                    4 => stages.clone(),
                    _ => return None,
                };
                if !pairs.iter().all(|p| {
                    p.as_array().is_some_and(|a| {
                        a.len() == 2
                            && a[0].as_str().is_some_and(|id| ID.is_match(id))
                            && effort(&a[1]).is_some()
                    })
                }) {
                    return None;
                }
                policy[provider] = json!(pairs);
            } else {
                return None;
            }
        }
    }
    Some(settings)
}

fn load(path: &Path) -> Result<Value> {
    match storage::json(path, LIMIT).map_err(|_| ERROR)? {
        Some(data) => validate(&data).ok_or_else(|| ERROR.into()),
        None => Ok(defaults()),
    }
}

fn save(path: &Path, data: &Value) -> Result<()> {
    let bytes = serde_json::to_vec_pretty(data).map_err(|_| ERROR)?;
    if bytes.len() > LIMIT || validate(data).as_ref() != Some(data) {
        return Err(ERROR.into());
    }
    storage::write(path, &bytes).map_err(|_| ERROR.into())
}

fn installed() -> Vec<&'static str> {
    PROVIDERS
        .into_iter()
        .filter(|p| crate::provider::tool(p).is_some())
        .collect()
}

// Freeze a single model for this request, including follow-up tool calls.
// No catalog lookup, adaptive tiers, policy edits or other CLI invocations.
pub(crate) fn solo_policy(solo: &Value) -> Result<Value> {
    let key = solo["provider"]
        .as_str()
        .filter(|v| PROVIDERS.contains(v))
        .ok_or(ERROR)?;
    let id = solo["model"]
        .as_str()
        .filter(|v| ID.is_match(v))
        .ok_or(ERROR)?;
    if solo["effort"] != "default" {
        effort(&solo["effort"]).ok_or(ERROR)?;
    }
    if key == "CLAUDE" && !matches!(id, "sonnet" | "opus" | "haiku" | "fable") {
        return Err(ERROR.into());
    }
    if key == "ANTIGRAVITY"
        && (!id.starts_with("gemini-")
            || id
                .rsplit('-')
                .next()
                .filter(|v| EFFORTS.contains(v))
                .unwrap_or("default")
                != solo["effort"])
    {
        return Err(ERROR.into());
    }
    if !solo["fast"].is_null() && (key != "CODEX" || !solo["fast"].is_boolean()) {
        return Err(ERROR.into());
    }
    if crate::provider::tool(key).is_none() {
        return Err("선택한 AI의 CLI를 실행 Mac에서 찾을 수 없습니다.".into());
    }
    Ok(json!({"solo":solo,"providers":vec![key;4],(key):vec![json!([id,solo["effort"]]);4]}))
}

// Alias targets belong to the execution Mac. Do not expose account IDs,
// gateway labels or the cache payload to clients.
fn claude_aliases(home: &Path) -> Value {
    let dir = home.join(".claude/cache/model-catalog");
    let Ok(entries) = std::fs::read_dir(dir) else {
        return json!({});
    };
    let mut aliases = json!({});
    let now = chrono::Utc::now().timestamp_millis();
    for entry in entries
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().ends_with("-cc.json"))
    {
        let Ok(Some(cache)) = storage::json(&entry.path(), 1024 * 1024) else {
            continue;
        };
        if cache["catalog"]["surface"] != "cc" || cache["staleAt"].as_i64().is_none_or(|t| t <= now)
        {
            continue;
        }
        let targets = &cache["catalog"]["config"]["provider_alias_targets"];
        let mut current = json!({});
        for key in ["opus", "sonnet", "haiku", "fable"] {
            if let Some(id) = targets[key]["default"]
                .as_str()
                .filter(|id| id.len() <= 64 && CLAUDE.captures(id).is_some_and(|c| &c[1] == key))
            {
                current[key] = json!(id);
            }
        }
        // Do not guess the active account when valid catalogs disagree.
        if aliases != json!({}) && current != aliases {
            return json!({});
        }
        aliases = current;
    }
    aliases
}

pub(super) fn api(s: &Settings, request: Value) -> Result<Value> {
    if request == json!({"solo":true}) {
        let keys = installed();
        let (mut rows, titles, fast) = std::thread::scope(|scope| {
            let models =
                scope.spawn(|| catalog(s, keys.contains(&"CODEX"), keys.contains(&"ANTIGRAVITY")));
            let codex = keys.contains(&"CODEX").then(|| {
                scope.spawn(|| {
                    process::codex(s, "account/read", json!({"refreshToken":false}))
                        .ok()
                        .is_some_and(|v| {
                            v.get("account") == Some(&Value::Null)
                                && v["requiresOpenaiAuth"] == true
                        })
                })
            });
            // Only use a definite signed-out result. Older versions may
            // not implement this command. Never return account data.
            let claude_off = keys.contains(&"CLAUDE")
                && process::host(s, "claude")
                    .and_then(|exe| {
                        let mut cmd = process::command(s, &exe, Path::new("/"));
                        cmd.args(["auth", "status", "--json"]);
                        let data = process::claude_auth(cmd).ok()?;
                        serde_json::from_slice::<Value>(&data).ok()
                    })
                    .is_some_and(|v| v["loggedIn"] == false);
            let (mut rows, titles, fast) = models
                .join()
                .unwrap_or_else(|_| (json!({}), Map::new(), json!([])));
            if keys.contains(&"CLAUDE") && !claude_off {
                rows["CLAUDE"] = json!({"opus":["low","medium","high","max"],"sonnet":["low","medium","high"],"haiku":[],"fable":["low","medium","high"]});
            }
            if codex.is_some_and(|check| check.join().unwrap_or(false)) {
                rows["CODEX"] = json!({});
            }
            (rows, titles, fast)
        });
        if let Some(models) = rows["ANTIGRAVITY"].as_object_mut() {
            models.retain(|name, _| name.starts_with("gemini-"));
        }
        let usable: Vec<_> = keys
            .into_iter()
            .filter(|k| rows[k].as_object().is_some_and(|m| !m.is_empty()))
            .collect();
        let aliases = if usable.contains(&"CLAUDE") {
            claude_aliases(&s.home)
        } else {
            json!({})
        };
        return Ok(
            json!({"installed":usable,"catalog":rows,"geminiTitles":titles,"claudeAliases":aliases,"fastModels":fast}),
        );
    }
    if request == json!({"catalog":true}) {
        return Ok(json!({"catalog":catalog(s, true, true).0}));
    }
    let path = s.base.join("models.json");
    let _guard =
        storage::lock(&s.base.join("models.json.lock"), libc::LOCK_EX).map_err(|_| ERROR)?;
    let mut policy = load(&path)?;
    if request != json!({}) {
        if !request.is_object() || request["before"] != policy {
            return Err("다른 곳에서 설정이 바뀌었습니다. 다시 불러오세요.".into());
        }
        save(&path, &request["after"])?;
        policy = request["after"].clone();
    }
    Ok(json!({"profiles":policy,"adaptiveModels":true,"installed":installed()}))
}

fn codex_catalog(value: &Value) -> Map<String, Value> {
    let mut rows = Map::new();
    for item in value["data"].as_array().into_iter().flatten().take(100) {
        if !matches!(&item["hidden"], Value::Null | Value::Bool(false)) {
            continue;
        }
        let id = item
            .get("model")
            .filter(|v| !v.is_null())
            .unwrap_or(&item["id"]);
        if let Some(id) = id.as_str().filter(|id| ID.is_match(id)) {
            let mut levels = Vec::new();
            for item in item["supportedReasoningEfforts"]
                .as_array()
                .into_iter()
                .flatten()
            {
                if let Some(i) = effort(&item["reasoningEffort"]) {
                    if !levels.contains(&EFFORTS[i]) {
                        levels.push(EFFORTS[i]);
                    }
                }
            }
            rows.insert(id.into(), json!(levels));
        }
    }
    rows
}

/// Codex models that offer the faster, higher-usage service tier.
fn codex_fast(value: &Value) -> Vec<&str> {
    value["data"]
        .as_array()
        .into_iter()
        .flatten()
        .take(100)
        .filter(|item| {
            item["serviceTiers"]
                .as_array()
                .is_some_and(|tiers| tiers.iter().any(|t| t["id"] == "priority"))
        })
        .filter_map(|item| item["model"].as_str().filter(|id| ID.is_match(id)))
        .collect()
}

type Titles = Map<String, Value>;

fn agy_catalog(text: &str) -> (Map<String, Value>, Titles) {
    let mut titles = Map::new();
    let mut rows = Map::new();
    for line in text.lines() {
        let Some((id, title)) = line.trim().split_once('\t') else {
            continue;
        };
        if !ID.is_match(id) || title.trim().is_empty() {
            continue;
        }
        let level = id.rsplit('-').next().unwrap_or_default();
        // A CLI alias may not encode the actual variant in its ID.
        // Preserve its advertised name, keeping IDs as the only invocation keys.
        let title = title.trim();
        if id.starts_with("gemini-")
            && !EFFORTS.contains(&level)
            && title.len() <= 160
            && !title.chars().any(char::is_control)
        {
            titles.insert(id.into(), json!(title));
        }
        rows.insert(
            id.into(),
            if EFFORTS.contains(&level) {
                json!([level])
            } else {
                json!([])
            },
        );
        if rows.len() >= 100 {
            break;
        }
    }
    (rows, titles)
}

fn catalog(s: &Settings, codex: bool, agy: bool) -> (Value, Titles, Value) {
    std::thread::scope(|scope| {
        let codex = codex.then(|| {
            scope.spawn(|| {
                let list =
                    process::codex(s, "model/list", json!({"limit":100})).unwrap_or_default();
                (codex_catalog(&list), json!(codex_fast(&list)))
            })
        });
        let agy = agy.then(|| {
            scope.spawn(|| {
                let Some(exe) = process::host(s, "agy") else {
                    return Default::default();
                };
                let mut cmd = process::command(s, &exe, Path::new("/"));
                cmd.arg("models");
                let bytes = process::capture(cmd, 22, 256 * 1024).unwrap_or_default();
                agy_catalog(&String::from_utf8_lossy(&bytes))
            })
        });
        let mut result = json!({});
        let mut fast = json!([]);
        if let Some(thread) = codex {
            let (rows, tiers) = thread.join().unwrap_or_else(|_| (Map::new(), json!([])));
            result["CODEX"] = json!(rows);
            fast = tiers;
        }
        let mut titles = Map::new();
        if let Some(thread) = agy {
            let (rows, names) = thread.join().unwrap_or_default();
            result["ANTIGRAVITY"] = json!(rows);
            titles = names;
        }
        (result, titles, fast)
    })
}

fn version(raw: &str) -> Vec<(usize, &str)> {
    raw.split('.')
        .map(|part| {
            let part = part.trim_start_matches('0');
            (part.len(), part)
        })
        .collect()
}

fn supports(rows: &Value, id: &str, level: &Value) -> bool {
    rows[id]
        .as_array()
        .is_some_and(|levels| levels.contains(level))
}

fn latest(provider: &str, id: &str, level: &Value, rows: &Value) -> String {
    if provider == "CLAUDE" {
        return CLAUDE
            .captures(id)
            .map_or(id, |m| m.get(1).unwrap().as_str())
            .into();
    }
    let pattern = if provider == "CODEX" { &*CODEX } else { &*AGY };
    let Some(current) = pattern.captures(id) else {
        return id.into();
    };
    let base = version(current.get(1).unwrap().as_str());
    rows.as_object()
        .into_iter()
        .flat_map(|m| m.keys())
        .filter_map(|candidate| {
            let m = pattern.captures(candidate)?;
            let v = version(m.get(1)?.as_str());
            (m[2] == current[2] && v > base && supports(rows, candidate, level))
                .then_some((v, candidate))
        })
        .max()
        .map_or_else(|| id.into(), |(_, id)| id.clone())
}

pub(crate) fn adaptive(policy: &Value, catalog: &Value) -> Value {
    let mut result = policy.clone();
    result["tiers"] = json!({});
    for provider in PROVIDERS {
        let pair = &policy[provider][1];
        let id = pair[0].as_str().unwrap();
        let tier = |light: bool| {
            let target = EFFORTS[effort(&pair[1]).unwrap().min(if light { 1 } else { 2 })];
            let rows = &catalog[provider];
            let candidate = match provider {
                "CLAUDE" => match (light, id) {
                    (true, "sonnet" | "opus") => "haiku".into(),
                    (false, "opus") => "sonnet".into(),
                    (_, "sonnet" | "haiku" | "default") => id.into(),
                    _ => return pair.clone(),
                },
                "CODEX" => {
                    let family = if light || id.ends_with("-luna") {
                        "-luna"
                    } else {
                        "-sol"
                    };
                    let current = CODEX.captures(id);
                    if current
                        .as_ref()
                        .is_some_and(|m| matches!(&m[2], "-astra" | "-sol" | "-luna"))
                    {
                        rows.as_object()
                            .into_iter()
                            .flat_map(|m| m.keys())
                            .filter_map(|k| {
                                let m = CODEX.captures(k)?;
                                (&m[2] == family && supports(rows, k, &json!(target)))
                                    .then_some((version(m.get(1)?.as_str()), k))
                            })
                            .max()
                            .map_or_else(|| id.into(), |(_, k)| k.clone())
                    } else {
                        id.into()
                    }
                }
                _ => {
                    if let Some(m) = AGY.captures(id) {
                        let old = m[2].split('-').nth(1).unwrap_or_default();
                        if matches!(old, "hydrogen" | "neon" | "carbon") {
                            let family = if light || old == "hydrogen" {
                                "hydrogen"
                            } else {
                                "neon"
                            };
                            format!("gemini-{}-{family}-{target}", &m[1])
                        } else {
                            id.into()
                        }
                    } else {
                        id.into()
                    }
                }
            };
            if provider == "CLAUDE" || id == "default" || supports(rows, &candidate, &json!(target))
            {
                json!([candidate, target])
            } else {
                pair.clone()
            }
        };
        result[provider][0] = pair.clone();
        result["tiers"][provider] = json!([tier(true), tier(false)]);
    }
    result
}

pub(super) fn profile(s: &Settings, name: &str) -> Result<Value> {
    if !PROFILES.iter().any(|(p, _)| *p == name) {
        return Err("Unknown model profile".into());
    }
    let path = s.base.join("models.json");
    let initial = load(&path)?;
    let uses = |provider: &str, prefix: &str| {
        initial[name][provider]
            .as_array()
            .unwrap()
            .iter()
            .any(|pair| pair[0].as_str().unwrap().starts_with(prefix))
    };
    let (codex, agy, claude) = (
        uses("CODEX", "gpt-"),
        uses("ANTIGRAVITY", "gemini-"),
        uses("CLAUDE", "claude-"),
    );
    if !(codex || agy || claude) {
        return Ok(adaptive(&initial[name], &Value::Null));
    }
    let (rows, _, _) = catalog(s, codex, agy);
    let update = || -> Result<Value> {
        let _lock =
            storage::lock(&s.base.join("models.json.lock"), libc::LOCK_EX).map_err(|_| ERROR)?;
        let mut config = load(&path)?;
        let before = config.clone();
        for (profile, _) in PROFILES {
            for provider in PROVIDERS {
                for pair in config[profile][provider].as_array_mut().unwrap() {
                    pair[0] = json!(latest(
                        provider,
                        pair[0].as_str().unwrap(),
                        &pair[1],
                        &rows[provider]
                    ));
                }
            }
        }
        if config != before {
            save(&path, &config)?;
        }
        Ok(adaptive(&config[name], &rows))
    };
    Ok(update().unwrap_or_else(|_| adaptive(&initial[name], &Value::Null)))
}

pub(super) fn report(s: &Settings) -> Result<String> {
    let config = load(&s.base.join("models.json"))?;
    let mut text = String::new();
    for (profile, _) in PROFILES {
        let suffix = if profile == "balanced" {
            " (default)"
        } else {
            ""
        };
        text.push_str(&format!("{profile}{suffix}\n"));
        // Show what a run really uses: planning follows the implementation model.
        let row = &adaptive(&config[profile], &Value::Null);
        for (i, (stage, default)) in [
            ("plan", "CLAUDE"),
            ("implement", "CODEX"),
            ("review", "ANTIGRAVITY"),
            ("signoff", "CLAUDE"),
        ]
        .into_iter()
        .enumerate()
        {
            let primary = row["providers"][i]
                .as_str()
                .filter(|p| *p != "AUTO")
                .unwrap_or(default);
            let pair = |p: &str| {
                format!(
                    "{}/{}",
                    row[p][i][0].as_str().unwrap(),
                    row[p][i][1].as_str().unwrap()
                )
            };
            let fallback = PROVIDERS
                .into_iter()
                .filter(|p| *p != primary)
                .map(|p| format!("{p}={}", pair(p)))
                .collect::<Vec<_>>()
                .join(", ");
            text.push_str(&format!(
                "  {stage}: {primary} {} (fallback: {fallback})\n",
                pair(primary)
            ));
        }
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alias_catalog_is_scoped_and_validated() {
        let (_root, s) = super::super::tests::fixture();
        let dir = s.home.join(".claude/cache/model-catalog");
        std::fs::create_dir_all(&dir).unwrap();
        let mut cache = json!({"staleAt":chrono::Utc::now().timestamp_millis()+60000,"catalog":{"surface":"cc","config":{"provider_alias_targets":{"opus":{"default":"claude-opus-5-6"},"sonnet":{"default":"claude-opus-4-6"},"haiku":{"default":"not-an-id"}}}}});
        let put = |name: &str, c: &Value| std::fs::write(dir.join(name), c.to_string()).unwrap();
        put("a-cc.json", &cache);
        assert_eq!(claude_aliases(&s.home), json!({"opus":"claude-opus-5-6"}));
        cache["catalog"]["config"]["provider_alias_targets"]["opus"]["default"] =
            json!("claude-opus-4-6");
        put("b-cc.json", &cache);
        assert_eq!(claude_aliases(&s.home), json!({}));
        cache["staleAt"] = json!(0);
        put("b-cc.json", &cache);
        assert_eq!(claude_aliases(&s.home)["opus"], "claude-opus-5-6");
    }

    #[test]
    fn fixtures_and_legacy_policy() {
        let (_root, s) = super::super::tests::fixture();
        let base = api(&s, json!({})).unwrap();
        let mut after = base["profiles"].clone();
        after["balanced"]["providers"][1] = json!("CLAUDE");
        assert!(api(&s, json!({"before":{},"after":after})).is_err());
        assert_eq!(
            api(&s, json!({"before":base["profiles"],"after":after})).unwrap()["profiles"],
            after
        );
        storage::write(
            &s.base.join("models.json"),
            br#"{"balanced":{"CLAUDE":["claude-opus-4-6","high"]}}"#,
        )
        .unwrap();
        let policy = profile(&s, "balanced").unwrap();
        assert_eq!(policy["CLAUDE"][2], json!(["opus", "high"]));
        assert_eq!(
            policy["tiers"]["CLAUDE"],
            json!([["haiku", "low"], ["sonnet", "medium"]])
        );
        assert!(validate(&json!({"deep":{"CODEX":["../bad","low"]}})).is_none());

        let rows = json!(codex_catalog(&json!({"data":[
            {"model":"gpt-5.10-sol","supportedReasoningEfforts":[{"reasoningEffort":"medium"}]},
            {"model":"gpt-6-sol","hidden":true}
        ]})));
        assert_eq!(
            latest("CODEX", "gpt-5.9-sol", &json!("medium"), &rows),
            "gpt-5.10-sol"
        );
        assert_eq!(
            latest("CODEX", "gpt-5.9-sol", &json!("high"), &rows),
            "gpt-5.9-sol"
        );
        assert_eq!(
            agy_catalog("gemini-3-neon-high\tName\n../bad\tBad").0["gemini-3-neon-high"],
            json!(["high"])
        );
    }

    #[test]
    fn fable_and_the_fast_tier_are_accepted_only_where_they_apply() {
        // Without the CLI only the last check fails, and its message differs from ERROR.
        let refused = |v: Value| solo_policy(&v).is_err_and(|e| e == ERROR);
        assert!(!refused(
            json!({"provider":"CLAUDE","model":"fable","effort":"high"})
        ));
        assert!(refused(
            json!({"provider":"CLAUDE","model":"other","effort":"high"})
        ));
        assert!(!refused(
            json!({"provider":"CODEX","model":"gpt-6-sol","effort":"low","fast":true})
        ));
        assert!(refused(
            json!({"provider":"CODEX","model":"gpt-6-sol","effort":"low","fast":"yes"})
        ));
        assert!(refused(
            json!({"provider":"CLAUDE","model":"opus","effort":"low","fast":true})
        ));
        let list = json!({"data":[{"model":"gpt-6-sol","serviceTiers":[{"id":"priority"}]},
            {"model":"gpt-6-luna","serviceTiers":[]},{"model":"gpt-5"}]});
        assert_eq!(codex_fast(&list), ["gpt-6-sol"]);
    }
    #[test]
    fn concurrent_edits_and_symlink_are_rejected() {
        use std::os::unix::fs::symlink;

        let (_root, s) = super::super::tests::fixture();
        let before = api(&s, json!({})).unwrap()["profiles"].clone();
        let request = |e| {
            let mut after = before.clone();
            after["balanced"]["CODEX"][0][1] = json!(e);
            json!({"before":before,"after":after})
        };
        std::thread::scope(|scope| {
            let high = scope.spawn(|| api(&s, request("high")));
            let low = scope.spawn(|| api(&s, request("low")));
            assert_ne!(high.join().unwrap().is_ok(), low.join().unwrap().is_ok());
        });
        let path = s.base.join("models.json");
        let copy = s.base.join("copy.json");
        std::fs::rename(&path, &copy).unwrap();
        symlink(&copy, &path).unwrap();
        assert!(api(&s, json!({})).is_err());
    }
}
