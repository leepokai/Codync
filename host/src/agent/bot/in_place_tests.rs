use super::*;
use crate::agent::bot::queue::turbo_tests::{
    DoneTx, PROCESS_EXIT, a_rebase_can_come, compaction, compaction_notices, finish, fixture_dir, hears, left,
    lists_compact, opens, prompts, rested, wait_for_prompts, writes,
};
use crate::agent::bot::test_support::{SID, TurboFixture, turbo_cfg, turbo_test_actor};
use crate::chat::calls::context::tests::hub;
use codync_network::Access;
use serde_json::Value;
use std::time::Duration;

/// The agent says that `kind` of work of its began apart from its turn, as `id`.
async fn starts(actor: &mut Actor, id: &str, kind: &str) {
    let task = json!({"sessionUpdate": "async_task_spawned", "asyncTaskId": id, "taskType": kind, "name": id});
    hears(actor, task).await;
}

/// The agent says that its work `id` ended in `state`.
async fn ends(actor: &mut Actor, id: &str, state: &str) {
    hears(actor, json!({"sessionUpdate": "async_task_state_update", "asyncTaskId": id, "state": state})).await;
}

/// The agent's last turn, and the last end of its work, are long enough ago that no turn of its own follows.
fn quiet(actor: &mut Actor) {
    let past = Instant::now().checked_sub(own_turn_wait() + Duration::from_secs(1)).expect("up that long");
    actor.conn.as_mut().expect("the agent runs").loaded.insert(SID.to_owned(), past);
}

/// The actor's conversation takes 150k tokens and was left 56 minutes ago, its hour-long cache about to go, while its
/// agent runs the workflow `review`.
async fn waits(actor: &mut Actor) {
    actor.hub.run_built_in_schedules();
    lists_compact(actor);
    a_rebase_can_come(actor);
    starts(actor, "review", "workflow").await;
    left(actor, 150_000, 56);
    quiet(actor);
}

/// A bot's own chat that [`waits`].
async fn chat(name: &str) -> TurboFixture {
    let mut fixture = Box::pin(rested(name)).await;
    waits(&mut fixture.actor).await;
    fixture
}

/// A thread that [`waits`].
async fn thread(name: &str) -> TurboFixture {
    crate::agent::init_runtime();
    let dir = fixture_dir(name);
    let mut cfg = turbo_cfg(&format!("thread-{name}"), &dir, Some("owner"), false);
    cfg.mode = Some("default".into());
    let mut fixture = turbo_test_actor(hub(), cfg, &dir, Access::Allow, Some(false)).await;
    Box::pin(waits(&mut fixture.actor)).await;
    fixture
}

/// The agent answers the compaction in place, as the actor's loop hears it.
async fn answered(actor: &mut Actor, done_tx: &DoneTx) {
    let done = tokio::time::timeout(PROCESS_EXIT, answer(&mut actor.in_place)).await.expect("answered in time");
    actor.in_place_answered(done, done_tx).await;
}

/// The agent's answer to the compaction in place is still on its way, until the returned end sends one.
fn unanswered(actor: &mut Actor) -> oneshot::Sender<Done> {
    let (tx, rx) = oneshot::channel();
    actor.in_place.as_mut().expect("one runs").answer = Answer::Awaited(rx);
    tx
}

/// The properties of each `name` event the host sent.
fn events(actor: &Actor, name: &str) -> Vec<Value> {
    let sent = actor.hub.analytics.take_events();
    sent.into_iter().filter(|e| e["event"] == name).map(|mut e| e["properties"].take()).collect()
}

fn background(actor: &Actor) -> usize {
    actor.hub.runtime(&actor.cfg.id).background.len()
}

#[tokio::test]
async fn a_chat_is_compacted_beside_the_work_its_agent_runs_and_what_comes_meanwhile_waits() {
    let mut fixture = chat("beside-work").await;
    let (done_tx, mut done_rx) = mpsc::unbounded_channel();
    let actor = &mut fixture.actor;
    let process = actor.conn.as_ref().and_then(|c| c.acp.pid());
    assert!(actor.check_rebase(RebaseCause::IdleTick).await);
    assert!(actor.queue.is_empty() && actor.turn.is_none(), "no turn of the chat's");
    let shown = actor.hub.runtime(&actor.cfg.id);
    assert_eq!((shown.status, shown.activity.as_str()), (BotStatus::Working, SUMMARIZING));
    assert!(!actor.check_rebase(RebaseCause::IdleTick).await, "one at a time");
    writes(actor, "how far is it?");
    actor.next_in_queue(&done_tx).await;
    assert!(actor.turn.is_none() && actor.queue.len() == 1, "the message waits");

    hears(actor, compaction("in_progress")).await;
    hears(actor, compaction("completed")).await;
    answered(actor, &done_tx).await;
    assert!(actor.turn.is_some() && actor.queue.is_empty(), "then it goes out");
    let c = actor.conversation(SID);
    assert_eq!((c.compactions, c.used, c.host_compactions.len()), (1, 0, 1));
    let notices = compaction_notices(actor);
    assert_eq!((notices.len(), &notices[0]["byHost"]), (1, &json!(true)), "the chat says so");
    assert_eq!(background(actor), 1, "the work goes on");
    finish(&mut fixture, &done_tx, &mut done_rx).await;

    let actor = &fixture.actor;
    assert_eq!(actor.conn.as_ref().and_then(|c| c.acp.pid()), process, "in the same agent");
    let log = wait_for_prompts(&fixture.log, 3, "compacted in place").await;
    let sent = prompts(&log);
    assert!(sent[1].contains("/compact") && sent[2].contains("how far is it?"), "{sent:?}");
    assert_eq!(opens(&log).len(), 1, "its session was never reopened");
    let rebases = events(actor, "rebase");
    assert_eq!(rebases.len(), 1, "{rebases:?}");
    let told = |key: &str| rebases[0][key].clone();
    assert_eq!((told("via"), told("outcome"), told("chat")), (json!("in_place"), json!("done"), json!("chat")));
    assert_eq!((told("jobs"), told("jobs_lost"), told("context_tokens")), (json!(1), json!(0), json!(150_000)));
}

#[tokio::test]
async fn a_thread_that_waits_for_its_work_is_compacted_once_a_wait_and_one_that_waits_for_none_never() {
    let mut fixture = thread("waits").await;
    let (done_tx, _done_rx) = mpsc::unbounded_channel();
    let actor = &mut fixture.actor;
    assert!(!actor.check_rebase(RebaseCause::Message).await, "a message goes out at once");
    left(actor, 150_000, 54);
    assert!(!actor.check_rebase(RebaseCause::IdleTick).await, "its cache is still far from going");
    left(actor, 90_000, 56);
    assert!(!actor.check_rebase(RebaseCause::IdleTick).await, "short of the bot's size");
    left(actor, 150_000, 56);
    assert!(actor.check_rebase(RebaseCause::IdleTick).await);
    hears(actor, compaction("completed")).await;
    answered(actor, &done_tx).await;
    let shown = actor.hub.runtime(&actor.cfg.id);
    assert_eq!((shown.status, shown.background.len()), (BotStatus::Idle, 1), "it waits as it did");
    assert_eq!(actor.conversation(SID).compactions, 1);

    left(actor, 150_000, 56);
    quiet(actor);
    assert!(!actor.check_rebase(RebaseCause::IdleTick).await, "as large again, but in the same wait");
    actor.rebase_input();
    actor.hub.set_runtime(&actor.cfg.id, |r| r.background.clear());
    assert!(!actor.check_rebase(RebaseCause::IdleTick).await, "it waits for no work");
}

/// The rule a chat goes by, in a thread too: a long wait after a summary isn't summarized again for little.
#[tokio::test]
async fn a_thread_compacted_before_waits_on_as_it_is_until_it_holds_100k_more() {
    let mut fixture = thread("little-new").await;
    let actor = &mut fixture.actor;
    let holds = |actor: &mut Actor, used: u64| {
        left(actor, used, 56);
        let mut c = actor.conversation(SID);
        (c.compactions, c.after) = (1, Some(60_000));
        actor.save_conversation(SID, &c);
    };
    holds(actor, 150_000);
    for _ in 0..3 {
        assert!(!actor.check_rebase(RebaseCause::IdleTick).await);
    }
    let rebases = events(actor, "rebase");
    assert_eq!(rebases.len(), 1, "said once: {rebases:?}");
    let told = |key: &str| rebases[0][key].clone();
    assert_eq!((told("held"), told("via"), told("chat")), (json!("little_new"), json!("in_place"), json!("thread")));
    assert_eq!((told("jobs"), told("context_tokens")), (json!(1), json!(150_000)));
    holds(actor, 160_000);
    assert!(actor.check_rebase(RebaseCause::IdleTick).await, "100k more than it left");
}

#[tokio::test]
async fn work_that_ends_meanwhile_is_answered_in_the_compacted_session() {
    let mut fixture = thread("ends-meanwhile").await;
    let actor = &mut fixture.actor;
    assert!(actor.check_rebase(RebaseCause::IdleTick).await);
    // Claude Code holds what the work said until the summary is in, and begins its turn as it answers the command.
    let _on_its_way = unanswered(actor);
    hears(actor, compaction("in_progress")).await;
    ends(actor, "review", "completed").await;
    assert!(actor.own_turn_due.is_some() && actor.in_place.is_some());
    hears(actor, compaction("completed")).await;
    starts(actor, "own-1", "turn").await;
    assert!(actor.in_place.is_none(), "over, though its answer is still on its way");
    assert!(actor.turn.is_some() && actor.queue.is_empty(), "the agent's turn is the thread's");
    assert_eq!(actor.conversation(SID).compactions, 1);
    let rebases = events(actor, "rebase");
    let told = |key: &str| rebases[0][key].clone();
    assert_eq!((rebases.len(), told("outcome"), told("chat")), (1, json!("done"), json!("thread")));
    assert_eq!((told("jobs"), told("jobs_lost")), (json!(1), json!(0)));
}

#[tokio::test]
async fn a_message_that_waited_is_answered_apart_from_the_work_that_ended_meanwhile() {
    let mut fixture = chat("both-answered").await;
    let (done_tx, _done_rx) = mpsc::unbounded_channel();
    let actor = &mut fixture.actor;
    assert!(actor.check_rebase(RebaseCause::IdleTick).await);
    writes(actor, "how far is it?");
    ends(actor, "review", "completed").await;
    hears(actor, compaction("completed")).await;
    answered(actor, &done_tx).await;
    assert!(actor.turn.is_some() && actor.queue.is_empty(), "the message goes out");
    // Claude Code answers the work first, then the message that reached it meanwhile.
    let says = |text: &str| json!({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": text}});
    starts(actor, "own-1", "turn").await;
    hears(actor, says("The review passed.")).await;
    ends(actor, "own-1", "completed").await;
    hears(actor, says("All of it ")).await;
    hears(actor, says("is done.")).await;
    actor.flush(true);
    let entries = actor.hub.store.history(&actor.cfg.id, i64::MAX, 50).expect("the chat");
    let said = entries.iter().rfind(|e| e.kind == "agent").map(|e| &e.data["text"]);
    assert_eq!(said, Some(&json!("The review passed.\n\nAll of it is done.")));
}

#[tokio::test]
async fn a_turn_the_agent_had_begun_goes_first_and_the_compaction_after_it_is_the_agents_own() {
    let mut fixture = thread("own-turn-first").await;
    let actor = &mut fixture.actor;
    assert!(actor.check_rebase(RebaseCause::IdleTick).await);
    let _on_its_way = unanswered(actor);
    starts(actor, "own-1", "turn").await;
    assert!(actor.in_place.is_none() && actor.turn.is_some());
    assert_eq!(actor.hub.runtime(&actor.cfg.id).activity, "Thinking…", "the turn shows, not the compaction");
    // Behind that turn the agent runs the command after all.
    hears(actor, compaction("completed")).await;
    let c = actor.conversation(SID);
    assert_eq!((c.compactions, c.host_compactions.len()), (1, 0));
    let rebases = events(actor, "rebase");
    assert_eq!((&rebases[0]["outcome"], &rebases[0]["held"]), (&json!("skipped"), &json!("turn")));
}

#[tokio::test]
async fn none_begins_while_the_agent_may_still_answer_work_that_just_ended() {
    let mut fixture = chat("just-ended").await;
    let actor = &mut fixture.actor;
    starts(actor, "tests", "shell").await;
    ends(actor, "tests", "completed").await;
    assert!(!actor.check_rebase(RebaseCause::IdleTick).await, "its turn about the tests comes first");
    assert!(actor.in_place.is_none() && !actor.conversation(SID).rebase_tried, "looked at again");
    // It began none.
    actor.own_turn_due = Some(Instant::now());
    quiet(actor);
    actor.tend_own_turn().await;
    assert!(actor.own_turn_due.is_none() && actor.in_place.is_some());
}

#[tokio::test]
async fn a_failed_one_changes_nothing_and_the_message_behind_it_goes_out_at_once() {
    let mut fixture = chat("fails").await;
    let (done_tx, _done_rx) = mpsc::unbounded_channel();
    let actor = &mut fixture.actor;
    assert!(actor.check_rebase(RebaseCause::IdleTick).await);
    actor.rebase_input();
    writes(actor, "hello");
    // Claude Code answers a compaction that failed as done; only its update tells.
    hears(actor, compaction("in_progress")).await;
    hears(actor, compaction("failed")).await;
    answered(actor, &done_tx).await;
    assert!(actor.turn.is_some() && !actor.compacts_unasked(), "the message's turn, not another try");
    assert_eq!(actor.conversation(SID).compactions, 0);
    assert_eq!(compaction_notices(actor), [] as [Value; 0]);
    assert_eq!(background(actor), 1);
    let sent = actor.hub.analytics.take_events();
    let of = |name: &str| sent.iter().find(|e| e["event"] == name).expect(name)["properties"].clone();
    assert_eq!(of("rebase")["outcome"], "failed");
    assert_eq!(of("context_compaction_failed")["reason"], "failed");
}

#[tokio::test]
async fn one_its_agent_answers_without_a_word_of_it_is_still_codyncs_own() {
    let mut fixture = chat("unreported").await;
    let (done_tx, _done_rx) = mpsc::unbounded_channel();
    let actor = &mut fixture.actor;
    assert!(actor.check_rebase(RebaseCause::IdleTick).await);
    // Neither a `compaction_update` nor a smaller context: only the answer tells that the command ran.
    answered(actor, &done_tx).await;
    let c = actor.conversation(SID);
    assert_eq!((c.compactions, c.host_compactions.len()), (1, 1), "one of the day's three");
    let notices = compaction_notices(actor);
    assert_eq!((notices.len(), &notices[0]["byHost"]), (1, &json!(true)));
    let sent = actor.hub.analytics.take_events();
    let of = |name: &str| sent.iter().find(|e| e["event"] == name).map(|e| &e["properties"]);
    assert_eq!(of("context_compacted"), None, "not the agent's");
    assert_eq!(of("context_compaction_failed").map(|p| &p["reason"]), Some(&json!("unconfirmed")));
    assert_eq!(of("rebase").map(|p| &p["outcome"]), Some(&json!("done")));
}

#[tokio::test]
async fn stop_ends_one_and_leaves_the_agent_with_its_work() {
    let mut fixture = chat("stopped").await;
    let (done_tx, _done_rx) = mpsc::unbounded_channel();
    let actor = &mut fixture.actor;
    assert!(actor.check_rebase(RebaseCause::IdleTick).await);
    let answers = unanswered(actor);
    actor.stop().await;
    let running = actor.in_place.as_ref().expect("until the agent lets it go");
    assert!(running.stopped && running.until <= Instant::now() + CANCEL_GRACE);
    answers.send(Ok(json!({"stopReason": "end_turn"}))).expect("waited for");
    answered(actor, &done_tx).await;
    assert!(actor.in_place.is_none() && actor.conn.is_some());
    assert_eq!((background(actor), actor.conversation(SID).compactions), (1, 0));
    assert_eq!(events(actor, "context_compaction_failed")[0]["reason"], "cancelled");
}

#[tokio::test]
async fn one_never_answered_is_given_up_on_without_stopping_the_agent() {
    let mut fixture = chat("never-answered").await;
    let actor = &mut fixture.actor;
    assert!(actor.check_rebase(RebaseCause::IdleTick).await);
    let _never = unanswered(actor);
    actor.tend_in_place();
    let running = actor.in_place.as_mut().expect("still waited for");
    running.until = Instant::now();
    actor.tend_in_place();
    assert!(actor.in_place.is_none() && actor.conn.is_some());
    assert_eq!((background(actor), actor.hub.runtime(&actor.cfg.id).status), (1, BotStatus::Idle));
}

#[tokio::test]
async fn work_that_goes_with_its_agent_meanwhile_is_told_as_lost() {
    let mut fixture = chat("lost").await;
    let actor = &mut fixture.actor;
    starts(actor, "tests", "shell").await;
    assert!(actor.check_rebase(RebaseCause::IdleTick).await);
    let _never = unanswered(actor);
    actor.kill_agent().await;
    assert!(actor.in_place.is_none() && background(actor) == 0);
    let sent = actor.hub.analytics.take_events();
    let rebase = sent.iter().find(|e| e["event"] == "rebase").expect("told");
    let told = |key: &str| rebase["properties"][key].clone();
    assert_eq!((told("outcome"), told("jobs"), told("jobs_lost")), (json!("failed"), json!(2), json!(2)));
    let lost = |e: &&Value| e["event"] == "thread_background" && e["properties"]["outcome"] == "lost";
    let lost: Vec<_> = sent.iter().filter(lost).map(|e| e["properties"]["kind"].clone()).collect();
    assert_eq!(lost, [json!("workflow"), json!("shell")]);
}

#[tokio::test]
async fn an_agent_with_no_compact_command_is_left_alone() {
    let mut fixture = Box::pin(rested("no-command")).await;
    let actor = &mut fixture.actor;
    a_rebase_can_come(actor);
    starts(actor, "review", "workflow").await;
    left(actor, 150_000, 56);
    quiet(actor);
    assert!(actor.compact_command().is_none());
    assert!(!actor.check_rebase(RebaseCause::IdleTick).await);
    assert!(actor.in_place.is_none() && actor.queue.is_empty() && actor.conn.is_some());
}

#[tokio::test]
async fn a_chat_isnt_started_over_while_work_that_answers_in_it_runs() {
    let mut fixture = chat("not-started-over").await;
    let actor = &mut fixture.actor;
    // Two hours: its cache is surely gone, which starts a large chat over.
    actor.cfg.compaction = codync_mem::compaction::Threshold::Early;
    crate::agent::bot::fallback::set_context_window(&actor.hub.store, &actor.cfg, 1_000_000);
    left(actor, 150_000, 120);
    actor.tend_idle();
    let waiting = |actor: &Actor| crate::chat::handoff::pending(&actor.hub.store, &actor.cfg.id).is_some();
    assert!(!waiting(actor));
    actor.hub.set_runtime(&actor.cfg.id, |r| r.background.clear());
    actor.tend_idle();
    assert!(waiting(actor), "with nothing left to answer");
}
