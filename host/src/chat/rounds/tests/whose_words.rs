//! A round notes whose words hold it, however these come in: what goes on from there carries them apart, so an answer
//! holds nothing where it came from and an agent that nothing can hold hears only its own (`asks_on`).

use super::*;
use crate::chat::team::BotReply;

/// [`With`], in words held to Ask that were said where it is asked from.
fn held(from: With<'_>) -> With<'_> {
    With { level: Some(Access::Ask), ..from }
}

/// Rev's answer repeats what others had told Rev, in a round that Cy's words hold as strictly already.
#[tokio::test]
async fn what_an_answer_brings_is_noted_also_where_the_round_is_held_as_strictly() {
    let talk = Talk::new();
    let ac = page_of(&talk.hub, "a", "c");
    talk.asks("first", "c", "a", &held(With::default()));
    talk.begins(&ac);
    let page = talk.writes("size", "a", &held(With::from(&ac, Some("first")))).page;
    assert_eq!(talk.round(&page).levels, Levels::from(&ac, Access::Ask));
    let others = Levels::of_others(Access::Ask);
    assert!(end(&talk.hub, "size", &End::Answered { text: "Big.".into(), held: others.clone(), shown: false }));
    assert_eq!(talk.round(&page).levels.besides(&ac), others);
}

/// The user quotes what Ada's fork on Cy's page had asked Bo in an earlier round. Dee's words hold this one as strictly.
#[tokio::test]
async fn a_message_quoted_from_an_earlier_round_is_still_whoever_said_it() {
    let talk = Talk::new();
    let (ab, ac, ad) = (&talk.page, page_of(&talk.hub, "a", "c"), page_of(&talk.hub, "a", "d"));
    for (id, from, page) in [("first", "c", &ac), ("second", "d", &ad)] {
        talk.asks(id, from, "a", &held(With::default()));
        talk.begins(page);
    }
    let old = talk.asks("OLD QUESTION", "a", "b", &held(With::from(&ac, Some("first")))).entry;
    talk.runs(ab, Ok(Some("Yes.")));
    assert!(talk.settles(ab));

    talk.asks("another", "a", "b", &held(With::from(&ad, Some("second"))));
    let row = conversation::get(&talk.hub.store, ab).unwrap();
    let quote = crate::chat::replies::quote(&talk.hub.store, ab, &old, None).unwrap();
    user_says(&talk.hub, &row, &json!({"text": "@Bo and this?", "replyTo": quote})).unwrap();
    let (_, turn) = talk.begins(ab);
    assert!(turn.prompt.contains("OLD QUESTION"), "{}", turn.prompt);
    assert_eq!(talk.round(ab).levels, Levels::from(&ac, Access::Ask).with(&Levels::from(&ad, Access::Ask)));
}

/// This computer's own row holds a turn on the words of its own bots, and goes no further than that turn. What it reads
/// of an earlier round does: Ada's fork on Cy's page had asked Bo in held words.
#[tokio::test]
async fn words_of_an_earlier_round_go_with_what_a_turn_under_the_own_row_sends_on() {
    let talk = Talk::new();
    let (ab, ac) = (&talk.page, page_of(&talk.hub, "a", "c"));
    talk.asks("first", "c", "a", &held(With::default()));
    talk.begins(&ac);
    talk.asks("OLD QUESTION", "a", "b", &held(With::from(&ac, Some("first"))));
    talk.runs(ab, Ok(Some("Yes.")));
    assert!(talk.settles(ab));

    crate::access::set_local(&talk.hub.store, Level::Ask).unwrap();
    talk.asks("colour", "a", "b", &With::default());
    talk.runs(ab, Ok(Some("Blue.")));
    let (side, turn) = talk.begins(ab);
    assert!(side == "a" && turn.prompt.contains("OLD QUESTION"), "{side}: {}", turn.prompt);
    assert_eq!((turn.asked.hold.row, turn.asked.hold.without_row()), (Access::Ask, Access::Ask));
    assert_eq!(talk.round(ab).levels, Levels::from(&ac, Access::Ask));
}

/// What a fork hands on under this computer's own row is no stricter for it on the page: a later round reads it as
/// freely as it was said, so what that sends on is held by nothing.
#[tokio::test]
async fn what_was_handed_on_under_the_own_row_holds_no_later_round() {
    let talk = Talk::new();
    let page = &talk.page;
    crate::access::set_local(&talk.hub.store, Level::Ask).unwrap();
    for round in 1..=2 {
        talk.asks(&format!("q{round}"), "a", "b", &With::default());
        let (side, turn) = talk.begins(page);
        assert_eq!(turn.prompt.contains("handed on: We sell shoes."), round == 2, "{}", turn.prompt);
        assert_eq!((turn.asked.hold.row, turn.asked.hold.without_row()), (Access::Ask, Access::Allow));
        talk.hands_on(page, &side, "We sell shoes.").unwrap();
        talk.ends(&side, &turn, Ok(Some("Shoes.")), false);
        talk.runs(page, Ok(None));
        assert!(talk.settles(page));
        assert_eq!(talk.record(page).levels, Levels::default(), "round {round}");
    }
}

/// The user stops a page and writes there at once, while the turn that others' held words hold still winds down. What it
/// says there then is held as its own round was, and nothing of it goes on to anybody else.
#[tokio::test]
async fn a_stopped_turns_last_words_are_held_as_its_own_round_was() {
    let talk = Talk::new();
    let (hub, ac) = (&talk.hub, page_of(&talk.hub, "a", "c"));
    talk.has_session(&ac, "a");
    let first = talk.asks("first", "c", "a", &held(With::default()));
    let (side, stopped) = talk.begins(&ac);
    stop(hub, &ac);
    let page = conversation::get(&hub.store, &ac).unwrap();
    user_says(hub, &page, &json!({"text": "@Cy what now?"})).unwrap();
    assert_eq!((talk.round(&ac).n, talk.round(&ac).levels), (2, Levels::default()));

    assert!(talk.hands_on(&ac, &side, "LATE").is_err());
    let sends = json!({"to": "bot:c", "text": "LATE"});
    let refused = crate::chat::send::call(hub, &chats::id(&ac, &side), &sends).await.unwrap_err();
    assert!(refused.to_string().contains("the user stopped this conversation"), "{refused}");
    // One on its way already as the user wrote joins their round, which its words hold.
    let _cy = hub.attach_bot_for_test("c");
    let late = talk.fork_sends(&ac, &side, "c", "LATE").await.unwrap();
    assert_eq!((talk.question(&late).asked, talk.round(&ac).levels), (first.asked.clone(), first.asked));

    talk.ends(&side, &stopped, Ok(Some("LAST WORDS")), false);
    let last = hub.store.messages_after(&Lane::main(&ac), 0, 9).unwrap().pop().unwrap();
    assert_eq!((last.data["text"].as_str(), work::level::of(&last.data)), (Some("LAST WORDS"), Access::Ask));
}

/// A report answers by itself where the turn that was to read it couldn't start.
#[tokio::test]
async fn a_report_no_turn_could_read_answers_held_as_it_was() {
    let talk = Talk::new();
    let page = &talk.page;
    talk.asks("q", "a", "b", &With::default());
    let (side, turn) = talk.begins(page);
    talk.works("b", "task", Some("q"), None);
    talk.ends(&side, &turn, Ok(Some("It takes a build.")), false);
    talk.works("b", "task", Some("q"), Some(Ok("Built: 42.")));
    talk.holds_report("b");
    talk.reports("b", page, "task");
    let (side, _, turn) = talk.takes_up(page);
    talk.ends(&side, &turn, Err("its agent isn't installed"), false);
    let q = talk.question("q");
    assert_eq!((q.answer.as_deref(), q.others()), (Some("Built: 42."), Levels::of_others(Access::Ask)));
}

/// Work for a question asked on the page itself comes back in a later round, in a report nothing holds. Its turn is to
/// answer that question, so it reads it again, held as it was.
#[tokio::test]
async fn a_report_is_read_held_as_the_question_it_answers_was_on_the_same_page() {
    let talk = Talk::new();
    let page = &talk.page;
    let q = talk.asks("OLD QUESTION", "a", "b", &held(With::from(page, None)));
    let (side, turn) = talk.begins(page);
    talk.works("b", "task", Some(&q.id), None);
    talk.ends(&side, &turn, Ok(Some("It takes a build.")), false);
    assert_eq!(talk.runs(page, Ok(None)).0, "a", "her fork hears that it is under way");
    assert!(talk.question(&q.id).waits() && talk.settles(page));

    talk.works("b", "task", Some(&q.id), Some(Ok("Built: 42.")));
    talk.reports("b", page, "task");
    let (side, turn) = talk.begins(page);
    assert!(side == "b" && !turn.prompt.contains(group::WITHHELD), "{side}: {}", turn.prompt);
    assert_eq!((turn.asked.hold.access(), talk.round(page).levels), (Access::Ask, q.asked));
}

/// Why a question failed may repeat what others had said to whoever was to answer it, or what its work had read. Ada,
/// whom nothing holds, hears it only where that isn't held either; the user sees it on the page.
#[tokio::test]
async fn why_a_question_failed_is_told_only_where_nothing_it_may_repeat_is_held() {
    type Fails = fn(&Talk, Access);
    let turn: Fails = |talk, level| {
        let ad = page_of(&talk.hub, "a", "d");
        talk.asks("first", "d", "a", &With::default());
        talk.begins(&ad);
        talk.asks("another", "a", "b", &With { level: Some(level), ..With::from(&ad, Some("first")) });
        talk.runs(&talk.page, Err("no such file: SECRET"));
    };
    let work: Fails = |talk, level| {
        let (side, turn) = talk.begins(&talk.page);
        talk.works("b", "task", Some("q"), None);
        talk.ends(&side, &turn, Ok(Some("It takes a build.")), false);
        talk.works("b", "task", Some("q"), Some(Err("no such file: SECRET")));
        if level.is_ceiling() {
            talk.holds_report("b");
        }
        talk.reports("b", &talk.page, "task");
        talk.runs(&talk.page, Ok(None));
    };
    for (what, fails) in [("its turn", turn), ("its work", work)] {
        for level in [Access::Ask, Access::Allow] {
            let talk = Talk::new();
            talk.asks("q", "a", "b", &With::default());
            fails(&talk, level);
            let q = talk.question("q");
            assert_eq!((q.state, q.held.strictest()), (State::Failed, level), "{what}");
            assert!(q.detail.as_ref().is_some_and(|why| why.contains("SECRET")), "{what}: for the user");
            let heard = BotReply::of(&talk.hub, &q, "a");
            let told = heard.original();
            assert_eq!(told.contains("SECRET"), !level.is_ceiling(), "{what}: {told}");
            assert_eq!((heard.hold().access(), q.level()), (Access::Allow, Access::Allow), "{what}: {told}");
        }
    }
}

/// How a task ended stands on its page held as its report is: it holds the round it is said in. Later, only a turn that
/// may read an earlier round's held words does, such as one on the user's words that is held as strictly.
#[tokio::test]
async fn how_a_task_ended_is_held_on_its_page_as_its_report_is() {
    for held in [Access::Ask, Access::Allow] {
        let talk = Talk::new();
        let page = &talk.page;
        talk.works("b", "task", None, Some(Ok("Built: 42.")));
        if held == Access::Ask {
            talk.holds_report("b");
        }
        talk.reports("b", page, "task");
        talk.runs(page, Err("the agent crashed"));
        let line = talk.hub.store.messages_after(&Lane::main(page), 0, 9).unwrap().pop().expect("how it ended");
        assert_eq!(line.data["text"], "Finished: Build\n\nBuilt: 42.");
        assert_eq!(work::level::of(&line.data), held);

        // Whether a prompt has the line's words, and whether it only says that something is there.
        let shows = |prompt: &str| (prompt.contains("Built: 42."), prompt.contains(group::WITHHELD));
        for (id, reads, level) in [("same", true, held), ("next", held == Access::Allow, Access::Allow)] {
            talk.asks(id, "b", "a", &With::default());
            let (side, turn) = talk.begins(page);
            assert_eq!((shows(&turn.prompt), turn.asked.hold.access()), ((reads, !reads), level), "{id} {held:?}");
            talk.ends(&side, &turn, Ok(Some("Yes.")), false);
            if level == Access::Ask {
                // Bo's fork reads the held answer.
                talk.runs(page, Ok(None));
            }
            assert!(talk.settles(page));
        }
        crate::access::set_local(&talk.hub.store, Level::Ask).unwrap();
        let row = conversation::get(&talk.hub.store, page).unwrap();
        user_says(&talk.hub, &row, &json!({"text": "What came of it?"})).unwrap();
        assert_eq!(shows(&talk.begins(page).1.prompt), (true, false), "the user asks {held:?}");
    }
}

/// Bo answers Ada's second question with a message. What Ada asked first came in held words, which Ada knows and hears
/// nothing new of; but the page keeps the answer as held as the turn that gave it, for whoever reads it in a later round.
#[tokio::test]
async fn an_answer_sent_as_a_message_is_kept_on_the_page_as_held_as_its_turn_was() {
    let talk = Talk::new();
    let page = &talk.page;
    talk.asks("first", "a", "b", &held(With::default()));
    talk.asks("second", "a", "b", &With::default());
    let (side, turn) = talk.begins(page);
    let fork = chats::id(page, "b");
    let says = |text: &str, reply_to: Option<&str>| {
        let answers = answering(&talk.hub, &fork, "a", reply_to).unwrap().expect("Ada asked");
        answer(&talk.hub, &answers, text).unwrap();
        let said = talk.hub.store.messages_after(&Lane::main(page), 0, 50).unwrap().pop().expect("the answer");
        assert_eq!((said.data["text"].as_str(), said.data["level"].as_str()), (Some(text), Some("ask")));
    };
    says("It's 42.", Some("second"));
    assert_eq!(talk.question("second").held, Levels::default(), "Ada said that itself");
    talk.works("b", "task", Some("first"), None);
    says("I'm building it.", None);
    talk.ends(&side, &turn, Ok(None), false);
}
