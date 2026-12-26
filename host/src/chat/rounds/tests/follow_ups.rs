//! What a side set itself to come back to on a page: whose turn it is there, and that it gets one turn, whenever a host
//! stops.

use super::*;
use crate::store::rounds::Running;

/// Two minutes from now, when what was set for one is due.
fn later() -> i64 {
    crate::store::now_ms() + 120_000
}

impl Talk {
    /// `side`'s running turn on `page`, a thread of Ada's or Ada herself, sets a follow-up: how far into its chain it is.
    fn sets_a_follow_up(&self, page: &str, side: &str) -> anyhow::Result<Value> {
        let args = json!({"minutes": 1, "note": "Check the build"});
        let set = self.hub.routines.follow_up(&self.hub, "a", &chats::id(page, side), &args)?;
        Ok(set["followUp"]["chain"].clone())
    }

    /// How many follow-ups of `bot`'s wait.
    fn waiting(&self, bot: &str) -> usize {
        self.hub.routines.list(bot)["followUps"].as_array().map_or(0, Vec::len)
    }
}

/// Ada and her thread each have a side of their page, and with Bo the thread has one alone: what a side sets is its own,
/// though both act as Ada.
#[tokio::test]
async fn a_follow_up_comes_back_to_the_side_that_set_it() {
    let talk = Talk::new();
    talk.has_thread("thread-t");
    for (id, asker, side) in [("q1", "a", "thread-t"), ("q2", "b", "thread-t"), ("q3", "thread-t", "a")] {
        let page = talk.asks(id, asker, side, &With::default()).page;
        let (who, turn) = talk.begins(&page);
        assert_eq!(who, side);
        talk.has_session(&page, side);
        assert_eq!(talk.sets_a_follow_up(&page, side).unwrap(), 0);
        talk.ends(side, &turn, Ok(Some("I'll look again in a minute.")), false);
        talk.hub.routines.send_due_follow_ups(&talk.hub, later()).unwrap();
        let due = talk.due(&page);
        assert!(due.len() == 1 && due[0].starts_with(&format!("{side} FollowUp")), "{due:?}");

        // And so does one it sets then, the second in a row.
        let (who, turn) = talk.begins(&page);
        assert!(who == side && turn.prompt.contains("Check the build"), "{who}: {}", turn.prompt);
        assert_eq!(talk.sets_a_follow_up(&page, side).unwrap(), 1);
        talk.ends(side, &turn, Ok(None), false);
        talk.hub.routines.send_due_follow_ups(&talk.hub, later()).unwrap();
        talk.runs(&page, Ok(Some("It builds.")));
        talk.reads(&page, asker);
        assert!(talk.settles(&page));
        assert_eq!(talk.waiting("a"), 0);
    }
}

/// The user's limit on rounds counts on over a follow-up on a page: its turn is as far into its chain as the one it was
/// set in, wherever the host stops.
#[tokio::test]
async fn a_follow_ups_turn_goes_on_in_the_chain_it_was_set_in() {
    let talk = Talk::new();
    let page = &talk.page;
    talk.asks("q", "a", "b", &With::default());
    let (side, turn) = talk.begins(page);
    talk.has_session(page, &side);
    let chat = chats::id(page, &side);
    talk.hub.team.start_turn(&chat, 5);
    let args = json!({"minutes": 1, "note": "Check the build"});
    talk.hub.routines.follow_up(&talk.hub, "b", &chat, &args).unwrap();
    talk.hub.team.end_turn(&chat);
    talk.ends(&side, &turn, Ok(Some("I'll look again in a minute.")), false);
    talk.hub.routines.send_due_follow_ups(&talk.hub, later()).unwrap();
    assert_eq!(talk.begins(page).1.asked.hops, 5);
    talk.restarts();
    assert_eq!(talk.begins(page).1.asked.hops, 5, "it was cut off");
}

/// It leaves its list once its agent has the turn it is for.
#[tokio::test]
async fn a_follow_up_gets_one_turn_wherever_a_host_stops() {
    let talk = Talk::new();
    let page = &talk.page;
    let due_again = || {
        talk.hub.routines.send_due_follow_ups(&talk.hub, later()).unwrap();
        talk.due(page)
    };
    let id = talk.hub.routines.due_for_test(&talk.hub, "b", Some(page), "Check the build");
    let turn_for = format!("b {:?}", Cause::FollowUp(id.clone()));
    assert_eq!(talk.due(page), [turn_for.as_str()]);

    // Before its turn came, and while its agent was still starting.
    talk.restarts();
    assert_eq!(due_again(), [turn_for.as_str()]);
    let (_, _, turn) = talk.takes_up(page);
    assert!(turn.prompt.contains("Check the build"), "{}", turn.prompt);
    assert_eq!((due_again().len(), talk.waiting("b")), (0, 1), "it is under way here");
    talk.restarts();
    assert_eq!(due_again(), [turn_for.as_str()]);

    // As its turn began: its round says so already, and its list has it still.
    talk.takes_up(page);
    let round = talk.round(page).n;
    let running = || Some(Running::of(Cause::FollowUp(id.clone()), None, 0));
    talk.hub
        .change_rounds(|c| c.side(page, round, "b", |_, state| (state.turns, state.turn) = (1, running())))
        .unwrap();
    talk.has_session(page, "b");
    talk.restarts();
    assert_eq!((due_again(), talk.waiting("b")), (vec![turn_for], 0), "the turn that was cut off, and no other");
    talk.runs(page, Ok(Some("It builds.")));
    assert!(due_again().is_empty() && talk.settles(page));
}

/// One whose turn couldn't start is cancelled, as where it was set says.
#[tokio::test]
async fn a_follow_up_whose_turn_couldnt_start_is_off_its_list_and_its_page_says_so() {
    let talk = Talk::new();
    let page = &talk.page;
    talk.hub.routines.due_for_test(&talk.hub, "b", Some(page), "Check the build");
    let (side, _, turn) = talk.takes_up(page);
    talk.ends(&side, &turn, Err("its agent isn't installed"), false);
    assert_eq!(talk.waiting("b"), 0);
    let said = talk.hub.store.history(page, i64::MAX, 20).unwrap();
    let cancelled = said.iter().filter(|e| e.data["text"] == "Follow-up cancelled: Check the build").count();
    assert_eq!(cancelled, 1, "{:?}", said.iter().map(|e| &e.data).collect::<Vec<_>>());
}

/// The user stopped the page while a turn there still winds down: it starts nothing that would open it again, and
/// changes no work under way and no routine.
#[tokio::test]
async fn a_turn_whose_page_was_stopped_sets_nothing_going() {
    let talk = Talk::new();
    let page = &talk.page;
    talk.asks("q", "b", "a", &With::default());
    let (side, turn) = talk.begins(page);
    talk.has_session(page, &side);
    let fork = chats::id(page, &side);
    stop(&talk.hub, page);
    let task = json!({"title": "Build", "brief": "Build it."});
    talk.works("a", "task", None, None);
    let steers = json!({"task": "task", "how": "stop"});
    let tells = json!({"task": "task", "text": "Go on."});
    let calls = |name, args| work::call(&talk.hub, &fork, name, args);
    let every_day = json!({
        "name": "Look", "instruction": "Look at the build.",
        "triggers": [{"type": "cron", "expression": "0 9 * * *", "timeZone": "UTC"}],
    });
    let saved = crate::routines::call(&talk.hub, "a", "a", "save_routine", &every_day).unwrap();
    let id = saved["routine"]["id"].as_str().expect("a saved routine has an id");
    let routine = |name, args| crate::routines::call(&talk.hub, "a", &fork, name, &args).map(drop);
    let refusals = [
        talk.sets_a_follow_up(page, &side).map(drop),
        calls("add_task", &task).await.map(drop),
        calls("steer_task", &steers).await.map(drop),
        calls("update_task", &tells).await.map(drop),
        routine("run_routine", json!({"id": id})),
        routine("save_routine", every_day.clone()),
        routine("set_routine_enabled", json!({"id": id, "enabled": false})),
        routine("delete_routine", json!({"id": id})),
        routine("routine_webhook", json!({"id": id, "rotate": true})),
        routine("save_progress", json!({"id": id, "content": "Done."})),
        routine("cancel_follow_up", json!({"id": "any"})),
    ];
    for refused in refusals {
        let why = refused.expect_err("the page is stopped").to_string();
        assert!(why.contains("the user stopped this conversation"), "{why}");
    }
    routine("list_routines", json!({})).expect("it may still read");
    routine("read_progress", json!({"id": id})).expect("it may still read");
    assert_eq!(talk.waiting("a"), 0);
    talk.ends(&side, &turn, Err("cancelled"), false);
}
