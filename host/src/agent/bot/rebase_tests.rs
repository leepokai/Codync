use super::typed_compact;
use crate::agent::bot::Adapter;

/// #1343: Codex compacts only on its bare `/compact`; words after it make a message there, not the user's rebase.
#[test]
fn only_a_compact_the_agent_runs_is_the_users_compaction() {
    assert!(typed_compact(Adapter::Codex, "/compact", "/compact"));
    assert!(typed_compact(Adapter::Codex, "/compact", "/compact \n"));
    assert!(!typed_compact(Adapter::Codex, "/compact", "/compact keep the plan"));
    // Claude's command takes what to keep.
    let claude = "/compact When your context is summarized";
    assert!(typed_compact(Adapter::Claude, claude, "/compact"));
    assert!(typed_compact(Adapter::Claude, claude, "/compact keep the plan"));
    assert!(typed_compact(Adapter::Other, "/compress", "/compress keep the plan"));
    assert!(!typed_compact(Adapter::Codex, "/compact", "compact"));
    assert!(!typed_compact(Adapter::Claude, claude, "/clear"));
}

// The stand-in agent the actor is built with runs on Unix.
#[cfg(unix)]
mod conditions {
    use crate::agent::bot::fallback::set_context_window;
    use crate::agent::bot::queue::turbo_tests::{
        a_rebase_can_come, caches, hears, left, left_compacted, lists_compact, opens, prompts, rested, run_turn,
        wait_for_prompts,
    };
    use crate::agent::bot::test_support::{SID, TurboFixture};
    use crate::agent::bot::{Actor, FreeRestart, Queued};
    use crate::analytics::RebaseCause;
    use crate::chat::context;
    use crate::hub::{BackgroundKind, BackgroundTask};
    use crate::prompt::PatchKind;
    use codync_agent::acp::Capabilities;
    use codync_mem::cache_ttl::{CacheTtl, Source};
    use codync_mem::compaction::Threshold;
    use serde_json::{Value, json};
    use tokio::sync::mpsc;

    const MINUTE_MS: i64 = 60_000;

    /// A bot's chat at rest in a session of its own, on an hour-long cache, whose agent lists `/compact`.
    async fn chat(name: &str) -> TurboFixture {
        let mut fixture = Box::pin(rested(name)).await;
        lists_compact(&fixture.actor);
        a_rebase_can_come(&mut fixture.actor);
        fixture
    }

    fn process(fixture: &TurboFixture) -> Option<u32> {
        fixture.actor.conn.as_ref().and_then(|conn| conn.acp.pid())
    }

    /// The chat, a short one, was left `minutes` ago, and since its session opened it was given the lead (its `chat`
    /// server would list `open_plan`) and a setting its agent reads as it starts.
    fn changed(actor: &mut Actor, minutes: i64) {
        left(actor, 30_000, minutes);
        actor.cfg.lead = true;
        actor.settings_waiting = true;
    }

    /// A tool or a setting alone used to have the chat summarized, however short it was.
    #[tokio::test]
    async fn what_waited_for_the_cache_comes_with_the_first_turn_after_it_in_the_same_session_and_brings_no_summary() {
        let between = |warm: i64, cold: i64| CacheTtl::between(warm * MINUTE_MS, Some(cold * MINUTE_MS), Source::Usage);
        // What is known of the cache, in minutes, and the last one a change still waits in.
        let table = [("hour", between(60, 60), 59), ("codex", between(30, 24 * 60), 29), ("five", between(5, 5), 4)];
        for (name, ttl, waits) in table {
            let mut fixture = chat(&format!("waited-{name}")).await;
            let (done_tx, mut done_rx) = mpsc::unbounded_channel();
            let opened = process(&fixture);
            for (text, minutes, comes) in [("second", waits, false), ("third", waits + 1, true)] {
                caches(&fixture.actor, ttl);
                changed(&mut fixture.actor, minutes);
                for cause in [RebaseCause::IdleTick, RebaseCause::Wake, RebaseCause::Patch, RebaseCause::Message] {
                    fixture.actor.rebase_input();
                    assert!(!fixture.actor.check_rebase(cause).await, "{name}, {minutes} minutes, {cause:?}");
                }
                run_turn(&mut fixture, text, &done_tx, &mut done_rx).await;
                assert_eq!(process(&fixture) != opened, comes, "{name}, after {minutes} minutes");
                assert_eq!(fixture.actor.settings_waiting, !comes, "{name}, after {minutes} minutes");
            }
            let log = wait_for_prompts(&fixture.log, 3, name).await;
            assert!(!prompts(&log).iter().any(|prompt| prompt.contains("/compact")), "{name}: {log:?}");
            let opens = opens(&log);
            assert_eq!(opens.len(), 2, "{name}: {opens:?}");
            assert_eq!(opens[1].0, "\"session/resume\"", "{name}: the same session: {opens:?}");
            assert!(opens[1].1.iter().any(|(_, args)| args.contains("--lead")), "{name}: {opens:?}");
        }
    }

    #[tokio::test]
    async fn a_change_that_waited_ends_neither_the_work_its_agent_runs_nor_its_report_once_that_ended() {
        let mut fixture = chat("waited-work").await;
        let (done_tx, mut done_rx) = mpsc::unbounded_channel();
        let (hub, id, opened) = (fixture.actor.hub.clone(), fixture.actor.cfg.id.clone(), process(&fixture));
        let build = BackgroundTask {
            id: "build".into(),
            kind: BackgroundKind::Shell,
            name: "npm run build".into(),
            activity: None,
            started_at: 0,
        };
        hub.set_runtime(&id, |r| r.background = vec![build]);
        changed(&mut fixture.actor, 61);
        run_turn(&mut fixture, "second", &done_tx, &mut done_rx).await;
        assert_eq!(process(&fixture), opened, "the build goes on");
        assert!(fixture.actor.settings_waiting);

        changed(&mut fixture.actor, 61);
        let ended = json!({"sessionUpdate": "async_task_state_update", "asyncTaskId": "build", "state": "completed"});
        hears(&mut fixture.actor, ended).await;
        run_turn(&mut fixture, "third", &done_tx, &mut done_rx).await;
        assert_eq!(process(&fixture), opened, "a message came before its agent began to tell how it ended");
        assert!(fixture.actor.settings_waiting);

        fixture.actor.own_turn_due = None;
        changed(&mut fixture.actor, 61);
        run_turn(&mut fixture, "fourth", &done_tx, &mut done_rx).await;
        assert_ne!(process(&fixture), opened, "with nothing left to end, it comes");
    }

    /// What a reopening can't bring still comes with a rebase.
    #[tokio::test]
    async fn an_agent_that_cant_reopen_its_session_takes_changes_with_a_rebase_as_do_instructions_to_render_anew() {
        let mut fixture = chat("rebased-changes").await;
        let actor = &mut fixture.actor;
        let id = actor.cfg.id.clone();
        left(actor, 30_000, 56);
        assert!(!actor.check_rebase(RebaseCause::IdleTick).await, "nothing changed");
        context::invalidate(&actor.hub.store, &id).expect("rendered anew next");
        assert!(actor.check_rebase(RebaseCause::IdleTick).await);
        let folds = |actor: &mut Actor| match actor.queue.pop_front() {
            Some(Queued::Rebase(rebase)) => rebase.patches,
            other => panic!("no rebase: {}", other.is_some()),
        };
        assert_eq!(folds(actor), [PatchKind::Instructions]);

        actor.hub.store.kv_delete(&format!("agent.commands.{id}")).expect("no command");
        actor.conn.as_mut().expect("the agent runs").sessions = Capabilities::default();
        context::rebase(&actor.hub.store, &actor.cfg, SID).expect("rendered");
        changed(actor, 56);
        actor.rebase_input();
        assert!(actor.check_rebase(RebaseCause::IdleTick).await);
        assert!(folds(actor).contains(&PatchKind::Settings));
    }

    #[tokio::test]
    async fn a_chat_compacted_before_is_left_as_it_is_until_it_holds_100k_more_which_is_said_once_an_absence() {
        let mut fixture = chat("little-new").await;
        let actor = &mut fixture.actor;
        left_compacted(actor, 139_000);
        // The user's message is a new input, and comes in the same absence.
        for cause in [RebaseCause::IdleTick, RebaseCause::IdleTick, RebaseCause::Message] {
            assert!(!actor.check_rebase(cause).await, "{cause:?}");
            actor.rebase_input();
        }
        let sent = actor.hub.analytics.take_events().into_iter().filter(|e| e["event"] == "rebase");
        let said: Vec<Value> = sent.map(|mut e| e["properties"].take()).collect();
        assert_eq!(said.len(), 1, "{said:?}");
        let of = |key: &str| said[0][key].clone();
        assert_eq!((of("outcome"), of("held")), (json!("skipped"), json!("little_new")));
        assert_eq!((of("context_tokens"), of("reasons")), (json!(139_000), json!(["size"])));
        assert_eq!((of("via"), of("time"), of("size")), (json!("compact"), json!("recommended"), json!("recommended")));

        left_compacted(actor, 140_000);
        // A larger size that waits for the agent's next start (#1626) comes with it, and doesn't hold it.
        actor.restart_when_free = Some(FreeRestart::LargerSize);
        assert!(actor.check_rebase(RebaseCause::IdleTick).await, "100k more than it left");
    }

    /// The handoff would carry that same summary, and drop the little that came after it.
    #[tokio::test]
    async fn a_chat_left_as_it_is_for_little_new_isnt_started_over_once_its_cache_is_gone_either() {
        let mut fixture = chat("little-new-cold").await;
        let actor = &mut fixture.actor;
        actor.cfg.compaction = Threshold::Early;
        set_context_window(&actor.hub.store, &actor.cfg, 1_000_000);
        left_compacted(actor, 139_000);
        assert!(!actor.check_rebase(RebaseCause::IdleTick).await);
        left(actor, 139_000, 61);
        assert!(actor.take_handoff().is_none(), "the user's message goes on in it");
        assert_eq!(actor.session_id.as_deref(), Some(SID));
        left(actor, 140_000, 61);
        assert!(actor.take_handoff().is_some(), "100k more than it left");
    }
}
