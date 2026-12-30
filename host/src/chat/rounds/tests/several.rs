//! A page of three, the user's group and one that bots share: both answer the user, and each other, the same way.

use super::*;
use crate::store::LimitKey;
use crate::store::rounds::Stands;

/// The two kinds of page of Ada, Bo and Cy.
#[derive(Clone, Copy, Debug)]
pub(super) enum Kind {
    Group,
    Shared,
}

pub(super) const KINDS: [Kind; 2] = [Kind::Group, Kind::Shared];

/// A talk whose page is of `kind`.
pub(super) fn talk(kind: Kind) -> Talk {
    let mut talk = Talk::new();
    talk.page = match kind {
        Kind::Shared => {
            let [a, b, c] = ["a", "b", "c"].map(|id| setup(&talk.hub, id));
            conversation::among(&talk.hub, &a, &[&b, &c]).unwrap().id
        }
        Kind::Group => {
            let group = json!({"id": "", "kind": "group", "name": "Crew", "members": ["a", "b", "c"]});
            let group = talk.hub.create_bot(serde_json::from_value(group).unwrap()).unwrap();
            group["id"].as_str().unwrap().to_owned()
        }
    };
    talk
}

impl Talk {
    /// The user writes `text` on the page, as an answer to message `to`.
    pub(super) fn user(&self, text: &str, to: Option<&Entry>) -> Entry {
        let mut data = json!({"text": text});
        if let Some(to) = to {
            data["replyTo"] = json!({"id": to.id, "author": to.data["author"], "text": to.data["text"]});
        }
        user_says(&self.hub, &setup(&self.hub, &self.page), &data, None).unwrap()
    }

    /// Those whose turns come at once now.
    fn at_once(&self) -> Vec<(String, GroupTurn)> {
        let mut turns = vec![self.begins(&self.page)];
        while !self.beside.locked().is_empty() {
            turns.push(self.begins(&self.page));
        }
        turns
    }

    /// Everybody's turns from here on, each saying its side's name: who spoke, those at once together.
    fn all_speak(&self) -> Vec<String> {
        let mut order = Vec::new();
        while !self.due(&self.page).is_empty() {
            let turns = self.at_once();
            order.push(turns.iter().map(|(side, _)| side.as_str()).collect::<Vec<_>>().join("+"));
            for (side, turn) in &turns {
                self.ends(side, turn, Ok(Some(&format!("words of {side}"))), false);
            }
        }
        order
    }

    /// The page's lines that say `text`.
    fn lines(&self, text: &str) -> usize {
        let entries = self.hub.store.entries_since(0, 500).unwrap();
        entries.iter().filter(|e| e.bot_id == self.page && e.data["text"] == text).count()
    }

    fn stand(&self) -> Vec<Stands> {
        let round = self.hub.store.newest_round(&self.page).unwrap().unwrap();
        round.panels.last().unwrap().seats.iter().map(|seat| seat.stands).collect()
    }

    /// `from` asks each of `to` in one message, in its own chat or from its running turn on the page.
    pub(super) fn asks_all(&self, from: &str, to: &[&str], here: bool) -> anyhow::Result<Vec<Question>> {
        let (asker, others) = (setup(&self.hub, from), to.iter().map(|id| setup(&self.hub, id)).collect::<Vec<_>>());
        let place = here.then_some(self.page.as_str());
        let asks: Vec<Ask<'_>> = others
            .iter()
            .map(|to| Ask {
                id: &to.id,
                page: &self.page,
                from: Side::Bot(&asker),
                to: Side::Bot(to),
                name: &to.name,
                text: "Which day?",
                via: Via::ToBot,
                lead: None,
                back: Back::to(&asker),
                signed: None,
                place,
                serves: None,
                hops: 1,
                levels: Levels::default(),
                waiter: None,
                letter: None,
                cap: None,
            })
            .collect();
        ask_each(&self.hub, &asks)
    }
}

const NOBODY: &str = "Nobody had anything to add.";

#[tokio::test]
async fn nobody_tagged_wakes_one_the_last_that_spoke_or_the_first() {
    for kind in KINDS {
        let talk = talk(kind);
        talk.user("Friday?", None);
        assert_eq!(talk.all_speak(), ["a"], "{kind:?}: the first in the list");
        assert!(talk.settles(&talk.page));
        talk.user("@Bo and you?", None);
        assert_eq!(talk.all_speak(), ["b"], "{kind:?}");
        talk.user("Sure?", None);
        assert_eq!(talk.all_speak(), ["b"], "{kind:?}: the last that spoke");
        assert_eq!(talk.lines(NOBODY), 0);
    }
}

#[tokio::test]
async fn one_that_passes_or_fails_leaves_it_to_the_next_until_all_did() {
    for kind in KINDS {
        let talk = talk(kind);
        talk.user("Friday?", None);
        assert_eq!(talk.runs(&talk.page, Ok(None)).0, "a", "{kind:?}");
        assert_eq!(talk.runs(&talk.page, Err("the agent crashed")).0, "b");
        assert!(!talk.settles(&talk.page), "Cy has a turn coming");
        assert_eq!(talk.runs(&talk.page, Ok(Some("Yes."))).0, "c");
        assert_eq!((talk.due(&talk.page).len(), talk.lines(NOBODY)), (0, 0), "{kind:?}: one answered");

        assert!(talk.settles(&talk.page));
        talk.user("Anything else?", None);
        let asked: Vec<String> = (0..3).map(|_| talk.runs(&talk.page, Ok(None)).0).collect();
        assert_eq!(asked, ["c", "a", "b"], "{kind:?}: the last that spoke, then the list");
        assert_eq!((talk.due(&talk.page).len(), talk.lines(NOBODY)), (0, 1), "{kind:?}: the page says so once");
        assert!(talk.settles(&talk.page));
    }
}

#[tokio::test]
async fn a_reaction_is_an_answer() {
    for kind in KINDS {
        let talk = talk(kind);
        talk.user("Thanks.", None);
        let (side, mut turn) = talk.begins(&talk.page);
        turn.page.reacts();
        talk.ends(&side, &turn, Ok(None), false);
        assert_eq!((talk.due(&talk.page).len(), talk.lines(NOBODY)), (0, 0), "{kind:?}");
    }
}

#[tokio::test]
async fn one_tagged_answers_alone_whatever_comes_of_it() {
    for kind in KINDS {
        for says in [Ok(Some("Yes.")), Ok(None), Err("the agent crashed")] {
            let talk = talk(kind);
            talk.user("@Bo ready?", None);
            assert_eq!(talk.runs(&talk.page, says).0, "b", "{kind:?}");
            assert!(talk.due(&talk.page).is_empty(), "{kind:?}: nobody takes it over");
            assert_eq!(talk.lines(NOBODY), usize::from(says == Ok(None)), "{kind:?}");
        }
    }
}

/// Who goes last, for each way to tag. Answering a message of a member's tags it before whatever is typed.
#[tokio::test]
async fn the_one_tagged_last_goes_last() {
    for kind in KINDS {
        for (text, answers, order) in [
            ("@Ada @Bo @Cy Friday?", None, vec!["a+b", "c"]),
            ("@Cy @Ada Friday?", None, vec!["c", "a"]),
            ("@all Friday?", None, vec!["b+c", "a"]),
            ("@all @Bo Friday?", None, vec!["a+c", "b"]),
            ("@Bo @all Friday?", None, vec!["a+c", "b"]),
            ("@Ada @Bo @Ada Friday?", None, vec!["b", "a"]),
            ("Friday?", Some("c"), vec!["c"]),
            ("@Bo Friday?", Some("c"), vec!["c", "b"]),
            ("@Cy @Bo Friday?", Some("c"), vec!["c", "b"]),
            ("@Bo @Cy Friday?", Some("c"), vec!["b", "c"]),
        ] {
            let talk = talk(kind);
            let quoted = answers.map(|by| {
                let id = talk.says(&talk.page, by, "Friday it is.", Access::Allow);
                let entries = talk.hub.store.entries_since(0, 500).unwrap();
                entries.into_iter().find(|e| e.bot_id == talk.page && e.seq == id).unwrap()
            });
            talk.user(text, quoted.as_ref());
            assert_eq!(talk.all_speak(), order, "{kind:?}: {text} answering {answers:?}");
            assert!(talk.settles(&talk.page));
        }
        let talk = talk(kind);
        talk.user("@Bo hello", None);
        talk.all_speak();
        talk.user("@all Friday?", None);
        assert_eq!(talk.all_speak(), ["a+c", "b"], "{kind:?}: the last that spoke sums up");
    }
}

#[tokio::test]
async fn those_that_answer_at_once_dont_see_each_other_and_the_last_reads_them_all() {
    for kind in KINDS {
        let talk = talk(kind);
        talk.user("@Ada @Bo @Cy Friday?", None);
        let turns = talk.at_once();
        assert_eq!(talk.due(&talk.page), ["c User"], "{kind:?}");
        // Bo's prompt is made while Ada's answer is there already.
        talk.ends("a", &turns[0].1, Ok(Some("words of a")), false);
        let turn = &turns[1].1;
        assert!(turn.prompt.contains("change no files") && turn.prompt.contains("Cy goes last"), "{}", turn.prompt);
        talk.ends("b", turn, Ok(Some("words of b")), false);
        let (side, last) = talk.runs(&talk.page, Ok(Some("Friday.")));
        assert_eq!(side, "c");
        for heard in ["words of a", "words of b", "You go last", "where they agree, where they differ"] {
            assert!(last.contains(heard), "{kind:?}: {heard}: {last}");
        }
        assert_eq!(talk.stand(), [Stands::Answered; 3]);
        assert!(talk.settles(&talk.page), "{kind:?}: nobody has another turn");
    }
}

/// One takes its turn up while the answer of one that came at once with it is there already: its prompt leaves that out.
#[tokio::test]
async fn an_answer_that_is_there_early_waits_for_the_last_one() {
    for kind in KINDS {
        let talk = talk(kind);
        talk.user("@Ada @Bo @Cy Friday?", None);
        talk.runs(&talk.page, Ok(Some("words of a")));
        let (side, prompt) = talk.runs(&talk.page, Ok(Some("words of b")));
        assert_eq!(side, "b", "{kind:?}");
        assert!(!prompt.contains("words of a"), "{kind:?}: {prompt}");
        assert!(talk.runs(&talk.page, Ok(None)).1.contains("words of a"));
        talk.user("@Bo anything to add?", None);
        assert!(talk.runs(&talk.page, Ok(None)).1.contains("words of a"), "{kind:?}: its next turn has it");
    }
}

#[tokio::test]
async fn the_last_one_goes_on_without_one_that_failed_passed_or_takes_long() {
    for kind in KINDS {
        let talk = talk(kind);
        talk.user("@Ada @Bo @Cy Friday?", None);
        let turns = talk.at_once();
        talk.ends("a", &turns[0].1, Err("the agent crashed"), false);
        assert_eq!(talk.due(&talk.page), ["c User"], "{kind:?}");
        // The page stops waiting on Bo after ten minutes ([`run`]).
        let (side, prompt) = talk.runs(&talk.page, Ok(Some("Friday.")));
        assert_eq!(side, "c", "{kind:?}");
        assert!(prompt.contains("Ada couldn't answer") && prompt.contains("Bo is still at work"), "{kind:?}: {prompt}");
        assert!(!talk.settles(&talk.page), "Bo still speaks");
        talk.ends("b", &turns[1].1, Ok(Some("words of b")), false);
        assert_eq!(talk.lines("words of b"), 1, "{kind:?}: a late answer still lands");
        assert!(talk.due(&talk.page).is_empty(), "{kind:?}: and wakes nobody");
        assert!(talk.settles(&talk.page));

        talk.user("@Ada @Bo sure?", None);
        talk.runs(&talk.page, Ok(None));
        assert!(talk.runs(&talk.page, Ok(None)).1.contains("Ada had nothing to add"), "{kind:?}");
    }
}

#[tokio::test]
async fn nobody_takes_over_for_the_last_one() {
    for kind in KINDS {
        let talk = talk(kind);
        talk.user("@all Friday?", None);
        for (side, turn) in &talk.at_once() {
            talk.ends(side, turn, Ok(Some("Yes.")), false);
        }
        assert_eq!(talk.runs(&talk.page, Err("the agent crashed")).0, "a", "{kind:?}");
        assert_eq!(talk.stand(), [Stands::Answered, Stands::Answered, Stands::Failed]);
        assert!(talk.due(&talk.page).is_empty() && talk.settles(&talk.page), "{kind:?}");
    }
}

#[tokio::test]
async fn a_stop_ends_every_turn_there_and_the_one_that_was_to_go_last() {
    for kind in KINDS {
        let talk = talk(kind);
        talk.user("@all Friday?", None);
        let turns = talk.at_once();
        stop(&talk.hub, &talk.page);
        for (side, turn) in &turns {
            talk.ends(side, turn, Err("stopped"), false);
        }
        assert!(talk.due(&talk.page).is_empty(), "{kind:?}");
        assert!(talk.settles(&talk.page), "{kind:?}");
        talk.user("Go on.", None);
        assert_eq!(talk.all_speak().len(), 1, "{kind:?}: what the user writes next is answered");
    }
}

/// Wherever the host stops, each that hasn't answered yet has its turn, once, and the last one after them.
#[tokio::test]
async fn a_restart_goes_on_with_each_that_hasnt_answered() {
    for kind in KINDS {
        for answered in 0..=2 {
            let talk = talk(kind);
            talk.user("@Ada @Bo @Cy Friday?", None);
            let turns = talk.at_once();
            for side in ["a", "b", "c"] {
                talk.has_session(&talk.page, side);
            }
            for (side, turn) in &turns[..answered] {
                talk.ends(side, turn, Ok(Some(&format!("words of {side}"))), false);
            }
            talk.restarts();
            let expected = [vec!["b+a", "c"], vec!["b", "c"], vec!["c"]];
            assert_eq!(talk.all_speak(), expected[answered], "{kind:?}: {answered} answered");
            assert_eq!(talk.stand(), [Stands::Answered; 3], "{kind:?}");
            assert_eq!((talk.lines("words of a"), talk.lines("words of c")), (1, 1), "{kind:?}: each answers once");
            assert!(talk.settles(&talk.page), "{kind:?}");
        }
        // Nothing had started.
        let talk = talk(kind);
        talk.user("@Ada @Bo @Cy Friday?", None);
        talk.restarts();
        assert_eq!(talk.all_speak(), ["a+b", "c"], "{kind:?}");
        // The one that goes last was at it.
        talk.user("@Ada @Bo sure?", None);
        talk.runs(&talk.page, Ok(Some("Yes.")));
        talk.has_session(&talk.page, "b");
        talk.begins(&talk.page);
        talk.restarts();
        assert_eq!(talk.all_speak(), ["b"], "{kind:?}");
    }
}

#[tokio::test]
async fn what_the_user_writes_meanwhile_goes_before_what_hasnt_started() {
    for kind in KINDS {
        let talk = talk(kind);
        talk.user("@Ada @Bo @Cy Friday?", None);
        let turns = talk.at_once();
        talk.user("@Bo or Monday?", None);
        assert_eq!(talk.due(&talk.page), ["c User", "b User"], "{kind:?}: nobody is interrupted");
        for (side, turn) in &turns {
            talk.ends(side, turn, Ok(Some("Friday.")), false);
        }
        let (side, prompt) = talk.runs(&talk.page, Ok(Some("Monday.")));
        assert_eq!((side.as_str(), prompt.contains("or Monday?")), ("b", true), "{kind:?}");
        let (side, prompt) = talk.runs(&talk.page, Ok(Some("Monday then.")));
        assert_eq!(
            (side.as_str(), prompt.contains("or Monday?")),
            ("c", true),
            "{kind:?}: the last one reads that too"
        );
        assert!(talk.due(&talk.page).is_empty(), "{kind:?}");
    }
}

/// A question that waits when the user writes comes after their words, and isn't dropped.
#[tokio::test]
async fn the_users_words_drop_no_question_that_waits() {
    for kind in KINDS {
        let talk = talk(kind);
        talk.asks_all("a", &["b"], false).unwrap();
        talk.user("@Cy hello", None);
        assert_eq!(talk.runs(&talk.page, Ok(Some("Hi."))).0, "c", "{kind:?}");
        assert_eq!(talk.runs(&talk.page, Ok(Some("Friday."))).0, "b");
        assert_eq!(talk.due(&talk.page), ["a Answers"], "{kind:?}");
    }
}

/// Several asked in one message hear it at once, and whoever asked has one turn with all they said.
#[tokio::test]
async fn several_asked_at_once_answer_apart_and_the_asker_reads_all_in_one_turn() {
    for kind in KINDS {
        for here in [false, true] {
            let talk = talk(kind);
            let asker = here.then(|| {
                talk.user("@Ada which day?", None);
                talk.begins(&talk.page)
            });
            let asked = talk.asks_all("a", &["b", "c"], here).unwrap();
            assert_eq!(talk.lines("Which day?"), 1, "{kind:?}: one message");
            assert_eq!(asked[0].entry, asked[1].entry);
            if let Some((side, turn)) = &asker {
                talk.ends(side, turn, Ok(Some("I asked them.")), false);
            }
            let turns = talk.at_once();
            assert_eq!(turns.iter().map(|(side, _)| side.as_str()).collect::<Vec<_>>(), ["b", "c"], "{kind:?}");
            assert!(talk.hub.rounds.answers_apart(&chats::id(&talk.page, "b")));
            talk.ends("b", &turns[0].1, Ok(Some("words of b")), false);
            assert!(talk.due(&talk.page).is_empty(), "{kind:?}, {here}: Cy is still to answer");
            talk.ends("c", &turns[1].1, Err("the agent crashed"), false);
            assert_eq!(talk.due(&talk.page), ["a Answers"], "{kind:?}, {here}");
            let (_, prompt) = talk.runs(&talk.page, Ok(Some("Friday.")));
            assert!(prompt.contains("words of b") && prompt.contains("the agent crashed"), "{kind:?}: {prompt}");
            assert!(talk.settles(&talk.page), "{kind:?}");
        }
    }
}

/// The host stops while one of two has answered: the other goes on, and the asker still has one turn with both.
#[tokio::test]
async fn a_restart_between_two_answers_loses_neither() {
    for kind in KINDS {
        let talk = talk(kind);
        talk.asks_all("a", &["b", "c"], false).unwrap();
        let turns = talk.at_once();
        for side in ["b", "c"] {
            talk.has_session(&talk.page, side);
        }
        talk.ends("b", &turns[0].1, Ok(Some("words of b")), false);
        talk.restarts();
        assert_eq!(talk.begins(&talk.page).0, "c", "{kind:?}");
        assert!(talk.due(&talk.page).is_empty(), "{kind:?}");
        talk.restarts();
        assert_eq!(talk.question("c").reason, Some(Reason::Restart), "{kind:?}: cut off twice, it fails");
        let (side, prompt) = talk.runs(&talk.page, Ok(None));
        assert_eq!(side, "a");
        assert!(prompt.contains("words of b"), "{kind:?}: {prompt}");
        assert!(talk.due(&talk.page).is_empty(), "{kind:?}");
    }
}

/// Of a page of three the chats have one capsule each that names the others and how each stands; a group's members none.
#[tokio::test]
async fn one_capsule_names_all_that_were_asked_with_a_state_each() {
    let talk = talk(Kind::Shared);
    let capsules = |home: &str| -> Vec<Value> {
        let entries = talk.hub.store.entries_since(0, 500).unwrap().into_iter();
        let shown = entries.filter(|e| e.bot_id == home && e.data["removed"] != true);
        shown.map(|e| e.data["conversation"].clone()).filter(Value::is_object).collect()
    };
    talk.asks_all("a", &["b", "c"], false).unwrap();
    let states = |home: &str| -> Vec<(String, String)> {
        let [capsule] = &capsules(home)[..] else { panic!("{home}: {:?}", capsules(home)) };
        let word = |one: &Value, key: &str| one[key].as_str().unwrap_or_default().to_owned();
        capsule["with"].as_array().unwrap().iter().map(|one| (word(one, "name"), word(one, "state"))).collect()
    };
    let pair = |name: &str, state: &str| (name.to_owned(), state.to_owned());
    assert_eq!(states("a"), [pair("Bo", "waiting"), pair("Cy", "waiting")]);
    assert_eq!(states("b"), [pair("Ada", ""), pair("Cy", "waiting")]);
    let turns = talk.at_once();
    talk.ends("b", &turns[0].1, Ok(Some("Friday.")), false);
    assert_eq!(states("a"), [pair("Bo", "answered"), pair("Cy", "waiting")]);
    // Whoever goes by another name does so in all of them.
    let renamed = BotConfig { name: "Bob".into(), ..setup(&talk.hub, "b") };
    talk.hub.store.save_bot(&renamed).unwrap();
    conversation::renamed(&talk.hub, "b");
    assert_eq!(states("a")[0], pair("Bob", "answered"));
    assert_eq!(setup(&talk.hub, &talk.page).name, "Ada ⇄ Bob ⇄ Cy");

    let talk = self::talk(Kind::Group);
    talk.asks_all("a", &["b", "c"], false).unwrap();
    let entries = talk.hub.store.entries_since(0, 500).unwrap();
    let homes: Vec<&str> =
        entries.iter().filter(|e| e.data["conversation"].is_object()).map(|e| e.bot_id.as_str()).collect();
    assert_eq!(homes, ["a"], "the user reads the group: only the chat that asked says where");
}

/// The page's own address finds it, in whatever order it names them.
#[tokio::test]
async fn a_page_of_several_goes_by_all_their_addresses() {
    let talk = talk(Kind::Shared);
    let (a, page) = (setup(&talk.hub, "a"), setup(&talk.hub, &talk.page));
    let at = conversation::address(&talk.hub, &page, &a).unwrap();
    assert_eq!(at, "bot:b,bot:c");
    let found = |at: &str| conversation::at_address(&talk.hub, &a, at).into_iter().map(|p| p.id).collect::<Vec<_>>();
    for at in [at.as_str(), "bot:c, bot:b"] {
        assert_eq!(found(at), [talk.page.as_str()]);
    }
    assert_ne!(found("bot:b"), [talk.page.as_str()], "the page of two is another");
    let [b, c] = ["b", "c"].map(|id| setup(&talk.hub, id));
    assert_eq!(conversation::among(&talk.hub, &c, &[&a, &b]).unwrap().id, talk.page, "one page, whoever asks first");
}

/// Words put in a group ask nobody, and the round they open is over at once.
#[tokio::test]
async fn words_put_in_a_group_wake_nobody() {
    let talk = talk(Kind::Group);
    let words = Post {
        page: &talk.page,
        from: "a",
        text: "It shipped.",
        signed: None,
        home: Some(&setup(&talk.hub, "a")),
        levels: &Levels::of_others(Access::Ask),
        nonce: None,
        files: &[],
        voice: false,
    };
    talk.hub.rounds.locked().held = false;
    post(&talk.hub, &words).unwrap();
    talk.hub.rounds.hold();
    assert!(talk.due(&talk.page).is_empty() && talk.hub.store.open_round(&talk.page).unwrap().is_none());
    let entries = talk.hub.store.entries_since(0, 500).unwrap();
    let said = entries.iter().find(|e| e.data["text"] == "It shipped.").unwrap();
    assert_eq!((&said.data["author"], &said.data["level"]), (&json!("a"), &json!("ask")), "at the level they came at");
}

pub(super) fn limited(talk: &Talk, key: LimitKey, at: u32) {
    let mut group = serde_json::to_value(setup(&talk.hub, &talk.page)).unwrap();
    group["limits"] = json!({json!(key).as_str().unwrap(): {"on": true, "at": at}});
    talk.hub.store.save_bot(&serde_json::from_value(group).unwrap()).unwrap();
}

/// The user's limit on replies counts the turns that run, and keeps a place for the one that goes last.
#[tokio::test]
async fn a_groups_limit_on_replies_holds_for_those_at_once_too() {
    let talk = talk(Kind::Group);
    limited(&talk, LimitKey::GroupReplies, 2);
    talk.user("@Ada @Bo @Cy Friday?", None);
    let turns = talk.at_once();
    assert_eq!(turns.len(), 1, "one, and the last");
    talk.ends(&turns[0].0, &turns[0].1, Ok(Some("Friday.")), false);
    let mut spoke = vec![turns[0].0.clone()];
    while !talk.due(&talk.page).is_empty() {
        if talk.beside.locked().is_empty() {
            let Some(next) = talk.next(&talk.page) else { continue };
            talk.beside.locked().push_front(next);
        }
        spoke.push(talk.runs(&talk.page, Ok(Some("Friday."))).0);
    }
    assert_eq!(spoke, ["a", "c"]);
    assert_eq!(talk.lines("The room stopped after 2 replies, its limit in the group's settings."), 1);
    talk.user("@Bo now you", None);
    assert_eq!(talk.runs(&talk.page, Ok(Some("Yes."))).0, "b", "the user's next message starts the count over");
}

/// The user's limit on rounds stops members asking on and on: the answer to the user is the first.
#[tokio::test]
async fn a_groups_limit_on_rounds_refuses_a_question_too_deep() {
    let talk = talk(Kind::Group);
    limited(&talk, LimitKey::GroupRounds, 2);
    talk.user("@Ada which day?", None);
    let (side, turn) = talk.begins(&talk.page);
    talk.asks_all("a", &["b"], true).unwrap();
    talk.ends(&side, &turn, Ok(Some("I asked Bo.")), false);
    talk.begins(&talk.page);
    let why = talk.asks_all("b", &["c"], true).unwrap_err().to_string();
    assert!(why.contains("2 rounds"), "{why}");
    assert_eq!(talk.lines("The room stopped after 2 rounds, its limit in the group's settings."), 1);
}

/// What a client draws of a message that asks several and of who is answering names each side by itself.
#[tokio::test]
async fn the_clients_get_who_is_asked_who_answers_and_who_sums_up_by_name() {
    for kind in KINDS {
        let talk = talk(kind);
        let row = || talk.hub.bot_json(&talk.hub.store.bot(&talk.page).unwrap().unwrap());
        assert_eq!(row()["answering"], json!([]), "{kind:?}");
        talk.user("@Ada @Bo @Cy When do we ship?", None);
        let turns = talk.at_once();
        let answering = || -> Vec<(String, bool, bool)> {
            let shown = row()["answering"].as_array().unwrap().clone();
            let one = |v: &Value| (v["name"].as_str().unwrap().to_owned(), v["working"] == true, v["sumsUp"] == true);
            shown.iter().map(one).collect()
        };
        let one = |name: &str, working, sums_up| (name.to_owned(), working, sums_up);
        assert_eq!(answering(), [one("Ada", true, false), one("Bo", true, false), one("Cy", false, true)], "{kind:?}");
        talk.ends("a", &turns[0].1, Ok(Some("Friday.")), false);
        assert_eq!(answering(), [one("Bo", true, false), one("Cy", false, true)], "{kind:?}");

        let talk = self::talk(kind);
        talk.asks_all("a", &["b", "c"], false).unwrap();
        let entries = talk.hub.store.entries_since(0, 500).unwrap();
        let asks = entries.iter().find(|e| e.bot_id == talk.page && e.data["request"].is_object()).unwrap();
        let shown = crate::chat::team::conclusion::timeline::wire(&talk.hub.store, asks);
        let to: Vec<Value> = ["b", "c"].iter().map(|id| json!({"id": id, "bot": id, "state": "waiting"})).collect();
        let named = |v: &Value, name: &str| {
            let mut v = v.clone();
            v["name"] = name.into();
            v
        };
        assert_eq!(shown["data"]["request"]["to"], json!([named(&to[0], "Bo"), named(&to[1], "Cy")]), "{kind:?}");
        // From its own chat: said in a group, whose members read it there; a page is between chats anyway.
        assert_eq!(shown["data"]["fromChat"] == true, matches!(kind, Kind::Group), "{kind:?}");
        let sides = row_sides(&talk);
        match kind {
            Kind::Shared => assert_eq!(sides, ["Ada", "Bo", "Cy"]),
            Kind::Group => assert!(sides.is_empty(), "a group has its own name"),
        }
    }
}

fn row_sides(talk: &Talk) -> Vec<String> {
    let row = talk.hub.bot_json(&talk.hub.store.bot(&talk.page).unwrap().unwrap());
    let sides = row["conversation"]["sides"].as_array().cloned().unwrap_or_default();
    sides.iter().filter_map(|side| Some(side["name"].as_str()?.to_owned())).collect()
}

/// Answers one side's own chat waits for reach it also where the limit leaves its fork no turn to read them.
#[tokio::test]
async fn an_answer_a_chat_waits_for_comes_home_past_the_limit_on_replies() {
    let talk = talk(Kind::Group);
    limited(&talk, LimitKey::GroupReplies, 1);
    talk.asks_all("a", &["b"], false).unwrap();
    talk.runs(&talk.page, Ok(Some("Friday.")));
    assert_eq!(talk.due(&talk.page), ["a Answers"]);
    assert!(talk.next(&talk.page).is_none(), "Bo's was the last");
    let heard = talk.homes_hear();
    assert!(heard.len() == 1 && heard[0].starts_with("a: ") && heard[0].contains("Friday."), "{heard:?}");
}

/// The count goes on until the user writes, however many rounds that takes.
#[tokio::test]
async fn a_groups_limit_on_replies_outlasts_a_round() {
    let talk = talk(Kind::Group);
    limited(&talk, LimitKey::GroupReplies, 1);
    talk.user("@Ada Friday?", None);
    talk.runs(&talk.page, Ok(Some("Friday.")));
    assert!(talk.settles(&talk.page));
    talk.asks_all("a", &["b"], false).unwrap();
    assert!(talk.next(&talk.page).is_none(), "nobody wrote since");
    assert_eq!(talk.question("b").reason, Some(Reason::Limited));
    talk.user("@Bo now you", None);
    assert_eq!(talk.runs(&talk.page, Ok(Some("Yes."))).0, "b");
}

/// What a side asked for something else, and still waits for, is no answer to what the user writes now.
#[tokio::test]
async fn a_side_that_passes_while_it_waits_for_another_answer_leaves_it_to_the_next() {
    for kind in KINDS {
        let talk = talk(kind);
        talk.user("@Ada which day?", None);
        let (side, turn) = talk.begins(&talk.page);
        talk.asks_all("a", &["b"], true).unwrap();
        talk.ends(&side, &turn, Ok(Some("I asked Bo.")), false);
        talk.works("b", "task", Some("b"), None);
        talk.runs(&talk.page, Ok(Some("I look it up.")));
        assert_eq!(talk.runs(&talk.page, Ok(Some("Bo is on it."))).0, "a", "{kind:?}");
        assert!(talk.question("b").waits(), "{kind:?}");
        talk.user("And who brings lunch?", None);
        assert_eq!(talk.runs(&talk.page, Ok(None)).0, "a", "{kind:?}");
        assert_eq!(talk.due(&talk.page), ["b User"], "{kind:?}");
    }
}
