//! A turn's start against an agent that holds it up (`tests/fixtures/switch_asking_agent.py`), and what the next host
//! does with one this host was killed in.

use super::super::inflight::{resumable, running_row};
use super::super::queue::turbo_tests::{fixture_dir, lists_compact, wait_for_calls};
use super::super::rebase::Rebase;
use super::super::test_support::{TurboFixture, turbo_cfg, turbo_test_actor};
use super::super::{HostTurn, Queued};
use super::*;
use crate::analytics::RebaseCause;
use crate::chat::calls::context::tests::hub;
use crate::hub::Hub;
use crate::store::{BotConfig, Entry, EntryKind, now_ms};
use codync_agent::acp::{Failure, FailureKind};
use codync_network::Access;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Bot `id` on model `big`, whose agent works in `dir` and opens a conversation on `small`: the switch is what it holds
/// up. `thread_of`: a thread of that bot's.
async fn bot(hub: Arc<Hub>, id: &str, dir: &Path, thread_of: Option<&str>) -> TurboFixture {
    crate::agent::init_runtime();
    let agent = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/switch_asking_agent.py");
    let cfg = BotConfig {
        backend: "custom".into(),
        command: Some(codync_agent::shell::python(&agent)),
        mode: None,
        model: Some("big".into()),
        ..turbo_cfg(id, dir, thread_of, false)
    };
    let fixture = turbo_test_actor(hub, cfg, dir, Access::Allow, None).await;
    fixture.actor.hub.store.save_bot(&fixture.actor.cfg).expect("saved");
    fixture
}

/// That bot on a host of its own, its agent as the files `does` say, and the agent's folder.
async fn whose_agent(id: &str, does: &[&str]) -> (TurboFixture, PathBuf) {
    let dir = fixture_dir(id);
    for how in does {
        std::fs::write(dir.join(how), "").expect("say what the agent does");
    }
    (bot(hub(), id, &dir, None).await, dir)
}

async fn requests(dir: &Path, method: &str) -> Vec<Value> {
    wait_for_calls(&dir.join("requests.jsonl"), method, 1, "the scripted agent").await
}

/// Until the agent has the switch, which it holds up.
async fn held_up(dir: &Path) {
    requests(dir, "session/set_config_option").await;
}

/// The words of the first prompt the agent gets.
async fn heard(dir: &Path) -> String {
    requests(dir, "session/prompt").await[0]["params"]["prompt"][0]["text"].as_str().expect("words").to_owned()
}

fn cards(hub: &Hub, bot: &str) -> Vec<Entry> {
    let entries = hub.store.history(bot, i64::MAX, 100).expect("the chat reads");
    entries.into_iter().filter(|entry| entry.kind == EntryKind::Permission.as_str()).collect()
}

/// The card the agent waits on.
async fn card(hub: &Hub, bot: &str) -> Entry {
    let up = async {
        loop {
            if let Some(card) = cards(hub, bot).pop() {
                return card;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(20), up).await.expect("the agent's question is a card")
}

/// Gives the bot a conversation, which its agent in `dir` has on `big`.
fn with_a_past(actor: &mut Actor, dir: &Path) {
    std::fs::write(dir.join("sessions.json"), r#"{"s1": {"model": "big", "heard": ["one"]}}"#).expect("a past");
    actor.session_id = Some("s1".into());
}

/// Presses Stop once the agent holds the start up.
async fn stop_once_held_up(commands: &mpsc::UnboundedSender<Cmd>, dir: &Path) {
    held_up(dir).await;
    commands.send(Cmd::Stop { seen: i64::MAX }).expect("the actor is there");
}

/// The actor goes on after a start a Stop cut short.
async fn hears_the_stop(actor: &mut Actor, done_tx: &mpsc::UnboundedSender<Done>) {
    let stop = actor.inbox.recv().await.expect("the Stop kept its place");
    Box::pin(actor.on_cmd(stop, done_tx)).await;
    Box::pin(actor.end_cut_start(done_tx)).await;
}

/// Starts a turn of the bot's chat that says `text`, with `meanwhile` beside it.
async fn start<T>(actor: &mut Actor, text: &str, meanwhile: impl Future<Output = T>) -> (Result<()>, T) {
    let (done_tx, _done_rx) = mpsc::unbounded_channel();
    let lane = actor.lane.clone();
    tokio::join!(Box::pin(actor.start_turn(lane, &[], text, false, &done_tx)), meanwhile)
}

/// Runs `starts` until its agent holds it up, then drops it, as a crash of the host does.
async fn killed_in(starts: impl Future<Output = ()>, dir: &Path) {
    tokio::select! {
        () = starts => panic!("the agent holds it up"),
        () = held_up(dir) => {}
    }
    std::fs::remove_file(dir.join("silent")).expect("the agent answers from now on");
}

/// #1844: it held its bot for days.
#[tokio::test]
async fn an_agent_that_never_answers_has_three_minutes() {
    let (mut fixture, dir) = whose_agent("never-answers", &["silent"]).await;
    let asked = async {
        held_up(&dir).await;
        tokio::time::pause();
        tokio::time::Instant::now()
    };
    let (started, asked) = start(&mut fixture.actor, "go", asked).await;
    let waited = asked.elapsed();
    tokio::time::resume();
    let error = started.expect_err("it never answered");
    assert_eq!(error.downcast_ref::<Failure>().map(|failure| failure.kind), Some(FailureKind::Timeout), "{error:#}");
    assert!((150..300).contains(&waited.as_secs()), "after {waited:?}");
    assert!(fixture.actor.conn.is_none(), "it might still open the conversation");
}

#[tokio::test]
async fn a_card_waits_as_long_as_the_user_takes_and_the_agent_has_its_time_again() {
    let (mut fixture, dir) = whose_agent("patient-card", &["asks"]).await;
    let (hub, commands) = (fixture.actor.hub.clone(), fixture.commands.clone());
    let allowed = async {
        let card = card(&hub, "patient-card").await;
        tokio::time::pause();
        tokio::time::advance(Duration::from_hours(5)).await;
        tokio::time::resume();
        let press = Cmd::Permission { entry_id: card.id, option_id: Some("allow_once".into()) };
        commands.send(press).expect("the actor is there");
        card.data
    };
    let (started, card) = start(&mut fixture.actor, "go", allowed).await;
    started.expect("the turn starts");
    assert_eq!(card["title"], "Large context switch: big");
    assert_eq!(card["detail"], "The next message re-reads the whole conversation.");
    assert!(heard(&dir).await.contains("go"));
}

#[tokio::test]
async fn a_start_ends_with_its_turns_time_and_its_card_with_it() {
    let (mut fixture, _dir) = whose_agent("out-of-time", &["asks"]).await;
    fixture.actor.routine_deadline = Some(Instant::now() + Duration::from_mins(10));
    let hub = fixture.actor.hub.clone();
    let asked = async {
        let card = card(&hub, "out-of-time").await;
        tokio::time::pause();
        card
    };
    let (started, card) = start(&mut fixture.actor, "go", asked).await;
    tokio::time::resume();
    assert!(started.expect_err("its time ran out").is::<SetupTimedOut>());
    assert_eq!(hub.store.entry(&card.id).expect("the card").data["status"], "expired", "nobody waits for its answer");
    assert!(fixture.actor.conn.is_none());
}

/// An agent that can open its conversations again stops with the start, so what held it up is gone. One that can't would
/// lose them all: it goes on.
#[tokio::test]
async fn a_stopped_start_ends_once_the_stop_was_heard() {
    for (id, does, runs) in [("reopens", &["silent"][..], false), ("forgets", &["silent", "forgets"], true)] {
        let (mut fixture, dir) = whose_agent(id, does).await;
        fixture.actor.restart_before_turn = true;
        let commands = fixture.commands.clone();
        let (started, ()) = start(&mut fixture.actor, "go", stop_once_held_up(&commands, &dir)).await;
        started.expect("cut short, not failed");
        let actor = &mut fixture.actor;
        assert_eq!(actor.conn.is_some(), runs, "{id}");
        assert!(actor.restart_before_turn, "{id}: it is still owed that");

        let (done_tx, _done_rx) = mpsc::unbounded_channel();
        actor.end_cut_start(&done_tx).await;
        assert!(actor.turn.is_some(), "{id}: the Stop says why it ends");
        hears_the_stop(actor, &done_tx).await;
        assert!(actor.turn.is_none(), "{id}");
        fixture.release_search_path();
    }
}

#[tokio::test]
async fn a_start_ends_for_what_ends_a_running_turn_and_the_rest_waits() {
    let (mut fixture, _dir) = whose_agent("what-ends-it", &[]).await;
    let actor = &mut fixture.actor;
    let typed = actor.hub.add_entry(&actor.lane, EntryKind::User, 1, &json!({"text": "hi"})).expect("typed").id;
    let rewind =
        |to: &str| Cmd::Rewind { entry_id: to.into(), folder: false, reply: tokio::sync::oneshot::channel().0 };
    let step = |id: &str| Cmd::WorkflowStop { step_id: id.into() };

    let ends = actor.ends_start();
    for cmd in [Cmd::Stop { seen: 1 }, Cmd::CancelGroup, Cmd::NewSession, Cmd::Shutdown, rewind(&typed)] {
        assert!(ends(&cmd));
    }
    for cmd in [rewind("gone"), step("mine"), Cmd::Unqueue { entry_id: typed.clone() }, Cmd::ApplyMode] {
        assert!(!ends(&cmd));
    }
    actor.active_workflow = Some("mine".into());
    let ends = actor.ends_start();
    assert!(ends(&step("mine")) && !ends(&step("another")));
    assert!(!ends(&rewind(&typed)), "it waits for a step's turn");
}

#[tokio::test]
async fn what_an_agent_says_in_a_turn_of_its_own_while_one_starts_shows_there() {
    let (mut fixture, _dir) = whose_agent("reports-early", &["reports"]).await;
    let (started, ()) = start(&mut fixture.actor, "go", async {}).await;
    started.expect("the turn starts");
    fixture.actor.close_seg();
    let entries = fixture.actor.hub.store.history("reports-early", i64::MAX, 100).expect("the chat reads");
    let said: Vec<_> = entries.iter().filter_map(|entry| entry.data["text"].as_str()).collect();
    assert!(said.contains(&"The walnuts are in."), "{said:?}");
}

#[tokio::test]
async fn what_an_agent_asks_of_a_conversations_past_is_no_card() {
    let (mut fixture, dir) = whose_agent("its-past", &["replays"]).await;
    with_a_past(&mut fixture.actor, &dir);
    let (started, ()) = start(&mut fixture.actor, "go", async {}).await;
    started.expect("the turn starts");
    assert_eq!(requests(&dir, "replayed").await[0]["params"], json!({"allowed": false}));
    assert!(cards(&fixture.actor.hub, "its-past").is_empty());
}

/// The command that compacts goes to the agent bare. The message after one that was stopped as it started doesn't.
#[tokio::test]
async fn a_message_after_a_stopped_compaction_comes_with_what_it_carries() {
    let (mut fixture, dir) = whose_agent("stopped-compaction", &["silent"]).await;
    let commands = fixture.commands.clone();
    let actor = &mut fixture.actor;
    with_a_past(actor, &dir);
    lists_compact(actor);
    let (done_tx, _done_rx) = mpsc::unbounded_channel();
    let rebase = Rebase::new(RebaseCause::IdleTick, codync_mem::compaction::Cache::Cold);
    tokio::join!(Box::pin(actor.start_rebase(rebase, &done_tx)), stop_once_held_up(&commands, &dir));
    hears_the_stop(actor, &done_tx).await;
    assert!(actor.compacting.is_none() && actor.turn.is_none());

    std::fs::remove_file(dir.join("silent")).expect("the agent answers from now on");
    actor.handoff = Some("We were in the orchard.".into());
    let (started, ()) = start(actor, "count the walnuts", async {}).await;
    started.expect("the turn starts");
    let heard = heard(&dir).await;
    assert!(heard.contains("count the walnuts") && heard.contains("We were in the orchard."), "{heard}");
}

/// It waits as a queued message does, which has no age either.
#[tokio::test]
async fn a_message_no_agent_heard_goes_out_again_with_what_it_carried_however_long_the_host_was_off() {
    let (mut fixture, dir) = whose_agent("unheard", &["silent"]).await;
    let (hub, lane) = (fixture.actor.hub.clone(), fixture.actor.lane.clone());
    let text = "count the walnuts";
    let typed = hub.add_entry(&lane, EntryKind::User, 1, &json!({"text": text})).expect("typed").id;
    let (done_tx, _done_rx) = mpsc::unbounded_channel();
    fixture.actor.handoff = Some("We were in the orchard.".into());
    fixture.actor.queue.push_back(Queued::User { lane: lane.clone(), entry_id: typed, text: text.into() });
    killed_in(Box::pin(fixture.actor.next_in_queue(&done_tx)), &dir).await;
    drop(fixture);

    let long_ago = || {
        let began = running_row("unheard", now_ms() - 24 * 3_600_000);
        hub.store.update_entries_kv(&[], &[], &[], &[began]).expect("saved");
    };
    long_ago();
    assert!(resumable(&hub.store, "unheard"));
    let mut next = bot(hub.clone(), "unheard", &dir, None).await;
    Box::pin(next.actor.resume_interrupted(lane, &done_tx)).await;
    let heard = heard(&dir).await;
    assert!(heard.contains(text) && heard.contains("We were in the orchard."), "{heard}");
    long_ago();
    assert!(!resumable(&hub.store, "unheard"), "an agent has it now: going on a day later is rarely wanted");
}

#[tokio::test]
async fn a_follow_up_no_agent_heard_starts_again_as_the_follow_up() {
    let (mut fixture, dir) = whose_agent("follow-up", &["silent"]).await;
    let (hub, lane) = (fixture.actor.hub.clone(), fixture.actor.lane.clone());
    fixture.actor.host_turn = Some(HostTurn::FollowUp);
    hub.routines.resume_follow_up("follow-up", 2);
    killed_in(async { drop(start(&mut fixture.actor, "look at the walnuts", async {}).await) }, &dir).await;
    drop(fixture);
    // What only the process that is gone knew.
    hub.routines.end_follow_up("follow-up");

    let mut next = bot(hub.clone(), "follow-up", &dir, None).await;
    let (done_tx, _done_rx) = mpsc::unbounded_channel();
    Box::pin(next.actor.resume_interrupted(lane, &done_tx)).await;
    let heard = heard(&dir).await;
    assert!(heard.contains("look at the walnuts") && !heard.contains("restart"), "{heard}");
    assert!(next.actor.host_turn == Some(HostTurn::FollowUp));
    assert_eq!(hub.routines.follow_up_chain("follow-up"), Some(2));
}

/// The note on its worktree is given once, as its task begins, and the next host starts after that.
#[tokio::test]
async fn a_thread_whose_start_was_cut_off_still_hears_where_it_works_once() {
    let owner = "walnut-owner";
    let worktree = crate::service::data_dir().join("worktrees").join(owner).join(uuid::Uuid::new_v4().to_string());
    std::fs::create_dir_all(worktree.join(".git")).expect("a worktree of Codync's");
    std::fs::write(worktree.join("silent"), "").expect("say what the agent does");
    let hub = hub();
    let mut fixture = bot(hub.clone(), "walnut-thread", &fixture_dir("walnut-thread"), Some(owner)).await;
    let task = json!({"id": "t1", "title": "Walnuts", "brief": "count them", "status": "working", "order": 0,
        "createdAt": 0, "startedAt": 1, "thread": "walnut-thread", "place": "worktree",
        "worktree": {"branch": "codync/walnuts", "path": worktree, "cwd": worktree, "base": "abc"}});
    hub.store.kv_set(&format!("work.{owner}"), &json!([task]).to_string()).expect("saved");
    let lane = fixture.actor.lane.clone();
    killed_in(async { drop(start(&mut fixture.actor, "count the walnuts", async {}).await) }, &worktree).await;
    drop(fixture);

    let mut next = bot(hub, "walnut-thread", &worktree, Some(owner)).await;
    let (done_tx, _done_rx) = mpsc::unbounded_channel();
    Box::pin(next.actor.resume_interrupted(lane, &done_tx)).await;
    let heard = heard(&worktree).await;
    assert!(heard.contains("count the walnuts"), "{heard}");
    assert_eq!(heard.matches("codync/walnuts").count(), 1, "{heard}");
}
