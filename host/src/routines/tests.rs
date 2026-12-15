use super::*;
pub(super) fn routine() -> Routine {
    Routine {
        id: "routine".into(),
        bot_id: "bot".into(),
        name: "Check".into(),
        instruction: "Check status".into(),
        triggers: vec![Trigger::Interval { seconds: 60 }],
        enabled: true,
        created_at: 0,
        updated_at: 0,
        next_runs: vec![Some(60_000)],
        webhook_key: "secret".into(),
        deleted: false,
        timeout_seconds: default_timeout(),
        last_error: None,
        progress: None,
        folder: None,
    }
}
/// An in-memory store and `Routines` holding `routine()`.
/// Saves bot `bot` with its routines' queue limited to `at` waiting runs.
pub(super) fn limit_queue(store: &Store, at: u32) {
    let limits = json!({"routineQueue": {"on": true, "at": at}});
    let bot = json!({"id": "bot", "name": "Bot", "backend": "claude", "limits": limits});
    store.save_bot(&serde_json::from_value(bot).unwrap()).unwrap();
}

pub(super) fn seeded() -> (Store, Routines) {
    let store = Store::open(std::path::Path::new(":memory:")).unwrap();
    let routines = Routines::default();
    routines
        .change(&store, |s| {
            s.routines.push(routine());
            Ok(())
        })
        .unwrap();
    (store, routines)
}
#[test]
fn pending_runs_survive_restart_and_a_run_an_older_host_ran_in_the_chat_goes_to_the_box_to_settle() {
    let store = Store::open(std::path::Path::new(":memory:")).unwrap();
    let routines = Routines::default();
    let r = routine();
    let pending = new_run(&r, Value::Null, None);
    let mut running = new_run(&r, Value::Null, None);
    running.status = Status::Running;
    let mut boxed = new_run(&r, Value::Null, None);
    boxed.status = Status::Running;
    boxed.boxed = true;
    routines
        .change(&store, |s| {
            s.routines.push(r);
            s.runs.extend([pending, running, boxed]);
            Ok(())
        })
        .unwrap();
    // What an older host left: a resuming run (`recovering`), its chat turn marked running, and the run's session.
    let mut raw: Value = serde_json::from_str(&store.kv_read(STATE_KEY).unwrap().unwrap()).unwrap();
    raw["runs"][1]["status"] = "recovering".into();
    store.kv_set(STATE_KEY, &raw.to_string()).unwrap();
    let run = raw["runs"][1]["id"].as_str().unwrap().to_owned();
    let session = crate::store::run_session_key("bot", &format!("routine-{run}"));
    store.kv_set("turn.inflight.bot", "1").unwrap();
    store.kv_set(&session, "s1").unwrap();

    let restored = Routines::default();
    restored.restore(&store).unwrap();
    let state = restored.state.locked();
    assert!(state.runs[0].status == Status::Pending && !state.runs[0].boxed);
    // `chat::work::sources::settle_runs` finds no task holding it, and interrupts it.
    assert!(state.runs[1].status == Status::Running && state.runs[1].boxed);
    assert!(state.runs[2].status == Status::Running && state.runs[2].boxed);
    assert!(store.kv_get("turn.inflight.bot").is_none(), "the chat doesn't resume the run's turn");
    assert!(store.kv_get(&session).is_none());
}
#[test]
fn pause_cancels_pending_and_resume_recalculates_schedule() {
    let store = Store::open(std::path::Path::new(":memory:")).unwrap();
    let routines = Routines::default();
    let r = routine();
    routines
        .change(&store, |s| {
            s.runs.push(new_run(&r, Value::Null, None));
            s.routines.push(r);
            Ok(())
        })
        .unwrap();
    routines.set_enabled(&store, "bot", "routine", false).unwrap();
    assert!(routines.state.locked().runs[0].status == Status::Cancelled);
    routines.set_enabled(&store, "bot", "routine", true).unwrap();
    assert!(routines.state.locked().routines[0].next_runs[0].unwrap() > now_ms());
}
#[test]
fn duplicate_delivery_is_idempotent_and_cross_bot_edits_fail() {
    let store = Store::open(std::path::Path::new(":memory:")).unwrap();
    let routines = Routines::default();
    routines
        .change(&store, |s| {
            s.routines.push(routine());
            Ok(())
        })
        .unwrap();
    let first = routines.enqueue(&store, "bot", "routine", Value::Null, Some("same".into()), false).unwrap();
    let second = routines.enqueue(&store, "bot", "routine", Value::Null, Some("same".into()), false).unwrap();
    assert_eq!(first["run"]["id"], second["run"]["id"]);
    assert!(routines.set_enabled(&store, "other", "routine", false).is_err());
    assert!(routines.enqueue(&store, "other", "routine", Value::Null, None, true).is_err());
    assert!(routines.owns("bot", "routine") && !routines.owns("other", "routine"));
    assert!(routines.enqueue(&store, "bot", "routine", Value::Null, None, false).is_ok(), "a new one queues behind");
}
#[test]
fn streamed_accounts_closed_segments_and_fingerprints_the_last_one() {
    let first = "intermediate status line";
    let second = "Lanzo la generación en segundo plano…\n";
    let mut streamed = Streamed::default();
    assert_eq!(streamed.segments, 0);
    assert_eq!(streamed.chars, 0);
    streamed.account(first);
    streamed.account(second);
    assert_eq!(streamed.segments, 2);
    assert_eq!(streamed.chars, (first.chars().count() + second.chars().count()) as u64);
    assert_eq!(streamed.tail, checksum(second), "the tail is the last segment");
    assert_ne!(streamed.tail, checksum(first));
}

#[test]
fn streamed_merges_turns_of_the_same_run() {
    let mut first = Streamed::default();
    first.account("one");
    let mut second = Streamed::default();
    second.account("two\nthree");
    first.merge(&Streamed::default());
    first.merge(&second);
    assert_eq!(first.segments, 2);
    assert_eq!(first.chars, 12);
    assert_eq!(first.tail, checksum("two\nthree"), "the last non-empty turn owns the tail");
}

#[test]
fn runs_saved_before_streaming_fingerprints_have_none() {
    let r = routine();
    let run = new_run(&r, Value::Null, None);
    let mut saved = serde_json::to_value(&run).unwrap();
    saved.as_object_mut().unwrap().remove("streamed");
    let restored: Run = serde_json::from_value(saved).unwrap();
    assert!(restored.streamed.is_none(), "rows written before the fingerprint default to none");
}

#[test]
fn pending_archives_survive_pruning_and_older_rows_default_to_none_pending() {
    let r = routine();
    let mut saved = serde_json::to_value(new_run(&r, Value::Null, None)).unwrap();
    assert_eq!(saved.get("archivePending"), None, "nothing pending stays off the wire");
    saved.as_object_mut().unwrap().remove("archivePending");
    let older: Run = serde_json::from_value(saved).unwrap();
    assert!(!older.archive_pending, "rows written before the flag default to false");

    let (store, routines) = seeded();
    let mut pending = new_run(&r, Value::Null, None);
    pending.status = Status::Succeeded;
    pending.finished_at = Some(now_ms());
    pending.result = Some("not yet on disk".into());
    pending.archive_pending = true;
    let pending_id = pending.id.clone();
    routines
        .change(&store, |s| {
            s.runs.push(pending);
            for n in 0..MAX_FINISHED_RUNS {
                let mut old = s.runs[0].clone();
                old.id = format!("old-{n}");
                old.archive_pending = false;
                s.runs.push(old);
            }
            Ok(())
        })
        .unwrap();
    assert!(routines.run(&pending_id).is_some(), "a run whose archive hasn't landed isn't pruned");
}

#[test]
fn a_delivery_while_a_retry_waits_is_queued() {
    let (store, routines) = seeded();
    let mut waiting = new_run(&routine(), json!({"text": "first"}), None);
    waiting.not_before = Some(now_ms() + 60_000);
    routines.state.locked().runs.push(waiting);
    routines.enqueue(&store, "bot", "routine", json!({"text": "second"}), None, false).unwrap();
    routines.enqueue(&store, "bot", "routine", json!({"text": "third"}), None, false).unwrap();
    assert_eq!(routines.state.locked().runs.len(), 3, "queued runs don't block a delivery");
}

#[test]
fn a_delivery_while_the_first_waits_for_its_busy_bot_is_queued() {
    // Issue #502: the first delivery is queued (Pending, waiting for the busy bot to be free);
    // a second delivery for the same routine must be queued too, not refused as busy.
    let (store, routines) = seeded();
    routines.enqueue(&store, "bot", "routine", json!({"text": "first"}), Some("d1".into()), false).unwrap();
    assert!(routines.state.locked().runs[0].status == Status::Pending, "the first waits for its bot");
    let second = routines.enqueue(&store, "bot", "routine", json!({"text": "second"}), Some("d2".into()), false);
    assert!(second.is_ok(), "the second delivery is refused: {:?}", second.err().map(|e| e.to_string()));
    let runs: Vec<_> = routines.state.locked().runs.iter().map(|r| r.delivery_id.clone().unwrap()).collect();
    assert_eq!(runs, ["d1", "d2"], "each once, in arrival order");
}

#[test]
fn a_delivery_is_refused_only_while_the_queue_is_full() {
    let (store, routines) = seeded();
    let deliver = |n: usize| routines.enqueue(&store, "bot", "routine", json!({"n": n}), Some(format!("d{n}")), false);
    for n in 0..20 {
        deliver(n).unwrap();
    }
    assert_eq!(queue_cap(&store, "bot"), HARD_QUEUED, "off by default: only the hidden cap");
    limit_queue(&store, 20);
    let refusal = |e: anyhow::Error| e.downcast::<Refused>().unwrap();
    assert_eq!(refusal(deliver(99).unwrap_err()), Refused::Busy, "the queue is full");
    assert!(deliver(0).is_ok(), "a retried delivery still finds its run");
}

#[test]
fn a_delivery_while_a_run_is_under_way_is_queued_behind_it() {
    // Issue #702: refusing it left the delivery to cloud retries backing off up to 15 min, out of order.
    let (store, routines) = seeded();
    routines.enqueue(&store, "bot", "routine", json!({"n": 1}), Some("d1".into()), false).unwrap();
    routines.state.locked().runs[0].status = Status::Running;
    for n in 2..=3 {
        let queued = routines.enqueue(&store, "bot", "routine", json!({"n": n}), Some(format!("d{n}")), false);
        assert!(queued.is_ok(), "delivery d{n} refused while d1 runs: {:?}", queued.err().map(|e| e.to_string()));
    }
    let runs: Vec<_> = routines.state.locked().runs.iter().map(|r| r.delivery_id.clone().unwrap()).collect();
    assert_eq!(runs, ["d1", "d2", "d3"], "queued in arrival order");
    let d2 = routines.state.locked().runs[1].id.clone();
    assert!(routines.waits_its_turn(&d2), "d2 waits for d1 to end");
}

#[test]
fn a_webhook_queues_behind_a_run_under_way_and_is_retried_once_the_queue_is_full() {
    let dir = std::env::temp_dir().join(format!("codync-receive-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let store = Store::open(std::path::Path::new(":memory:")).unwrap();
    let identity = crate::remote::identity::Identity::load_or_create(&dir).unwrap();
    let hub = Hub::new(store, "test".into(), identity, "test".into(), 0);
    let mut r = routine();
    r.triggers = vec![Trigger::Webhook];
    let mut running = new_run(&r, Value::Null, None);
    running.status = Status::Running;
    let seeded = hub.routines.change(&hub.store, |s| {
        s.routines.push(r);
        s.runs.push(running);
        Ok(())
    });
    seeded.unwrap();
    let deliver = |n: usize| {
        let headers = hooks::Headers::from([
            ("authorization".to_owned(), "Bearer secret".to_owned()),
            ("x-delivery-id".to_owned(), format!("d{n}")),
        ]);
        hub.routines.receive(&hub, "routine", &headers, br#"{"n":1}"#)
    };
    limit_queue(&hub.store, 16);
    for n in 0..16 {
        assert!(deliver(n).is_ok(), "delivery d{n} queued behind the run under way");
    }
    let refused = deliver(16).unwrap_err();
    assert_eq!(refused, Refused::Busy);
    assert!(refused.retry(), "the cloud retries it later");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_queued_run_waits_for_its_routines_started_run_and_the_next_starts_in_order() {
    let (store, routines) = seeded();
    for n in 1..=2 {
        routines.enqueue(&store, "bot", "routine", json!({"n": n}), Some(format!("d{n}")), false).unwrap();
    }
    let ids: Vec<_> = routines.state.locked().runs.iter().map(|r| r.id.clone()).collect();
    assert!(!routines.waits_its_turn(&ids[0]) && !routines.waits_its_turn(&ids[1]), "none has started");
    routines.state.locked().runs[0].status = Status::Running;
    assert!(routines.waits_its_turn(&ids[1]), "a second thread doesn't take d2 while d1 runs");
    routines.state.locked().runs[0].status = Status::Succeeded;
    assert!(!routines.waits_its_turn(&ids[1]), "d2 goes once d1 ended");
}

#[tokio::test(flavor = "multi_thread")]
async fn add_task_needs_a_turn_in_the_bots_own_chat() {
    let dir = std::env::temp_dir().join(format!("codync-routine-work-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let store = Store::open(&dir.join("t.db")).unwrap();
    store
        .save_bot(&serde_json::from_value(json!({"id": "bot", "name": "B", "backend": "claude", "cwd": dir})).unwrap())
        .unwrap();
    let identity = crate::remote::identity::Identity::load_or_create(&dir).unwrap();
    let hub = Hub::new(store, "test".into(), identity, "test".into(), 0);
    let args = json!({"title": "Dig", "brief": "Look into it"});
    let add = || crate::chat::work::call(&hub, "bot", "add_task", &args);
    let refusal = "add_task works only in your own chat with the user: its report comes back there";
    assert_eq!(add().await.unwrap_err().to_string(), refusal, "no turn runs in its chat");

    // A turn runs in its own chat (so nothing starts before it ends).
    hub.set_runtime("bot", |r| {
        r.status = crate::hub::BotStatus::Working;
        r.lane = Some(Lane::main("bot"));
    });
    assert_eq!(add().await.unwrap()["status"], "waiting");
    let _ = std::fs::remove_dir_all(dir);
}
