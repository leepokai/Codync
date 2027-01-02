//! Rounds on a hub whose forks don't run: who speaks next, what a question comes to, how a round ends and what the next
//! host takes up. With agents that answer: `chat::team::tests` and `tests/rounds_e2e.rs`.

use super::restart::take_up;
use super::*;
use crate::access::Level;
use crate::agent::bot::Cmd;
use crate::chat::calls::context::tests::{bot, hub};
use crate::chat::group::{GroupTurn, HISTORY_LINES, TurnKind};
use crate::chat::team::conversation::Side;
use crate::chat::work;
use crate::hub::BotStatus;
use crate::store::rounds::records::{self, How};
use crate::store::rounds::{Back, Concluded, Lead, Letter, Reason, RoundState, State, UnderWay, Via};
use crate::store::{INTERRUPTED, PeerRule};
use codync_network::Access;
use futures::FutureExt;
use std::sync::atomic::{AtomicI64, Ordering};

mod asks_on;
mod cards;
mod follow_ups;
mod in_a_group;
mod several;
mod stuck;
mod whose_words;

/// Ada (`a`), Bo (`b`), Cy (`c`) and Dee (`d`) on a hub that runs none of them: what is due waits until the test has its
/// side take it up ([`Self::begins`]), as that side's fork would.
struct Talk {
    hub: Arc<Hub>,
    /// The page of Ada and Bo.
    page: String,
    /// Turns that came at once with one the test took up, still to take up.
    beside: Mutex<VecDeque<(u64, Due)>>,
}

/// What sets a question apart from one asked in the asker's own chat.
#[derive(Default)]
struct With<'a> {
    /// The page it is asked from, and the question that turn is part of answering.
    from: Option<(&'a str, Option<&'a str>)>,
    /// How far words that were said where it is asked from hold it.
    level: Option<Access>,
    via: Option<Via>,
}

impl<'a> With<'a> {
    fn from(page: &'a str, question: Option<&'a str>) -> Self {
        Self { from: Some((page, question)), ..Self::default() }
    }
}

fn setup(hub: &Hub, id: &str) -> BotConfig {
    hub.store.bot(id).unwrap().unwrap().config
}

/// The report on the task `id` that was made `at` a time, and says it came with `outcome`.
fn report_on(id: &str, outcome: Result<&str, &str>, at: i64) -> Report {
    let report = json!({"task": id, "title": "Build", "outcome": outcome, "hops": 1, "at": at});
    serde_json::from_value(report).unwrap()
}

/// The reports `task` still has, as its bot's box keeps them, oldest first.
fn unread(task: &Value) -> Vec<Value> {
    let earlier = task["earlier"].as_array().cloned().unwrap_or_default();
    earlier.into_iter().chain(Some(task["report"].clone()).filter(Value::is_object)).collect()
}

/// The turn of `b` that runs on the page of bots `a` and `b`: on a question of `a`'s (`asked`), else on the user's words.
pub fn turn_for_test(hub: &Arc<Hub>, asked: bool) -> String {
    let page = page_of(hub, "a", "b");
    let talk = Talk { hub: hub.clone(), page: page.clone(), beside: Mutex::default() };
    stop(hub, &page);
    if asked {
        talk.asks("q", "a", "b", &With::default());
    } else {
        user_says(hub, &setup(hub, &page), &json!({"text": "@b look"}), None).unwrap();
    }
    assert_eq!(talk.begins(&page).0, "b");
    page
}

/// What carries a question to another computer.
fn letter() -> Letter {
    Letter { signed: "asker".into(), session: None, until: i64::MAX, level: Access::Allow }
}

/// The rule of `agent`, on a computer called laptop.
fn on_laptop(agent: &str) -> PeerRule {
    PeerRule::Computer { network: "n".into(), computer: "laptop".into(), agent: agent.into(), cloud: None }
}

/// The page of this computer's `a` and `b`.
fn page_of(hub: &Hub, a: &str, b: &str) -> String {
    conversation::between(hub, &setup(hub, a), Side::Bot(&setup(hub, b))).unwrap().id
}

impl Talk {
    fn new() -> Self {
        let hub = hub();
        hub.rounds.hold();
        for (id, name) in [("a", "Ada"), ("b", "Bo"), ("c", "Cy"), ("d", "Dee")] {
            hub.store.save_bot(&bot(id, name, "/nowhere")).unwrap();
        }
        let page = page_of(&hub, "a", "b");
        Self { hub, page, beside: Mutex::default() }
    }

    /// `from` asks `to` on their page, under `id`, which is also what it says.
    fn asks(&self, id: &str, from: &str, to: &str, with: &With<'_>) -> Question {
        self.tries(id, from, to, with).unwrap()
    }

    fn tries(&self, id: &str, from: &str, to: &str, with: &With<'_>) -> anyhow::Result<Question> {
        self.puts(id, from, Side::Bot(&setup(&self.hub, to)), with, None)
    }

    /// `from` asks Rev, a bot on another computer, under `id`; its letter is on its way.
    fn writes(&self, id: &str, from: &str, with: &With<'_>) -> Question {
        let rule = on_laptop("rev");
        let rev = Side::Peer { id: "rev@laptop", name: "Rev on laptop", rule: &rule };
        self.puts(id, from, rev, with, Some(letter())).unwrap()
    }

    fn puts(
        &self,
        id: &str,
        from: &str,
        to: Side<'_>,
        with: &With<'_>,
        letter: Option<Letter>,
    ) -> anyhow::Result<Question> {
        let asker = setup(&self.hub, from);
        let page = conversation::between(&self.hub, &asker, to).unwrap().id;
        let place = with.from.map(|(page, _)| page);
        let level = with.level.unwrap_or_default();
        let what = Ask {
            id,
            page: &page,
            from: Side::Bot(&asker),
            to,
            name: to.name(),
            text: id,
            via: with.via.unwrap_or(Via::ToBot),
            lead: Some(Lead::Words { prompt: format!("ASKED {id}") }),
            back: Back::to(&asker),
            signed: None,
            place,
            serves: with.from.and_then(|(_, question)| question.map(str::to_owned)),
            hops: 1,
            levels: place.map_or(Levels::of_others(level), |place| Levels::from(place, level)),
            waiter: None,
            letter,
            cap: None,
        };
        ask(&self.hub, &what)
    }

    fn question(&self, id: &str) -> Question {
        self.hub.store.question(id).unwrap().expect("asked")
    }

    /// The open round of `page`.
    fn round(&self, page: &str) -> Round {
        self.hub.store.open_round(page).unwrap().expect("an open round")
    }

    /// The last round of `page` that is over.
    fn record(&self, page: &str) -> Round {
        self.hub.store.rounds_over(page, 1).unwrap().pop().expect("a round that is over")
    }

    /// Whose turns are due on `page`, in order, and what each is for ("b Question").
    fn due(&self, page: &str) -> Vec<String> {
        let pages = self.hub.rounds.locked();
        let due = pages.all.get(page).into_iter().flat_map(|page| &page.due);
        due.map(|due| format!("{} {:?}", due.side, due.why)).collect()
    }

    /// `side` says `text` on `page`, held to `level`; its place there (its `seq`).
    fn says(&self, page: &str, side: &str, text: &str, level: Access) -> i64 {
        let mut data = json!({"text": text, "final": true, "author": side});
        if level.is_ceiling() {
            work::level::stamp(&mut data, level);
        }
        let lane = Lane::main(page);
        self.hub.add_entry(&lane, EntryKind::Agent, self.hub.store.max_turn(page), &data).unwrap().seq
    }

    /// The next turn on `page`, one of those that come at once or else what is due.
    fn next(&self, page: &str) -> Option<(u64, Due)> {
        let mut beside = self.beside.locked();
        if beside.is_empty() {
            match self.hub.rounds.next(&self.hub, page)? {
                Next::Turns(turns) => beside.extend(turns),
                Next::LeftOut(due, max) => {
                    limits::left_out(&self.hub, page, due, max);
                    return None;
                }
            }
        }
        beside.pop_front()
    }

    /// The next turn due on `page`, on its way to its side's fork: whose it is, and the turn.
    fn hands_over(&self, page: &str) -> (String, GroupTurn) {
        let (token, due) = self.next(page).expect("a turn is due");
        let turn = Turn::of(&due, token, due.left.is_some()).on(page, due.hops).0;
        (due.side, turn)
    }

    /// The next turn due on `page`, as its side's fork takes it up: whose it is, how it stands, and the turn.
    fn takes_up(&self, page: &str) -> (String, Ready, GroupTurn) {
        let (side, mut turn) = self.hands_over(page);
        // Its session is there once it had a turn in this round.
        let session = self.round(page).side(&side).turns > 0;
        let stands = ready(&self.hub, &mut turn, &side, session).unwrap();
        self.hub.ceilings.hold(&chats::id(page, &side), turn.asked.hold);
        (side, stands, turn)
    }

    /// The next turn due on `page` begins: whose it is, and the turn.
    fn begins(&self, page: &str) -> (String, GroupTurn) {
        let (side, stands, mut turn) = self.takes_up(page);
        assert!(matches!(stands, Ready::Runs { .. }), "nothing is left of what it was for");
        started(&self.hub, &mut turn, &side);
        self.hub.set_runtime(&chats::id(page, &side), |r| {
            r.status = BotStatus::Working;
            r.lane = Some(Lane::main(page));
        });
        (side, turn)
    }

    /// `side`'s turn is over and its last message was `says` (none: nothing to add), or why it failed. `left`: its agent
    /// still runs something in the background.
    fn ends(&self, side: &str, turn: &GroupTurn, says: Result<Option<&str>, &str>, left: bool) {
        let page = &turn.lane.chat;
        if let Ok(Some(text)) = says {
            self.says(page, side, text, Heard::on(&self.hub, page, side).level());
        }
        self.hub.set_runtime(&chats::id(page, side), |r| (r.status, r.lane) = (BotStatus::Idle, None));
        let result = says.map(|text| text.map(str::to_owned)).map_err(|why| anyhow!(why.to_owned()));
        ended(&self.hub, side, turn, &result, left);
    }

    /// The next turn due on `page` finds nothing left of what it was for.
    fn passes_over(&self, page: &str) {
        let (token, due) = self.next(page).expect("a turn is due");
        let (mut turn, _) = Turn::of(&due, token, false).on(page, due.hops);
        assert_eq!(ready(&self.hub, &mut turn, &due.side, true).unwrap(), Ready::Over);
        turn::over(&self.hub, page, token, &due, false, Ok(()));
    }

    /// The next turn due on `page` runs from start to end ([`Self::ends`]): whose it was, and its prompt.
    fn runs(&self, page: &str, says: Result<Option<&str>, &str>) -> (String, String) {
        let (side, turn) = self.begins(page);
        self.ends(&side, &turn, says, false);
        (side, turn.prompt)
    }

    /// `side`'s fork on `page` reads what came back for its chat, and hands nothing on.
    fn reads(&self, page: &str, side: &str) {
        assert_eq!(self.due(page).first().map(String::as_str), Some(format!("{side} Answers").as_str()));
        self.runs(page, Ok(None));
    }

    /// Whether `page`'s round is over, once someone looks.
    fn settles(&self, page: &str) -> bool {
        self.hub.rounds.locked().held = false;
        settle::settle(&self.hub, page);
        self.hub.rounds.hold();
        self.hub.store.open_round(page).unwrap().is_none()
    }

    /// The running turn of `side`'s fork on `page` hands `text` on to its home.
    fn hands_on(&self, page: &str, side: &str, text: &str) -> anyhow::Result<()> {
        let handing = Handing { text: text.to_owned(), topic: Some("The shop".to_owned()), now: false };
        submit(&self.hub, &chats::id(page, side), handing)
    }

    /// What waits for the homes to read, whose first ("a: It builds.").
    fn homes_hear(&self) -> Vec<String> {
        let homes = self.hub.store.homes_with_news().expect("read");
        let records = homes.iter().flat_map(|home| self.hub.store.unread_records(home).expect("read"));
        records.flat_map(|r| r.news.into_iter().map(move |news| format!("{}: {}", r.home, news.text))).collect()
    }

    /// Those of [`Self::homes_hear`] that wait for Bo's chat.
    fn bos_chat_hears(&self) -> Vec<String> {
        self.homes_hear().into_iter().filter(|heard| heard.starts_with("b: ")).collect()
    }

    /// `bot`'s box has the task `id`, handed out for `question`: a thread is at it, or it came back with `came`, in a
    /// report of its own each time, beside those nobody has read yet.
    fn works(&self, bot: &str, id: &str, question: Option<&str>, came: Option<Result<&str, &str>>) {
        static MADE: AtomicI64 = AtomicI64::new(1);
        let mut task = json!({
            "id": id, "title": "Build", "brief": "x", "status": "working", "order": 1, "createdAt": 0, "startedAt": 1,
            "source": {"kind": "bot"}, "askedFrom": [{"question": question}],
        });
        let key = format!("work.{bot}");
        let mut tasks: Vec<Value> = self.hub.store.kv_get_json(&key).unwrap_or_default();
        let before = tasks.iter().position(|other| other["id"] == id).map(|at| tasks.remove(at));
        if let Some(came) = came {
            task["status"] = "done".into();
            let came = report_on(id, came, MADE.fetch_add(1, Ordering::Relaxed));
            task["report"] = json!(Report {
                from: work::AskedFrom { question: question.map(str::to_owned), ..Default::default() },
                ..came
            });
            task["earlier"] = json!(before.iter().flat_map(unread).collect::<Vec<_>>());
        }
        tasks.push(task);
        self.hub.store.kv_set_json(&key, &tasks).unwrap();
    }

    /// `bot`'s only task goes on, now for `question`, and nobody has read yet what it came back with.
    fn goes_on(&self, bot: &str, question: &str) {
        let key = format!("work.{bot}");
        let mut tasks: Vec<Value> = self.hub.store.kv_get_json(&key).unwrap();
        (tasks[0]["status"], tasks[0]["askedFrom"]) = ("working".into(), json!([{"question": question}]));
        self.hub.store.kv_set_json(&key, &tasks).unwrap();
    }

    /// The reports `bot`'s box still has are handed out again, as each host does as it starts (`work::restore`).
    fn hands_out_again(&self, bot: &str, page: &str) {
        let tasks: Vec<Value> = self.hub.store.kv_get_json(&format!("work.{bot}")).unwrap();
        for came in tasks.iter().flat_map(unread) {
            let came = serde_json::from_value(came).unwrap();
            assert!(report(&self.hub, bot, page, &came));
        }
    }

    /// What came of `bot`'s only task was read in words held to Ask.
    fn holds_report(&self, bot: &str) {
        let key = format!("work.{bot}");
        let mut tasks: Vec<Value> = self.hub.store.kv_get_json(&key).unwrap();
        tasks[0]["report"]["level"] = "ask".into();
        self.hub.store.kv_set_json(&key, &tasks).unwrap();
    }

    /// What `bot`'s task `id` came to is due on `page`, where it handed it out.
    fn reports(&self, bot: &str, page: &str, id: &str) {
        let came = work::report_of(&self.hub.store, bot, id).expect("a report");
        assert!(report(&self.hub, bot, page, &came));
    }

    /// Ada has a thread `id`.
    fn has_thread(&self, id: &str) {
        let thread = BotConfig { id: id.to_owned(), thread_of: Some("a".into()), ..setup(&self.hub, "a") };
        self.hub.store.save_bot(&thread).unwrap();
    }

    /// `side`'s fork on `page` has a session of its own, as it has from its first turn on.
    fn has_session(&self, page: &str, side: &str) {
        let id = chats::id(page, side);
        let fork = BotConfig { id: id.clone(), thread_of: Some(side.to_owned()), ..setup(&self.hub, side) };
        self.hub.store.save_bot(&fork).unwrap();
        self.hub.store.set_session(&id, Some("session")).unwrap();
    }

    /// The host stops as it is and another one starts over what it kept.
    fn restarts(&self) {
        self.hub.store.expire_pending().unwrap();
        *self.hub.rounds.locked() = Pages { held: true, ..Pages::default() };
        self.hub.routines.restart_for_test(&self.hub.store);
        take_up(&self.hub).unwrap();
    }
}

#[tokio::test]
async fn what_is_said_joins_the_open_round_and_only_makes_it_stricter() {
    let talk = Talk::new();
    let page = &talk.page;
    let before = talk.says(page, "a", "from before", Access::Allow);
    let first = talk.asks("q1", "a", "b", &With::default());
    let round = talk.round(page);
    assert_eq!((first.round, round.opener.as_str(), round.level()), (1, "a", Access::Allow));
    assert_eq!(round.since, before, "what was said before isn't of it");
    let second = talk.asks("q2", "a", "b", &With { level: Some(Access::Ask), ..With::default() });
    assert_eq!((second.round, talk.round(page).level()), (1, Access::Ask));
    assert!(talk.tries("q2", "a", "b", &With::default()).is_err(), "a letter that comes twice is asked once");
    assert_eq!(talk.due(page), ["b Question", "b Question"]);
    talk.runs(page, Ok(None));
    talk.runs(page, Ok(None));
    talk.reads(page, "a");
    assert!(talk.settles(page));
    let third = talk.asks("q3", "a", "b", &With::default());
    assert_eq!((third.round, talk.round(page).level()), (2, Access::Allow), "the next starts from the rules");
}

#[tokio::test]
async fn the_users_words_go_first_and_a_turn_that_waits_takes_in_what_it_covers() {
    let talk = Talk::new();
    let rounds = &talk.hub.rounds;
    let due = |side: &str, why, question: Option<&str>| Due::new(side, why, question.map(str::to_owned));
    let reports = |tasks: &[&str]| Cause::Report(tasks.iter().map(|task| report_on(task, Ok("done"), 1)).collect());
    {
        let mut pages = rounds.locked();
        let page = pages.page("p");
        page.add(due("b", Cause::Question, Some("q1")));
        page.add(due("a", Cause::Answers, None));
        page.add(due("a", reports(&["t1"]), None));
        page.add(due("b", Cause::User, None));
        // What waits covers these.
        page.add(due("a", Cause::Answers, None));
        page.add(due("b", Cause::User, None));
        page.add(due("a", reports(&["t1", "t2"]), None));
        // Not these: for another question, and written after a turn the last host left had begun.
        page.add(due("a", Cause::Answers, Some("q1")));
        let says = |words: &str| Due { words: vec![words.to_owned()], ..due("a", Cause::User, None) };
        page.due.push_back(Due { left: Some(Left::CutOff), ..says("first") });
        page.add(says("second"));
    }
    let order: Vec<_> = std::iter::from_fn(|| talk.next("p")).map(|(_, due)| (due.side, due.why)).collect();
    let expected = [
        ("a", Cause::User),
        ("b", Cause::User),
        ("a", Cause::User),
        ("b", Cause::Question),
        ("a", Cause::Answers),
        ("a", reports(&["t1", "t2"])),
        ("a", Cause::Answers),
    ];
    assert_eq!(order, expected.map(|(side, why)| (side.to_owned(), why)));
}

#[tokio::test]
async fn the_users_words_wake_whom_they_name_and_one_when_they_name_nobody() {
    let talk = Talk::new();
    let page = &talk.page;
    let row = conversation::get(&talk.hub.store, page).unwrap();
    user_says(&talk.hub, &row, &json!({"text": "@Bo is it ready?"}), None).unwrap();
    assert_eq!(talk.due(page), ["b User"]);
    user_says(&talk.hub, &row, &json!({"text": "What do you both think?"}), None).unwrap();
    assert_eq!(talk.due(page), ["b User", "a User"], "Bo's turn reads both");
    assert_eq!(talk.round(page).opener, USER);
    let (_, prompt) = talk.runs(page, Ok(Some("Yes.")));
    assert!(prompt.contains("is it ready?") && prompt.contains("What do you both think?"), "{prompt}");
}

#[tokio::test]
async fn a_question_ends_as_its_turn_did() {
    let ended_with = |says: Result<Option<&str>, &str>| {
        let talk = Talk::new();
        talk.asks("q", "a", "b", &With::default());
        talk.runs(&talk.page, says);
        assert!(!talk.question("q").heard, "her fork reads it first");
        talk.reads(&talk.page, "a");
        talk.question("q")
    };
    let answered = ended_with(Ok(Some("Blue.")));
    assert_eq!((answered.state, answered.heard), (State::Answered, true));
    assert_eq!(ended_with(Ok(None)).state, State::Passed);
    let failed = ended_with(Err("the agent crashed"));
    assert_eq!((failed.state, failed.reason), (State::Failed, Some(Reason::Error)));
    assert!(failed.detail.unwrap().contains("the agent crashed"));
    assert_eq!(ended_with(Err(INTERRUPTED)).reason, Some(Reason::Restart));

    let talk = Talk::new();
    talk.asks("q", "a", "b", &With::default());
    let (side, _, turn) = talk.takes_up(&talk.page);
    talk.ends(&side, &turn, Err("no such agent"), false);
    assert_eq!(talk.question("q").reason, Some(Reason::NotStarted), "its agent never had the prompt");
}

#[tokio::test]
async fn a_question_waits_for_what_its_turn_asked_which_comes_back_as_one_turn() {
    let talk = Talk::new();
    let ab = &talk.page;
    let (bc, bd) = (page_of(&talk.hub, "b", "c"), page_of(&talk.hub, "b", "d"));
    talk.asks("q", "a", "b", &With::default());
    let (side, turn) = talk.begins(ab);
    talk.asks("colour", "b", "c", &With::from(ab, Some("q")));
    talk.asks("size", "b", "d", &With::from(ab, Some("q")));
    talk.ends(&side, &turn, Ok(Some("I asked them.")), false);
    let q = talk.question("q");
    assert!(q.waits());
    assert_eq!(q.under_way.unwrap().said.as_deref(), Some("I asked them."));
    assert!(!talk.settles(ab), "their answers come back into it");

    talk.runs(&bc, Ok(Some("Blue.")));
    assert!(talk.due(ab).is_empty(), "Dee is still at it");
    talk.runs(&bd, Err("the agent crashed"));
    assert_eq!(talk.due(ab), ["b Answers"]);
    assert!(!talk.settles(ab));
    let (_, prompt) = talk.runs(ab, Ok(Some("Blue, size unknown.")));
    for told in ["Blue.", "Dee couldn't finish", "It is for what Ada asked you here (request q)"] {
        assert!(prompt.contains(told), "{told}: {prompt}");
    }
    assert_eq!(talk.question("q").state, State::Answered);
    talk.reads(ab, "a");
    assert!([ab, &bc, &bd].iter().all(|page| talk.settles(page)));
}

#[tokio::test]
async fn work_holds_no_round_and_its_report_answers_the_question_in_the_next() {
    let talk = Talk::new();
    let (ab, ac) = (&talk.page, page_of(&talk.hub, "a", "c"));
    talk.asks("first", "c", "a", &With::default());
    let (side, turn) = talk.begins(&ac);
    talk.asks("q", "a", "b", &With::from(&ac, Some("first")));
    talk.ends(&side, &turn, Ok(Some("I asked Bo.")), false);
    let (side, turn) = talk.begins(ab);
    talk.works("b", "task", Some("q"), None);
    talk.ends(&side, &turn, Ok(Some("It takes a build.")), false);
    assert!(talk.question("q").waits() && talk.settles(ab));
    let (_, prompt) = talk.runs(&ac, Ok(Some("Bo is building it.")));
    assert!(prompt.contains("Bo is still at work on") && prompt.contains("It takes a build."), "{prompt}");
    assert!(talk.question("first").waits() && talk.settles(&ac), "said once, and nobody has a turn left");

    // Its fork has nothing to add to the report, which is the answer then.
    talk.works("b", "task", Some("q"), Some(Ok("Built: 42.")));
    talk.reports("b", ab, "task");
    assert_eq!(talk.round(ab).n, 2);
    let (_, prompt) = talk.runs(ab, Ok(None));
    assert!(prompt.contains("Built: 42."), "{prompt}");
    assert_eq!(talk.question("q").state, State::Answered);
    let said = talk.hub.store.messages_after(&Lane::main(ab), 0, 50).unwrap().pop().unwrap().data;
    assert_eq!((&said["author"], &said["text"]), (&json!("b"), &json!("Built: 42.")), "the page has it");
    let (_, prompt) = talk.runs(&ac, Ok(Some("It's 42.")));
    assert!(prompt.contains("Built: 42."), "{prompt}");
    assert_eq!(talk.question("first").state, State::Answered);
    talk.reads(&ac, "c");
    assert!(talk.settles(ab) && talk.settles(&ac));
    let heard = talk.homes_hear();
    assert!(
        heard.len() == 1 && heard[0].starts_with("c: "),
        "what somebody else asked for goes to them alone: {heard:?}"
    );
}

/// A thread that is told to go on may be done again before its last report was read, or while it is: each is read once,
/// also over a restart, and what the work was for waits for all of them.
#[tokio::test]
async fn every_report_of_a_task_is_read_whenever_its_next_one_comes() {
    fn cut_off(talk: &Talk) -> GroupTurn {
        take_up(&talk.hub).unwrap();
        talk.begins(&talk.page).1
    }
    fn runs_on(talk: &Talk) -> GroupTurn {
        let turn = taken_over(&talk.hub, &talk.page, "b").expect("its agent runs on");
        talk.next(&talk.page).expect("its page gets to it");
        turn
    }
    type GoesOn = fn(&Talk) -> GroupTurn;
    let hosts: [(&str, Option<GoesOn>); 3] = [
        ("the same host", None),
        ("the next one, which cut it off", Some(cut_off)),
        ("the next one, which took its agent over", Some(runs_on)),
    ];
    for (host, goes_on) in hosts {
        let talk = Talk::new();
        let page = &talk.page;
        talk.asks("q", "a", "b", &With::default());
        let (side, turn) = talk.begins(page);
        talk.has_session(page, "b");
        talk.works("b", "task", Some("q"), None);
        talk.ends(&side, &turn, Ok(Some("It takes a build.")), false);
        let comes = |words: &str| {
            talk.works("b", "task", Some("q"), Some(Ok(words)));
            talk.reports("b", page, "task");
        };
        let words = ["It builds.", "It passes.", "It ships.", "It is out."];
        let reads = |prompt: &str| words.map(|words| prompt.contains(words));

        comes(words[0]);
        let (side, mut turn) = talk.begins(page);
        assert_eq!(reads(&turn.prompt), [true, false, false, false]);
        comes(words[1]);
        comes(words[2]);
        if let Some(goes_on) = goes_on {
            *talk.hub.rounds.locked() = Pages { held: true, ..Pages::default() };
            talk.hands_out_again("b", page);
            turn = goes_on(&talk);
        }
        comes(words[3]);
        talk.ends(&side, &turn, Ok(Some("One is done, the rest is to come.")), false);
        assert!(talk.question("q").waits(), "{host}");
        let (_, prompt) = talk.runs(page, Ok(Some("Built, tested and shipped.")));
        assert_eq!(reads(&prompt), [false, true, true, true], "{host}: {prompt}");
        assert_eq!(talk.question("q").state, State::Answered, "{host}");
        talk.reads(page, "a");
        assert!(work::report_of(&talk.hub.store, "b", "task").is_none() && talk.settles(page), "{host}: all were read");
    }
}

/// The user has a task that failed start over, or removes it: its home hears nothing of the failure any more.
#[tokio::test]
async fn a_report_goes_to_nobody_once_its_task_starts_over_or_is_removed() {
    fn starts_over(talk: &Talk) {
        talk.works("a", "task", None, None);
    }
    type Goes = fn(&Talk, &str);
    let cases: [(&str, Goes, &[&str]); 5] = [
        (
            "removed before its turn",
            |talk, page| {
                talk.hub.store.kv_set_json("work.a", &json!([])).unwrap();
                talk.passes_over(page);
            },
            &[],
        ),
        (
            "before its turn",
            |talk, page| {
                starts_over(talk);
                talk.passes_over(page);
            },
            &[],
        ),
        (
            "and is done before its turn",
            |talk, page| {
                starts_over(talk);
                talk.works("a", "task", None, Some(Ok("It builds.")));
                talk.reports("a", page, "task");
                let (_, prompt) = talk.runs(page, Ok(None));
                assert!(prompt.contains("It builds.") && !prompt.contains("it was cut off"), "{prompt}");
            },
            &["a: It builds."],
        ),
        (
            "before a Stop there",
            |talk, page| {
                starts_over(talk);
                stop(&talk.hub, page);
            },
            &[],
        ),
        (
            "while its turn reads it",
            |talk, page| {
                let (side, turn) = talk.begins(page);
                starts_over(talk);
                talk.ends(&side, &turn, Ok(None), false);
            },
            &[],
        ),
    ];
    for (case, goes, heard) in cases {
        let talk = Talk::new();
        talk.works("a", "task", None, Some(Err("it was cut off")));
        talk.reports("a", &talk.page, "task");
        goes(&talk, &talk.page);
        assert!(talk.due(&talk.page).is_empty() && talk.settles(&talk.page), "{case}");
        assert_eq!(talk.homes_hear(), heard, "{case}");
    }
}

#[tokio::test]
async fn work_that_ends_without_a_report_ends_its_question_too() {
    let under_way = || {
        let talk = Talk::new();
        talk.asks("q", "a", "b", &With::default());
        let (side, turn) = talk.begins(&talk.page);
        talk.works("b", "task", Some("q"), None);
        talk.ends(&side, &turn, Ok(Some("It takes a build.")), false);
        work_over(&talk.hub, "q", None);
        assert!(talk.question("q").waits(), "its thread is at it");
        talk.works("b", "task", None, None);
        talk
    };
    let stopped = under_way();
    work_over(&stopped.hub, "q", Some("its thread was stopped"));
    assert_eq!(stopped.question("q").reason, Some(Reason::Error));
    let cancelled = under_way();
    work_over(&cancelled.hub, "q", None);
    assert_eq!(cancelled.question("q").state, State::Answered, "with what Bo said last");
}

/// Bo's thread goes on for Ada's second question before he read what it had found for the first, and the user or Bo
/// stops it: the second waits for nothing more, and the report still answers the first.
#[tokio::test]
async fn a_report_answers_only_the_question_it_was_made_for() {
    for by_bo in [false, true] {
        let talk = Talk::new();
        let page = &talk.page;
        let stops = || work::stop(&talk.hub, "b", Some("task")).unwrap();
        talk.asks("first", "a", "b", &With::default());
        let (side, turn) = talk.begins(page);
        talk.works("b", "task", Some("first"), None);
        talk.ends(&side, &turn, Ok(Some("It takes a build.")), false);
        talk.asks("second", "a", "b", &With::default());
        let (side, turn) = talk.begins(page);
        talk.works("b", "task", Some("first"), Some(Ok("It builds.")));
        talk.reports("b", page, "task");
        talk.goes_on("b", "second");
        if by_bo {
            stops();
        }
        talk.ends(&side, &turn, Ok(Some("On it.")), false);
        if !by_bo {
            assert!(talk.question("second").waits(), "the thread is at it");
            stops();
        }
        let second = talk.question("second");
        // With no work left for it as his turn ends, Bo's words are the answer.
        assert_eq!(second.state, if by_bo { State::Answered } else { State::Failed });
        let why = second.detail.unwrap_or_default();
        assert_eq!(why.contains("\"Build\" was stopped"), !by_bo, "{why}");

        assert!(talk.question("first").waits(), "for the report");
        talk.runs(page, Ok(Some("It builds.")));
        assert_eq!(talk.question("first").state, State::Answered);
        talk.reads(page, "a");
        assert!(talk.settles(page));
    }
}

/// A thread that goes on for the question its unread report was made for, and is stopped: the report still answers it,
/// and is told nowhere else.
#[tokio::test]
async fn work_stopped_after_its_report_leaves_that_as_the_answer() {
    for reads in [Some(Ok(None)), Some(Err("the agent crashed")), None] {
        let talk = Talk::new();
        let page = &talk.page;
        talk.asks("q", "a", "b", &With::default());
        let (side, turn) = talk.begins(page);
        talk.works("b", "task", Some("q"), None);
        talk.ends(&side, &turn, Ok(Some("It takes a build.")), false);
        talk.works("b", "task", Some("q"), Some(Ok("It builds.")));
        talk.reports("b", page, "task");
        talk.goes_on("b", "q");
        let reading = reads.map(|says| (talk.begins(page), says));
        work::stop(&talk.hub, "b", Some("task")).unwrap();
        assert!(talk.question("q").waits(), "{reads:?}: for the report");
        if let Some(((side, turn), says)) = reading {
            talk.ends(&side, &turn, says, false);
        } else {
            let (token, due) = talk.next(page).expect("a turn is due");
            turn::over(&talk.hub, page, token, &due, false, Err(anyhow!("no such agent")));
        }
        let (question, said) = (talk.question("q"), talk.hub.store.messages_after(&Lane::main(page), 0, 50).unwrap());
        assert_eq!(question.state, State::Answered, "{reads:?}: {:?}", question.detail);
        assert_eq!(said.last().expect("the answer").data["text"], "It builds.", "{reads:?}: the page has it");
        assert!(!work::works_for(&talk.hub.store, "b", "q", &[]), "{reads:?}: read");
        assert_eq!(talk.homes_hear(), Vec::<String>::new(), "{reads:?}");
    }
}

/// Two threads work for Ada's question, and Bo's agent crashes on each report. The first goes home, for the other one is
/// still at it. The second is the answer, and goes nowhere else.
#[tokio::test]
async fn a_report_no_turn_told_of_goes_home_unless_it_is_the_answer() {
    let talk = Talk::new();
    let page = &talk.page;
    talk.asks("q", "a", "b", &With::default());
    let (side, turn) = talk.begins(page);
    for task in ["parser", "lexer"] {
        talk.works("b", task, Some("q"), None);
    }
    talk.ends(&side, &turn, Ok(Some("It takes two builds.")), false);
    for (task, words) in [("parser", "It parses."), ("lexer", "It lexes.")] {
        assert!(talk.question("q").waits(), "{task}");
        talk.works("b", task, Some("q"), Some(Ok(words)));
        talk.reports("b", page, task);
        talk.runs(page, Err("the agent crashed"));
        assert!(work::report_of(&talk.hub.store, "b", task).is_none(), "{task}: told");
    }
    assert_eq!(talk.question("q").state, State::Answered);
    let said = talk.hub.store.messages_after(&Lane::main(page), 0, 50).unwrap();
    let said: Vec<_> = said.iter().filter_map(|line| line.data["text"].as_str()).collect();
    assert_eq!(said, ["q", "It takes two builds.", "Finished: Build\n\nIt parses.", "It lexes."]);
    let heard = talk.homes_hear();
    assert!(heard.len() == 1 && heard[0].starts_with("b: ") && heard[0].contains("It parses."), "{heard:?}");
}

#[tokio::test]
async fn a_message_to_whoever_asked_is_the_answer_unless_work_for_it_still_runs() {
    let talk = Talk::new();
    let page = &talk.page;
    let bo = chats::id(page, "b");
    let says = |text: &str, reply_to: Option<&str>| {
        let answers = answering(&talk.hub, &bo, "a", reply_to).unwrap().expect("Ada asked");
        answer(&talk.hub, &answers, text).unwrap()["state"].clone()
    };
    talk.asks("q1", "a", "b", &With::default());
    let (side, turn) = talk.begins(page);
    talk.works("b", "task", Some("q1"), None);
    assert_eq!(says("I'm building it.", None), "waiting");
    let q1 = talk.question("q1");
    assert!(q1.waits());
    assert_eq!(q1.under_way.unwrap().said.as_deref(), Some("I'm building it."));
    assert_eq!(says("It's 42.", Some("q1")), "answered", "named, it is the answer now");
    assert!(answering(&talk.hub, &bo, "a", None).unwrap().is_none(), "none is open: a question of its own");
    talk.ends(&side, &turn, Ok(None), false);
    talk.reads(page, "a");

    // The report its turn has in hand is no work that still runs.
    for (id, then) in [("q2", Ok(None)), ("q2, and its agent crashes", Err("the agent crashed"))] {
        talk.asks(id, "a", "b", &With::default());
        let (side, turn) = talk.begins(page);
        talk.works("b", "task", Some(id), None);
        talk.ends(&side, &turn, Ok(Some("It takes a build.")), false);
        talk.works("b", "task", Some(id), Some(Ok("Built: 42.")));
        talk.reports("b", page, "task");
        let (side, turn) = talk.begins(page);
        assert_eq!(says("Done: 42.", None), "answered");
        talk.ends(&side, &turn, then, false);
        talk.reads(page, "a");
        assert!(talk.settles(page));
        assert_eq!(
            talk.bos_chat_hears(),
            Vec::<String>::new(),
            "{id}: Ada has it, so Bo's chat hears no report beside that"
        );
    }

    // One that came once its question was answered is no part of that answer.
    talk.asks("q3", "a", "b", &With::default());
    let (side, turn) = talk.begins(page);
    talk.works("b", "task", Some("q3"), None);
    assert_eq!(says("It's 43.", Some("q3")), "answered");
    talk.ends(&side, &turn, Ok(None), false);
    talk.reads(page, "a");
    talk.works("b", "task", Some("q3"), Some(Ok("Built: 44.")));
    talk.reports("b", page, "task");
    let (side, turn) = talk.begins(page);
    let kept = talk.round(page).side("b").turn.expect("the next host goes on with it");
    assert_eq!(kept.question, None, "nor does the next host have it answer that again");
    talk.ends(&side, &turn, Ok(None), true);
    let left = talk.hub.rounds.locked().all.get(page).and_then(|page| page.busy.get("b")?.question.clone());
    assert_eq!(left.as_deref(), Some("q3"), "what that leaves running is no answer to the user");
    rested(&talk.hub, page, "b");
    talk.passes_over(page);
    assert!(talk.settles(page));
    assert_eq!(talk.bos_chat_hears(), ["b: Built: 44."]);
}

/// Bo's work for "q" came back, and its report is due on the page. `answered`: a message of his had answered it already.
fn work_came_back(answered: bool) -> Talk {
    let talk = Talk::new();
    let page = &talk.page;
    talk.asks("q", "a", "b", &With::default());
    let (side, turn) = talk.begins(page);
    talk.works("b", "task", Some("q"), None);
    if answered {
        let answers = answering(&talk.hub, &chats::id(page, "b"), "a", Some("q")).unwrap().expect("Ada asked");
        answer(&talk.hub, &answers, "It's 42.").unwrap();
    }
    talk.ends(&side, &turn, Ok(None), false);
    talk.works("b", "task", Some("q"), Some(Ok("Built: 42.")));
    talk.reports("b", page, "task");
    talk
}

/// Bo's message gave Ada what his work came to, then the host went: his chat hears no report beside that, whatever
/// becomes of the turn.
#[tokio::test]
async fn work_a_message_answered_with_is_told_once_also_over_a_restart() {
    type Becomes = fn(&Talk);
    let becomes: [(&str, bool, Becomes); 4] = [
        ("its session is gone", false, |_| {}),
        ("the user stops the page before it goes on", true, |talk| stop(&talk.hub, &talk.page)),
        ("it can't go on", true, |talk| {
            let (side, turn) = talk.hands_over(&talk.page);
            assert!(turn.page.cut_off);
            talk.ends(&side, &turn, Err("no such agent"), false);
        }),
        ("it is handed to nobody", true, |talk| {
            let (token, due) = talk.next(&talk.page).expect("a turn is due");
            talk.hub.store.delete_bot("b").unwrap();
            let took = turn::take(talk.hub.clone(), talk.page.clone(), token, due);
            took.now_or_never().expect("Bo is no longer in the conversation");
        }),
    ];
    for (case, session, then) in becomes {
        let talk = work_came_back(false);
        let page = &talk.page;
        if session {
            talk.has_session(page, "b");
        }
        talk.begins(page);
        let answers = answering(&talk.hub, &chats::id(page, "b"), "a", None).unwrap().expect("Ada asked");
        assert_eq!(answer(&talk.hub, &answers, "Done: 42.").unwrap()["state"], "answered");
        talk.restarts();
        then(&talk);
        assert_eq!(talk.bos_chat_hears(), Vec::<String>::new(), "{case}");
    }
}

/// The question was over before the report's turn, which a Stop then overtook: Bo's chat hears the report.
#[tokio::test]
async fn a_report_after_the_answer_is_told_also_when_a_stop_overtakes_its_turn() {
    let talk = work_came_back(true);
    talk.reads(&talk.page, "a");
    let (side, mut turn) = talk.hands_over(&talk.page);
    stop(&talk.hub, &talk.page);
    let error = ready(&talk.hub, &mut turn, &side, true).unwrap_err();
    ended(&talk.hub, &side, &turn, &Err(error), false);
    let heard = talk.bos_chat_hears();
    assert!(heard.len() == 1 && heard[0].contains("Built: 42."), "{heard:?}");
}

/// Ada's fork asked Cy in held words and he had nothing to add, but her fork can't start to read that: her chat hears it with
/// those words, at their level.
#[tokio::test]
async fn a_chat_told_that_no_answer_came_hears_the_question_at_its_level() {
    let talk = Talk::new();
    let page = &talk.page;
    let row = conversation::get(&talk.hub.store, page).unwrap();
    user_says(&talk.hub, &row, &json!({"text": "@Ada is it done?"}), None).unwrap();
    let (side, turn) = talk.begins(page);
    let asked = With { level: Some(Access::Ask), ..With::from(page, None) };
    let ac = talk.asks("HELD WORDS", "a", "c", &asked).page;
    talk.ends(&side, &turn, Ok(None), false);
    talk.runs(&ac, Ok(None));
    assert_eq!(talk.due(page), ["a Answers"]);
    let (token, due) = talk.next(page).expect("a turn is due");
    turn::over(&talk.hub, page, token, &due, false, Err(anyhow!("no such agent")));
    assert!(talk.homes_hear().iter().any(|heard| heard.contains("HELD WORDS")), "{:?}", talk.homes_hear());
    let prompt = crate::chat::team::conclusion::take(&talk.hub, "a").expect("it waits for Ada's chat").prompt;
    assert!(prompt.contains("level=\"ask\""), "{prompt}");
}

#[tokio::test]
async fn what_an_agent_left_running_is_part_of_its_turn() {
    let left_running = || {
        let talk = Talk::new();
        talk.asks("q", "a", "b", &With::default());
        let (side, turn) = talk.begins(&talk.page);
        talk.ends(&side, &turn, Ok(Some("Building.")), true);
        assert!(talk.question("q").waits() && !talk.settles(&talk.page));
        assert!(talk.round(&talk.page).answering().iter().all(|one| !one.working), "no turn of its runs");
        talk
    };
    // It says nothing of it by itself: it is asked, once.
    let talk = left_running();
    rested(&talk.hub, &talk.page, "b");
    rested(&talk.hub, &talk.page, "b");
    assert_eq!(talk.due(&talk.page), ["b Background"]);
    let (_, prompt) = talk.runs(&talk.page, Ok(Some("Built.")));
    assert!(prompt.contains("What you ran in the background here has ended"), "{prompt}");
    assert_eq!(talk.question("q").state, State::Answered);
    talk.reads(&talk.page, "a");
    assert!(talk.settles(&talk.page));

    // Its agent begins a turn about it by itself.
    let talk = left_running();
    let turn = own_turn(&talk.hub, &talk.page, "b").expect("a turn of the open round");
    assert_eq!(turn.asked.hops, 1, "as far into its chain as the turn that left it running");
    talk.ends("b", &turn, Ok(Some("Built.")), false);
    assert_eq!(talk.question("q").state, State::Answered);
    talk.reads(&talk.page, "a");
    assert!(talk.settles(&talk.page));
    assert!(own_turn(&talk.hub, &talk.page, "b").is_none(), "no round is open to take part in");
    talk.asks("later", "a", "b", &With::default());
    assert!(own_turn(&talk.hub, &talk.page, "b").is_none(), "that session read nothing of the new round");

    // It ended during a later turn, whose words are the last on it.
    let talk = left_running();
    talk.asks("next", "a", "b", &With::default());
    talk.runs(&talk.page, Ok(Some("Built, and yes.")));
    assert_eq!(talk.question("next").state, State::Answered);
    assert_eq!(talk.question("q").state, State::Answered);
    talk.reads(&talk.page, "a");
    assert!(talk.settles(&talk.page));
}

/// The user's limit on rounds counts those of work a turn left running too, whoever says what came of it.
#[tokio::test]
async fn what_comes_of_work_left_running_is_as_far_into_its_chain_as_the_turn_that_left_it() {
    let talk = Talk::new();
    let page = talk.writes("size", "a", &With::default()).page;
    let big = End::Answered { text: "Big.".into(), held: Levels::default(), shown: false };
    assert!(end_after(&talk.hub, "size", &big, 3));
    let (side, turn) = talk.begins(&page);
    let hops = turn.asked.hops;
    assert!(hops >= 3, "{hops}");
    talk.ends(&side, &turn, Ok(Some("Building.")), true);
    rested(&talk.hub, &page, &side);
    let (_, asked) = talk.begins(&page);
    assert_eq!(asked.asked.hops, hops, "it is asked what came of it");
    talk.ends(&side, &asked, Ok(Some("Still building.")), true);
    assert_eq!(own_turn(&talk.hub, &page, &side).unwrap().asked.hops, hops, "it says so by itself");
}

/// So does one that begins once a later turn went further, while it still ran or when nobody knew of it, and so does
/// asking what came of it when that later turn failed.
#[tokio::test]
async fn a_turn_an_agent_begins_goes_on_from_the_furthest_turn_before_it() {
    for (known, fails) in [(true, false), (false, false), (true, true)] {
        let talk = Talk::new();
        let page = talk.writes("size", "a", &With::default()).page;
        talk.writes("price", "a", &With::default());
        let answer = |id: &str, hops: u8| {
            let answer = End::Answered { text: "Big.".into(), held: Levels::default(), shown: false };
            assert!(end_after(&talk.hub, id, &answer, hops));
        };
        answer("size", 3);
        let (side, first) = talk.begins(&page);
        answer("price", 6);
        talk.ends(&side, &first, Ok(Some("Building.")), known);
        let (_, second) = talk.begins(&page);
        assert!(second.asked.hops > first.asked.hops, "{} and {}", second.asked.hops, first.asked.hops);
        let chat = chats::id(&page, &side);
        talk.hub.team.start_turn(&chat, second.asked.hops);
        talk.hub.team.end_turn(&chat);
        let next = if fails {
            talk.ends(&side, &second, Err("it crashed"), false);
            talk.begins(&page).1
        } else {
            talk.ends(&side, &second, Ok(Some("Still building.")), known);
            own_turn(&talk.hub, &page, &side).expect("a turn of the open round")
        };
        assert_eq!(next.asked.hops, second.asked.hops, "left running: {known}, the later turn failed: {fails}");
    }
}

#[tokio::test]
async fn a_computer_that_is_away_holds_no_round() {
    let talk = Talk::new();
    let page = talk.writes("q", "a", &With::default()).page;
    assert!(talk.due(&page).is_empty(), "no fork here answers it");
    assert!(!talk.settles(&page), "that computer does");
    assert!(took(&talk.hub, "q", true));
    assert!(talk.settles(&page) && talk.question("q").waits());
    let answer = End::Answered { text: "Looks good.".into(), held: Levels::default(), shown: false };
    assert!(end(&talk.hub, "q", &answer));
    // No rule here lets that computer further than Ask, and Ada's chat is never held: her fork reads it.
    assert_eq!(talk.due(&page), ["a Answers"]);
    assert_eq!(talk.begins(&page).1.asked.hold.access(), Access::Ask);
    assert_eq!((talk.round(&page).n, talk.round(&page).level()), (2, Access::Allow), "a rule is read at each turn");
}

/// Bo's fork asks Cy and a bot on another computer at once, and Cy answers while that letter is still on its way. It
/// reads the answer once the letter has to wait or can't go, not whenever the other computer is back.
#[tokio::test]
async fn an_answer_waits_for_no_letter_that_cant_arrive_now() {
    for (refused_there, turn_over) in [(false, false), (false, true), (true, false), (true, true)] {
        let case = format!("refused: {refused_there}, the turn that asked is over: {turn_over}");
        let talk = Talk::new();
        let (ab, bc) = (&talk.page, page_of(&talk.hub, "b", "c"));
        talk.asks("q", "a", "b", &With::default());
        let (side, turn) = talk.begins(ab);
        talk.asks("colour", "b", "c", &With::from(ab, Some("q")));
        talk.writes("size", "b", &With::from(ab, Some("q")));
        talk.runs(&bc, Ok(Some("Blue.")));
        assert!(talk.due(ab).is_empty(), "{case}: the letter may still arrive");
        let ends = || talk.ends(&side, &turn, Ok(Some("I asked them.")), false);
        if turn_over {
            ends();
        }
        if refused_there {
            refused(&talk.hub, "size", &anyhow!("it takes no letters"));
        } else {
            assert!(took(&talk.hub, "size", true), "{case}");
        }
        if !turn_over {
            ends();
        }
        assert_eq!(talk.due(ab), ["b Answers"], "{case}");
        let (_, prompt) = talk.runs(ab, Ok(Some("Blue.")));
        assert!(prompt.contains("Blue."), "{case}: {prompt}");
        assert_eq!(talk.question("q").waits(), !refused_there, "{case}");
        if refused_there {
            talk.reads(ab, "a");
        }
        assert!(talk.settles(ab), "{case}");
    }
}

/// The same when the other one asked is only back to waiting for work, which the fork was told of before: after a turn,
/// or one that found nothing left of what it was for.
#[tokio::test]
async fn an_answer_waits_for_nobody_who_has_only_work_left() {
    for runs in [true, false] {
        let talk = Talk::new();
        let (ab, bc, bd) = (&talk.page, page_of(&talk.hub, "b", "c"), page_of(&talk.hub, "b", "d"));
        talk.asks("q", "a", "b", &With::default());
        let (side, turn) = talk.begins(ab);
        talk.asks("size", "b", "d", &With::from(ab, Some("q")));
        talk.ends(&side, &turn, Ok(Some("I asked Dee.")), false);
        let (side, turn) = talk.begins(&bd);
        talk.works("d", "height", Some("size"), None);
        talk.works("d", "width", Some("size"), None);
        talk.ends(&side, &turn, Ok(Some("I'm measuring it.")), false);
        let (side, turn) = talk.begins(ab);
        assert!(turn.prompt.contains("I'm measuring it."), "{}", turn.prompt);
        talk.asks("colour", "b", "c", &With::from(ab, Some("q")));
        talk.ends(&side, &turn, Ok(Some("Dee is measuring it.")), false);

        talk.works("d", "height", Some("size"), Some(Ok("3 m high.")));
        talk.reports("d", &bd, "height");
        talk.runs(&bc, Ok(Some("Blue.")));
        assert!(talk.due(ab).is_empty(), "Dee has a turn that may answer it");
        if runs {
            talk.runs(&bd, Ok(Some("The width is to come.")));
        } else {
            // Its thread was taken up again, and its report with it.
            talk.works("d", "height", Some("size"), None);
            talk.passes_over(&bd);
        }
        assert_eq!(talk.due(ab), ["b Answers"], "its turn ran: {runs}");
        let (_, prompt) = talk.runs(ab, Ok(Some("Blue.")));
        assert!(prompt.contains("Blue."), "{prompt}");
        assert!([ab, &bc, &bd].iter().all(|page| talk.settles(page)));
    }
}

/// Ada's fork asks Bo and Dee for what Cy asked; Bo's asks another computer in turn. Dee answered while that letter was
/// on its way: once it has to wait, nobody has a turn left for Bo's part either.
#[tokio::test]
async fn an_answer_waits_for_nobody_whose_own_question_has_to_wait() {
    let talk = Talk::new();
    let (ab, ac, ad) = (&talk.page, page_of(&talk.hub, "a", "c"), page_of(&talk.hub, "a", "d"));
    talk.asks("first", "c", "a", &With::default());
    let (side, turn) = talk.begins(&ac);
    talk.asks("colour", "a", "b", &With::from(&ac, Some("first")));
    talk.asks("size", "a", "d", &With::from(&ac, Some("first")));
    talk.ends(&side, &turn, Ok(Some("I asked them.")), false);
    let (side, turn) = talk.begins(ab);
    talk.writes("far", "b", &With::from(ab, Some("colour")));
    talk.ends(&side, &turn, Ok(Some("I asked Rev.")), false);
    talk.runs(&ad, Ok(Some("3 m.")));
    assert!(talk.due(&ac).is_empty(), "the letter may still arrive");

    assert!(took(&talk.hub, "far", true));
    assert_eq!(talk.due(&ac), ["a Answers"]);
    let (_, prompt) = talk.runs(&ac, Ok(Some("3 m; the colour is to come.")));
    for told in ["3 m.", "Bo is still at work on", "I asked Rev."] {
        assert!(prompt.contains(told), "{told}: {prompt}");
    }
    assert!([ab, &ac, &ad].iter().all(|page| talk.settles(page)));
}

/// Rev's computer has what Bo's fork asked and says nothing for a day: Bo hears that Rev is still at it, no round stays
/// open for it, and its answer opens the next one.
#[tokio::test]
async fn an_answer_another_computer_takes_over_a_day_for_keeps_nobody_waiting() {
    let talk = Talk::new();
    let ab = &talk.page;
    talk.asks("q", "a", "b", &With::default());
    let (side, turn) = talk.begins(ab);
    let page = talk.writes("size", "b", &With::from(ab, Some("q"))).page;
    assert!(took(&talk.hub, "size", false));
    talk.ends(&side, &turn, Ok(Some("I asked Rev.")), false);
    assert!(talk.due(ab).is_empty() && !talk.settles(ab), "Rev has a turn to take");
    takes_long(&talk.hub, &talk.question("size"));
    takes_long(&talk.hub, &talk.question("size"));
    let (_, prompt) = talk.runs(ab, Ok(Some("Rev is measuring it.")));
    assert!(prompt.contains("Rev on laptop is still at work on"), "{prompt}");
    assert!([ab, &page].iter().all(|page| talk.settles(page)));
    assert!(talk.question("q").waits() && talk.question("size").waits());
    talk.restarts();
    let answer = End::Answered { text: "3 m.".into(), held: Levels::default(), shown: false };
    assert!(end(&talk.hub, "size", &answer));
    assert_eq!((talk.due(ab), talk.round(ab).n), (vec!["b Answers".to_owned()], 2));
    assert!(!end(&talk.hub, "size", &answer));
    talk.runs(ab, Ok(Some("3 m.")));
    assert!(!talk.question("q").waits() && !talk.question("size").waits());
}

#[tokio::test]
async fn a_question_ends_once_the_last_letter_sent_for_it_cant_go() {
    let talk = Talk::new();
    let ab = &talk.page;
    talk.asks("q", "a", "b", &With::default());
    let (side, turn) = talk.begins(ab);
    talk.writes("size", "b", &With::from(ab, Some("q")));
    talk.ends(&side, &turn, Ok(Some("It's blue. I asked Rev for the size.")), false);
    assert!(talk.question("q").waits());
    let mut home = talk.hub.attach_bot_for_test("a");
    refused(&talk.hub, "size", &anyhow!("it takes no letters"));
    assert_eq!(talk.question("q").state, State::Answered);
    assert!(home.try_recv().is_err(), "her fork reads it first");
    let (side, prompt) = talk.runs(ab, Ok(None));
    assert!(side == "a" && prompt.contains("It's blue. I asked Rev for the size."), "{prompt}");
    assert!(talk.settles(ab));
    assert!(matches!(home.try_recv(), Ok(Cmd::Records)), "it handed on nothing: her chat hears it as it came");
    assert!(talk.homes_hear()[0].ends_with("It's blue. I asked Rev for the size."), "{:?}", talk.homes_hear());
}

#[tokio::test]
async fn what_a_side_hands_on_goes_home_at_once_each_thing_once() {
    let talk = Talk::new();
    let page = &talk.page;
    talk.asks("q", "a", "b", &With::default());
    assert!(!talk.settles(page), "Bo has it to answer");
    let (side, turn) = talk.begins(page);
    talk.hands_on(page, &side, "Ada asked.").unwrap();
    talk.hands_on(page, &side, "We sell shoes.").unwrap();
    talk.hands_on(page, &side, "Ada asked.").unwrap();
    let handed = ["b: Ada asked.", "b: We sell shoes."];
    assert!(!talk.settles(page), "Bo is at it");
    assert_eq!(talk.homes_hear(), handed);
    talk.ends(&side, &turn, Ok(Some("Shoes.")), false);
    assert!(talk.hands_on(page, &side, "too late").is_err());
    talk.reads(page, "a");
    assert!(talk.settles(page));
    let heard = talk.homes_hear();
    assert_eq!(heard.iter().filter(|told| told.starts_with("b: ")).collect::<Vec<_>>(), handed.each_ref());
    assert!(heard.len() == 3 && heard[0].starts_with("a: ") && heard[0].contains("Shoes."), "{heard:?}");
    let record = talk.record(page);
    let of_bo = |text: &str| Concluded { by: "b".into(), text: text.into(), level: Access::Allow };
    assert_eq!((record.state, record.topic.as_deref()), (RoundState::Settled, Some("The shop")));
    assert_eq!(record.conclusions, [of_bo("Ada asked."), of_bo("We sell shoes.")]);
}

/// The same words again, for another report that the fork read in a later turn: they stand for that one too, and what
/// still waits is read at once when they are wanted so, whichever record it waits in.
#[tokio::test]
async fn the_same_words_again_stand_for_what_the_later_turn_read_and_can_be_wanted_now() {
    let talk = Talk::new();
    let page = &talk.page;
    for (task, now) in [("first", false), ("second", true)] {
        talk.works("a", task, None, Some(Ok("It builds.")));
        talk.reports("a", page, task);
        let (side, turn) = talk.begins(page);
        let handing = Handing { text: "All good.".to_owned(), topic: None, now };
        submit(&talk.hub, &chats::id(page, &side), handing).unwrap();
        talk.ends(&side, &turn, Ok(None), false);
    }
    let waits = talk.hub.store.unread_records("a").unwrap().into_iter().flat_map(|record| record.news);
    let waits: Vec<_> = waits.map(|news| (news.text, news.how)).collect();
    assert_eq!(waits, [("All good.".to_owned(), How::Now)]);
    assert!(talk.settles(page));
    assert_eq!(talk.homes_hear(), ["a: All good."], "and no report comes as it was beside them");
}

/// Two tasks report in one round and their fork hands on nothing: each goes home under its own name.
#[tokio::test]
async fn each_report_that_comes_as_it_came_goes_by_its_own_task() {
    let talk = Talk::new();
    talk.has_thread("t");
    let page = conversation::handed(&talk.hub, "a", "t", "one").unwrap().id;
    for (task, title, came) in [("one", "Icons", "Drawn."), ("two", "Docs", "Written.")] {
        talk.works("a", task, None, Some(Ok(came)));
        let mut tasks: Vec<Value> = talk.hub.store.kv_get_json("work.a").unwrap();
        for of in tasks.iter_mut().filter(|of| of["id"] == task) {
            (of["title"], of["report"]["title"]) = (title.into(), title.into());
        }
        talk.hub.store.kv_set("work.a", &json!(tasks).to_string()).unwrap();
        talk.reports("a", &page, task);
        talk.runs(&page, Ok(None));
    }
    assert!(talk.settles(&page));
    let records = talk.hub.store.unread_records("a").unwrap();
    let mut heard: Vec<_> = records.into_iter().flat_map(|r| r.news).map(|news| (news.from, news.text)).collect();
    heard.sort();
    let said = |from: &str, text: &str| (from.to_owned(), text.to_owned());
    assert_eq!(heard, [said("Docs", "Written."), said("Icons", "Drawn.")]);
}

/// What both sides took home stands in the order the page names them in, whatever their ids: whoever first asked there,
/// then the other.
#[tokio::test]
async fn both_sides_conclusions_stand_in_the_order_of_the_page() {
    let talk = Talk::new();
    let page = &page_of(&talk.hub, "d", "c");
    let row = conversation::get(&talk.hub.store, page).unwrap();
    user_says(&talk.hub, &row, &json!({"text": "@all Agree on a day."}), None).unwrap();
    for _ in ["Cy", "Dee"] {
        let (side, turn) = talk.begins(page);
        talk.hands_on(page, &side, "Friday.").unwrap();
        talk.ends(&side, &turn, Ok(Some("Friday.")), false);
    }
    assert!(talk.settles(page));
    let by: Vec<String> = talk.record(page).conclusions.into_iter().map(|c| c.by).collect();
    assert_eq!(by, ["c", "d"], "the first in the list goes last");
}

/// Each thing a side hands on is held by itself, also what a turn that failed after had handed on, and what a restart
/// left is there once.
#[tokio::test]
async fn each_conclusion_of_a_side_has_a_level_of_its_own_and_outlasts_its_turn() {
    let talk = Talk::new();
    let page = &talk.page;
    talk.asks("q1", "a", "b", &With::default());
    let (side, turn) = talk.begins(page);
    talk.hands_on(page, &side, "The first.").unwrap();
    talk.ends(&side, &turn, Ok(Some("Yes.")), false);
    talk.reads(page, "a");
    talk.asks("q2", "a", "b", &With { level: Some(Access::Ask), ..With::default() });
    let (side, turn) = talk.begins(page);
    talk.hands_on(page, &side, "The second.").unwrap();
    talk.ends(&side, &turn, Err("the agent crashed"), false);
    talk.reads(page, "a");
    assert!(talk.settles(page));
    let of_bo = |text: &str, level| Concluded { by: "b".into(), text: text.into(), level };
    let record = talk.record(page);
    assert_eq!(record.conclusions, [of_bo("The first.", Access::Allow), of_bo("The second.", Access::Ask)]);
    let events = talk.hub.analytics.take_events();
    let settled: Vec<_> = events.iter().filter(|e| e["event"] == "round_settled").map(|e| &e["properties"]).collect();
    assert_eq!(settled.len(), 1, "{settled:?}");
    assert_eq!((&settled[0]["conclusions"], &settled[0]["originals"]), (&json!(2), &json!(2)), "{settled:?}");
    assert_eq!(settled[0]["topic"], true, "{settled:?}");

    let talk = Talk::new();
    let page = &talk.page;
    talk.asks("q", "a", "b", &With::default());
    let (side, _) = talk.begins(page);
    talk.hands_on(page, &side, "Before it went down.").unwrap();
    talk.restarts();
    talk.restarts();
    talk.reads(page, "a");
    assert!(talk.settles(page));
    let heard = talk.homes_hear();
    assert_eq!(heard.iter().filter(|told| told.starts_with("b: ")).collect::<Vec<_>>(), ["b: Before it went down."]);
}

/// The card of a page names the level its home is held to, also where the rule holds it and not a message.
#[tokio::test]
async fn a_conclusions_card_names_the_level_its_home_gets_it_at() {
    let talk = Talk::new();
    let page = &talk.page;
    crate::access::set_local(&talk.hub.store, Level::Ask).unwrap();
    talk.asks("q", "a", "b", &With::default());
    let (side, _) = talk.begins(page);
    talk.hands_on(page, &side, "Yes.").unwrap();
    let page = talk.hub.store.history(page, i64::MAX, 50).unwrap();
    let cards: Vec<_> = page.iter().filter_map(|e| e.data["conclusion"]["level"].as_str()).collect();
    assert_eq!(cards, ["ask"]);
}

/// What the page keeps for a chat of an answer its fork read is held as the answer would be if it went there by itself.
#[tokio::test]
async fn an_answer_kept_for_a_chat_is_held_by_the_rules_it_was_read_under() {
    let talk = Talk::new();
    let page = &talk.page;
    talk.asks("which colour?", "a", "b", &With::default());
    crate::access::set_local(&talk.hub.store, Level::Ask).unwrap();
    talk.runs(page, Ok(Some("Blue.")));
    talk.begins(page);
    let owed = talk.round(page).side("a").owed;
    assert_eq!(owed.iter().map(|owed| owed.said.level).collect::<Vec<_>>(), [Access::Ask]);
}

/// Ada's fork asked Cy on in held words, and he has nothing to add: what her chat is told quotes those words.
#[tokio::test]
async fn what_is_kept_for_a_chat_is_held_by_the_question_it_quotes_also_when_no_answer_came() {
    let talk = Talk::new();
    let page = &talk.page;
    let row = conversation::get(&talk.hub.store, page).unwrap();
    user_says(&talk.hub, &row, &json!({"text": "@Ada is it done?"}), None).unwrap();
    let (side, turn) = talk.begins(page);
    let ac = talk.asks("done?", "a", "c", &With { via: Some(Via::OwnThread), ..With::from(page, None) }).page;
    talk.ends(&side, &turn, Ok(None), false);
    talk.runs(&ac, Ok(Some("Yes.")));
    let (side, turn) = talk.begins(page);
    let levels = || talk.round(page).side("a").owed.iter().map(|owed| owed.said.level).collect::<Vec<_>>();
    assert_eq!(levels(), [Access::Allow]);
    talk.asks("HELD WORDS", "a", "c", &With { level: Some(Access::Ask), ..With::from(page, None) });
    talk.ends(&side, &turn, Ok(None), false);
    talk.runs(&ac, Ok(None));
    talk.begins(page);
    assert_eq!(levels(), [Access::Ask]);
}

/// A bot's own chat asked, and the answer is held below Allow: its fork on the page reads it, and the chat hears it once,
/// framed at its level, whatever becomes of that turn. Unless the fork hands on something of its own.
#[tokio::test]
async fn a_chat_that_asked_hears_a_held_answer_once_whatever_becomes_of_its_forks_turn() {
    type Read = fn(&Talk);
    let read_by = |read: Read| {
        let talk = Talk::new();
        talk.asks("which colour?", "a", "b", &With { level: Some(Access::Ask), ..With::default() });
        talk.runs(&talk.page, Ok(Some("Blue.")));
        assert_eq!(talk.due(&talk.page), ["a Answers"], "never the chat");
        assert!(!talk.settles(&talk.page));
        read(&talk);
        assert!(talk.settles(&talk.page));
        assert!(talk.question("which colour?").heard);
        talk
    };
    let as_it_came: [(&str, Read); 4] = [
        ("its fork hands on nothing", |talk| {
            talk.runs(&talk.page, Ok(Some("Fine.")));
        }),
        ("its turn fails", |talk| {
            talk.runs(&talk.page, Err("the agent crashed"));
        }),
        ("its turn never begins", |talk| {
            let (side, _, turn) = talk.takes_up(&talk.page);
            talk.ends(&side, &turn, Err("no such agent"), false);
        }),
        ("the user stops the page first", |talk| stop(&talk.hub, &talk.page)),
    ];
    for (case, read) in as_it_came {
        let talk = read_by(read);
        let heard = talk.homes_hear();
        assert_eq!(heard.len(), 1, "{case}: {heard:?}");
        for told in ["a: ", "Bo replied to your send_message request", "Blue."] {
            assert!(heard[0].contains(told), "{case}: {told}: {heard:?}");
        }
        let prompt = crate::chat::team::conclusion::take(&talk.hub, "a").expect("it waits for Ada's chat").prompt;
        assert!(prompt.contains("level=\"ask\""), "{case}: {prompt}");
    }
    let talk = read_by(|talk| {
        let (side, turn) = talk.begins(&talk.page);
        talk.hands_on(&talk.page, &side, "It's blue.").unwrap();
        talk.ends(&side, &turn, Ok(None), false);
    });
    assert_eq!(talk.homes_hear(), ["a: It's blue."]);
}

/// Reports that share a turn go by the newest: the conclusion is named after its task, and says whether that failed.
#[tokio::test]
async fn a_conclusion_on_finished_work_goes_by_the_newest_report_its_fork_read() {
    let (done, cut) = (Ok("exported"), Err("its agent stopped"));
    let read = |outcomes: &[(Result<&str, &str>, bool)]| {
        let talk = Talk::new();
        let tasks: Vec<Value> = outcomes
            .iter()
            .enumerate()
            .map(|(n, (outcome, stayed_done))| {
                let (id, title) = (format!("t{n}"), format!("Export {n}"));
                let report =
                    json!({"task": id, "title": title, "outcome": outcome, "hops": 1, "stayedDone": stayed_done});
                json!({"id": id, "title": title, "brief": "x", "status": "done", "order": n, "createdAt": 0,
                    "startedAt": 1, "source": {"kind": "bot"}, "report": report})
            })
            .collect();
        talk.hub.store.kv_set("work.a", &json!(tasks).to_string()).unwrap();
        for n in 0..outcomes.len() {
            talk.reports("a", &talk.page, &format!("t{n}"));
        }
        talk.runs(&talk.page, Ok(None));
        let state = talk.round(&talk.page).side("a");
        let owed: Vec<_> = state.owed.iter().map(|owed| owed.said.text.as_str()).collect();
        (state.reported.expect("it read reports"), owed.join("\n"))
    };
    let cases: [(&[_], _); 4] = [(&[done], false), (&[cut], true), (&[cut, done], false), (&[done, cut], true)];
    for (outcomes, failed) in cases {
        let last = outcomes.len() - 1;
        let (reported, owed) = read(&outcomes.iter().map(|outcome| (*outcome, false)).collect::<Vec<_>>());
        assert_eq!((reported.failed, reported.title), (failed, format!("Export {last}")), "{outcomes:?}");
        assert_eq!(owed.matches("exported").count(), outcomes.iter().filter(|o| o.is_ok()).count(), "{owed}");
    }
    // One that stayed done as its thread couldn't go on is still done, and says why.
    let (reported, owed) = read(&[(Err("folder /gone does not exist"), true)]);
    assert!(!reported.failed, "a failed resume of a done task does not mark the card failed");
    assert!(owed.contains("/gone") && owed.contains("still done"), "{owed}");
}

#[tokio::test]
async fn a_home_hears_its_works_report_as_it_came_unless_its_fork_hands_something_on() {
    let talk = Talk::new();
    let page = &talk.page;
    talk.works("a", "silent", None, Some(Ok("It builds.")));
    talk.reports("a", page, "silent");
    talk.runs(page, Ok(None));
    assert!(talk.settles(page));
    assert_eq!(talk.homes_hear(), ["a: It builds."]);
    assert!(talk.record(page).conclusions.is_empty(), "nobody wrote one");

    talk.works("a", "told", None, Some(Ok("It passes.")));
    talk.reports("a", page, "told");
    let (side, turn) = talk.begins(page);
    talk.hands_on(page, &side, "Built and tested.").unwrap();
    talk.ends(&side, &turn, Ok(Some("Done.")), false);
    assert!(talk.settles(page));
    let heard = talk.homes_hear();
    assert!(heard.iter().any(|told| told == "a: Built and tested."), "{heard:?}");
    assert!(!heard.iter().any(|told| told.contains("It passes.")), "{heard:?}");
}

/// A fork that reads two tasks' reports in one round, a turn each, and hands something on only of the second: the first
/// still comes home, as it came.
#[tokio::test]
async fn what_a_turn_hands_on_of_one_tasks_report_leaves_anothers_owed() {
    let talk = Talk::new();
    let page = &talk.page;
    talk.works("a", "first", None, Some(Ok("It builds.")));
    talk.reports("a", page, "first");
    let (side, turn) = talk.begins(page);
    // The second comes while it reads the first.
    talk.works("a", "second", None, Some(Ok("It passes.")));
    talk.reports("a", page, "second");
    talk.ends(&side, &turn, Ok(None), false);
    let (side, turn) = talk.begins(page);
    talk.hands_on(page, &side, "Built and tested.").unwrap();
    talk.ends(&side, &turn, Ok(Some("Done.")), false);
    assert!(talk.settles(page));
    let mut heard = talk.homes_hear();
    heard.sort_unstable();
    assert_eq!(heard, ["a: Built and tested.", "a: It builds."]);
}

/// What a turn handed on stands for the report it read, also where a restart cuts that turn off: once, or twice, after
/// which it doesn't go on.
#[tokio::test]
async fn what_a_cut_off_turn_handed_on_stands_for_the_report_it_read() {
    for cuts in [1, 2] {
        let talk = Talk::new();
        let page = &talk.page;
        talk.has_session(page, "a");
        talk.works("a", "told", None, Some(Ok("It passes.")));
        talk.reports("a", page, "told");
        let (side, _) = talk.begins(page);
        talk.hands_on(page, &side, "Built and tested.").unwrap();
        talk.restarts();
        if cuts == 1 {
            talk.runs(page, Ok(Some("Done.")));
        } else {
            talk.begins(page);
            talk.restarts();
        }
        assert!(talk.settles(page), "{cuts}");
        assert_eq!(talk.homes_hear(), ["a: Built and tested."], "{cuts}");
    }
}

/// A report whose fork didn't get to the end of reading it goes home by itself, beside what an earlier one left owed:
/// each once, however that turn ended.
#[tokio::test]
async fn a_report_its_fork_didnt_finish_reading_comes_home_once() {
    type Ends = fn(&Talk, &str, &GroupTurn);
    let cases: [(&str, Ends); 5] = [
        ("its turn fails", |talk, side, turn| talk.ends(side, turn, Err("the agent crashed"), false)),
        ("a Stop cuts it off", |talk, side, turn| {
            stop(&talk.hub, &talk.page);
            talk.ends(side, turn, Err("cancelled"), false);
        }),
        ("a Stop comes as it ends", |talk, side, turn| {
            stop(&talk.hub, &talk.page);
            talk.ends(side, turn, Ok(None), false);
        }),
        ("its host goes, and its session with it", |talk, _, _| talk.restarts()),
        ("a Stop cuts it off on the next host", |talk, side, _| {
            *talk.hub.rounds.locked() = Pages { held: true, ..Pages::default() };
            let turn = taken_over(&talk.hub, &talk.page, side).expect("its agent runs on");
            stop(&talk.hub, &talk.page);
            talk.ends(side, &turn, Err("cancelled"), false);
        }),
    ];
    for (case, ends) in cases {
        let talk = Talk::new();
        let page = &talk.page;
        talk.works("a", "first", None, Some(Ok("It builds.")));
        talk.reports("a", page, "first");
        talk.runs(page, Ok(None));
        talk.works("a", "second", None, Some(Ok("It ships.")));
        talk.reports("a", page, "second");
        let (side, turn) = talk.begins(page);
        ends(&talk, &side, &turn);
        assert!(talk.settles(page), "{case}");
        let heard = talk.homes_hear();
        let chat = talk.hub.store.history("a", i64::MAX, 50).unwrap();
        let shown: Vec<_> = chat.iter().map(|line| line.data.to_string()).collect();
        for report in ["It builds.", "It ships."] {
            let waits = heard.iter().filter(|told| told.contains(report)).count();
            assert_eq!(waits, 1, "{case}: {report}: {heard:?}");
            assert!(!shown.iter().any(|line| line.contains(report)), "{case}: {report} in the chat: {shown:?}");
        }
    }
}

/// What a thread asked is answered to its fork on their page, which hands it on, or its words go to the thread as they
/// came: once, and holding the turn that reads them as the answer did.
#[tokio::test]
async fn what_a_thread_asked_comes_to_it_once_through_its_fork() {
    for hands_on in [true, false] {
        let talk = Talk::new();
        talk.has_thread("t");
        let page = page_of(&talk.hub, "t", "b");
        talk.asks("which colour?", "t", "b", &With { level: Some(Access::Ask), ..With::default() });
        talk.runs(&page, Ok(Some("Blue.")));
        assert_eq!(talk.due(&page), ["t Answers"], "{hands_on}");
        let (side, turn) = talk.begins(&page);
        assert!(turn.prompt.contains("Blue."), "{}", turn.prompt);
        if hands_on {
            talk.hands_on(&page, "t", "It is blue.").unwrap();
        }
        talk.ends(&side, &turn, Ok(None), false);
        assert!(talk.question("which colour?").heard && talk.settles(&page), "{hands_on}");
        let heard = talk.homes_hear();
        let words = if hands_on { "It is blue." } else { "Blue." };
        let threads: Vec<_> = heard.iter().filter(|heard| heard.starts_with("t: ")).collect();
        assert!(threads.len() == 1 && threads[0].contains(words), "{hands_on}: {heard:?}");
        assert!(!heard.iter().any(|heard| heard.starts_with("a: ")), "nor its bot: {heard:?}");
        let news = talk.hub.store.unread_records("t").unwrap().remove(0).news.remove(0);
        assert_eq!(news.answers.map(|holds| holds.level), Some(Access::Ask), "{hands_on}: its turn is held as far");
    }
}

/// Work has one capsule in its bot's chat: what its thread asks that bot on the way adds none until something came of it.
#[tokio::test]
async fn a_thread_that_asks_its_bot_shows_as_its_work_alone() {
    for has_capsule in [true, false] {
        let talk = Talk::new();
        talk.has_thread("t");
        let task = json!({"id": "task", "title": "Ship", "brief": "x", "status": "working", "order": 1, "createdAt": 0,
            "startedAt": 1, "thread": "t"});
        talk.hub.store.kv_set_json("work.a", &json!([task])).unwrap();
        let page = page_of(&talk.hub, "a", "t");
        if has_capsule {
            let to = json!({"id": page, "name": "Ship", "work": true});
            talk.hub.change_rounds(|c| c.capsule("a", &records::of_work("task"), &page, 1, &to)).unwrap();
        }
        let asked = talk.asks("which colour?", "t", "a", &With::default());
        let capsule = |home: &str| talk.hub.store.record(home, &records::of_round(&page, asked.round)).unwrap();
        assert_eq!(capsule("a").is_none(), has_capsule);
        assert!(capsule("t").is_some(), "the thread shows what it asked");
    }
}

/// A thread goes by its task on a page, as the user reads it there: its bot's name is its bot's alone.
#[tokio::test]
async fn what_the_user_writes_is_for_the_side_it_names() {
    let talk = Talk::new();
    talk.has_thread("t");
    let task = json!({"id": "task", "title": "Shop page", "brief": "x", "status": "working", "order": 1, "createdAt": 0,
        "startedAt": 1, "thread": "t"});
    talk.hub.store.kv_set_json("work.a", &json!([task])).unwrap();
    let page = page_of(&talk.hub, "a", "t");
    let users = conversation::get(&talk.hub.store, &page).unwrap();
    for (text, whose) in [("@Ada go on", vec!["a"]), ("@Shop page go on", vec!["t"]), ("Go on", vec!["a", "t"])] {
        user_says(&talk.hub, &users, &json!({"text": text}), None).unwrap();
        let mut speak: Vec<String> = whose.iter().map(|_| talk.runs(&page, Ok(None)).0).collect();
        speak.sort();
        assert_eq!(
            (speak, talk.due(&page).len()),
            (whose.iter().map(|side| (*side).to_owned()).collect(), 0),
            "{text}"
        );
    }
}

/// What the user told a thread since is no part of the round its report opened.
#[tokio::test]
async fn a_thread_the_user_told_to_go_on_holds_no_round_of_its_report() {
    let talk = Talk::new();
    talk.has_thread("t");
    talk.works("a", "task", None, Some(Ok("It builds.")));
    let page = conversation::handed(&talk.hub, "a", "t", "task").unwrap().id;
    talk.reports("a", &page, "task");
    talk.hub.set_runtime("t", |r| r.status = BotStatus::Working);
    talk.runs(&page, Ok(None));
    assert!(talk.settles(&page));
    assert_eq!(talk.homes_hear(), ["a: It builds."]);
}

/// A conclusion on its way to a thread waits for its box's lock, and whoever holds that may ask about any page.
#[tokio::test]
async fn a_conclusion_going_home_to_a_thread_holds_up_no_page() {
    let talk = Talk::new();
    talk.has_thread("t");
    let task = json!({"id": "task", "title": "Build", "brief": "x", "status": "working", "order": 1, "createdAt": 0,
        "startedAt": 1, "thread": "t"});
    talk.hub.store.kv_set("work.a", &json!([task]).to_string()).unwrap();
    let page = page_of(&talk.hub, "b", "t");
    talk.asks("q", "b", "t", &With { via: Some(Via::ToThread), ..With::default() });
    let (side, _) = talk.begins(&page);
    let (hub, runtime) = (talk.hub.clone(), tokio::runtime::Handle::current());
    let hands_on = work::with_boxes_held(&talk.hub, || {
        let hands_on = std::thread::spawn(move || {
            let _runtime = runtime.enter();
            let now = Handing { text: "Bo asked.".to_owned(), topic: None, now: true };
            submit(&hub, &chats::id(&page, &side), now).unwrap();
        });
        let until = std::time::Instant::now() + Duration::from_secs(10);
        while talk.hub.store.homes_with_news().unwrap().is_empty() {
            assert!(std::time::Instant::now() < until, "it is kept before it goes home");
            std::thread::sleep(Duration::from_millis(5));
        }
        std::thread::sleep(Duration::from_millis(50));
        assert!(talk.hub.rounds.pages.try_lock().is_ok(), "the pages go on meanwhile");
        hands_on
    });
    hands_on.join().unwrap();
    assert!(talk.homes_hear().is_empty(), "handed over");
    let heard = talk.hub.store.history("t", i64::MAX, 10).unwrap();
    assert_eq!(heard.iter().filter(|e| e.data["concluded"] == true).count(), 1, "{heard:?}");
}

#[tokio::test]
async fn what_a_finished_threads_fork_hands_on_reaches_the_thread_and_the_record() {
    let talk = Talk::new();
    talk.has_thread("t");
    let page = page_of(&talk.hub, "a", "t");
    let finished = With { via: Some(Via::OwnThread), ..With::from(&page, None) };
    talk.asks("q", "a", "t", &finished);
    let (side, turn) = talk.begins(&page);
    assert_eq!(side, "t");
    talk.hands_on(&page, &side, "Ada asked about the parser.").unwrap();
    talk.ends(&side, &turn, Ok(Some("I changed the parser.")), false);
    // Ada's fork reads the answer and has nothing to add: her chat, which asked, hears it as it came.
    assert_eq!(talk.runs(&page, Ok(None)).0, "a");
    assert!(talk.settles(&page));
    assert_eq!(talk.homes_hear(), ["a: I changed the parser.", "t: Ada asked about the parser."]);
    let by: Vec<String> = talk.record(&page).conclusions.into_iter().map(|c| c.by).collect();
    assert_eq!(by, ["t"]);
}

#[tokio::test]
async fn stop_ends_what_waits_there_and_leaves_an_unread_answer_where_it_was_given() {
    let talk = Talk::new();
    let (page, bc) = (&talk.page, page_of(&talk.hub, "b", "c"));
    talk.asks("running", "a", "b", &With::default());
    talk.asks("waiting", "a", "b", &With::default());
    let (side, turn) = talk.begins(page);
    talk.asks("answered", "b", "c", &With::from(page, Some("running")));
    talk.runs(&bc, Ok(Some("Blue.")));
    talk.works("a", "task", None, Some(Ok("It builds.")));
    talk.reports("a", page, "task");
    assert_eq!(talk.due(page).len(), 3);
    stop(&talk.hub, page);

    let (cut, never) = (talk.question("running"), talk.question("waiting"));
    assert_eq!((cut.reason, never.reason), (Some(Reason::Stopped), Some(Reason::Stopped)));
    assert!(cut.detail.unwrap().contains("Partial work may have happened"));
    assert_eq!(never.detail.as_deref(), Some("Cancelled before execution."));
    assert_eq!(talk.due(page), Vec::<String>::new());
    let answered = talk.question("answered");
    assert_eq!((answered.state, answered.heard), (State::Answered, true));
    let heard = talk.homes_hear();
    assert!(heard.iter().all(|told| told.starts_with("a: ")), "{heard:?}");
    for told in ["It builds.", "Partial work may have happened", "Cancelled before execution."] {
        assert_eq!(heard.iter().filter(|heard| heard.contains(told)).count(), 1, "{told}: {heard:?}");
    }
    assert_eq!(heard.len(), 3, "{heard:?}");
    assert_eq!(talk.record(page).state, RoundState::Stopped);
    // The turn it cut off ends now, and changes nothing more.
    talk.ends(&side, &turn, Err("cancelled"), false);
    assert_eq!(talk.question("running").reason, Some(Reason::Stopped));
    assert!(talk.settles(page));
}

#[tokio::test]
async fn what_was_asked_from_a_page_the_user_stopped_holds_up_nothing_asked_later() {
    let talk = Talk::new();
    let (ab, bc, bd) = (&talk.page, page_of(&talk.hub, "b", "c"), page_of(&talk.hub, "b", "d"));
    let row = conversation::get(&talk.hub.store, ab).unwrap();
    user_says(&talk.hub, &row, &json!({"text": "@Bo what size is it?"}), None).unwrap();
    let (side, turn) = talk.begins(ab);
    talk.asks("size", "b", "d", &With::from(ab, None));
    stop(&talk.hub, ab);
    talk.ends(&side, &turn, Err("cancelled"), false);
    assert!(talk.question("size").waits(), "Dee is asked on another page, which goes on");

    user_says(&talk.hub, &row, &json!({"text": "@Bo what colour, then?"}), None).unwrap();
    let (side, turn) = talk.begins(ab);
    talk.asks("colour", "b", "c", &With::from(ab, None));
    talk.ends(&side, &turn, Ok(Some("I asked Cy.")), false);
    talk.runs(&bc, Ok(Some("Blue.")));
    assert_eq!(talk.due(ab), ["b Answers"], "it waits for nothing the stopped talk wanted");
    let (_, prompt) = talk.runs(ab, Ok(Some("Blue.")));
    assert!(prompt.contains("Blue.") && !prompt.contains("size"), "{prompt}");
    talk.runs(&bd, Ok(Some("3 m.")));
    assert!(talk.due(ab).is_empty(), "the answer stays where it was given");
    let size = talk.question("size");
    assert_eq!((size.state, size.heard), (State::Answered, true));
    assert!([ab, &bc, &bd].iter().all(|page| talk.settles(page)));
}

/// Bo is deleted while Ada's fork on Cy's page waits for his answer: his page goes with him, and what was asked there
/// once that fork heard that none comes.
#[tokio::test]
async fn whoever_asked_a_bot_hears_that_it_was_deleted() {
    let talk = Talk::new();
    let (ab, ac) = (&talk.page, page_of(&talk.hub, "a", "c"));
    talk.asks("first", "c", "a", &With::default());
    let (side, turn) = talk.begins(&ac);
    talk.asks("colour", "a", "b", &With::from(&ac, Some("first")));
    talk.asks("heard", "a", "b", &With::default());
    talk.ends(&side, &turn, Ok(Some("I asked Bo.")), false);
    talk.begins(ab);
    talk.hub.delete_bot("b").unwrap();
    assert_eq!(talk.due(&ac), ["a Answers"]);
    talk.restarts();
    assert_eq!(talk.due(&ac), ["a Answers"], "the next host tells it too");
    let (_, prompt) = talk.runs(&ac, Ok(Some("Bo is gone.")));
    assert!(prompt.contains("Recipient stopped."), "{prompt}");
    assert_eq!(talk.question("first").state, State::Answered);
    for id in ["colour", "heard"] {
        assert!(talk.hub.store.question(id).unwrap().is_none(), "{id}: nothing is left of his page");
    }
}

/// A deleted bot's threads and pages go with it: what one still had to report, and what its fork handed on elsewhere,
/// have no chat left to go to.
#[tokio::test]
async fn nothing_waits_for_a_bot_that_was_deleted() {
    let talk = Talk::new();
    talk.has_thread("thread-t");
    let page = conversation::handed(&talk.hub, "a", "thread-t", "task").unwrap().id;
    talk.works("a", "task", None, Some(Ok("It builds.")));
    talk.reports("a", &page, "task");
    talk.asks("q", "b", "a", &With::default());
    let (side, _) = talk.begins(&talk.page);
    talk.hands_on(&talk.page, &side, "Bo asked.").unwrap();
    talk.hub.delete_bot("a").unwrap();
    let heard = talk.homes_hear();
    assert!(!heard.iter().any(|told| told.starts_with("a: ")), "{heard:?}");
}

/// A Stop may overtake a turn on its way to its fork: the round it was part of is gone as it would begin.
#[tokio::test]
async fn a_report_whose_turn_a_stop_overtook_comes_home() {
    let talk = Talk::new();
    let page = &talk.page;
    talk.works("a", "task", None, Some(Ok("It builds.")));
    talk.reports("a", page, "task");
    let (side, mut turn) = talk.hands_over(page);
    stop(&talk.hub, page);
    let over = ready(&talk.hub, &mut turn, &side, false).unwrap_err();
    ended(&talk.hub, &side, &turn, &Err(over), false);
    assert!(work::report_of(&talk.hub.store, "a", "task").is_none(), "told");
    let heard = talk.homes_hear();
    assert!(heard.len() == 1 && heard[0].starts_with("a: ") && heard[0].contains("It builds."), "{heard:?}");
}

/// A turn on answers reads each once: as the answer, not as the message its page has of it. Another message that says
/// the same is somebody else's word.
#[tokio::test]
async fn a_turn_on_answers_leaves_out_their_messages_and_no_other_that_says_the_same() {
    let talk = Talk::new();
    let (ab, bc) = (&talk.page, page_of(&talk.hub, "b", "c"));
    talk.asks("q", "a", "b", &With::default());
    let (side, turn) = talk.begins(ab);
    talk.asks("colour", "b", "c", &With::from(ab, Some("q")));
    talk.ends(&side, &turn, Ok(Some("I asked Cy.")), false);
    talk.says(ab, "a", "Blue.", Access::Allow);
    talk.runs(&bc, Ok(Some("Blue.")));
    let (_, prompt) = talk.runs(ab, Ok(None));
    assert_eq!(prompt.matches("Blue.").count(), 2, "Cy's answer, and what Ada said: {prompt}");

    let talk = Talk::new();
    talk.asks("which?", "a", "b", &With { level: Some(Access::Ask), ..With::default() });
    talk.runs(&talk.page, Ok(Some("Blue.")));
    let (side, prompt) = talk.runs(&talk.page, Ok(None));
    assert_eq!((side.as_str(), prompt.matches("Blue.").count()), ("a", 1), "{prompt}");
}

#[tokio::test]
async fn a_fork_reads_the_page_as_it_enters_a_round_and_then_only_what_is_new() {
    let talk = Talk::new();
    let page = &talk.page;
    talk.asks("q1", "a", "b", &With::default());
    let (side, turn) = talk.begins(page);
    talk.hands_on(page, &side, "We sell shoes.").unwrap();
    talk.ends(&side, &turn, Ok(Some("Shoes.")), false);
    talk.reads(page, "a");
    assert!(talk.settles(page));
    for n in 0..HISTORY_LINES {
        talk.says(page, "a", &format!("line {n}"), Access::Allow);
    }
    talk.asks("q2", "a", "b", &With::default());
    let (_, entered) = talk.runs(page, Ok(Some("Yes.")));
    for told in [
        "You are Bo",
        "- Ada, another of the user's bots",
        "round=\"1\" topic=\"The shop\" state=\"answered\"",
        "Ada asked Bo: \"q1\" (answered)",
        "Bo handed on: We sell shoes.",
        "3 earlier ones aren't shown.",
        "line 23",
        "report_conclusion",
        "ASKED q2",
    ] {
        assert!(entered.contains(told), "{told}: {entered}");
    }
    assert!(!entered.contains("line 0"), "{entered}");
    talk.reads(page, "a");

    talk.asks("q3", "a", "b", &With::default());
    let (_, next) = talk.runs(page, Ok(Some("No.")));
    assert!(next.contains("ASKED q3") && next.contains("No other new messages here"), "{next}");
    assert!(!next.contains("You are Bo") && !next.contains("line 23"), "{next}");
    talk.reads(page, "a");

    // Its session was summarized: it reads all of it again.
    summarized(&talk.hub, page, "b");
    talk.asks("q4", "a", "b", &With::default());
    let (_, again) = talk.runs(page, Ok(None));
    assert!(again.contains("You are Bo") && again.contains("line 23") && again.contains("ASKED q4"), "{again}");
}

#[tokio::test]
async fn held_words_hold_the_round_they_are_said_in_and_are_withheld_from_a_freer_one() {
    let talk = Talk::new();
    let page = &talk.page;
    talk.asks("OLD QUESTION", "a", "b", &With { level: Some(Access::Ask), ..With::default() });
    let (side, turn) = talk.begins(page);
    assert_eq!(turn.asked.hold.access(), Access::Ask);
    talk.hands_on(page, &side, "OLD CONCLUSION").unwrap();
    talk.ends(&side, &turn, Ok(None), false);
    talk.reads(page, "a");
    assert!(talk.settles(page));

    talk.asks("q", "a", "b", &With::default());
    let (side, turn) = talk.begins(page);
    assert_eq!(turn.asked.hold.access(), Access::Allow);
    assert!(!turn.prompt.contains("OLD ") && !turn.prompt.contains("The shop"), "{}", turn.prompt);
    let withheld = turn.prompt.matches("this turn can't read it").count();
    assert_eq!(withheld, 3, "the message, and what its round's record says of it: {}", turn.prompt);
    talk.ends(&side, &turn, Ok(None), false);
    talk.reads(page, "a");

    talk.says(page, "a", "NEW SECRET", Access::Ask);
    talk.asks("next", "a", "b", &With::default());
    let (_, turn) = talk.begins(page);
    assert!(turn.prompt.contains("NEW SECRET"), "{}", turn.prompt);
    assert_eq!((turn.asked.hold.access(), talk.round(page).level()), (Access::Ask, Access::Ask));
}

/// Ada's chat and her fork on Cy's page both ask Bo, on the one page the two bots have.
#[tokio::test]
async fn an_answer_is_held_by_what_was_asked_from_elsewhere_and_not_by_its_own_question() {
    let talk = Talk::new();
    let (ab, ac) = (&talk.page, page_of(&talk.hub, "a", "c"));
    talk.asks("first", "c", "a", &With { level: Some(Access::Ask), ..With::default() });
    talk.begins(&ac);
    talk.asks("held", "a", "b", &With { level: Some(Access::Ask), ..With::from(&ac, Some("first")) });
    talk.asks("free", "a", "b", &With::default());
    talk.runs(ab, Ok(Some("Blue.")));
    talk.runs(ab, Ok(Some("Red.")));
    let levels = |id: &str| (talk.question(id).others(), talk.question(id).level());
    assert_eq!(levels("held"), (Levels::default(), Access::Ask), "whoever asked said the held words itself");
    assert_eq!(levels("free"), (Levels::from(&ac, Access::Ask), Access::Ask), "Bo had read the other one by then");
}

/// Ada asks Bo, who asks Rev on another computer, whose words no rule here lets further than Ask.
#[tokio::test]
async fn an_answers_own_words_hold_nothing_that_goes_back_to_where_they_were_said() {
    let talk = Talk::new();
    let ab = &talk.page;
    talk.asks("q", "a", "b", &With::default());
    let (side, turn) = talk.begins(ab);
    let rev = talk.writes("size", "b", &With::from(ab, Some("q"))).page;
    talk.ends(&side, &turn, Ok(Some("I asked Rev.")), false);
    assert!(end(&talk.hub, "size", &End::Answered { text: "Big.".into(), held: Levels::default(), shown: false }));
    let (side, turn) = talk.begins(ab);
    assert_eq!((turn.asked.hold.access(), talk.round(ab).level()), (Access::Ask, Access::Ask));
    talk.asks("back", "b", "a", &With::from(&rev, None));
    talk.ends(&side, &turn, Ok(Some("Big.")), false);
    assert_eq!(talk.question("q").others(), Levels::from(&rev, Access::Ask), "Ada's chat never had Rev's words");
    talk.runs(ab, Ok(Some("Fine.")));
    assert_eq!(talk.question("back").others(), Levels::default(), "Rev said them on that page");
}

/// Bo asked Rev in a round that Ada's fork on Cy's page opened with held words, and hears in a later one, which her chat
/// opened with free ones.
#[tokio::test]
async fn an_answer_holds_a_later_round_by_what_held_the_one_it_was_asked_in() {
    let talk = Talk::new();
    let (ab, ac) = (&talk.page, page_of(&talk.hub, "a", "c"));
    let asks = |level, from| With { level: Some(level), ..from };
    talk.asks("first", "c", "a", &asks(Access::Auto, With::default()));
    talk.begins(&ac);
    talk.asks("held", "a", "b", &asks(Access::Auto, With::from(&ac, Some("first"))));
    let (side, turn) = talk.begins(ab);
    let rev = talk.writes("size", "b", &asks(Access::Auto, With::from(ab, Some("held")))).page;
    talk.ends(&side, &turn, Ok(Some("I asked Rev.")), false);
    assert!(took(&talk.hub, "size", true), "that computer is away");
    assert!(talk.settles(ab) && talk.question("held").waits());

    talk.asks("free", "a", "b", &With::default());
    talk.runs(ab, Ok(Some("Yes.")));
    assert_eq!((talk.round(ab).n, talk.question("free").others()), (2, Levels::default()), "nothing held it yet");
    talk.asks("also free", "a", "b", &With::default());
    assert!(end(&talk.hub, "size", &End::Answered { text: "Big.".into(), held: Levels::default(), shown: false }));
    let round = talk.round(ab).levels;
    assert_eq!(round.besides(&rev), Levels::from(&ac, Access::Auto), "what was asked in the first round");
    assert_eq!(round.besides(&ac), Levels::from(&rev, Access::Ask), "Rev's own words");
}

/// Rev answers what Ada's chat asked two rounds ago, held by what others had told Rev meanwhile: so is the round that
/// answer opens.
#[tokio::test]
async fn an_answer_holds_the_round_it_opens_by_what_others_had_said() {
    let talk = Talk::new();
    let page = talk.writes("size", "a", &With::default()).page;
    assert!(took(&talk.hub, "size", true), "that computer is away");
    assert!(talk.settles(&page));
    let row = conversation::get(&talk.hub.store, &page).unwrap();
    user_says(&talk.hub, &row, &json!({"text": "Any news?"}), None).unwrap();
    talk.runs(&page, Ok(None));
    assert!(talk.settles(&page));
    assert!(end(
        &talk.hub,
        "size",
        &End::Answered { text: "Big.".into(), held: Levels::of_others(Access::Ask), shown: false }
    ));
    assert_eq!((talk.round(&page).n, talk.round(&page).level()), (3, Access::Ask));
}

/// Ada's chat asks her thread, and Bo asks it too.
#[tokio::test]
async fn a_question_counts_as_one_to_an_ended_thread_only_from_whoever_has_it_work() {
    let talk = Talk::new();
    talk.has_thread("t");
    let page = page_of(&talk.hub, "a", "t");
    let own = talk.asks("own", "a", "t", &With { via: Some(Via::OwnThread), ..With::from(&page, None) });
    let others = talk.asks("others", "b", "t", &With::default());
    for (status, ended) in [("working", false), ("done", true), ("stopped", true)] {
        let task = json!({
            "id": "task", "title": "Build", "brief": "x", "status": status, "order": 1, "createdAt": 0, "thread": "t",
        });
        talk.hub.store.kv_set_json("work.a", &json!([task])).unwrap();
        assert_eq!(ask::of_ended_work(&talk.hub, &own), ended, "{status}");
        assert!(!ask::of_ended_work(&talk.hub, &others), "{status}");
    }
}

/// Ada's chat asks her thread about its finished work, which only the fork on their page hears of.
#[tokio::test]
async fn what_a_chat_asks_on_a_page_is_held_by_the_round_that_is_open_there() {
    let talk = Talk::new();
    talk.has_thread("t");
    let page = page_of(&talk.hub, "a", "t");
    talk.hub.change_rounds(|c| c.join(&page, "t", &Levels::of_others(Access::Ask))).unwrap();
    for (id, held) in [("said in it", Access::Ask), ("said after it", Access::Allow)] {
        let finished = With { via: Some(Via::OwnThread), ..With::from(&page, None) };
        assert_eq!(talk.asks(id, "a", "t", &finished).asked, Levels::of_others(held), "{id}");
        let (side, turn) = talk.begins(&page);
        assert_eq!(turn.asked.hold.access(), held, "{id}");
        talk.ends(&side, &turn, Ok(Some("I changed the parser.")), false);
        talk.runs(&page, Ok(None));
        assert!(talk.settles(&page), "{id}");
    }
}

/// This computer's own row holds a fork from what it first read under it until its round is over, as the row is by then:
/// what goes on after a restart, what comes of work its agent left running, and the user's words, too. Not an app's
/// thread's question, which that app's rules hold.
#[tokio::test]
async fn this_computers_own_row_holds_a_fork_until_the_round_it_read_under_it_is_over() {
    let row = |turn: &GroupTurn| {
        assert_eq!(turn.asked.hold.without_row(), Access::Allow, "nothing it answers or sends on carries the row");
        turn.asked.hold.row
    };
    for answers in [false, true] {
        let talk = Talk::new();
        let hub = &talk.hub;
        talk.has_thread("t");
        let page = page_of(hub, "a", "t");
        let users = conversation::get(&hub.store, &page).unwrap();
        let writes = |text: &str| user_says(hub, &users, &json!({"text": text}), None).unwrap();
        if answers {
            writes("@Ada which colour?");
            let (side, turn) = talk.begins(&page);
            assert_eq!(row(&turn), Access::Allow, "the user's own words");
            talk.asks("colour", "a", "b", &With::from(&page, None));
            talk.ends(&side, &turn, Ok(Some("I asked Bo.")), false);
            talk.runs(&talk.page, Ok(Some("Blue.")));
        } else {
            talk.asks("colour", "t", "a", &With::default());
        }
        assert_eq!(row(&talk.begins(&page).1), Access::Allow, "answers: {answers}");
        talk.has_session(&page, "a");
        crate::access::set_local(&hub.store, Level::Ask).unwrap();
        talk.restarts();
        let (side, turn) = talk.begins(&page);
        assert!(turn.page.is_cut_off());
        assert_eq!(row(&turn), Access::Ask, "answers: {answers}: cut off, it goes on under the row as it is now");
        talk.ends(&side, &turn, Ok(Some("Building.")), true);
        rested(hub, &page, "a");
        let (side, turn) = talk.begins(&page);
        assert_eq!(row(&turn), Access::Ask, "answers: {answers}: what came of what it left running");
        writes("@Ada go on");
        talk.ends(&side, &turn, Ok(Some("Built.")), false);
        let (side, turn) = talk.begins(&page);
        assert_eq!(row(&turn), Access::Ask, "answers: {answers}: its session has those words");
        talk.ends(&side, &turn, Ok(None), false);
        if !answers {
            assert_eq!(talk.runs(&page, Ok(None)).0, "t", "whoever asked reads the answer");
        }
        assert!(talk.settles(&page));
        writes("@Ada and now?");
        assert_eq!(row(&talk.begins(&page).1), Access::Allow, "answers: {answers}: a new round, a fresh fork");
    }

    let talk = Talk::new();
    talk.hub.store.kv_set_json("work.a", &json!([apps_task("x")])).unwrap();
    talk.has_thread("x");
    crate::access::set_local(&talk.hub.store, Level::Ask).unwrap();
    let page = talk.asks("colour", "x", "a", &With::default());
    assert_eq!(talk.begins(&page.page).1.asked.hold.row, Access::Allow);
}

/// Ada's fork on Cy's page asked Bo in held words. In a later round he reads them for that fork alone: an answer to any
/// other would bring them to somebody new.
#[tokio::test]
async fn held_words_of_an_earlier_round_are_read_only_for_whoever_said_them() {
    let talk = Talk::new();
    let (ab, ac, ad) = (&talk.page, page_of(&talk.hub, "a", "c"), page_of(&talk.hub, "a", "d"));
    let held = |from| With { level: Some(Access::Ask), ..from };
    for (id, from, page) in [("first", "c", &ac), ("second", "d", &ad)] {
        talk.asks(id, from, "a", &held(With::default()));
        talk.begins(page);
    }
    talk.asks("OLD QUESTION", "a", "b", &held(With::from(&ac, Some("first"))));
    talk.runs(ab, Ok(Some("OLD ANSWER")));
    assert!(talk.settles(ab));
    for (id, page, serves, reads) in [("again", &ac, "first", true), ("another", &ad, "second", false)] {
        talk.asks(id, "a", "b", &held(With::from(page, Some(serves))));
        let (side, turn) = talk.begins(ab);
        assert_eq!(turn.asked.hold.access(), Access::Ask, "{id} is as strict");
        for old in ["OLD QUESTION", "OLD ANSWER"] {
            assert_eq!(turn.prompt.contains(old), reads, "{id}: {old}: {}", turn.prompt);
        }
        assert_eq!(turn.prompt.contains("this turn can't read it"), !reads, "{id}: {}", turn.prompt);
        talk.ends(&side, &turn, Ok(Some("Yes.")), false);
        assert_eq!(talk.question(id).others(), Levels::default(), "{id}'s answer brings nothing new");
        assert!(talk.settles(ab));
    }
}

#[tokio::test]
async fn a_rule_the_user_changes_holds_from_the_next_turn_of_the_same_round() {
    let talk = Talk::new();
    let hub = &talk.hub;
    let rule = PeerRule::Sender { from: "session:codex-1".into() };
    let session = Side::Peer { id: "session:k", name: "codex-1", rule: &rule };
    let page = conversation::between(hub, &setup(hub, "a"), session).unwrap();
    for level in [Level::Ask, Level::Allow, Level::Auto] {
        crate::access::change(&hub.store, |rows| {
            *rows = vec![crate::access::Row::new("session:codex-1", "*", level)];
            Ok(())
        })
        .unwrap();
        user_says(hub, &page, &json!({"text": "Go on."}), None).unwrap();
        let (side, turn) = talk.begins(&page.id);
        assert_eq!((turn.asked.hold.access(), talk.round(&page.id).n), (level.ceiling(), 1));
        talk.ends(&side, &turn, Ok(Some("Done.")), false);
    }
    assert_eq!(talk.round(&page.id).level(), Access::Allow, "nothing held was read there");
}

#[tokio::test]
async fn the_next_host_asks_again_what_hadnt_started_and_goes_on_once_with_a_turn_it_finds_cut_off() {
    let talk = Talk::new();
    let page = &talk.page;
    talk.asks("running", "a", "b", &With::default());
    talk.begins(page);
    talk.has_session(page, "b");
    talk.asks("waiting", "a", "b", &With::default());
    talk.restarts();
    assert_eq!(talk.due(page), ["b Question", "b Question"]);
    let (_, turn) = talk.begins(page);
    assert!(turn.prompt.contains(crate::agent::bot::RESUME_PROMPT), "{}", turn.prompt);
    assert!(turn.page.is_cut_off());
    assert_eq!(talk.round(page).side("b").turns, 1, "the same turn");

    talk.restarts();
    assert_eq!(talk.question("running").reason, Some(Reason::Restart), "twice is enough");
    assert_eq!(talk.due(page), ["a Answers", "b Question"]);
    talk.reads(page, "a");
    talk.runs(page, Ok(Some("Yes.")));
    talk.reads(page, "a");
    assert_eq!(talk.question("waiting").state, State::Answered);
    assert!(talk.settles(page));
}

/// The page says so once nobody answers what the user wrote there any more.
#[tokio::test]
async fn the_user_is_told_when_their_turn_was_cut_off_twice() {
    let talk = Talk::new();
    let page = &talk.page;
    let row = conversation::get(&talk.hub.store, page).unwrap();
    user_says(&talk.hub, &row, &json!({"text": "@Bo is it ready?"}), None).unwrap();
    talk.begins(page);
    talk.has_session(page, "b");
    let told = || {
        let said = talk.hub.store.history(page, i64::MAX, 20).unwrap();
        said.iter().filter(|e| e.data["text"].as_str().is_some_and(|text| text.contains(INTERRUPTED))).count()
    };
    talk.restarts();
    talk.begins(page);
    assert_eq!(told(), 0, "it goes on once");
    talk.restarts();
    assert_eq!((told(), talk.due(page)), (1, vec![]));
}

/// The turn that was to tell of a report comes to nothing for good: the report is the answer, and is told nowhere else.
#[tokio::test]
async fn a_report_whose_turn_restarts_cut_off_twice_answers_its_question() {
    let talk = Talk::new();
    let page = &talk.page;
    talk.asks("q", "a", "b", &With::default());
    let (side, turn) = talk.begins(page);
    talk.has_session(page, "b");
    talk.works("b", "task", Some("q"), None);
    talk.ends(&side, &turn, Ok(Some("It takes a build.")), false);
    talk.works("b", "task", Some("q"), Some(Ok("It builds.")));
    talk.reports("b", page, "task");
    let next_host = || {
        *talk.hub.rounds.locked() = Pages { held: true, ..Pages::default() };
        talk.hands_out_again("b", page);
        take_up(&talk.hub).unwrap();
    };
    talk.begins(page);
    next_host();
    let (_, turn) = talk.begins(page);
    assert!(turn.page.is_cut_off() && talk.question("q").waits());
    next_host();
    let (question, said) = (talk.question("q"), talk.hub.store.messages_after(&Lane::main(page), 0, 50).unwrap());
    assert_eq!(question.state, State::Answered, "{:?}", question.detail);
    assert_eq!(said.last().expect("the answer").data["text"], "It builds.", "the page has it");
    assert_eq!((talk.due(page), talk.homes_hear()), (vec!["a Answers".to_owned()], vec![]));
    assert!(work::report_of(&talk.hub.store, "b", "task").is_none());
}

/// Analytics count a turn once, before and after a restart cut it off.
#[tokio::test]
async fn a_turn_a_restart_cut_off_is_the_same_turn_of_its_round() {
    let talk = Talk::new();
    let page = &talk.page;
    let nth = |turn: &GroupTurn| nth(&talk.hub, page, "b", Some(&turn.page));
    for question in ["first", "second"] {
        talk.asks(question, "a", "b", &With::default());
    }
    let (_, _, mut first) = talk.takes_up(page);
    assert_eq!(nth(&first), 1);
    started(&talk.hub, &mut first, "b");
    talk.has_session(page, "b");
    talk.restarts();
    let (_, _, mut again) = talk.takes_up(page);
    assert_eq!(nth(&again), 1);
    started(&talk.hub, &mut again, "b");
    let (_, _, second) = talk.takes_up(page);
    assert_eq!(nth(&second), 2);
}

/// This computer's own row closes what its bots and threads send each other, not what an outside app's thread asks or is
/// asked.
#[tokio::test]
async fn the_next_host_asks_again_what_the_user_didnt_close_since() {
    let talk = Talk::new();
    talk.has_thread("x");
    talk.hub.store.kv_set_json("work.a", &json!([apps_task("x")])).unwrap();
    talk.has_thread("t");
    talk.asks("a bot's", "a", "b", &With::default());
    talk.asks("a thread's", "t", "b", &With::default());
    talk.asks("a thread's, to its bot", "t", "a", &With::default());
    talk.asks("an app's thread's", "x", "b", &With::default());
    talk.asks("to an app's thread", "b", "x", &With { via: Some(Via::ToThread), ..With::default() });
    talk.asks("an app's thread's, to its bot", "x", "a", &With::default());
    crate::access::set_local(&talk.hub.store, Level::Read).unwrap();
    talk.restarts();
    for closed in ["a bot's", "a thread's", "a thread's, to its bot"] {
        assert_eq!(talk.question(closed).reason, Some(Reason::Closed), "{closed}");
    }
    for open in ["an app's thread's", "to an app's thread", "an app's thread's, to its bot"] {
        assert!(talk.question(open).waits(), "{open}");
    }
}

/// An agent the last host left in a turn speaks on from the start: what it asks and hands on before this host took up
/// the rest is part of that turn, and its answer goes as it has one.
#[tokio::test]
async fn a_turn_its_agent_runs_on_with_is_its_sides_from_the_start() {
    let runs_on = |left: bool| {
        let talk = Talk::new();
        talk.asks("q", "a", "b", &With::default());
        talk.begins(&talk.page);
        *talk.hub.rounds.locked() = Pages { held: true, ..Pages::default() };
        let turn = taken_over(&talk.hub, &talk.page, "b").expect("its agent runs on");
        assert_eq!(talk.hub.rounds.question_of(&chats::id(&talk.page, "b")).as_deref(), Some("q"));
        talk.hands_on(&talk.page, "b", "Ada asked.").unwrap();
        talk.ends("b", &turn, Ok(Some("Blue.")), left);
        talk
    };
    let talk = runs_on(false);
    assert_eq!(talk.question("q").state, State::Answered, "before the page gets to it");
    take_up(&talk.hub).unwrap();
    assert_eq!(talk.due(&talk.page), ["b Question", "a Answers"]);
    assert!(talk.next(&talk.page).is_some());
    talk.reads(&talk.page, "a");
    assert!(talk.settles(&talk.page), "nothing is left of it");
    assert_eq!(talk.homes_hear().iter().filter(|told| told.starts_with("b: ")).count(), 1);

    let talk = runs_on(true);
    take_up(&talk.hub).unwrap();
    assert_eq!(talk.due(&talk.page), ["b Question"], "what it still runs is this host's too: nothing was cut off");
    assert!(talk.question("q").waits());
}

/// An agent the last host left running, or the user, may write before this one took up what that left.
#[tokio::test]
async fn what_comes_in_as_the_host_starts_is_taken_up_once() {
    let talk = Talk::new();
    let page = &talk.page;
    talk.asks("q", "a", "b", &With::default());
    let row = conversation::get(&talk.hub.store, page).unwrap();
    user_says(&talk.hub, &row, &json!({"text": "@Ada look at this"}), None).unwrap();
    take_up(&talk.hub).unwrap();
    assert_eq!(talk.due(page), ["b Question", "a User"]);
}

#[tokio::test]
async fn a_turn_whose_session_went_with_the_last_host_ends() {
    let talk = Talk::new();
    talk.asks("q", "a", "b", &With::default());
    talk.begins(&talk.page);
    talk.restarts();
    assert_eq!(talk.question("q").reason, Some(Reason::Restart));
    talk.reads(&talk.page, "a");
    assert!(talk.settles(&talk.page));
}

#[tokio::test]
async fn the_next_host_takes_up_unread_answers_unread_words_and_what_ran_in_the_background() {
    // The last one stopped as Cy's held answer was written down, before anyone was told.
    let talk = Talk::new();
    let page = &talk.page;
    talk.asks("q", "a", "b", &With::default());
    let (side, turn) = talk.begins(page);
    talk.asks("colour", "b", "c", &With::from(page, Some("q")));
    talk.ends(&side, &turn, Ok(Some("I asked Cy.")), false);
    let mut colour = talk.question("colour");
    let blue = End::Answered { text: "Blue.".into(), held: Levels::of_others(Access::Ask), shown: true };
    talk.hub.change_rounds(|c| ask::finish(c, &mut colour, &blue, None)).unwrap();
    talk.restarts();
    assert_eq!(talk.due(page), ["b Answers"]);
    assert_eq!(talk.round(page).level(), Access::Ask, "read no freer than it was given");
    assert!(talk.runs(page, Ok(Some("It's blue."))).1.contains("Blue."));

    let talk = Talk::new();
    let page = &talk.page;
    let row = conversation::get(&talk.hub.store, page).unwrap();
    user_says(&talk.hub, &row, &json!({"text": "@all what do you think?"}), None).unwrap();
    assert_eq!(talk.runs(page, Ok(Some("Fine."))).0, "b");
    talk.restarts();
    assert_eq!(talk.due(page), ["a User"], "Bo answered them");

    let talk = Talk::new();
    let page = &talk.page;
    talk.asks("q", "a", "b", &With::default());
    let (side, turn) = talk.begins(page);
    talk.has_session(page, "b");
    talk.ends(&side, &turn, Ok(Some("Building.")), true);
    talk.restarts();
    assert_eq!(talk.due(page), ["b Background"]);
    let (_, prompt) = talk.runs(page, Ok(Some("Built.")));
    assert!(prompt.contains("may have stopped it"), "{prompt}");
    assert_eq!(talk.question("q").state, State::Answered);
}

/// Bo's fork asked Cy, whose thread is at it, and the last host stopped before the turn that was to tell Bo so.
#[tokio::test]
async fn the_next_host_says_once_that_only_work_is_left() {
    let talk = Talk::new();
    let (ab, bc) = (&talk.page, page_of(&talk.hub, "b", "c"));
    talk.asks("q", "a", "b", &With::default());
    let (side, turn) = talk.begins(ab);
    talk.asks("size", "b", "c", &With::from(ab, Some("q")));
    talk.ends(&side, &turn, Ok(Some("I asked Cy.")), false);
    let (side, turn) = talk.begins(&bc);
    talk.works("c", "height", Some("size"), None);
    talk.ends(&side, &turn, Ok(Some("I'm measuring it.")), false);
    assert_eq!(talk.due(ab), ["b Answers"]);
    talk.restarts();
    assert_eq!(talk.due(ab), ["b Answers"]);
    assert!(talk.runs(ab, Ok(Some("Cy is measuring it."))).1.contains("I'm measuring it."));
    talk.restarts();
    assert!(talk.due(ab).is_empty(), "it heard so");
}

#[tokio::test]
async fn a_question_nothing_is_left_to_come_for_ends_and_one_under_way_stays() {
    let talk = Talk::new();
    let page = &talk.page;
    talk.asks("lost", "a", "b", &With::default());
    talk.begins(page);
    talk.hub.rounds.locked().all.clear();
    talk.works("b", "task", Some("works"), None);
    put(&talk.hub, Question::for_test("works", "b"), |q| (q.page, q.begun) = (page.clone(), true));
    put(&talk.hub, Question::for_test("away", "rev@laptop"), |q| {
        q.letter = Some(letter());
        q.under_way = Some(UnderWay::default());
        q.asked_at = crate::store::now_ms();
    });
    talk.hub.rounds.locked().held = false;
    sweep(&talk.hub);
    assert_eq!(talk.question("lost").reason, Some(Reason::Lost));
    assert!(talk.question("works").waits() && talk.question("away").waits());
    talk.reads(page, "a");
    talk.hub.rounds.locked().all.clear();
    assert!(talk.settles(page), "and its round is over");
}

/// The task in Ada's box that app `id` started, on whose plan thread `id` works.
fn apps_task(id: &str) -> Value {
    json!({"id": id, "title": format!("Plan of {id}"), "brief": "b", "status": "working", "order": 1, "createdAt": 0,
        "startedAt": 1, "thread": id, "source": {"kind": "user"},
        "startedBy": {"client": id, "label": id, "level": "allow", "from": format!("app:{id}")}})
}

/// Threads `x` and `y` of Ada, each at work on the plan of the app it is named after; answers their page.
fn threads_of_two_apps(hub: &Hub) -> String {
    crate::chat::team::control::clients::let_in(&hub.store, &["x", "y"], &[]);
    let tasks = ["x", "y"].map(|id| {
        let thread = BotConfig { id: id.into(), thread_of: Some("a".into()), ..setup(hub, "a") };
        hub.store.save_bot(&thread).unwrap();
        apps_task(id)
    });
    hub.store.kv_set("work.a", &json!(tasks).to_string()).unwrap();
    page_of(hub, "x", "y")
}

/// Each side reads of the other by the name it may see: a bot of its thread by the task's title, an app's thread of
/// another app's by what stands in for it.
#[tokio::test]
async fn a_side_reads_of_the_other_by_the_name_it_may_see() {
    let talk = Talk::new();
    let hub = &talk.hub;
    let apps = threads_of_two_apps(hub);
    for (page, sides) in [(&apps, ["x", "y"]), (&page_of(hub, "a", "x"), ["a", "x"])] {
        for side in sides {
            talk.says(page, side, &format!("words of {side}"), Access::Allow);
        }
        let row = conversation::get(&hub.store, page).unwrap();
        user_says(hub, &row, &json!({"text": "@all words of the user"}), None).unwrap();
        for _ in sides {
            let (me, prompt) = talk.runs(page, Ok(None));
            let (name, title) = match me.as_str() {
                "x" if page == &apps => ("y thread y", Some("Plan of y")),
                "y" => ("x thread x", Some("Plan of x")),
                "x" => ("Ada", None),
                _ => ("Plan of x", None),
            };
            assert!(prompt.contains(&format!(r#"from="{name}""#)), "{me} reads {name}: {prompt}");
            assert!(title.is_none_or(|title| !prompt.contains(title)), "{me} never reads {title:?}: {prompt}");
        }
    }
}

/// Where the user closed the way from one app's threads to another's, the fork that way reads none of the other side's
/// lines, only the user's.
#[tokio::test]
async fn a_side_the_user_closed_the_way_to_reads_none_of_the_others_lines() {
    let talk = Talk::new();
    let hub = &talk.hub;
    let page = threads_of_two_apps(hub);
    let row = conversation::get(&hub.store, &page).unwrap();
    for (access, reads) in [("allow", true), ("deny", false)] {
        let rows = json!([
            {"from": "app:y", "to": "app:x", "access": access}, {"from": "app:*", "to": "*", "access": "allow"},
        ]);
        hub.store.kv_set(crate::access::KV, &rows.to_string()).unwrap();
        talk.says(&page, "x", "words of x", Access::Allow);
        talk.says(&page, "y", "words of y", Access::Allow);
        user_says(hub, &row, &json!({"text": "@all words of the user"}), None).unwrap();
        let prompts = HashMap::from([talk.runs(&page, Ok(None)), talk.runs(&page, Ok(None))]);
        assert_eq!(prompts["x"].contains("words of y"), reads, "{access}: {}", prompts["x"]);
        assert!(prompts["x"].contains("words of the user"), "{}", prompts["x"]);
        assert!(prompts["y"].contains("words of x"), "the other way stays open");
    }
}

/// Nor does a record of an earlier round say what the other side asked or handed on there, or how it named that.
#[tokio::test]
async fn a_side_the_user_closed_the_way_to_reads_none_of_the_others_words_in_a_record() {
    let talk = Talk::new();
    let hub = &talk.hub;
    let page = threads_of_two_apps(hub);
    let row = conversation::get(&hub.store, &page).unwrap();
    let open_to_x = |access: &str| {
        let rows = json!([
            {"from": "app:y", "to": "app:x", "access": access}, {"from": "app:*", "to": "*", "access": "allow"},
        ]);
        hub.store.kv_set(crate::access::KV, &rows.to_string()).unwrap();
    };
    open_to_x("allow");
    talk.asks("asked by y", "y", "x", &With::default());
    talk.asks("asked by x", "x", "y", &With::default());
    talk.runs(&page, Ok(Some("Yes.")));
    let (side, turn) = talk.begins(&page);
    talk.hands_on(&page, &side, "handed on by y").unwrap();
    talk.ends(&side, &turn, Ok(Some("Sure.")), false);
    talk.reads(&page, "y");
    talk.reads(&page, "x");
    assert!(talk.settles(&page));
    for (access, reads) in [("allow", true), ("deny", false)] {
        open_to_x(access);
        user_says(hub, &row, &json!({"text": "@all And now?"}), None).unwrap();
        let (side, prompt) = talk.runs(&page, Ok(None));
        assert_eq!(side, "x");
        assert!(prompt.contains("<record") && prompt.contains("asked by x"), "{access}: {prompt}");
        for words in ["asked by y", "handed on by y", "The shop"] {
            assert_eq!(prompt.contains(words), reads, "{access}: {words}: {prompt}");
        }
        assert!(talk.runs(&page, Ok(None)).1.contains("asked by y"), "the other way stays open");
        assert!(talk.settles(&page));
    }
}

/// A fork is one of its bot's own chat at every level: it may answer from it, held or not.
#[tokio::test]
async fn a_fork_may_answer_from_the_users_chat_at_every_level() {
    for level in [Access::Allow, Access::Ask] {
        let talk = Talk::new();
        talk.asks("q", "a", "b", &With { level: Some(level), ..With::default() });
        let (_, prompt) = talk.runs(&talk.page, Ok(None));
        assert!(prompt.contains("You may answer from what you know of your own chat with the user"), "{prompt}");
    }
}

/// A turn on `page` on the user's words there, for whichever side takes it up.
#[cfg(unix)] // Only the scripted agents of the Unix tests take one up.
pub fn on_users_words(page: &str) -> GroupTurn {
    Turn::new(Cause::User, None, 0).on(page, 0).0
}

/// Somebody asked `recipient` something at `asked_at` (ms), under `id`.
pub fn put_asked(hub: &Hub, id: &str, recipient: &str, asked_at: i64) {
    put(hub, Question::for_test(id, recipient), |question| question.asked_at = asked_at);
}

/// [`put_asked`], on `page`, asked as `via` says.
pub fn put_asked_on(hub: &Hub, id: &str, (recipient, page): (&str, &str), via: Via, asked_at: i64) {
    put(hub, Question::for_test(id, recipient), |question| {
        (question.page, question.via, question.asked_at) = (page.to_owned(), via, asked_at);
    });
}

fn put(hub: &Hub, mut question: Question, edit: impl FnOnce(&mut Question)) {
    edit(&mut question);
    hub.change_rounds(|c| c.save(&question)).expect("saved");
}
