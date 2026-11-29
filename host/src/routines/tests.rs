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
fn pending_runs_survive_restart_but_running_runs_are_not_duplicated() {
    let store = Store::open(std::path::Path::new(":memory:")).unwrap();
    let routines = Routines::default();
    let r = routine();
    let pending = new_run(&r, Value::Null, None);
    let mut running = new_run(&r, Value::Null, None);
    running.status = Status::Running;
    routines
        .change(&store, |s| {
            s.routines.push(r);
            s.runs.extend([pending, running]);
            Ok(())
        })
        .unwrap();
    let restored = Routines::default();
    restored.restore(&store).unwrap();
    let state = restored.state.locked();
    assert!(state.runs[0].status == Status::Pending);
    assert!(state.runs[1].status == Status::Recovering);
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
fn a_delivery_waits_while_a_run_has_started_or_the_queue_is_full() {
    let (store, routines) = seeded();
    let deliver = |n: usize| routines.enqueue(&store, "bot", "routine", json!({"n": n}), Some(format!("d{n}")), false);
    for n in 0..MAX_QUEUED {
        deliver(n).unwrap();
    }
    let refusal = |e: anyhow::Error| e.downcast::<Refused>().unwrap();
    assert_eq!(refusal(deliver(99).unwrap_err()), Refused::Busy, "the queue is full");
    assert!(deliver(0).is_ok(), "a retried delivery still finds its run");
    routines.state.locked().runs.truncate(1);
    routines.state.locked().runs[0].status = Status::Running;
    assert_eq!(refusal(deliver(99).unwrap_err()), Refused::Busy, "a run has started");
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
async fn a_routine_run_cannot_add_task_to_the_bots_box() {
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
    assert!(!hub.routines.running("bot"));
    assert_eq!(add().await.unwrap()["status"], "waiting");

    // The same lane, but the turn is a run's: its reply is the run's result, not a message to the user.
    let r = routine();
    let mut run = new_run(&r, Value::Null, None);
    run.status = Status::Running;
    let started = hub.routines.change(&hub.store, |s| {
        s.runs.push(run);
        Ok(())
    });
    started.unwrap();
    assert!(hub.routines.running("bot"));
    assert_eq!(add().await.unwrap_err().to_string(), refusal);
    let _ = std::fs::remove_dir_all(dir);
}

/// Greptile's interleaving on a pause (#587): the pause saves `paused: true`, then the bot resumes and admits a run
/// before the older pause's cancellation lands. Only what the pause captured may be cancelled; the run the resume
/// started is not in that set.
#[test]
fn a_pause_that_lands_after_a_resume_does_not_cancel_the_resumed_run() {
    let (store, routines) = seeded();
    routines
        .change(&store, |s| {
            s.runs.push(new_run(&routine(), Value::Null, None));
            Ok(())
        })
        .unwrap();
    // What the pause captures while it saves the flag.
    let captured: Vec<String> =
        routines.state.locked().runs.iter().filter(|r| r.status.active()).map(|r| r.id.clone()).collect();
    // The resume commits, and its run is admitted, before the older pause's cancellation arrives.
    let resumed = new_run(&routine(), Value::Null, None);
    let resumed_id = resumed.id.clone();
    routines
        .change(&store, |s| {
            s.runs.push(resumed);
            Ok(())
        })
        .unwrap();
    routines.cancel_ids_for_pause(&store, &captured).unwrap();

    let runs = routines.state.locked();
    assert!(
        runs.runs.iter().any(|r| r.id == resumed_id && r.status.active()),
        "the run the resume started was cancelled by the older pause; {} of {} runs are still active",
        runs.runs.iter().filter(|r| r.status.active()).count(),
        runs.runs.len()
    );
}

/// Greptile on this branch (#587): `cancel_queued` leaves out a run working in the bot's box, so a pause kept it
/// pending and it started on resume, spending usage the switch promised not to spend. A pause cancels every active
/// run it captured: the boxed one, and one still pending for its next trigger.
#[test]
fn a_pause_cancels_a_run_working_in_a_box() {
    let (store, routines) = seeded();
    let mut boxed = new_run(&routine(), Value::Null, None);
    boxed.boxed = true;
    boxed.status = Status::Running;
    let pending = new_run(&routine(), Value::Null, None);
    let (boxed_id, pending_id) = (boxed.id.clone(), pending.id.clone());
    routines
        .change(&store, |s| {
            s.runs.extend([boxed, pending]);
            Ok(())
        })
        .unwrap();

    routines.cancel_ids_for_pause(&store, &routines.active_ids("bot")).unwrap();

    let runs = routines.state.locked();
    let boxed = runs.runs.iter().find(|r| r.id == boxed_id).expect("the boxed run is still listed");
    assert!(boxed.status == Status::Cancelled, "a paused bot's boxed run stays active and starts on resume");
    assert_eq!(boxed.detail.as_deref(), Some("the bot is paused"), "the timeline says why the boxed run ended");
    let pending = runs.runs.iter().find(|r| r.id == pending_id).expect("the pending run is still listed");
    assert!(pending.status == Status::Cancelled, "a paused bot's pending run stays active and starts on resume");
}
