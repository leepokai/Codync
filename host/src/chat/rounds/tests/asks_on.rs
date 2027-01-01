//! A fork goes back to an agent whose answer it read. One that nothing can hold to a level (a coding agent's session, a
//! cloud assistant, an agent elsewhere that is no bot) may hear again what it said itself, and nobody else's held words;
//! and the chat that asked hears of the whole talk once.

use super::*;
use crate::chat::team::{Message, tests::send_one};
use crate::network::CLOUD;
use crate::network::addresses::session_holder;
use crate::network::sessions::{Caller, Session};
use crate::store::{Limit, LimitKey};
use codync_network::AgentKind;

/// The session of a coding agent here, at `address`.
fn session(hub: &Hub, address: &str) -> Session {
    let caller = Caller {
        kind: AgentKind::Codex,
        session: Some(address.to_owned()),
        process: "1-t".into(),
        cwd: "/nowhere".into(),
        named: None,
    };
    hub.network.sessions.register(&hub.store, &caller, None, None, || Ok(address.to_owned())).unwrap().0
}

/// The address of an agent whose mail waits here: a cloud assistant's, or a coding agent's session's.
fn mailbox(hub: &Hub, cloud: bool) -> String {
    if cloud {
        let assistant = crate::remote::assistants::mailbox(hub, "client", "chatgpt", "ChatGPT").unwrap();
        return format!("{}@{CLOUD}", assistant.address);
    }
    session(hub, "codex-1").address
}

impl Talk {
    /// `turn`, a chat of `bot`'s, writes to `to` while it runs, `hops` handoffs into its chain: the request's id, or why
    /// nothing was sent.
    async fn sends(&self, bot: &str, turn: &str, hops: u8, to: &str, text: &str) -> anyhow::Result<String> {
        self.hub.team.start_turn(turn, hops);
        let sent = send_one(&self.hub, bot, turn, Message { to, text, reply_to: None }).await;
        self.hub.team.end_turn(turn);
        Ok(sent?["requestId"].as_str().expect("a request").to_owned())
    }

    /// [`Self::sends`], from the running turn of `side`'s fork on `page`.
    pub(super) async fn fork_sends(&self, page: &str, side: &str, to: &str, text: &str) -> anyhow::Result<String> {
        self.sends(side, &chats::id(page, side), 1, to, text).await
    }

    /// Whoever has question `id` answers it.
    fn answered(&self, id: &str, text: &str) {
        assert!(end(&self.hub, id, &End::Answered { text: text.into(), held: Levels::default(), shown: false }));
    }

    /// Ada's fork on Cy's page passes held words of his on to Bo, on `self.page`.
    fn passes_held_words_on(&self) {
        let ac = page_of(&self.hub, "a", "c");
        self.asks("first", "c", "a", &With { level: Some(Access::Ask), ..With::default() });
        self.begins(&ac);
        self.asks("HELD WORDS", "a", "b", &With { level: Some(Access::Ask), ..With::from(&ac, Some("first")) });
    }
}

/// Bo's fork on Ada's page asks an agent for her. Its answer is held, and Bo may ask it again about that; not another
/// one, and not once he read somebody's held words: also in a turn that brings none itself.
#[tokio::test]
async fn a_fork_may_go_back_to_the_agent_whose_words_alone_hold_it() {
    for cloud in [false, true] {
        let talk = Talk::new();
        let (hub, ab) = (&talk.hub, &talk.page);
        let (to, other) = (mailbox(hub, cloud), session(hub, "codex-2").address);
        talk.asks("q", "a", "b", &With::default());
        let (side, turn) = talk.begins(ab);
        let first = talk.fork_sends(ab, &side, &to, "Is it fixed?").await.unwrap();
        talk.ends(&side, &turn, Ok(Some("I asked.")), false);
        talk.answered(&first, "One is missing.");

        let (side, turn) = talk.begins(ab);
        assert!(turn.asked.hold.access().is_ceiling(), "{to}: its answer is held");
        let again = talk.fork_sends(ab, &side, &to, "Which one?").await.unwrap();
        assert_eq!(talk.question(&again).asked, Levels::default(), "{to}: nothing of anybody else's goes with it");
        let refused = talk.fork_sends(ab, &side, &other, "Which one?").await.unwrap_err().to_string();
        assert!(refused.contains("words that aren't codex-2's own"), "{refused}");
        talk.passes_held_words_on();
        let third = talk.fork_sends(ab, &side, &to, "And since when?").await.unwrap();
        talk.ends(&side, &turn, Ok(Some("I asked which.")), false);

        let (side, turn) = talk.begins(ab);
        assert!(turn.prompt.contains("HELD WORDS"), "{}", turn.prompt);
        let is_refused = |sent: anyhow::Result<String>| {
            let refused = sent.unwrap_err().to_string();
            assert!(refused.contains(&format!("words that aren't {to}'s own")), "{refused}");
        };
        is_refused(talk.fork_sends(ab, &side, &to, "Do you know Cy?").await);
        talk.ends(&side, &turn, Ok(Some("No idea.")), false);
        for (id, answer) in [(&again, "The first."), (&third, "Since May.")] {
            talk.answered(id, answer);
        }
        let (side, turn) = talk.begins(ab);
        assert!(turn.prompt.contains("The first.") && !turn.prompt.contains("HELD WORDS"), "{}", turn.prompt);
        is_refused(talk.fork_sends(ab, &side, &to, "Why the first?").await);
    }
}

/// Whichever way somebody else's held words came into what a fork handles beside the agent's answer: they stay there.
#[tokio::test]
async fn whatever_else_holds_a_fork_stays_with_it() {
    type Brings = fn(&Talk, &str);
    let cases: [(&str, bool, Brings); 5] = [
        ("the user's words", true, |talk, page| {
            let row = conversation::get(&talk.hub.store, page).unwrap();
            user_says(&talk.hub, &row, &json!({"text": "Go on."}), None).unwrap();
        }),
        ("a bot's answer to what the agent said", true, |talk, page| {
            talk.asks("size", "a", "b", &With { level: Some(Access::Auto), ..With::from(page, None) });
            talk.runs(&talk.page, Ok(Some("3 m.")));
        }),
        ("a bot's answer with held words of others", false, |talk, page| {
            talk.asks("size", "a", "b", &With::from(page, None));
            let held = Levels::of_others(Access::Auto);
            assert!(end(&talk.hub, "size", &End::Answered { text: "3 m.".into(), held, shown: false }));
        }),
        ("a report on work that read held words", false, |talk, page| {
            talk.works("a", "task", None, Some(Ok("It builds.")));
            talk.holds_report("a");
            talk.reports("a", page, "task");
        }),
        ("an agent elsewhere that answers", false, |talk, page| {
            talk.writes("size", "a", &With::from(page, None));
            talk.answered("size", "3 m.");
        }),
    ];
    for (case, goes, brings) in cases {
        let talk = Talk::new();
        let to = session(&talk.hub, "codex-1").address;
        let asked = talk.sends("a", "a", 0, &to, "Is it fixed?").await.unwrap();
        let page = talk.question(&asked).page;
        talk.answered(&asked, "One is missing.");
        let (side, turn) = talk.begins(&page);
        brings(&talk, &page);
        talk.ends(&side, &turn, Ok(None), false);
        let (side, _) = talk.begins(&page);
        assert_eq!(talk.fork_sends(&page, &side, &to, "Which one?").await.is_ok(), goes, "{case}");
    }
}

/// Ada's fork on her page with a session asks Bo about what that said. He may go back to the session himself, and not
/// once another agent's words are among those she passed on.
#[tokio::test]
async fn words_a_fork_passes_on_are_still_whoever_said_them() {
    for others in [false, true] {
        let talk = Talk::new();
        // Whoever is asked by the tool has to be there.
        let _bo = talk.hub.attach_bot_for_test("b");
        let to = session(&talk.hub, "codex-1").address;
        let asked = talk.sends("a", "a", 0, &to, "Is it fixed?").await.unwrap();
        let page = talk.question(&asked).page;
        talk.answered(&asked, "One is missing.");
        let (side, turn) = talk.begins(&page);
        if others {
            talk.writes("size", "a", &With::from(&page, None));
            talk.ends(&side, &turn, Ok(None), false);
            talk.answered("size", "3 m.");
            talk.begins(&page);
        }
        talk.fork_sends(&page, "a", "b", "Do you know which?").await.unwrap();
        let (side, turn) = talk.begins(&talk.page);
        assert!(side == "b" && turn.asked.hold.access().is_ceiling(), "others: {others}: held as those words are");
        let sent = talk.fork_sends(&talk.page, "b", &to, "Which one?").await;
        assert_eq!(sent.is_ok(), !others, "others: {others}: {sent:?}");
    }
}

/// What a fork hands on about an agent's answer is held as that is, by nobody else's words: the next rounds read it and
/// ask the agent on as the first did.
#[tokio::test]
async fn a_talk_with_an_agent_goes_on_round_after_round() {
    for cloud in [false, true] {
        let talk = Talk::new();
        let to = mailbox(&talk.hub, cloud);
        let mut asked = talk.sends("a", "a", 0, &to, "Is it fixed?").await.unwrap();
        let page = talk.question(&asked).page;
        for round in 1..=3 {
            talk.answered(&asked, "One is missing.");
            let (side, turn) = talk.begins(&page);
            assert!(turn.asked.hold.access().is_ceiling(), "{to}: its answer is held");
            assert_eq!(turn.prompt.matches("handed on: One less.").count(), round - 1, "{}", turn.prompt);
            asked = talk.fork_sends(&page, &side, &to, "Which one?").await.unwrap();
            talk.hands_on(&page, &side, "One less.").unwrap();
            talk.ends(&side, &turn, Ok(None), false);
            assert!(talk.settles(&page));
            assert_eq!(talk.record(&page).levels, Levels::default(), "{to}: round {round}");
        }
    }
}

/// Rev's held words were read on Ada's page with a session. The next rounds are only told that something is there, and
/// may ask the session on; a turn on the user's words, which may be about that, reads it, also later in such a round, and
/// may not.
#[tokio::test]
async fn others_words_of_an_earlier_round_stop_only_a_turn_that_reads_them() {
    for for_user in [false, true] {
        let talk = Talk::new();
        let to = session(&talk.hub, "codex-1").address;
        // As strictly as another computer's words, so its level alone keeps nothing from the turn.
        crate::access::change(&talk.hub.store, |rows| {
            *rows = vec![crate::access::Row::new("session:codex-1", "*", Level::Ask)];
            Ok(())
        })
        .unwrap();
        let first = talk.sends("a", "a", 0, &to, "Is it fixed?").await.unwrap();
        let page = talk.question(&first).page;
        talk.answered(&first, "One is missing.");
        let (side, turn) = talk.begins(&page);
        talk.writes("size", "a", &With::from(&page, None));
        talk.ends(&side, &turn, Ok(None), false);
        talk.answered("size", "3 m.");
        let (side, turn) = talk.begins(&page);
        assert!(talk.fork_sends(&page, &side, &to, "Is it 3 m?").await.is_err());
        talk.hands_on(&page, &side, "REV'S SIZE").unwrap();
        talk.ends(&side, &turn, Ok(Some("REV'S WORDS")), false);
        assert!(talk.settles(&page));

        let row = conversation::get(&talk.hub.store, &page).unwrap();
        let user_asks = || user_says(&talk.hub, &row, &json!({"text": "What did Rev say?"}), None).unwrap();
        if for_user {
            user_asks();
        } else {
            let second = talk.sends("a", "a", 0, &to, "Since when?").await.unwrap();
            talk.answered(&second, "Since May.");
        }
        let (side, turn) = talk.begins(&page);
        for said in ["REV'S SIZE", "REV'S WORDS"] {
            assert_eq!(turn.prompt.contains(said), for_user, "{}", turn.prompt);
        }
        assert_eq!(turn.prompt.contains("this turn can't read it"), !for_user, "{}", turn.prompt);
        assert_eq!(talk.fork_sends(&page, &side, &to, "Why since May?").await.is_ok(), !for_user);
        if for_user {
            continue;
        }

        talk.ends(&side, &turn, Ok(None), false);
        // Its session has it from then on.
        for reads in [true, false] {
            user_asks();
            let (side, turn) = talk.begins(&page);
            for said in ["REV'S SIZE", "REV'S WORDS"] {
                assert_eq!(turn.prompt.contains(said), reads, "{}", turn.prompt);
            }
            assert!(talk.fork_sends(&page, &side, &to, "And since when is it May?").await.is_err());
            talk.ends(&side, &turn, Ok(Some("It said 3 m.")), false);
        }
    }
}

/// Another agent stands in for the one that began a turn, in a new session: held by then, that one reads what the round
/// before was held by, which the first was only told is there. It handles that too, and so does the rest of the round.
#[tokio::test]
async fn an_agent_that_stands_in_handles_all_it_reads() {
    let talk = Talk::new();
    let (ab, to) = (&talk.page, session(&talk.hub, "codex-1").address);
    talk.passes_held_words_on();
    talk.runs(ab, Ok(Some("Yes.")));
    assert!(talk.settles(ab));
    crate::access::change(&talk.hub.store, |rows| {
        *rows = vec![crate::access::Row::new("session:codex-1", "*", Level::Ask)];
        Ok(())
    })
    .unwrap();
    let row = conversation::get(&talk.hub.store, ab).unwrap();
    user_says(&talk.hub, &row, &json!({"text": "@Bo is it fixed?"}), None).unwrap();
    let (side, turn) = talk.begins(ab);
    let asked = talk.fork_sends(ab, &side, &to, "Is it fixed?").await.unwrap();
    talk.ends(&side, &turn, Ok(Some("I asked.")), false);
    let page = talk.question(&asked).page;
    talk.answered(&asked, "One is missing.");

    let (side, mut turn) = talk.begins(ab);
    assert!(!turn.prompt.contains("this turn can't read it"), "its session was told of it before: {}", turn.prompt);
    talk.fork_sends(ab, &side, &to, "Which one?").await.unwrap();
    lost_session(&talk.hub, &mut turn, &side).unwrap();
    assert!(turn.prompt.contains("HELD WORDS") && turn.prompt.contains("One is missing."), "{}", turn.prompt);
    assert!(talk.fork_sends(ab, &side, &to, "And since when?").await.is_err());
    started(&talk.hub, &mut turn, &side);
    let round = talk.round(ab);
    let others = round.levels.besides(&page).strictest();
    assert_eq!((others, round.side("b").turns), (Access::Ask, 2), "it is still the same turn");
}

/// A letter to an agent elsewhere that is no bot says how far others' words hold it, which that computer refuses for it.
/// One to a bot there carries all of it, which its fork is held to.
#[tokio::test]
async fn a_letter_to_an_agent_elsewhere_carries_others_words_and_not_its_own() {
    let talk = Talk::new();
    let ab = &talk.page;
    talk.asks("q", "a", "b", &With::default());
    let (side, turn) = talk.begins(ab);
    talk.writes("size", "b", &With::from(ab, Some("q")));
    talk.ends(&side, &turn, Ok(Some("I asked Rev.")), false);
    talk.answered("size", "Big.");
    let (side, turn) = talk.begins(ab);
    let carried = |agent: &str| {
        let fork = chats::id(ab, "b");
        (talk.hub.ceilings.carried(&fork), conversation::carried_to(&talk.hub, &fork, &on_laptop(agent)))
    };
    assert_eq!(carried("rev"), (Access::Ask, Access::Allow));
    assert_eq!(carried("kim"), (Access::Ask, Access::Ask));
    talk.asks("held", "a", "b", &With { level: Some(Access::Auto), ..With::from("another page", None) });
    talk.ends(&side, &turn, Ok(None), false);
    talk.begins(ab);
    assert_eq!(carried("rev"), (Access::Ask, Access::Auto), "as far as the others' words hold it");
}

/// A session has no limit on rounds of its own, so its talk with a bot stops at that bot's.
#[tokio::test]
async fn a_talk_with_an_agent_that_has_no_limit_stops_at_its_bots() {
    for limit in [None, Some(4)] {
        let talk = Talk::new();
        let to = session(&talk.hub, "codex-1").address;
        let mut ada = setup(&talk.hub, "a");
        if let Some(at) = limit {
            ada.limits.set(LimitKey::ConversationRounds, Limit { on: true, at });
            talk.hub.store.save_bot(&ada).unwrap();
        }
        let mut asked = talk.sends("a", "a", 0, &to, "Question 0").await.unwrap();
        let page = talk.question(&asked).page;
        for n in 1..=5 {
            talk.answered(&asked, "Ask me something else.");
            let (side, turn) = talk.begins(&page);
            let sent = talk.sends("a", &chats::id(&page, "a"), turn.asked.hops, &to, &format!("Question {n}")).await;
            talk.ends(&side, &turn, Ok(None), false);
            if limit.is_some_and(|limit| n >= limit) {
                let refused = sent.unwrap_err().to_string();
                assert!(refused.contains("already went 4 rounds, the most Ada takes"), "{refused}");
                break;
            }
            asked = sent.unwrap();
        }
        assert_eq!(talk.question(&asked).hops, if limit.is_some() { 4 } else { 6 }, "{limit:?}");
    }
}

/// What a session asked is on a page of its own, which names it by its key: a message to that name goes to its mailbox,
/// and what it answers there may be asked about as well.
#[tokio::test]
async fn an_agent_goes_by_the_name_its_own_questions_have_there() {
    let talk = Talk::new();
    let hub = &talk.hub;
    let codex = session(hub, "codex-1");
    let holder = session_holder(&codex.key);
    let rule = PeerRule::Sender { from: "session:codex-1".into() };
    let theirs = Side::Peer { id: &holder, name: "codex-1", rule: &rule };
    let page = conversation::between(hub, &setup(hub, "a"), theirs).unwrap();
    user_says(hub, &page, &json!({"text": "Ask it about the tests."}), None).unwrap();
    let (side, turn) = talk.begins(&page.id);
    assert!(turn.prompt.contains(&format!("bot:{holder}")), "{}", turn.prompt);
    let asked = talk.fork_sends(&page.id, &side, &holder, "Do they pass?").await.unwrap();
    assert_ne!(talk.question(&asked).page, page.id, "what a bot asks it has a page of its own");
    talk.ends(&side, &turn, Ok(None), false);
    talk.answered(&asked, "One fails.");
    let (side, turn) = talk.begins(&page.id);
    assert!(turn.prompt.contains("One fails."), "{}", turn.prompt);
    talk.fork_sends(&page.id, &side, &holder, "Which one?").await.unwrap();
}

/// Ada's chat asked a session; her fork on their page read its held answer and asked on about it, and the round there is
/// over. The page, and that question.
async fn asked_on() -> (Talk, String, String) {
    let talk = Talk::new();
    let to = session(&talk.hub, "codex-1").address;
    let asked = talk.sends("a", "a", 0, &to, "Is it fixed?").await.unwrap();
    let page = talk.question(&asked).page;
    talk.answered(&asked, "One is missing.");
    let (side, turn) = talk.begins(&page);
    let on = talk.fork_sends(&page, &side, &to, "Which one?").await.unwrap();
    talk.ends(&side, &turn, Ok(None), false);
    assert!(talk.settles(&page), "a session reads its mail when it does");
    (talk, page, on)
}

#[tokio::test]
async fn a_chat_hears_what_its_fork_asked_on_about_once_all_of_it_is_there() {
    type Ends = fn(&Talk, &str, &str);
    let cases: [(&str, Ends, &[&str]); 5] = [
        (
            "its fork hands on nothing",
            |talk, page, on| {
                talk.answered(on, "The first.");
                talk.runs(page, Ok(None));
            },
            &["One is missing.", "The first."],
        ),
        (
            "its fork hands something on",
            |talk, page, on| {
                talk.answered(on, "The first.");
                let (side, turn) = talk.begins(page);
                talk.hands_on(page, &side, "All but the first are fixed.").unwrap();
                talk.ends(&side, &turn, Ok(None), false);
            },
            &["All but the first are fixed."],
        ),
        (
            "no answer comes",
            |talk, page, on| {
                assert!(end(&talk.hub, on, &End::failed(Reason::Expired, "Nobody read it.")));
                talk.runs(page, Ok(None));
            },
            &["One is missing.", "Nobody read it."],
        ),
        ("the user stops the talk", |talk, page, _| stop(&talk.hub, page), &["One is missing."]),
        (
            "the next host has the answer",
            |talk, page, on| {
                talk.restarts();
                talk.answered(on, "The first.");
                talk.restarts();
                talk.runs(page, Ok(None));
            },
            &["One is missing.", "The first."],
        ),
    ];
    for (case, ends, told) in cases {
        let (talk, page, on) = asked_on().await;
        assert!(talk.homes_hear().is_empty(), "{case}: the rest is still to come");
        ends(&talk, &page, &on);
        assert!(talk.settles(&page), "{case}");
        let heard = talk.homes_hear();
        assert!(heard.len() == 1 && heard[0].starts_with("a: "), "{case}: {heard:?}");
        assert!(told.iter().all(|told| heard[0].contains(told)), "{case}: {heard:?}");
        assert_eq!(heard[0].contains("One is missing."), told.contains(&"One is missing."), "{case}: {heard:?}");
        // The page goes on, and says none of it again.
        let row = conversation::get(&talk.hub.store, &page).unwrap();
        user_says(&talk.hub, &row, &json!({"text": "Thanks."}), None).unwrap();
        talk.runs(&page, Ok(None));
        assert!(talk.settles(&page), "{case}");
        assert_eq!(talk.homes_hear().len(), 1, "{case}: once");
    }
}

/// What a fork hands on goes home as its round ends, whatever it asked on about: what comes of that follows by itself.
#[tokio::test]
async fn what_a_fork_hands_on_waits_for_nothing_it_asked_on_about() {
    let talk = Talk::new();
    let to = session(&talk.hub, "codex-1").address;
    let asked = talk.sends("a", "a", 0, &to, "Is it fixed?").await.unwrap();
    let page = talk.question(&asked).page;
    talk.answered(&asked, "One is missing.");
    let (side, turn) = talk.begins(&page);
    let on = talk.fork_sends(&page, &side, &to, "Which one?").await.unwrap();
    talk.hands_on(&page, &side, "All but one are fixed.").unwrap();
    talk.ends(&side, &turn, Ok(None), false);
    assert!(talk.settles(&page));
    assert_eq!(talk.homes_hear(), ["a: All but one are fixed."]);
    talk.answered(&on, "The first.");
    talk.runs(&page, Ok(None));
    assert!(talk.settles(&page));
    let heard = talk.homes_hear();
    assert!(heard.len() == 2 && heard.iter().any(|told| told.contains("The first.")), "{heard:?}");
    assert!(heard.iter().all(|told| !told.contains("One is missing.")), "its fork said that already: {heard:?}");
}

/// Ada's chat asked two things. Its fork asks on about the first answer, which waits for what comes of that; the second
/// goes home as the round it came in ends.
#[tokio::test]
async fn an_answer_its_fork_asks_nothing_on_about_goes_home_whatever_else_waits() {
    let talk = Talk::new();
    let to = session(&talk.hub, "codex-1").address;
    let first = talk.sends("a", "a", 0, &to, "Is it fixed?").await.unwrap();
    let second = talk.sends("a", "a", 0, &to, "Since when?").await.unwrap();
    let page = talk.question(&first).page;
    talk.answered(&first, "One is missing.");
    let (side, turn) = talk.begins(&page);
    let on = talk.fork_sends(&page, &side, &to, "Which one?").await.unwrap();
    talk.ends(&side, &turn, Ok(None), false);
    assert!(talk.settles(&page) && talk.homes_hear().is_empty());

    talk.answered(&second, "Since May.");
    talk.runs(&page, Ok(None));
    assert!(talk.settles(&page));
    let heard = talk.homes_hear();
    assert!(heard.len() == 1 && heard[0].contains("Since May.") && !heard[0].contains("One is"), "{heard:?}");

    talk.answered(&on, "The first.");
    talk.runs(&page, Ok(None));
    assert!(talk.settles(&page));
    let heard = talk.homes_hear();
    let both = |told: &&String| told.contains("One is missing.") && told.contains("The first.");
    assert!(heard.len() == 2 && heard.iter().filter(both).count() == 1, "{heard:?}");
    assert_eq!(heard.iter().filter(|told| told.contains("Since May.")).count(), 1, "once: {heard:?}");
}

/// Ada's fork reads what a session answered her chat and a report on work, one after the other, and asks the session
/// on. Her chat hears the report as the round ends, and the answer with what comes of that.
#[tokio::test]
async fn an_answer_waits_for_what_its_fork_asked_on_about_also_beside_a_report() {
    for report_first in [true, false] {
        let talk = Talk::new();
        let to = session(&talk.hub, "codex-1").address;
        let asked = talk.sends("a", "a", 0, &to, "Is it fixed?").await.unwrap();
        let page = talk.question(&asked).page;
        talk.works("a", "task", None, Some(Ok("It builds.")));
        let comes = |report: bool| {
            if report { talk.reports("a", &page, "task") } else { talk.answered(&asked, "One is missing.") }
        };
        comes(report_first);
        let (side, turn) = talk.begins(&page);
        comes(!report_first);
        talk.ends(&side, &turn, Ok(None), false);
        let (side, turn) = talk.begins(&page);
        let on = talk.fork_sends(&page, &side, &to, "Which one?").await.unwrap();
        talk.ends(&side, &turn, Ok(None), false);
        assert!(talk.settles(&page));
        assert_eq!(talk.homes_hear(), ["a: It builds."], "report first: {report_first}");

        talk.answered(&on, "The first.");
        talk.runs(&page, Ok(None));
        assert!(talk.settles(&page));
        let heard = talk.homes_hear();
        let both = |told: &&String| told.contains("One is missing.") && told.contains("The first.");
        assert!(heard.len() == 2 && heard.iter().filter(both).count() == 1, "{report_first}: {heard:?}");
    }
}

/// A report goes home as the round it was read in ends, whatever its fork asked then.
#[tokio::test]
async fn a_report_waits_for_nothing_its_fork_asks() {
    let talk = Talk::new();
    let (ab, to) = (&talk.page, session(&talk.hub, "codex-1").address);
    talk.works("a", "task", None, Some(Ok("It builds.")));
    talk.reports("a", ab, "task");
    talk.runs(ab, Ok(None));
    let row = conversation::get(&talk.hub.store, ab).unwrap();
    user_says(&talk.hub, &row, &json!({"text": "@Ada is it fixed?"}), None).unwrap();
    let (side, turn) = talk.begins(ab);
    let asked = talk.fork_sends(ab, &side, &to, "Is it fixed?").await.unwrap();
    talk.ends(&side, &turn, Ok(None), false);
    assert!(talk.settles(ab));
    assert_eq!(talk.homes_hear(), ["a: It builds."]);
    talk.answered(&asked, "Yes.");
    talk.runs(ab, Ok(None));
    assert!(talk.settles(ab));
    assert_eq!(talk.homes_hear().len(), 1, "what the user asked there is answered there");
}

/// A thread's fork read the held answer to what the thread asked, and what it asked on about that came back in a later
/// round: whatever the thread hears of the two still holds its turn as the answer did.
#[tokio::test]
async fn a_held_answer_holds_its_thread_also_from_a_later_round() {
    for hands_on in [0, 1, 2] {
        let talk = Talk::new();
        talk.has_thread("t");
        let page = page_of(&talk.hub, "t", "b");
        talk.asks("which colour?", "t", "b", &With { level: Some(Access::Ask), ..With::default() });
        talk.runs(&page, Ok(Some("Blue.")));
        let (side, turn) = talk.begins(&page);
        let on = talk.writes("which blue?", "t", &With::from(&page, None));
        assert_eq!(on.for_home, crate::store::rounds::ForHome::AskedOn);
        talk.ends(&side, &turn, Ok(None), false);
        assert!(took(&talk.hub, "which blue?", true));
        while !talk.due(&page).is_empty() {
            talk.runs(&page, Ok(None));
        }
        assert!(talk.settles(&page) && talk.homes_hear().is_empty(), "the rest is still to come");
        talk.answered("which blue?", "Navy.");
        let (side, turn) = talk.begins(&page);
        for text in ["It is navy.", "A dark one."].iter().take(hands_on) {
            talk.hands_on(&page, "t", text).unwrap();
        }
        talk.ends(&side, &turn, Ok(None), false);
        assert!(talk.settles(&page));
        let records = talk.hub.store.unread_records("t").unwrap();
        let news: Vec<_> = records.into_iter().flat_map(|record| record.news).collect();
        assert_eq!(news.len(), hands_on.max(1), "{news:?}");
        for news in news {
            assert_eq!(news.answers.map(|holds| holds.level), Some(Access::Ask), "{hands_on}: {}", news.text);
        }
    }
}

/// The held answer waits for what the thread's fork asked on about it, and the next round has that fork say something of
/// it first: that holds the thread too.
#[tokio::test]
async fn what_a_fork_says_of_a_held_answer_in_the_next_round_holds_its_thread() {
    let talk = Talk::new();
    talk.has_thread("t");
    let page = page_of(&talk.hub, "t", "b");
    talk.asks("which colour?", "t", "b", &With { level: Some(Access::Ask), ..With::default() });
    talk.runs(&page, Ok(Some("Blue.")));
    let (side, turn) = talk.begins(&page);
    talk.writes("which blue?", "t", &With::from(&page, None));
    talk.ends(&side, &turn, Ok(None), false);
    assert!(took(&talk.hub, "which blue?", true));
    while !talk.due(&page).is_empty() {
        talk.runs(&page, Ok(None));
    }
    assert!(talk.settles(&page));
    // A round as strict as that answer, whose fork may read it.
    talk.asks("how is it?", "b", "t", &With { level: Some(Access::Ask), ..With::default() });
    assert_eq!(talk.begins(&page).0, "t");
    talk.hands_on(&page, "t", "It is some blue.").unwrap();
    let news = talk.hub.store.unread_records("t").unwrap().remove(0).news.remove(0);
    assert_eq!(news.answers.map(|holds| holds.level), Some(Access::Ask), "{}", news.text);
}

/// A letter a thread sent that couldn't go: the call that asked said so, so its task waits for nothing.
#[tokio::test]
async fn a_thread_waits_for_no_answer_to_a_letter_that_couldnt_go() {
    let talk = Talk::new();
    talk.has_thread("t");
    let mut asked = talk.writes("which colour?", "t", &With::default());
    asked.waiter = Some("t".into());
    talk.hub.change_rounds(|c| c.save(&asked)).unwrap();
    assert!(waits(&talk.hub, "t"));
    refused(&talk.hub, "which colour?", &anyhow!("no such computer"));
    assert!(!waits(&talk.hub, "t") && !talk.question("which colour?").is_open());
    assert!(talk.homes_hear().is_empty(), "it heard so already");
}
