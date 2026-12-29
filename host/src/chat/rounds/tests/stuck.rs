//! A side's look at a turn that seems stuck: its chat hears what it did or needs, and that nobody could look, wherever a
//! host stops; it hears nothing where all is well.

use super::several::{KINDS, Kind, limited, talk};
use super::*;
use crate::store::LimitKey;
use crate::store::rounds::{Stuck, StuckTurn};

/// Bo's turn on `question` hangs.
fn hung(question: &str) -> Stuck {
    Stuck {
        turn: StuckTurn::Answer { question: question.into() },
        name: "Bo".into(),
        evidence: "its turn has shown no new step for 60 minutes".into(),
        level: Access::Allow,
        hops: 1,
        tried: false,
    }
}

impl Talk {
    /// Bo handed task `t` to a thread of his on this page, whose turn looks stuck.
    fn stuck() -> Self {
        let talk = Self::new();
        talk.works("b", "t", None, None);
        let mut tasks: Vec<Value> = talk.hub.store.kv_get_json("work.b").unwrap();
        tasks[0]["thread"] = "thread-t".into();
        talk.hub.store.kv_set_json("work.b", &tasks).unwrap();
        talk
    }

    /// The watchdog has Bo's fork look at it.
    fn flags(&self, tried: bool) {
        let stuck = Stuck {
            turn: StuckTurn::Work { task: "t".into(), thread: "thread-t".into() },
            name: "Build".into(),
            evidence: "it has called \"Read\" 6 times in a row".into(),
            level: Access::Allow,
            hops: 2,
            tried,
        };
        assert!(watchdog(&self.hub, "b", &self.page, stuck));
    }

    /// What Bo's chat should read at once.
    fn wakes_bos_chat(&self) -> Vec<String> {
        let records = self.hub.store.unread_records("b").unwrap();
        let news = records.into_iter().flat_map(|record| record.news);
        news.filter(|news| news.how.wakes()).map(|news| news.text).collect()
    }
}

#[tokio::test]
async fn a_look_that_finds_all_well_says_nothing_to_the_chat() {
    let talk = Talk::stuck();
    talk.flags(false);
    let (side, mut turn) = talk.begins(&talk.page);
    assert_eq!((side.as_str(), turn.asked.kind, turn.asked.hops), ("b", TurnKind::Watchdog, 2));
    for said in ["Task \"Build\" (t) looks stuck: it has called", "steer_task", "report_conclusion", "(pass)"] {
        assert!(turn.prompt.contains(said), "{}", turn.prompt);
    }
    turn.page.passes();
    talk.ends("b", &turn, Ok(None), false);
    assert!(talk.settles(&talk.page));
    assert_eq!(talk.homes_hear(), Vec::<String>::new());
}

/// What the chat has to hear reaches it at once, however the fork marks it, and the fork's last words add nothing.
#[tokio::test]
async fn what_a_look_hands_on_wakes_the_chat_at_once() {
    let talk = Talk::stuck();
    talk.flags(false);
    let (side, turn) = talk.begins(&talk.page);
    acted(&talk.hub, &chats::id(&talk.page, "b"));
    talk.hands_on(&talk.page, "b", "I stopped it: it read one file again and again.").unwrap();
    assert_eq!(talk.wakes_bos_chat(), ["I stopped it: it read one file again and again."]);
    talk.ends(&side, &turn, Ok(Some("Stopped.")), false);
    assert!(talk.settles(&talk.page));
    assert_eq!(talk.wakes_bos_chat().len(), 1);
}

/// Whatever becomes of a look that hands nothing on, its chat hears of it unless the look said that all is well.
#[tokio::test]
async fn no_look_goes_quiet_unless_it_said_all_is_well() {
    type Went = fn(&Talk, &str, GroupTurn);
    let went: [(&str, bool, Went); 6] = [
        ("couldn't (no agent)", false, |talk, side, turn| talk.ends(side, &turn, Err("no agent"), false)),
        ("couldn't (it ended without a word)", false, |talk, side, turn| talk.ends(side, &turn, Ok(None), false)),
        ("Which branch?", false, |talk, side, turn| talk.ends(side, &turn, Ok(Some("Which branch?")), false)),
        ("Changed it.", false, |talk, side, turn| {
            acted(&talk.hub, &chats::id(&talk.page, side));
            talk.ends(side, &turn, Ok(Some("Changed it.")), false);
        }),
        ("did something about it", false, |talk, side, mut turn| {
            acted(&talk.hub, &chats::id(&talk.page, side));
            turn.page.passes();
            talk.ends(side, &turn, Ok(None), false);
        }),
        ("did something about it", true, |talk, side, mut turn| {
            turn.page.passes();
            talk.ends(side, &turn, Ok(None), false);
        }),
    ];
    for (hears, tried, went) in went {
        let talk = Talk::stuck();
        talk.flags(tried);
        let (side, turn) = talk.begins(&talk.page);
        went(&talk, &side, turn);
        assert!(talk.settles(&talk.page));
        let heard = talk.wakes_bos_chat();
        assert!(heard.len() == 1 && heard[0].contains(hears), "{hears}: {heard:?}");
    }
}

#[tokio::test]
async fn a_look_that_never_ran_is_told_and_one_with_nothing_left_to_look_at_isnt() {
    let talk = Talk::stuck();
    talk.flags(false);
    let (token, due) = talk.next(&talk.page).unwrap();
    turn::over(&talk.hub, &talk.page, token, &due, false, Err(anyhow!("no fork")));
    assert!(talk.settles(&talk.page));
    let heard = talk.wakes_bos_chat();
    assert!(heard.len() == 1 && heard[0].contains("couldn't (no fork)"), "{heard:?}");

    let talk = Talk::stuck();
    talk.flags(false);
    talk.works("b", "t", None, Some(Ok("Done.")));
    talk.passes_over(&talk.page);
    assert!(talk.settles(&talk.page));
    assert_eq!(talk.wakes_bos_chat(), Vec::<String>::new());
}

/// The next host has the look again, before its turn, in it and after it was cut off twice.
#[tokio::test]
async fn a_look_outlasts_the_host_at_every_step() {
    let talk = Talk::stuck();
    talk.flags(false);
    talk.restarts();
    assert_eq!(talk.due(&talk.page).len(), 1, "it hadn't begun");
    talk.begins(&talk.page);
    talk.has_session(&talk.page, "b");
    talk.restarts();
    assert_eq!(talk.due(&talk.page).len(), 1, "cut off once, it goes on");
    let (_, turn) = talk.begins(&talk.page);
    assert_eq!(turn.asked.hops, 2);
    talk.restarts();
    assert_eq!(talk.due(&talk.page), Vec::<String>::new());
    assert!(talk.settles(&talk.page));
    let heard = talk.wakes_bos_chat();
    assert!(heard.len() == 1 && heard[0].contains("nobody"), "{heard:?}");
}

/// A look that asked the thread goes on with the answer, whose turn has the last word.
#[tokio::test]
async fn a_look_that_asked_goes_on_with_the_answer() {
    let talk = Talk::stuck();
    talk.flags(false);
    let (side, turn) = talk.begins(&talk.page);
    let page = talk.asks("q", "b", "c", &With::from(&talk.page, None)).page;
    talk.ends(&side, &turn, Ok(Some("I asked how far it is.")), false);
    assert!(!talk.settles(&talk.page), "its answer is still to come");
    talk.runs(&page, Ok(Some("A long test runs.")));
    let (side, mut turn) = talk.begins(&talk.page);
    turn.page.passes();
    talk.ends(&side, &turn, Ok(None), false);
    assert!(talk.settles(&talk.page));
    assert_eq!(talk.wakes_bos_chat(), Vec::<String>::new());
}

/// The user stopped the talk: they know, and the next look finds what is still stuck.
#[tokio::test]
async fn a_look_on_a_page_the_user_stopped_says_nothing() {
    let talk = Talk::stuck();
    talk.flags(false);
    let (side, turn) = talk.begins(&talk.page);
    stop(&talk.hub, &talk.page);
    talk.ends(&side, &turn, Err("cancelled"), false);
    assert_eq!(talk.wakes_bos_chat(), Vec::<String>::new());
}

/// A fork that hangs keeps its round open for as long as it does: whoever's fork looked at it hears of that meanwhile.
#[tokio::test]
async fn what_a_look_came_to_is_told_while_the_stuck_turn_runs_on() {
    for (says, hears) in [(Err("no agent"), "couldn't (no agent)"), (Ok(Some("Bo is stuck.")), "Bo is stuck.")] {
        let talk = Talk::new();
        talk.asks("q", "a", "b", &With::default());
        let (_, hangs) = talk.begins(&talk.page);
        assert!(watchdog(&talk.hub, "a", &talk.page, hung("q")));
        talk.runs(&talk.page, says);
        assert!(!talk.settles(&talk.page), "Bo's turn runs");
        let heard = talk.homes_hear();
        assert!(heard.len() == 1 && heard[0].starts_with("a: ") && heard[0].contains(hears), "{heard:?}");
        talk.ends("b", &hangs, Ok(Some("Done.")), false);
        talk.runs(&talk.page, Ok(None));
        assert!(talk.settles(&talk.page));
        let told = talk.homes_hear().iter().filter(|told| told.contains(hears)).count();
        assert_eq!(told, 1, "once");
    }
}

/// What a look found stands whatever that side's next turn, on something else, comes to.
#[tokio::test]
async fn an_answer_to_something_else_takes_nothing_of_what_a_look_found() {
    let talk = Talk::stuck();
    let user = conversation::get(&talk.hub.store, &talk.page).unwrap();
    user_says(&talk.hub, &user, &json!({"text": "@Bo ask Cy"}), None).unwrap();
    let (side, turn) = talk.begins(&talk.page);
    let page = talk.asks("q", "b", "c", &With::from(&talk.page, None)).page;
    talk.ends(&side, &turn, Ok(Some("I asked Cy.")), false);
    talk.flags(false);
    talk.runs(&talk.page, Ok(Some("Which branch?")));
    talk.runs(&page, Ok(Some("Blue.")));
    let (side, mut turn) = talk.begins(&talk.page);
    turn.page.passes();
    talk.ends(&side, &turn, Ok(None), false);
    assert!(talk.settles(&talk.page));
    assert_eq!(talk.wakes_bos_chat(), ["Which branch?"]);
}

/// A look that asked the very side that hangs is told meanwhile: that answer comes after the turn that hangs, if ever.
#[tokio::test]
async fn a_look_that_asked_the_side_that_hangs_is_told_all_the_same() {
    let talk = Talk::new();
    talk.asks("q", "a", "b", &With::default());
    talk.begins(&talk.page);
    assert!(watchdog(&talk.hub, "a", &talk.page, hung("q")));
    let (side, turn) = talk.begins(&talk.page);
    talk.asks("still there?", "a", "b", &With::from(&talk.page, None));
    talk.ends(&side, &turn, Ok(Some("Bo is stuck, I asked it.")), false);
    assert_eq!(talk.homes_hear(), ["a: Bo is stuck, I asked it."]);
}

/// What a thread's look says may repeat the held answer its fork read there: it holds the thread's turn as that did.
#[tokio::test]
async fn what_a_look_says_beside_a_held_answer_holds_its_thread_too() {
    let talk = Talk::new();
    talk.has_thread("t");
    let page = page_of(&talk.hub, "t", "b");
    talk.asks("which colour?", "t", "b", &With { level: Some(Access::Ask), ..With::default() });
    talk.runs(&page, Ok(Some("Blue.")));
    talk.asks("which size?", "t", "b", &With::default());
    talk.runs(&page, Ok(None));
    talk.begins(&page);
    assert!(watchdog(&talk.hub, "t", &page, hung("which size?")));
    talk.runs(&page, Ok(Some("Bo is stuck. The colour is blue.")));
    let records = talk.hub.store.unread_records("t").unwrap();
    let news: Vec<_> = records.into_iter().flat_map(|record| record.news).collect();
    let said = news.iter().find(|news| news.text.contains("Bo is stuck")).expect("told while Bo's turn runs");
    assert_eq!(said.answers.map(|holds| holds.level), Some(Access::Ask));
}

/// So does what is told only as the round closes, since the look still waits for a computer that is away.
#[tokio::test]
async fn what_a_look_said_beside_a_held_answer_holds_its_thread_as_the_round_closes_too() {
    let talk = Talk::new();
    talk.has_thread("t");
    let page = page_of(&talk.hub, "t", "b");
    talk.asks("which colour?", "t", "b", &With { level: Some(Access::Ask), ..With::default() });
    talk.runs(&page, Ok(Some("Blue.")));
    talk.asks("which size?", "t", "b", &With::default());
    talk.runs(&page, Ok(None));
    let (_, hangs) = talk.begins(&page);
    assert!(watchdog(&talk.hub, "t", &page, hung("which size?")));
    let (side, turn) = talk.begins(&page);
    talk.writes("is it slow?", "t", &With::from(&page, None));
    talk.ends(&side, &turn, Ok(Some("Bo is stuck, I asked Rev. The colour is blue.")), false);
    assert!(took(&talk.hub, "is it slow?", true), "that computer is away");
    let told = || {
        let records = talk.hub.store.unread_records("t").unwrap();
        records.into_iter().flat_map(|record| record.news).find(|news| news.text.contains("Bo is stuck"))
    };
    assert!(told().is_none(), "it waits for Rev");
    talk.ends("b", &hangs, Ok(Some("Large.")), false);
    talk.runs(&page, Ok(None));
    assert!(talk.settles(&page));
    let said = told().expect("told as the round closes");
    assert_eq!(said.answers.map(|holds| holds.level), Some(Access::Ask));
}

/// A look that a restart ended for good is told though Bo's turn, which the next host took over, keeps the round open.
#[tokio::test]
async fn a_look_the_last_host_left_is_told_while_the_stuck_turn_runs_on() {
    for (goes_on, hears) in [(false, "nobody"), (true, "Asked Cy.")] {
        let talk = Talk::new();
        talk.asks("q", "a", "b", &With::default());
        talk.begins(&talk.page);
        assert!(watchdog(&talk.hub, "a", &talk.page, hung("q")));
        let (side, turn) = talk.begins(&talk.page);
        if goes_on {
            // It went on with an answer, and that turn is the one cut off for good.
            let page = talk.asks("cy", "a", "c", &With::from(&talk.page, None)).page;
            talk.ends(&side, &turn, Ok(Some("Asked Cy.")), false);
            talk.runs(&page, Ok(Some("No idea.")));
            talk.begins(&talk.page);
        }
        *talk.hub.rounds.locked() = Pages { held: true, ..Pages::default() };
        assert!(taken_over(&talk.hub, &talk.page, "b").is_some(), "its agent runs on");
        take_up(&talk.hub).unwrap();
        talk.hub.rounds.locked().held = false;
        sweep(&talk.hub);
        assert!(talk.hub.store.open_round(&talk.page).unwrap().is_some(), "Bo's turn runs");
        let heard = talk.homes_hear();
        assert!(heard.iter().any(|heard| heard.starts_with("a: ") && heard.contains(hears)), "{goes_on}: {heard:?}");
    }
}

/// A look went on with what it asked, a restart cut that turn off and it couldn't start again: what the look said is
/// told, though the stuck turn, which the next host took over, runs on.
#[tokio::test]
async fn a_look_whose_next_turn_couldnt_go_on_is_told_while_the_stuck_turn_runs_on() {
    let talk = Talk::new();
    talk.asks("q", "a", "b", &With::default());
    talk.begins(&talk.page);
    assert!(watchdog(&talk.hub, "a", &talk.page, hung("q")));
    let (side, turn) = talk.begins(&talk.page);
    let page = talk.asks("cy", "a", "c", &With::from(&talk.page, None)).page;
    talk.ends(&side, &turn, Ok(Some("Asked Cy.")), false);
    talk.runs(&page, Ok(Some("No idea.")));
    talk.begins(&talk.page);
    talk.has_session(&talk.page, "a");
    *talk.hub.rounds.locked() = Pages { held: true, ..Pages::default() };
    assert!(taken_over(&talk.hub, &talk.page, "b").is_some(), "its agent runs on");
    take_up(&talk.hub).unwrap();
    talk.hub.rounds.locked().held = false;
    let (token, due) = talk.next(&talk.page).unwrap();
    assert!(!talk.homes_hear().iter().any(|heard| heard.contains("Asked Cy.")), "it goes on");
    turn::over(&talk.hub, &talk.page, token, &due, true, Err(anyhow!("no fork")));
    assert!(talk.hub.store.open_round(&talk.page).unwrap().is_some(), "Bo's turn runs");
    let heard = talk.homes_hear();
    assert!(heard.iter().any(|heard| heard.starts_with("a: ") && heard.contains("Asked Cy.")), "{heard:?}");
}

/// On a page of three, a group's too, Bo's turn hangs and Ada's fork looks at it by asking Cy. Her chat hears what came of
/// that once, while Bo's turn runs on, also when the host stopped on the way.
#[tokio::test]
async fn a_look_on_a_page_of_three_goes_on_with_another_sides_answer() {
    for kind in KINDS {
        for restarts in [false, true] {
            let talk = talk(kind);
            talk.asks_all("a", &["b"], false).unwrap();
            talk.begins(&talk.page);
            assert!(watchdog(&talk.hub, "a", &talk.page, hung("b")));
            let (side, turn) = talk.begins(&talk.page);
            assert_eq!(side, "a", "{kind:?}");
            talk.asks_all("a", &["c"], true).unwrap();
            talk.ends(&side, &turn, Ok(Some("I asked Cy.")), false);
            assert_eq!(talk.homes_hear(), Vec::<String>::new(), "{kind:?}: Cy is still to answer");
            if restarts {
                for side in ["a", "b"] {
                    talk.has_session(&talk.page, side);
                }
                talk.restarts();
                // Bo's turn goes on, and hangs again.
                assert_eq!(talk.begins(&talk.page).0, "b", "{kind:?}");
            }
            assert_eq!(talk.runs(&talk.page, Ok(Some("Bo waits for a build."))).0, "c", "{kind:?}");
            let (side, prompt) = talk.runs(&talk.page, Ok(Some("Bo waits for a build, all is well.")));
            assert!(side == "a" && prompt.contains("Bo waits for a build."), "{kind:?}: {prompt}");
            assert_eq!(talk.homes_hear(), ["a: Bo waits for a build, all is well."], "{kind:?}, {restarts}");
        }
    }
}

/// The user's limit on a group's replies leaves a look its turn; what it asked gets none, and its chat hears so at once.
#[tokio::test]
async fn a_look_in_a_group_at_its_limit_is_told_all_the_same() {
    let talk = talk(Kind::Group);
    limited(&talk, LimitKey::GroupReplies, 2);
    talk.asks_all("a", &["b"], false).unwrap();
    talk.begins(&talk.page);
    assert!(watchdog(&talk.hub, "a", &talk.page, hung("b")));
    let (side, turn) = talk.begins(&talk.page);
    talk.asks_all("a", &["c"], true).unwrap();
    talk.ends(&side, &turn, Ok(Some("Bo hangs, I asked Cy.")), false);
    while !talk.due(&talk.page).is_empty() {
        assert!(talk.next(&talk.page).is_none(), "no place is left");
    }
    assert_eq!(talk.homes_hear(), ["a: Bo hangs, I asked Cy."]);
}

/// Stop on a page of three ends the look, the turn it looks at and what it asked; the chats hear nothing of a look.
#[tokio::test]
async fn a_stop_on_a_page_of_three_ends_a_look_too() {
    for kind in KINDS {
        let talk = talk(kind);
        talk.asks_all("a", &["b"], false).unwrap();
        let (_, hangs) = talk.begins(&talk.page);
        assert!(watchdog(&talk.hub, "a", &talk.page, hung("b")));
        let (_, turn) = talk.begins(&talk.page);
        talk.asks_all("a", &["c"], true).unwrap();
        stop(&talk.hub, &talk.page);
        talk.ends("a", &turn, Err("stopped"), false);
        talk.ends("b", &hangs, Err("stopped"), false);
        assert!(talk.due(&talk.page).is_empty() && talk.settles(&talk.page), "{kind:?}");
        let heard = talk.homes_hear();
        assert!(!heard.iter().any(|heard| heard.contains("look")), "{kind:?}: {heard:?}");
    }
}
