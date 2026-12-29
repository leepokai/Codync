//! A choice card on a page: whoever asked waits for it, a round doesn't, its answer is one turn of the side that put it
//! up, and the bot's chat has a copy that stands as it does, wherever a host stops.

use super::*;
use crate::chat::decision::{self, ANSWER_WAITS, Status};
use crate::store::Entry;
use crate::store::rounds::Stands;

impl Talk {
    /// `side`'s running turn on this page asks the user `question`.
    fn asks_the_user(&self, side: &str, question: &str) -> anyhow::Result<Entry> {
        let choices = ["Red".to_owned(), "Blue".to_owned()];
        let data = decision::card(question, &choices, None, decision::Answers::OptionsOrOwnWords);
        put_up(&self.hub, &chats::id(&self.page, side), data, i64::MAX)
    }

    fn entry(&self, id: &str) -> Entry {
        self.hub.store.entry(id).expect("an entry")
    }

    /// The copy of `card` in its bot's chat.
    fn copy(&self, card: &Entry) -> Entry {
        self.entry(self.entry(&card.id).data["copy"].as_str().expect("a copy"))
    }

    /// How `card` and its copy stand.
    fn stands(&self, card: &Entry) -> (Option<Status>, Option<Status>) {
        (Status::of(&self.entry(&card.id).data), Status::of(&self.copy(card).data))
    }

    /// Bo, asked `q` by Ada, asks the user, says so and ends his turn: his card.
    fn waits_on_a_card(&self) -> Entry {
        self.asks("q", "a", "b", &With::default());
        let (side, turn) = self.begins(&self.page);
        let card = self.asks_the_user(&side, "Which colour?").unwrap();
        self.ends(&side, &turn, Ok(Some("I asked the user.")), false);
        card
    }

    async fn presses(&self, card: &Entry, option: &str) -> anyhow::Result<Value> {
        decision::respond(&self.hub, &card.id, option, None).await
    }
}

const ANSWERED: (Option<Status>, Option<Status>) = (Some(Status::Answered), Some(Status::Answered));
const EXPIRED: (Option<Status>, Option<Status>) = (Some(Status::Expired), Some(Status::Expired));

#[tokio::test]
async fn whoever_asked_waits_for_the_users_choice_and_the_round_doesnt() {
    let talk = Talk::new();
    let card = talk.waits_on_a_card();
    let (on_page, copy) = (talk.entry(&card.id), talk.copy(&card));
    assert_eq!((on_page.bot_id.as_str(), copy.bot_id.as_str()), (talk.page.as_str(), "b"));
    assert_eq!((&on_page.data["askedFor"], &copy.data["page"]["name"]), (&json!("q"), &json!("Ada")));
    assert_eq!(work::card_actor(&copy), chats::id(&talk.page, "b"), "the chat's own agent has nothing to do with it");
    assert!(talk.question("q").waits());
    assert!(talk.settles(&talk.page));

    talk.presses(&talk.copy(&card), "Blue").await.unwrap();
    assert_eq!(talk.stands(&card), ANSWERED);
    assert!(talk.presses(&card, "Red").await.is_err(), "it has its answer");
    let (side, turn) = talk.begins(&talk.page);
    assert_eq!(side, "b");
    for said in ["Which colour?", "Blue", "request q"] {
        assert!(turn.prompt.contains(said), "{}", turn.prompt);
    }
    talk.ends(&side, &turn, Ok(Some("Blue it is.")), false);
    assert_eq!(talk.question("q").state, State::Answered);
    assert!(talk.runs(&talk.page, Ok(None)).1.contains("Blue it is."));
    assert!(talk.settles(&talk.page) && talk.due(&talk.page).is_empty());
}

/// Every place a host may stop between a card and what it was asked for.
#[tokio::test]
async fn a_card_and_its_answer_outlast_the_host_at_every_step() {
    let talk = Talk::new();
    let card = talk.waits_on_a_card();
    talk.restarts();
    sweep(&talk.hub);
    assert!(talk.question("q").waits(), "the card is still to come");
    assert_eq!(talk.stands(&card), (Some(Status::Pending), Some(Status::Pending)));
    talk.presses(&card, "Red").await.unwrap();

    // Before its turn came, and while its agent was starting.
    let turn_for = |talk: &Talk| {
        let due = talk.due(&talk.page);
        due.into_iter().filter(|due| due.starts_with("b Choice")).count()
    };
    talk.restarts();
    assert_eq!(turn_for(&talk), 1);
    while talk.due(&talk.page)[0].starts_with("a ") {
        talk.runs(&talk.page, Ok(None));
    }
    talk.takes_up(&talk.page);
    talk.restarts();
    assert_eq!(turn_for(&talk), 1);

    // As it ran: it is that turn that goes on, and no other.
    talk.begins(&talk.page);
    talk.has_session(&talk.page, "b");
    talk.restarts();
    assert_eq!(turn_for(&talk), 1);
    let (side, turn) = talk.begins(&talk.page);
    talk.ends(&side, &turn, Ok(Some("Red it is.")), false);
    assert_eq!(talk.question("q").state, State::Answered);
    assert_eq!(turn_for(&talk), 0);
}

/// What the user writes on the page is the answer too, whatever it says, and its side reads it once.
#[tokio::test]
async fn the_users_own_words_on_the_page_answer_its_card() {
    let talk = Talk::new();
    let card = talk.waits_on_a_card();
    let row = setup(&talk.hub, &talk.page);
    user_says(&talk.hub, &row, &json!({"text": "@Ada is it done?"}), None).unwrap();
    assert_eq!(talk.stands(&card).0, Some(Status::Pending), "that was for Ada");
    talk.runs(&talk.page, Ok(Some("Not yet.")));

    let words = user_says(&talk.hub, &row, &json!({"text": "@Bo neither, make it green"}), None).unwrap();
    assert_eq!(talk.stands(&card), ANSWERED);
    assert_eq!(talk.due(&talk.page), [format!("b {:?}", Cause::Choice(words.id.clone()))]);
    talk.restarts();
    assert_eq!(talk.due(&talk.page), [format!("b {:?}", Cause::Choice(words.id))], "not a turn on their words too");
    let (side, prompt) = talk.runs(&talk.page, Ok(Some("Green it is.")));
    assert_eq!((side.as_str(), prompt.matches("make it green").count()), ("b", 1), "{prompt}");
    assert_eq!(talk.question("q").state, State::Answered);
}

#[tokio::test]
async fn a_stop_ends_a_card_and_an_answer_nobody_read() {
    let talk = Talk::new();
    let card = talk.waits_on_a_card();
    stop(&talk.hub, &talk.page);
    assert_eq!(talk.stands(&card), EXPIRED);
    assert!(talk.presses(&card, "Red").await.is_err());

    let talk = Talk::new();
    let card = talk.waits_on_a_card();
    talk.presses(&card, "Red").await.unwrap();
    stop(&talk.hub, &talk.page);
    assert_eq!(talk.stands(&card), EXPIRED, "it doesn't read answered");
    assert!(talk.due(&talk.page).is_empty() && talk.hub.store.open_round(&talk.page).unwrap().is_none());
}

/// A turn asks one thing, and a side's next card takes the place of the one it set for the same thing.
#[tokio::test]
async fn one_card_waits_for_each_thing_that_was_asked() {
    let talk = Talk::new();
    let first = talk.waits_on_a_card();
    talk.asks("q2", "a", "b", &With::default());
    let next = |talk: &Talk| {
        while talk.due(&talk.page)[0].starts_with("a ") {
            talk.runs(&talk.page, Ok(None));
        }
        talk.begins(&talk.page)
    };
    let (side, turn) = next(&talk);
    let second = talk.asks_the_user(&side, "Which size?").unwrap();
    assert_eq!(talk.stands(&first).0, Some(Status::Pending), "that one is for q");
    talk.ends(&side, &turn, Ok(None), false);

    talk.presses(&second, "Red").await.unwrap();
    let (side, turn) = next(&talk);
    let third = talk.asks_the_user(&side, "Which size, then?").unwrap();
    let up = decision::card("Again?", &["A".into(), "B".into()], None, decision::Answers::OptionsOrOwnWords);
    assert!(put_up(&talk.hub, &chats::id(&talk.page, &side), up, 0).is_err(), "one a turn");
    let fourth = talk.asks_the_user(&side, "And now?").unwrap();
    assert_eq!((talk.stands(&third), talk.stands(&fourth).0), (EXPIRED, Some(Status::Pending)));
    talk.ends(&side, &turn, Ok(None), false);
    assert!(talk.question("q").waits() && talk.question("q2").waits());
}

/// A card may repeat what its turn read, and so may the answer that quotes it.
#[tokio::test]
async fn an_answer_is_read_as_strictly_as_its_card_was_put_up() {
    let talk = Talk::new();
    talk.asks("q", "a", "b", &With::default());
    talk.says(&talk.page, "a", "Outside words.", Access::Ask);
    let (side, turn) = talk.begins(&talk.page);
    let card = talk.asks_the_user(&side, "Outside words?").unwrap();
    talk.ends(&side, &turn, Ok(None), false);
    assert!(talk.settles(&talk.page));
    talk.presses(&card, "Red").await.unwrap();
    assert_eq!(talk.round(&talk.page).level(), Access::Ask);
    assert_eq!(talk.begins(&talk.page).1.asked.hold.access(), Access::Ask);
}

/// A choice that comes while a turn runs there waits for it, as its card says.
#[tokio::test]
async fn a_card_says_that_its_answer_waits() {
    let talk = Talk::new();
    talk.asks("q", "a", "b", &With::default());
    let (side, turn) = talk.begins(&talk.page);
    let card = talk.asks_the_user(&side, "Which colour?").unwrap();
    talk.presses(&card, "Red").await.unwrap();
    assert_eq!(talk.copy(&card).data[ANSWER_WAITS], "other_turn");
    talk.ends(&side, &turn, Ok(Some("I asked the user.")), false);
    assert!(talk.question("q").waits(), "its answer is still to be read");
    talk.begins(&talk.page);
    assert!(talk.entry(&card.id).data[ANSWER_WAITS].is_null() && talk.copy(&card).data[ANSWER_WAITS].is_null());
}

/// The turn that was to read a choice couldn't start, as the page says: the card doesn't go on saying that it waits, and
/// no later host has that turn again.
#[tokio::test]
async fn a_choice_whose_turn_couldnt_start_waits_no_more() {
    let talk = Talk::new();
    talk.asks("q", "a", "b", &With::default());
    let (side, turn) = talk.begins(&talk.page);
    let card = talk.asks_the_user(&side, "Which colour?").unwrap();
    talk.presses(&card, "Red").await.unwrap();
    talk.ends(&side, &turn, Ok(Some("I asked the user.")), false);
    let (token, due) = talk.next(&talk.page).unwrap();
    turn::over(&talk.hub, &talk.page, token, &due, false, Err(anyhow!("no fork")));
    assert_eq!(talk.stands(&card), ANSWERED);
    assert!(talk.entry(&card.id).data[ANSWER_WAITS].is_null() && talk.copy(&card).data[ANSWER_WAITS].is_null());
    assert_eq!(talk.question("q").state, State::Failed);
    talk.restarts();
    assert!(!talk.due(&talk.page).iter().any(|due| due.contains("Choice")), "{:?}", talk.due(&talk.page));
}

/// A thread's own card on the page of the two names that thread in its bot's chat.
#[tokio::test]
async fn a_card_of_a_threads_fork_names_the_thread() {
    let mut talk = Talk::new();
    talk.has_thread("t");
    let task = json!({"id": "task", "title": "Shop page", "brief": "x", "status": "working", "order": 1, "createdAt": 0,
        "startedAt": 1, "thread": "t"});
    talk.hub.store.kv_set_json("work.a", &json!([task])).unwrap();
    talk.page = page_of(&talk.hub, "a", "t");
    talk.asks("q", "a", "t", &With::default());
    let (side, _) = talk.begins(&talk.page);
    let card = talk.asks_the_user(&side, "Which colour?").unwrap();
    let copy = talk.copy(&card);
    assert_eq!((side.as_str(), copy.bot_id.as_str(), &copy.data["page"]["name"]), ("t", "a", &json!("Shop page")));
}

/// One message answers the cards of two sides: each reads it as the answer to its own, in the order the user tagged them,
/// also after a restart.
#[tokio::test]
async fn one_message_answers_a_card_of_each_side_it_tags() {
    for restarts in [false, true] {
        let talk = several::talk(several::Kind::Group);
        let row = setup(&talk.hub, &talk.page);
        let cards = [("a", "Which colour?"), ("b", "Which size?")].map(|(side, question)| {
            user_says(&talk.hub, &row, &json!({"text": if side == "a" { "@Ada" } else { "@Bo" }}), None).unwrap();
            let (_, turn) = talk.begins(&talk.page);
            let card = talk.asks_the_user(side, question).unwrap();
            talk.ends(side, &turn, Ok(None), false);
            card
        });
        let status = |card: &Entry| Status::of(&talk.entry(&card.id).data);
        user_says(&talk.hub, &row, &json!({"text": "@Ada @Bo Red"}), None).unwrap();
        assert_eq!(cards.each_ref().map(status), [Some(Status::Answered); 2]);
        if restarts {
            talk.restarts();
        }
        for (side, question) in [("a", "Which colour?"), ("b", "Which size?")] {
            let (who, turn) = talk.begins(&talk.page);
            assert_eq!(who, side, "restarts: {restarts}");
            let its_own = turn.prompt.split("Answers your card:").nth(1).unwrap_or_default();
            assert!(its_own.trim_start().starts_with(question), "{}", turn.prompt);
            assert!(talk.entry(&cards[usize::from(side == "b")].id).data[ANSWER_WAITS].is_null());
            talk.ends(side, &turn, Ok(Some("Noted.")), false);
        }
        assert_eq!(talk.due(&talk.page), Vec::<String>::new());
        let round = talk.hub.store.newest_round(&talk.page).unwrap().unwrap();
        let stands: Vec<_> = round.panels.last().unwrap().seats.iter().map(|seat| seat.stands).collect();
        assert_eq!(stands, [Stands::Answered; 2], "restarts: {restarts}");
    }
}

/// The user's limit on a group's replies ends what others were to say, never the turn that reads the user's choice.
#[tokio::test]
async fn an_answer_to_a_card_has_its_turn_past_the_limit_on_replies() {
    let talk = several::talk(several::Kind::Group);
    talk.user("@Bo which one?", None);
    let (_, turn) = talk.begins(&talk.page);
    let card = talk.asks_the_user("b", "Which colour?").unwrap();
    talk.ends("b", &turn, Ok(None), false);
    several::limited(&talk, crate::store::LimitKey::GroupReplies, 2);
    talk.user("@Ada @Bo @Cy Red", None);
    let mut spoke = Vec::new();
    while !talk.due(&talk.page).is_empty() {
        if talk.beside.locked().is_empty() {
            let Some(next) = talk.next(&talk.page) else { continue };
            talk.beside.locked().push_front(next);
        }
        spoke.push(talk.runs(&talk.page, Ok(Some("Noted."))).0);
    }
    assert_eq!(spoke, ["b", "c"], "Ada's reply is what the limit leaves out");
    assert!(talk.entry(&card.id).data[ANSWER_WAITS].is_null());
}

/// Whoever reads the answer to its card beside others still answers apart from them once the host restarted.
#[tokio::test]
async fn an_answer_to_a_card_beside_others_stays_apart_over_a_restart() {
    let talk = several::talk(several::Kind::Group);
    talk.user("@Ada which one?", None);
    let (_, turn) = talk.begins(&talk.page);
    talk.asks_the_user("a", "Which colour?").unwrap();
    talk.ends("a", &turn, Ok(None), false);
    talk.user("@Ada @Bo Red", None);
    let apart = || talk.hub.rounds.answers_apart(&chats::id(&talk.page, "a"));
    talk.begins(&talk.page);
    assert!(apart());
    talk.has_session(&talk.page, "a");
    talk.restarts();
    assert_eq!(talk.begins(&talk.page).0, "a");
    assert!(apart());
}
