use super::*;
use crate::agent::bot::Handover;
use crate::remote::identity::Identity;
use crate::store::{EntryKind, Lane, Store};
use tokio::sync::mpsc::UnboundedReceiver;

fn hub(dir: &std::path::Path) -> Arc<Hub> {
    let store = Store::open(std::path::Path::new(":memory:")).expect("store");
    for (id, manage) in [("lead", true), ("dev", false)] {
        let cfg: BotConfig = serde_json::from_value(json!({"id": id, "name": id, "backend": "claude",
            "cwd": dir.to_string_lossy(), "manageTeam": manage, "connectors": [], "skills": [], "mode": "default"}))
        .expect("a bot");
        store.save_bot(&cfg).expect("saved");
    }
    let hub = Hub::new(store, "actions-test".into(), Identity::load_or_create(dir).expect("identity"), "t".into(), 0);
    hub.start().expect("started");
    hub
}

fn temp() -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("codync-actions-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).expect("a folder");
    dir
}

/// `lead` asks to rename `dev` (its mode asks, so a card shows) in a call keyed `call`.
fn rename(hub: &Arc<Hub>, call: &str, to: &str) -> tokio::task::JoinHandle<Result<Value>> {
    let (hub, call, args) = (hub.clone(), call.to_owned(), json!({"botId": "dev", "name": to}));
    tokio::spawn(async move {
        Box::pin(with_call(Some(call), crate::chat::manage::call(&hub, "lead", "update_bot", &args))).await
    })
}

/// Plays `lead`'s actor: posts the next action card it is asked for, as `Actor::show_action` does.
async fn post_card(hub: &Hub, actor: &mut UnboundedReceiver<Cmd>) -> Entry {
    loop {
        let cmd = tokio::time::timeout(Duration::from_secs(10), actor.recv()).await.expect("a command").expect("open");
        if let Cmd::ShowAction { title, detail, action, reply, .. } = cmd {
            let data = json!({"title": title, "detail": detail, "action": action, "status": "pending",
                "options": [{"optionId": "allow", "kind": "allow_once"}, {"optionId": "deny", "kind": "reject_once"}]});
            let card = hub.add_entry(&Lane::main("lead"), EntryKind::Permission, 1, &data).expect("posted");
            link_card(hub, &action, &card.id).expect("noted");
            reply.answer(|| Ok(card.id.clone()));
            return card;
        }
    }
}

fn row_of(hub: &Hub, card: &Entry) -> ActionRow {
    hub.store.action(card.data["action"].as_str().expect("an action")).expect("read").expect("a row")
}

fn name_of(hub: &Hub, bot: &str) -> String {
    hub.store.bot(bot).expect("read").expect("a bot").config.name
}

#[tokio::test]
async fn an_allowed_change_runs_once_and_a_call_asked_again_reads_what_it_did() {
    let hub = hub(&temp());
    let mut actor = hub.attach_bot_for_test("lead");
    let call = rename(&hub, "k1", "Dev Two");
    let card = post_card(&hub, &mut actor).await;
    assert_eq!(row_of(&hub, &card).state, ActionState::Pending);

    press(&hub, &card, Some("allow")).expect("pressed");
    let done = call.await.expect("joined").expect("renamed");
    assert_eq!(done["bot"]["name"], "Dev Two");
    assert_eq!(hub.store.entry(&card.id).expect("card").data["status"], "answered");
    // A second press (another device) changes nothing.
    press(&hub, &card, Some("deny")).expect("pressed again");
    assert_eq!(row_of(&hub, &card).state, ActionState::Done);

    // The same call asked again (its bridge, after a restart) reads the result: no second card, nothing done twice.
    let again = rename(&hub, "k1", "Dev Two").await.expect("joined").expect("the same answer");
    assert_eq!(again, done);
    while let Ok(cmd) = actor.try_recv() {
        assert!(!matches!(cmd, Cmd::ShowAction { .. }), "no second card");
    }
    let read = await_call(&hub, "lead", "k1").await.expect("read");
    assert_eq!(read, done);
    assert!(await_call(&hub, "dev", "k1").await.is_err(), "only the row's own bot reads it");
}

#[tokio::test]
async fn a_denied_change_changes_nothing() {
    let hub = hub(&temp());
    let mut actor = hub.attach_bot_for_test("lead");
    let call = rename(&hub, "k2", "Nope");
    let card = post_card(&hub, &mut actor).await;
    press(&hub, &card, Some("deny")).expect("pressed");
    let refused = call.await.expect("joined").expect_err("denied").to_string();
    assert!(refused.contains("didn't allow"), "{refused}");
    assert_eq!(name_of(&hub, "dev"), "dev");
}

#[tokio::test]
async fn a_card_whose_agent_went_with_the_last_host_expires_at_start_and_says_why() {
    let hub = hub(&temp());
    let mut actor = hub.attach_bot_for_test("lead");
    let call = rename(&hub, "k3", "Later");
    let card = post_card(&hub, &mut actor).await;
    // No kept agent is recorded for `lead`: its call ended with the host.
    restore(&hub).run(&hub);
    let refused = call.await.expect("joined").expect_err("expired").to_string();
    assert!(refused.contains("restarted"), "{refused}");
    assert_eq!(hub.store.entry(&card.id).expect("card").data["status"], "expired");
    // A press on the old card changes nothing.
    press(&hub, &hub.store.entry(&card.id).expect("card"), Some("allow")).expect("pressed");
    assert_eq!(name_of(&hub, "dev"), "dev");
}

#[tokio::test]
async fn a_turn_that_ends_takes_its_pending_cards_with_it() {
    let hub = hub(&temp());
    let mut actor = hub.attach_bot_for_test("lead");
    let call = rename(&hub, "k4", "Later");
    let card = post_card(&hub, &mut actor).await;
    turn_ended(&hub, "lead", false);
    let refused = call.await.expect("joined").expect_err("expired").to_string();
    assert!(refused.contains("turn ended"), "{refused}");
    assert_eq!(row_of(&hub, &card).state, ActionState::Expired);
}

/// Moves `card`'s action as a host that stopped there left it.
fn left_at(hub: &Hub, card: &Entry, to: ActionState) {
    let id = card.data["action"].as_str().expect("an action");
    let moved = hub.store.move_action(&Move { id, from: ActionState::Pending, to, result: None, card: None });
    assert!(moved.expect("moved").0);
}

#[tokio::test]
async fn an_action_approved_before_a_crash_runs_once_on_the_next_host() {
    let hub = hub(&temp());
    let mut actor = hub.attach_bot_for_test("lead");
    let _call = rename(&hub, "k5", "After");
    let card = post_card(&hub, &mut actor).await;
    left_at(&hub, &card, ActionState::Approved);
    restore(&hub).run(&hub);
    let done = await_call(&hub, "lead", "k5").await.expect("ran");
    assert_eq!(done["bot"]["name"], "After");
    restore(&hub).run(&hub);
    assert_eq!(row_of(&hub, &card).state, ActionState::Done, "ran once");
}

#[tokio::test]
async fn an_action_cut_off_while_it_ran_fails_and_says_to_check_rather_than_running_again() {
    let hub = hub(&temp());
    let mut actor = hub.attach_bot_for_test("lead");
    let _call = rename(&hub, "k6", "Twice");
    let card = post_card(&hub, &mut actor).await;
    left_at(&hub, &card, ActionState::Executing);
    restore(&hub).run(&hub);
    let refused = await_call(&hub, "lead", "k6").await.expect_err("failed").to_string();
    assert!(refused.contains("check before retrying"), "{refused}");
    assert_eq!(name_of(&hub, "dev"), "dev", "not run again");
    // Nobody waits on it any more: the chat says so.
    let history = hub.store.history("lead", i64::MAX, 20).expect("history");
    assert!(history.iter().any(|e| e.data["text"].as_str().is_some_and(|t| t.contains("check before retrying"))));
}

#[tokio::test]
async fn an_approval_whose_bot_changed_since_its_card_fails_saying_what_changed() {
    let hub = hub(&temp());
    let mut actor = hub.attach_bot_for_test("lead");
    let call = rename(&hub, "k7", "Mine");
    let card = post_card(&hub, &mut actor).await;
    hub.update_bot(&json!({"id": "dev", "name": "Theirs"})).expect("renamed meanwhile");
    press(&hub, &card, Some("allow")).expect("pressed");
    let refused = call.await.expect("joined").expect_err("stale").to_string();
    assert!(refused.contains("changed dev") && refused.contains("wasn't made"), "{refused}");
    assert_eq!(name_of(&hub, "dev"), "Theirs");
}

#[tokio::test]
async fn an_action_whose_level_cant_be_read_never_runs() {
    let hub = hub(&temp());
    let mut actor = hub.attach_bot_for_test("lead");
    let _call = rename(&hub, "k8", "Unread");
    let card = post_card(&hub, &mut actor).await;
    let mut row = row_of(&hub, &card);
    // A copy of it under a level this host can't read, approved as a crash left it.
    row.id = "unreadable".into();
    row.call = Some("k9".into());
    row.access = "elevated".into();
    row.state = ActionState::Approved;
    hub.store.insert_action(&row).expect("inserted");
    restore(&hub).run(&hub);
    let refused = await_call(&hub, "lead", "k9").await.expect_err("refused").to_string();
    assert!(refused.contains("couldn't be read"), "{refused}");
    assert_eq!(name_of(&hub, "dev"), "dev");
}

#[test]
fn a_level_that_cant_be_read_or_denies_never_lets_a_press_go_ahead() {
    assert!(readable("allow") && readable("auto") && readable("ask"));
    assert!(!readable("deny"));
    assert!(!readable(""));
    assert!(!readable("free"));
}

#[tokio::test]
async fn closing_the_last_hosts_cards_at_start_leaves_actions_cards_to_their_rows() {
    let hub = hub(&temp());
    let mut actor = hub.attach_bot_for_test("lead");
    let _call = rename(&hub, "k10", "Kept");
    let card = post_card(&hub, &mut actor).await;
    hub.store.expire_pending().expect("closed");
    assert_eq!(hub.store.entry(&card.id).expect("card").data["status"], "pending");
}

#[tokio::test]
async fn a_call_that_stops_waiting_takes_its_card_with_it() {
    let hub = hub(&temp());
    let mut actor = hub.attach_bot_for_test("lead");
    let call = rename(&hub, "k11", "Gone");
    let card = post_card(&hub, &mut actor).await;
    // The agent cancelled the call: its MCP server dropped it.
    call.abort();
    let _ = call.await;
    assert_eq!(row_of(&hub, &card).state, ActionState::Expired);
    assert_eq!(hub.store.entry(&card.id).expect("card").data["status"], "expired");
}

/// Takes `lead`'s next action command and posts its card without linking it, as `Actor::show_action` does first; its
/// reply still to answer.
async fn post_unlinked(hub: &Hub, actor: &mut UnboundedReceiver<Cmd>) -> (String, Entry, Handover<String>) {
    loop {
        let cmd = tokio::time::timeout(Duration::from_secs(10), actor.recv()).await.expect("a command").expect("open");
        if let Cmd::ShowAction { action, reply, .. } = cmd {
            let data = json!({"action": action, "status": "pending"});
            let card = hub.add_entry(&Lane::main("lead"), EntryKind::Permission, 1, &data).expect("posted");
            return (action, card, reply);
        }
    }
}

#[tokio::test]
async fn a_call_dropped_while_its_card_goes_up_leaves_no_card_waiting() {
    let hub = hub(&temp());
    let mut actor = hub.attach_bot_for_test("lead");
    let call = rename(&hub, "k12", "Late");
    let (action, card, _reply) = post_unlinked(&hub, &mut actor).await;
    call.abort();
    let _ = call.await;
    assert_eq!(hub.store.action(&action).expect("read").expect("a row").state, ActionState::Expired);
    assert!(link_card(&hub, &action, &card.id).is_err(), "an ended action takes no card");
    assert_eq!(hub.store.entry(&card.id).expect("card").data["status"], "expired");
}

/// The user answers a card the moment it shows, before its actor has linked it to the action: the answer counts, the
/// caller hears what came of it, and the actor hears that its card no longer waits.
#[tokio::test]
async fn a_card_pressed_before_it_is_linked_is_answered_all_the_same() {
    let hub = hub(&temp());
    let mut actor = hub.attach_bot_for_test("lead");
    for (call, option, name) in [("k15", "allow", "Quick"), ("k16", "deny", "Never")] {
        let asked = rename(&hub, call, name);
        let (action, card, reply) = post_unlinked(&hub, &mut actor).await;
        press(&hub, &card, Some(option)).expect("pressed");
        link_card(&hub, &action, &card.id).expect("the pressed card is its action's");
        reply.answer(|| Ok(card.id.clone()));
        let answer = asked.await.expect("joined");
        if option == "allow" {
            assert_eq!(answer.expect("renamed")["bot"]["name"], name);
        } else {
            assert_eq!(answer.expect_err("denied").to_string(), DENIED);
        }
        assert_eq!(hub.store.entry(&card.id).expect("card").data["status"], "answered");
        let settled = std::iter::from_fn(|| actor.try_recv().ok())
            .any(|cmd| matches!(cmd, Cmd::CardSettled { entry_id } if entry_id == card.id));
        assert!(settled, "{option}: the actor goes on");
    }
    assert_eq!(name_of(&hub, "dev"), "Quick");
}

#[tokio::test]
async fn an_expiry_that_read_its_row_before_the_card_was_linked_still_closes_the_card() {
    let hub = hub(&temp());
    let mut actor = hub.attach_bot_for_test("lead");
    let _call = rename(&hub, "k13", "Raced");
    let (action, card, _reply) = post_unlinked(&hub, &mut actor).await;
    let read_before = hub.store.action(&action).expect("read").expect("a row");
    link_card(&hub, &action, &card.id).expect("linked");
    expire(&hub, &read_before, "cancelled", CANCELLED);
    assert_eq!(hub.store.entry(&card.id).expect("card").data["status"], "expired");
}

/// A host killed after posting a card but before linking it to its action: the next host's start closes that card
/// with its action, rather than leaving it waiting on nothing.
#[tokio::test]
async fn a_card_posted_but_not_linked_before_a_crash_closes_at_start() {
    let hub = hub(&temp());
    let mut actor = hub.attach_bot_for_test("lead");
    let _call = rename(&hub, "k14", "Killed");
    let (action, card, _reply) = post_unlinked(&hub, &mut actor).await;
    restore(&hub).run(&hub);
    assert_eq!(hub.store.action(&action).expect("read").expect("a row").state, ActionState::Expired);
    assert_eq!(hub.store.entry(&card.id).expect("card").data["status"], "expired");
}

/// A host killed between an action's end and closing the card linked after that end's row was read: the next start
/// closes the card, however the action ended, though the row already names it.
#[tokio::test]
async fn a_linked_card_still_open_on_an_ended_action_closes_at_start() {
    let hub = hub(&temp());
    let mut actor = hub.attach_bot_for_test("lead");
    for (call, to) in [("k17", ActionState::Expired), ("k18", ActionState::Denied)] {
        let _call = rename(&hub, call, "Killed");
        let (action, card, _reply) = post_unlinked(&hub, &mut actor).await;
        link_card(&hub, &action, &card.id).expect("linked");
        let end = Move { id: &action, from: ActionState::Pending, to, result: None, card: None };
        assert!(hub.move_action(&end).expect("ended"));
        restore(&hub).run(&hub);
        assert_eq!(hub.store.entry(&card.id).expect("card").data["status"], "expired", "{to:?}");
    }
}
