use super::super::tests::Fixture;
use super::*;
use chrono::FixedOffset;

const ID: &str = "dev-20000101-000000-abcdef";
const NEW: &str = "dev-20000102-000000-abcdef";

fn at(text: &str) -> DateTime<FixedOffset> {
    DateTime::parse_from_rfc3339(text).unwrap()
}

fn shown(rule: Value, after: &str) -> Option<String> {
    let after = at(after);
    next(&rule, &after).map(|t| {
        after
            .timezone()
            .timestamp_opt(t, 0)
            .unwrap()
            .format("%a %m-%d %H:%M")
            .to_string()
    })
}

#[test]
fn next_times_follow_the_wall_clock_of_the_execution_mac() {
    // 2026-12-29 is a Tuesday.
    let week = json!({"kind":"days","time":"09:00","days":[1,2,3,4,5]});
    assert_eq!(
        shown(week.clone(), "2026-12-29T08:59:00+09:00").unwrap(),
        "Tue 12-29 09:00"
    );
    assert_eq!(
        shown(week.clone(), "2026-12-29T09:00:00+09:00").unwrap(),
        "Wed 12-30 09:00"
    );
    assert_eq!(
        shown(week, "2027-01-01T10:00:00+09:00").unwrap(),
        "Mon 01-04 09:00"
    );
    let one = json!({"kind":"days","time":"09:00","days":[2]});
    assert_eq!(
        shown(one, "2026-12-29T09:00:00+09:00").unwrap(),
        "Tue 01-05 09:00"
    );
    let once = json!({"kind":"once","at":"2026-12-30T07:30"});
    assert_eq!(
        shown(once.clone(), "2026-12-29T09:00:00+09:00").unwrap(),
        "Wed 12-30 07:30"
    );
    assert_eq!(shown(once, "2026-12-30T07:30:00+09:00"), None);
    let start = at("2026-12-29T09:10:00+09:00").timestamp();
    let hours = json!({"kind":"hours","every":3,"start":start});
    assert_eq!(
        shown(hours.clone(), "2026-12-29T09:10:00+09:00").unwrap(),
        "Tue 12-29 12:10"
    );
    assert_eq!(
        shown(hours, "2026-12-29T20:00:00+09:00").unwrap(),
        "Tue 12-29 21:10"
    );
    assert_eq!(
        shown(
            json!({"kind":"days","time":"25:00","days":[1]}),
            "2026-12-29T09:00:00+09:00"
        ),
        None
    );
}

fn rule(extra: Value) -> Value {
    let mut rule =
        json!({"text":"아침 요약","profile":"balanced","kind":"hours","every":1,"folder":""});
    rule.as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    json!({"action":"scheduleSave","rule":rule.to_string()})
}

fn accept(f: &Fixture) {
    f.binary(&format!(
        r#"
[ "$1" = receive ] || exit 3
printf '%s|%s|%s\n' "$LIDRELAY_PERMISSION" "$LIDRELAY_PARENT" "$LIDRELAY_FOLDER" >> sent
printf 'RUN_ID {NEW}\n'
"#
    ));
}

fn sent(f: &Fixture) -> usize {
    fs::read_to_string(f.base.join("sent")).map_or(0, |s| s.lines().count())
}

/// Move the due time into the past and run one check.
fn due(f: &Fixture, seconds: i64) -> Value {
    edit(&f.base, |rows| {
        rows[0]["next"] = json!(Local::now().timestamp() - seconds);
        Ok(())
    })
    .unwrap();
    tick(&f.base).unwrap();
    read(&f.base).unwrap().remove(0)
}

#[test]
fn a_due_request_is_sent_once_with_manual_approval() {
    let f = Fixture::new();
    accept(&f);
    let reply = f.project(rule(json!({})));
    assert_eq!(reply["schedules"][0]["enabled"], true, "{reply}");
    // Tests never register a background item.
    assert_eq!(reply["background"], false);
    tick(&f.base).unwrap();
    assert_eq!(sent(&f), 0);
    let row = due(&f, 60);
    assert_eq!(row["last"]["run"], NEW, "{row}");
    assert!(row["next"].as_i64().unwrap() > Local::now().timestamp());
    tick(&f.base).unwrap();
    assert_eq!(
        fs::read_to_string(f.base.join("sent")).unwrap(),
        "manual||\n"
    );
}

#[test]
fn an_interrupted_send_is_looked_up_but_never_repeated() {
    let f = Fixture::new();
    accept(&f);
    f.project(rule(json!({})));
    let pending = |request: &str| {
        edit(&f.base, |rows| {
            rows[0]["pending"] = json!({"request":request,"parent":"","folder":""});
            Ok(())
        })
        .unwrap();
        tick(&f.base).unwrap();
        read(&f.base).unwrap().remove(0)
    };
    let row = pending(&"a".repeat(32));
    assert_eq!((sent(&f), &row["last"]["state"]), (0, &json!("error")));
    fs::create_dir_all(f.base.join("receipts")).unwrap();
    f.job(NEW, "running", false);
    fs::write(
        f.base
            .join("receipts")
            .join(format!("{}.run", "b".repeat(32))),
        NEW,
    )
    .unwrap();
    let row = pending(&"b".repeat(32));
    assert_eq!((sent(&f), &row["last"]["run"]), (0, &json!(NEW)));
    assert_eq!(row["pending"], Value::Null);
}

#[test]
fn late_busy_and_failing_requests_do_not_pile_up() {
    let f = Fixture::new();
    accept(&f);
    f.project(rule(json!({})));
    assert_eq!(due(&f, LATE + 60)["last"]["state"], "missed");
    assert_eq!(sent(&f), 0);
    due(&f, 60);
    assert_eq!(sent(&f), 1);
    f.job(NEW, "running", false);
    assert_eq!(due(&f, 60)["last"]["state"], "skipped");
    f.job(NEW, "awaiting_action", false);
    assert_eq!(due(&f, 60)["last"]["state"], "skipped");
    assert_eq!(sent(&f), 1);
    // Three failed runs in a row stop it. Each run counts once.
    f.job(NEW, "failed", false);
    // Different due times: the same request in the same second is sent only once.
    assert_eq!(due(&f, 61)["failures"], 1);
    assert_eq!(due(&f, 62)["failures"], 2);
    let row = due(&f, 63);
    assert_eq!((&row["enabled"], sent(&f)), (&json!(false), 3), "{row}");
    tick(&f.base).unwrap();
    assert_eq!(sent(&f), 3);
    let id = row["id"].clone();
    let reply = f.project(json!({"action":"scheduleResume","item":id}));
    assert_eq!(reply["schedules"][0]["enabled"], true);
    f.job(NEW, "agent_done", true);
    assert_eq!(due(&f, 60)["failures"], 0);
    let reply = f.project(json!({"action":"schedulePause","item":id}));
    assert_eq!(reply["schedules"][0]["enabled"], false);
    let reply = f.project(json!({"action":"scheduleRemove","item":id}));
    assert_eq!(reply["schedules"], json!([]));
}

#[test]
fn a_conversation_is_continued_only_when_it_is_free() {
    let f = Fixture::new();
    accept(&f);
    f.job(ID, "running", false);
    f.project(json!({"action":"list"}));
    let reply = f.project(rule(json!({"thread":ID})));
    assert_eq!(reply["schedules"][0]["thread"], ID, "{reply}");
    assert_eq!(due(&f, 60)["last"]["state"], "skipped");
    f.job(ID, "agent_done", true);
    assert_eq!(due(&f, 60)["last"]["state"], "sent");
    assert_eq!(
        fs::read_to_string(f.base.join("sent")).unwrap(),
        format!("manual|{ID}|\n")
    );
}

#[test]
fn unusable_rules_are_refused_and_a_damaged_list_is_kept() {
    let f = Fixture::new();
    for bad in [
        json!({"text":""}),
        json!({"text":"-x"}),
        json!({"every":0}),
        json!({"kind":"days","days":[],"time":"09:00"}),
        json!({"kind":"days","days":[1],"time":"9시"}),
        json!({"kind":"once","at":"2001-01-01T00:00"}),
        json!({"folder":"none"}),
        json!({"thread":ID}),
        json!({"profile":"turbo"}),
    ] {
        assert!(f.project(rule(bad.clone())).get("error").is_some(), "{bad}");
    }
    for _ in 0..LIMIT {
        assert!(f.project(rule(json!({}))).get("error").is_none());
    }
    assert!(f.project(rule(json!({}))).get("error").is_some());
    fs::write(path(&f.base), "{").unwrap();
    assert!(f.project(rule(json!({}))).get("error").is_some());
    assert_eq!(fs::read(path(&f.base)).unwrap(), b"{");
}

#[test]
fn the_background_item_names_this_runner() {
    let text = plist(Path::new("/Users/a&b/.local/share/lidrelay"));
    assert!(text.contains("<string>/Users/a&amp;b/.local/share/lidrelay/lidrelay-runner</string>"));
    assert!(text.contains("org.lidrelay.schedule.lidrelay<"));
}
