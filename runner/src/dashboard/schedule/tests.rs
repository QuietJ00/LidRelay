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
    fs::create_dir_all(f.base.join("receipts")).unwrap();
    let pending = |request: &str| {
        edit(&f.base, |rows| {
            rows[0]["pending"] =
                json!({"request":request,"parent":"","folder":"","at":Local::now().timestamp()});
            Ok(())
        })
        .unwrap();
        tick(&f.base).unwrap();
        read(&f.base).unwrap().remove(0)
    };
    // The receipt was written, so a job may exist somewhere.
    fs::write(
        f.base.join("receipts").join("a".repeat(32)),
        r#"{"state":"pending","digest":"x"}"#,
    )
    .unwrap();
    let row = pending(&"a".repeat(32));
    assert_eq!((sent(&f), &row["last"]["state"]), (0, &json!("error")));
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
    // No receipt at all: it ended before anything was sent, so it is sent now, once.
    let row = pending(&"c".repeat(32));
    assert_eq!((sent(&f), &row["last"]["state"]), (1, &json!("sent")));
    pending(&"c".repeat(32));
    assert_eq!(sent(&f), 1);
    // Not when it was paused or is too old.
    for extra in [
        json!({"held":true}),
        json!({"at":Local::now().timestamp() - LATE - 60}),
    ] {
        edit(&f.base, |rows| {
            rows[0]["pending"] =
                json!({"request":"d".repeat(32),"parent":"","folder":"","at":Local::now().timestamp()});
            for (k, v) in extra.as_object().unwrap() {
                rows[0]["pending"][k] = v.clone();
            }
            Ok(())
        })
        .unwrap();
        tick(&f.base).unwrap();
        assert_eq!(sent(&f), 1, "{extra}");
    }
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
    // Whole minutes apart, so a clock tick between two checks cannot make them equal.
    assert_eq!(due(&f, 120)["failures"], 1);
    assert_eq!(due(&f, 180)["failures"], 2);
    let row = due(&f, 240);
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
        json!({"text":format!("use sk-ant-{}", "a1B2".repeat(12))}),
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

#[test]
fn failures_stop_a_schedule_after_an_earlier_success_too() {
    let f = Fixture::new();
    accept(&f);
    f.project(rule(json!({})));
    due(&f, 60);
    f.job(NEW, "agent_done", true);
    f.binary("exit 3");
    for n in 1..=3 {
        let row = due(&f, 60 + 60 * n);
        assert_eq!(
            (&row["failures"], &row["enabled"]),
            (&json!(n), &json!(n < 3)),
            "{row}"
        );
    }
}

#[test]
fn a_failed_conversation_stops_its_schedule() {
    let f = Fixture::new();
    accept(&f);
    f.job(ID, "agent_done", true);
    f.project(json!({"action":"list"}));
    f.project(rule(json!({"thread":ID})));
    f.job(ID, "failed", false);
    for n in 1..=3 {
        let row = due(&f, 60 + 60 * n);
        assert_eq!(
            (&row["failures"], &row["enabled"]),
            (&json!(n), &json!(n < 3)),
            "{row}"
        );
    }
    assert_eq!(sent(&f), 0);
}

#[test]
fn run_now_works_while_paused_and_a_resumed_run_still_blocks() {
    let f = Fixture::new();
    accept(&f);
    f.project(rule(json!({})));
    due(&f, 60);
    f.job(NEW, "failed", false);
    let id = read(&f.base).unwrap()[0]["id"].clone();
    f.project(json!({"action":"schedulePause","item":id}));
    let now = |f: &Fixture| {
        edit(&f.base, |rows| {
            rows[0]["now"] = json!(true);
            Ok(())
        })
        .unwrap();
        tick(&f.base).unwrap();
        read(&f.base).unwrap().remove(0)
    };
    let row = now(&f);
    assert_eq!((sent(&f), &row["enabled"]), (2, &json!(false)), "{row}");
    // The failure was counted. Then someone continued the same run.
    let reply = f.project(json!({"action":"scheduleResume","item":id}));
    assert_eq!(reply["schedules"][0]["enabled"], true);
    due(&f, 120);
    let before = sent(&f);
    edit(&f.base, |rows| {
        rows[0]["last"]["counted"] = json!("failed");
        Ok(())
    })
    .unwrap();
    f.job(NEW, "running", false);
    assert_eq!(due(&f, 180)["last"]["state"], "skipped");
    assert_eq!(sent(&f), before);
}

#[test]
fn editing_keeps_a_paused_schedule_paused() {
    let f = Fixture::new();
    f.project(rule(json!({})));
    let id = read(&f.base).unwrap()[0]["id"].clone();
    let mut change = rule(json!({"text":"고친 요청"}));
    change["item"] = id.clone();
    assert_eq!(f.project(change.clone())["schedules"][0]["enabled"], true);
    f.project(json!({"action":"schedulePause","item":id}));
    let reply = f.project(change.clone());
    assert_eq!(reply["schedules"][0]["enabled"], false);
    assert_eq!(reply["schedules"][0]["text"], "고친 요청");
    // A one-time request that has run gets a new time.
    edit(&f.base, |rows| {
        rows[0]["next"] = Value::Null;
        Ok(())
    })
    .unwrap();
    assert_eq!(f.project(change)["schedules"][0]["enabled"], true);
}

#[test]
fn only_one_check_runs_and_a_newer_request_is_not_cleared() {
    let f = Fixture::new();
    accept(&f);
    f.project(rule(json!({})));
    let held = lock(&f.base.join("schedules.lock.tick"), true).unwrap();
    due(&f, 60);
    assert_eq!(sent(&f), 0);
    drop(held);
    // Another request became pending while this one was being sent.
    f.binary(&format!(
        r#"sed -E 's/"request": ?"[0-9a-f]+"/"request":"{}"/' schedules.json > other && mv other schedules.json
printf 'RUN_ID {NEW}\n'"#,
        "e".repeat(32)
    ));
    let row = due(&f, 60);
    assert_eq!(row["pending"]["request"], "e".repeat(32), "{row}");
}

#[test]
fn an_open_app_starts_what_the_background_item_missed() {
    let f = Fixture::new();
    f.binary(r#"printf '%s ' "$@" > started"#);
    f.project(rule(json!({})));
    let overdue = |seconds: i64| {
        edit(&f.base, |rows| {
            rows[0]["next"] = json!(Local::now().timestamp() - seconds);
            Ok(())
        })
        .unwrap();
        nudge(&f.base);
    };
    let started = f.base.join("started");
    overdue(10);
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert!(!started.exists());
    overdue(120);
    let limit = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while fs::read_to_string(&started).unwrap_or_default() != "menu projects --schedule-tick " {
        assert!(std::time::Instant::now() < limit);
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

/// New York in 2027: clocks go forward on 14 March and back on 7 November.
#[derive(Clone)]
struct NewYork;

impl TimeZone for NewYork {
    type Offset = FixedOffset;
    fn from_offset(_: &FixedOffset) -> Self {
        NewYork
    }
    fn offset_from_local_date(&self, _: &chrono::NaiveDate) -> chrono::LocalResult<FixedOffset> {
        unreachable!()
    }
    fn offset_from_utc_date(&self, _: &chrono::NaiveDate) -> FixedOffset {
        unreachable!()
    }
    fn offset_from_utc_datetime(&self, utc: &NaiveDateTime) -> FixedOffset {
        let time = |s| NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M").unwrap();
        let summer = (time("2027-03-14 07:00")..time("2027-11-07 06:00")).contains(utc);
        FixedOffset::west_opt(if summer { 4 } else { 5 } * 3600).unwrap()
    }
    fn offset_from_local_datetime(&self, wall: &NaiveDateTime) -> chrono::LocalResult<FixedOffset> {
        let fits: Vec<_> = [4, 5]
            .map(|h| FixedOffset::west_opt(h * 3600).unwrap())
            .into_iter()
            .filter(|o| self.offset_from_utc_datetime(&(*wall - *o)) == *o)
            .collect();
        match fits[..] {
            [] => chrono::LocalResult::None,
            [one] => chrono::LocalResult::Single(one),
            _ => chrono::LocalResult::Ambiguous(fits[0], fits[1]),
        }
    }
}

#[test]
fn clock_changes_neither_drop_nor_repeat_a_daily_request() {
    let daily = |time: &str| json!({"kind":"days","time":time,"days":[1,2,3,4,5,6,7]});
    let from = |s: &str| at(s).with_timezone(&NewYork);
    let after = |rule: &Value, s: &DateTime<NewYork>| {
        NewYork.timestamp_opt(next(rule, s).unwrap(), 0).unwrap()
    };
    // 02:30 does not exist on 14 March.
    let run = after(&daily("02:30"), &from("2027-03-13T12:00:00-05:00"));
    assert_eq!(run.to_rfc3339(), "2027-03-14T03:00:00-04:00");
    let run = after(&daily("02:30"), &run);
    assert_eq!(run.to_rfc3339(), "2027-03-15T02:30:00-04:00");
    // 01:30 happens twice on 7 November.
    let run = after(&daily("01:30"), &from("2027-11-06T12:00:00-04:00"));
    assert_eq!(run.to_rfc3339(), "2027-11-07T01:30:00-04:00");
    let run = after(&daily("01:30"), &run);
    assert_eq!(run.to_rfc3339(), "2027-11-08T01:30:00-05:00");
}

#[test]
fn its_own_failed_run_counts_once_and_a_click_ignores_the_limit() {
    let f = Fixture::new();
    accept(&f);
    f.job(ID, "agent_done", true);
    f.project(json!({"action":"list"}));
    let reply = f.project(rule(json!({"thread":ID})));
    let row = &reply["schedules"][0];
    let next = Local
        .timestamp_opt(row["next"].as_i64().unwrap(), 0)
        .unwrap();
    assert_eq!(row["nextOffset"], next.offset().local_minus_utc());
    // The last run of the schedule is also the conversation it continues.
    f.job(ID, "failed", false);
    edit(&f.base, |rows| {
        rows[0]["last"] = json!({"at":1,"state":"sent","run":ID});
        Ok(())
    })
    .unwrap();
    for n in 1..=3 {
        let row = due(&f, 60 + 60 * n);
        assert_eq!(
            (&row["failures"], &row["enabled"]),
            (&json!(n), &json!(n < 3)),
            "{row}"
        );
    }
    f.job(ID, "tests_failed", true);
    edit(&f.base, |rows| {
        rows[0]["now"] = json!(true);
        Ok(())
    })
    .unwrap();
    tick(&f.base).unwrap();
    assert_eq!(sent(&f), 1);
}

#[test]
fn pausing_also_holds_an_interrupted_send() {
    let f = Fixture::new();
    accept(&f);
    f.project(rule(json!({})));
    let id = read(&f.base).unwrap()[0]["id"].clone();
    edit(&f.base, |rows| {
        rows[0]["pending"] = json!({"request":"f".repeat(32),"parent":"","folder":"",
            "at":Local::now().timestamp()});
        Ok(())
    })
    .unwrap();
    f.project(json!({"action":"schedulePause","item":id}));
    tick(&f.base).unwrap();
    assert_eq!(sent(&f), 0);
}
