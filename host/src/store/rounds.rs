//! The rounds of every page, and the questions asked on them
//! (docs/features/conversations.md#data-model): the one record of whose turn it is, what was asked and what became of
//! it. Each step of a round ([`Change`]) is one transaction, so a host that dies leaves it before or after the step,
//! never between. What the clients read of a question (its message's `data.request`, its capsules'
//! `data.conversation.state`) is a copy written with it.

use super::entries::{ENTRY_COLS, insert, row_entry};
use super::model::{Entry, EntryKind, Lane};
use super::{BotConfig, Put, Store};
use crate::LockExt;
use crate::access::stricter;
use crate::chat::team::RequestStatus;
use crate::chat::work::Report;
use anyhow::Result;
use codync_network::{Access, AgentKind};
use rusqlite::types::Type;
use rusqlite::{Connection, OptionalExtension, Row, Transaction, params};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

mod levels;
mod panels;
pub mod records;
mod watches;

pub use levels::Levels;
pub use panels::{Panel, Picked, Seated, Stands};
pub use watches::{GoesOn, Look, Looks, Stuck, StuckTurn, Unsaid, Watch};

/// The tables, made with the others (`Store::open`). `rounds_open`: a page has one open round at most. A question is
/// `open` until whoever asked heard how it ended, so what a host looks at while it runs is a handful of rows.
pub(super) const TABLES: &str = "
    CREATE TABLE IF NOT EXISTS rounds(
        page TEXT NOT NULL, n INTEGER NOT NULL, state TEXT NOT NULL, data TEXT NOT NULL,
        PRIMARY KEY(page, n)) WITHOUT ROWID;
    CREATE UNIQUE INDEX IF NOT EXISTS rounds_open ON rounds(page) WHERE state = 'open';
    CREATE TABLE IF NOT EXISTS questions(
        id TEXT PRIMARY KEY, page TEXT NOT NULL, round INTEGER NOT NULL, asked_at INTEGER NOT NULL,
        open INTEGER NOT NULL, data TEXT NOT NULL);
    CREATE INDEX IF NOT EXISTS questions_open ON questions(asked_at) WHERE open = 1;
    CREATE INDEX IF NOT EXISTS questions_page ON questions(page, round);";

/// The user, where a side or an outside party is named.
pub const USER: &str = "user";

/// One talk on a page, from its first words until nobody has a turn left to take.
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Round {
    pub page: String,
    pub n: i64,
    /// Whose words, report or follow-up opened it: `user`, a side, or an outside party.
    pub opener: String,
    pub state: RoundState,
    /// What was said or read in it, which holds every later turn of it as strictly.
    #[serde(default)]
    pub levels: Levels,
    /// The page's newest entry before it (its `seq`): what comes after belongs to it.
    pub since: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub topic: Option<String>,
    /// What its sides handed their homes, in order.
    #[serde(default)]
    pub conclusions: Vec<Concluded>,
    /// The work whose report opened it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub work: Option<Reported>,
    /// Its divider's entry on the page, which shows its record. One from before records has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub divider: Option<String>,
    /// Where each side of this computer stands in it, by member.
    #[serde(default)]
    pub sides: BTreeMap<String, SideState>,
    /// Who answers each message the user wrote in it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub panels: Vec<Panel>,
    /// The side that last said something in it, or reacted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spoke: Option<String>,
    /// How many times its sides said something since the user last wrote, which a group's own limit counts.
    #[serde(default)]
    pub replies: u32,
    /// That limit, or the one on rounds, was reached since, as the page says.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub limited: bool,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum RoundState {
    Open,
    /// Nobody had a turn left to take.
    Settled,
    /// The user stopped it.
    Stopped,
}

impl RoundState {
    pub const fn word(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Settled => "settled",
            Self::Stopped => "stopped",
        }
    }
}

/// A conclusion in a round's record: whose it was, and its words' level there ([`Said::stamp`]).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Concluded {
    pub by: String,
    pub text: String,
    pub level: Access,
}

/// One side's fork in a round.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct SideState {
    /// Its session heard what the page is and what was said there; not (again) yet, and its next turn says all of it.
    pub opened: bool,
    /// The newest message it was shown (its `seq`).
    pub read: i64,
    /// Its turns so far.
    pub turns: u32,
    /// The turn it is in handed something on, which stands for what that turn read.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub handed_on: bool,
    /// What its home is owed unless its fork hands something on after it: reports' own words, and the answers to what
    /// the home asked and to what its fork asked on for it ([`ForHome`]), by the turn that read them. Not what somebody
    /// else asked for, which goes to them. In a round that is over: what waits for such an answer still, which the next
    /// round takes along.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub owed: Vec<Owed>,
    /// It read an answer there that its home asked for itself, or that its fork asked on about one ([`ForHome`]).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub answers: bool,
    /// The newest report it read there.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reported: Option<Reported>,
    /// Its session was only told that there are words of earlier rounds which its answers would have taken where they
    /// don't go. A turn on the user's words reads them, so the next one says all of it again.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub left_out: bool,
    /// It read something there that came under this computer's own row, which holds each turn of it from then on, as the
    /// row is by then.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub own_row: bool,
    /// The user's messages that answer its cards there, which no turn of it has begun to read yet.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub chosen: Vec<String>,
    /// What the watchdog has it look at there, until its home heard of that or the round is over.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub watches: Vec<Watch>,
    /// Who takes part, as its session was last told of each, by member: what changed since is said in its next turn.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub told: BTreeMap<String, String>,
    /// The turn it is in, or what its agent still runs in the background after one ([`Cause::Background`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub turn: Option<Running>,
}

impl SideState {
    /// What its home hears as it came as the round ends, and is owed no more: all but what waits for the answer to one
    /// of the questions that are `open`.
    pub fn goes_home(&mut self, open: &[Question]) -> Vec<Owed> {
        let waits = |owed: &Owed| owed.asked_on.iter().any(|id| open.iter().any(|q| q.id == *id));
        self.owed.extract_if(.., |owed| !waits(owed)).collect()
    }

    /// Its fork handed something on in round `n`: that stands for what it had read there. In a turn on reports it tells of
    /// their tasks alone, so another task's report from an earlier turn is still owed.
    pub fn hands_on(&mut self, n: i64) {
        self.handed_on = true;
        let reads = self.turn.as_ref().map_or(&[][..], |turn| turn.why.reports());
        let of_others = |report: &Reported| !reads.is_empty() && reads.iter().all(|read| read.task != report.task);
        self.owed.retain(|owed| owed.round != n || owed.report.as_ref().is_some_and(of_others));
    }

    /// Whether its home is owed an answer read in round `n`, which waits for what its fork asks on about it
    /// ([`Self::asks_on`]).
    pub fn owes_answer(&self, n: i64) -> bool {
        self.owed.iter().any(|owed| owed.is_answer(n))
    }

    /// Its home is owed `said`, a report's words that a turn in round `n` read, in its record `about`.
    pub fn owe_report(&mut self, n: i64, about: String, said: Said, report: Reported) {
        self.owed.push(Owed { said, round: n, about, report: Some(report), asked_on: Vec::new() });
    }

    /// Its home is owed `said`, which a turn in round `n` read as the answers to `questions`, with what waited for these,
    /// in its record `about`.
    pub fn owe(&mut self, n: i64, about: String, questions: &[String], said: Said) {
        let mut owed = Owed { said, round: n, about, report: None, asked_on: Vec::new() };
        let mut before = None;
        for waited in self.owed.extract_if(.., |owed| owed.asked_on.iter().any(|id| questions.contains(id))) {
            owed.asked_on.extend(waited.asked_on.into_iter().filter(|id| !questions.contains(id)));
            before = Some(waited.said.after(before));
        }
        owed.said = owed.said.after(before);
        self.owed.push(owed);
        self.answers = true;
    }

    /// Its fork asked `question` on about the last answer it read for its home in round `n`.
    pub fn asks_on(&mut self, n: i64, question: &str) {
        if let Some(owed) = self.owed.iter_mut().rev().find(|owed| owed.is_answer(n)) {
            owed.asked_on.push(question.to_owned());
        }
    }
}

/// What a side's home is owed of one turn of its fork.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Owed {
    pub said: Said,
    /// The round it was read in.
    pub round: i64,
    /// The home's record it is of ([`records`]).
    #[serde(default)]
    pub about: String,
    /// The report it is, which waits for nothing its fork asks. Else it is an answer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub report: Option<Reported>,
    /// What its fork asked on about that answer: the home hears both at once.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub asked_on: Vec<String>,
}

impl Owed {
    /// Whether it is an answer that was read in round `n`.
    fn is_answer(&self, n: i64) -> bool {
        self.round == n && self.report.is_none()
    }
}

/// A report as a side read it: what its home hears goes by that task's name, and says when it didn't finish.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Reported {
    /// The task, whose later name it goes by too. Empty for one kept before that was.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub task: String,
    pub title: String,
    #[serde(default)]
    pub failed: bool,
}

impl Reported {
    pub fn of(report: &Report) -> Self {
        Self { task: report.task.clone(), title: report.title.clone(), failed: report.failed() }
    }
}

/// Words on their way to a side's home.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Said {
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub topic: Option<String>,
    /// The level the turn that said it was held to, at which its home reads it.
    pub level: Access,
    /// The level its words have on their page, as a message said there then (`rounds::Heard::level`): that of others'
    /// words in them. The rules between the page's two sides are read again by whoever reads it there.
    pub stamp: Access,
    /// How far into its chain that turn was (`limit::hops`).
    pub hops: u8,
}

impl Said {
    /// `text`, whose words are at `level`, unless there are none.
    pub fn of(text: String, level: Access, hops: u8) -> Option<Self> {
        (!text.trim().is_empty()).then_some(Self { text, topic: None, level, stamp: level, hops })
    }

    /// These words behind `before`, which wait for the same home, at the stricter of their levels.
    pub fn after(self, before: Option<Self>) -> Self {
        let Some(before) = before else { return self };
        Self {
            text: format!("{}\n\n{}", before.text, self.text),
            topic: self.topic.or(before.topic),
            level: stricter(self.level, before.level),
            stamp: stricter(self.stamp, before.stamp),
            hops: self.hops.max(before.hops),
        }
    }
}

/// A turn a side is in, as the host that starts after this one died takes it up.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Running {
    pub why: Cause,
    /// The question it answers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub question: Option<String>,
    /// A restart cut it off once already: the next one ends it.
    #[serde(default)]
    pub cut: bool,
    /// Its follow-up's place in its chain.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub follow_up: Option<u32>,
    pub hops: u8,
    /// The home's record that what it reads is of, where that isn't the one of its round ([`records`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub about: Option<String>,
    /// The user's messages it answers ([`Panel::words`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub words: Vec<String>,
    /// How many questions on this page led to it ([`Question::depth`]).
    #[serde(default)]
    pub depth: u32,
}

impl Running {
    pub fn of(why: Cause, question: Option<String>, hops: u8) -> Self {
        Self { why, question, cut: false, follow_up: None, hops, about: None, words: Vec::new(), depth: 0 }
    }
}

/// What a side's turn on a page is for.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Cause {
    /// The user wrote there.
    User,
    /// It was asked something.
    Question,
    /// What it asked from there came back, or is under way.
    Answers,
    /// These reports, on tasks handed out there, came back. It has them in hand: their tasks may have the next by now.
    Report(Vec<Report>),
    /// A run this chat started has a result for its fork.
    Workflow(String),
    /// The follow-up of this id, set there, came due.
    FollowUp(String),
    /// This message of the user's, on the page, answers a card it had put up there.
    Choice(String),
    /// This turn looks stuck: that of a thread it handed work to, or of whoever it asked something.
    Watchdog(Stuck),
    /// What its agent left running in the background there: it runs on, or ended and the turn is about that.
    Background,
}

impl Cause {
    /// The word analytics knows it by.
    pub const fn word(&self) -> &'static str {
        match self {
            Self::User => "user",
            Self::Question => "question",
            Self::Answers => "answers",
            Self::Report(_) => "report",
            Self::Workflow(_) => "workflow",
            Self::FollowUp(_) => "followUp",
            Self::Choice(_) => "choice",
            Self::Watchdog(_) => "watchdog",
            Self::Background => "background",
        }
    }

    /// Whether a turn for it needs a place under the user's limit on a group's replies: what is a side's own needs none.
    pub const fn needs_place(&self) -> bool {
        matches!(self, Self::User | Self::Question | Self::Answers)
    }

    /// The looks a turn for it is about, as [`SideState`] picks them: none for any other turn.
    pub const fn looks(&self) -> Option<Looks<'_>> {
        match self {
            Self::Watchdog(stuck) => Some(Looks::At(&stuck.turn)),
            Self::Answers => Some(Looks::On(GoesOn::Answers)),
            Self::Background => Some(Looks::On(GoesOn::Background)),
            Self::User | Self::Question | Self::Workflow(_) | Self::Report(_) | Self::FollowUp(_) | Self::Choice(_) => {
                None
            }
        }
    }

    /// The reports it brings.
    pub fn reports(&self) -> &[Report] {
        if let Self::Report(reports) = self { reports } else { &[] }
    }
}

/// Words that ask someone on a page.
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Question {
    pub id: String,
    pub page: String,
    pub round: i64,
    /// Its message on the page.
    pub entry: String,
    /// Who asked, as the page names them: a bot, a thread or an outside party.
    pub asker: String,
    /// Where it was asked from, whose fork there reads the answer; none: the asker's home did, or an outside party.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<Place>,
    #[serde(default)]
    pub for_home: ForHome,
    pub recipient: String,
    /// What whoever asked calls the recipient.
    pub name: String,
    pub state: State,
    /// Why it failed: the kind, and in words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<Reason>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// The question it was asked for: the one the turn that asked was itself answering.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub serves: Option<String>,
    pub via: Via,
    /// What its recipient's turn is asked with, until it took it up.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lead: Option<Lead>,
    pub back: Back,
    /// What its words carry, by whose they are: whatever becomes of it is read at that at least.
    #[serde(default)]
    pub asked: Levels,
    /// The chain's handoffs so far.
    pub hops: u8,
    /// How many questions asked on this page led to it, itself included: a group's own limit on rounds counts these.
    #[serde(default)]
    pub depth: u32,
    /// The thread whose task waits for its answer, until that is on its way home (`records::News`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waiter: Option<String>,
    /// The recipient took it up.
    #[serde(default)]
    pub begun: bool,
    /// Its turn is over and only work or somebody away still stands between it and its answer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub under_way: Option<UnderWay>,
    /// The answer, whole, until whoever asked read it, and what holds it beside the question's own words: what others
    /// had said to whoever gave it ([`Levels::besides`]). Of one that failed, that holds its `detail` the same way.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answer: Option<String>,
    #[serde(default)]
    pub held: Levels,
    /// Whoever asked heard how it ended, or won't: the user stopped the talk it was asked in.
    #[serde(default)]
    pub heard: bool,
    /// The recipient isn't one of this computer's bots or threads: a letter carries the question.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub letter: Option<Letter>,
    pub asked_at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_at: Option<i64>,
}

/// What the home of whoever asked a question has to do with it, where a fork reads the answer.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ForHome {
    /// Nothing: it hears of it what its fork hands on.
    #[default]
    No,
    /// It asked the question, but the answer is held, so the fork on its page reads that: the home is owed it.
    Asked,
    /// Its fork asked it while the home was owed an answer that fork had read: the home is owed this one too, and hears
    /// both once it is there, unless its fork hands something on before.
    AskedOn,
}

/// A round of a page.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Place {
    pub page: String,
    pub round: i64,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum State {
    Waiting,
    Answered,
    /// Its recipient had nothing to add.
    Passed,
    Failed,
}

/// Why a question failed.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Reason {
    /// The user stopped it.
    Stopped,
    /// The recipient's turn failed, or ended early.
    Error,
    /// The recipient's turn never started.
    NotStarted,
    /// A host restart cut its turn off twice.
    Restart,
    /// The recipient, the page or the way there was gone.
    Gone,
    /// The user closed messages between the two before it was asked.
    Closed,
    /// The thread asked, or the one that asked, ended.
    Over,
    /// Nobody answered within the time it waits, or its letter was dropped unread.
    Expired,
    /// The other computer, or its mailbox, refused it.
    Refused,
    /// The user's own limit on the group left no turn for it.
    Limited,
    /// Nothing ran for it any more, which no path should leave.
    Lost,
}

impl Reason {
    /// Somebody ended it on purpose, rather than it going wrong.
    pub const fn cancels(self) -> bool {
        matches!(self, Self::Stopped | Self::Over | Self::Limited)
    }

    /// Whether the words kept with it (`Question::detail`) may be the recipient's agent's or another computer's. Any
    /// other reason comes with this host's own.
    pub const fn quotes(self) -> bool {
        matches!(self, Self::Error | Self::NotStarted | Self::Refused)
    }
}

/// What a question's turn opens with.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase", tag = "as")]
pub enum Lead {
    /// A request, worded as its turn starts, for the level it then runs at.
    #[serde(rename_all = "camelCase")]
    Request {
        /// Who asks, as its first sentence opens ("Another Codync bot, Ada,").
        who: String,
        /// Their name, and the address `send_message` answers them at.
        name: String,
        handle: String,
    },
    /// Words made as it was asked.
    #[serde(rename_all = "camelCase")]
    Words { prompt: String },
}

/// How a question was asked, which says how its answer reads.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Via {
    /// `send_message` to a bot, a thread's own too.
    ToBot,
    /// `send_message` to another thread of the box (`work::asks`), or from outside to one.
    ToThread,
    /// `send_message` to a thread from whoever has it work, its bot or the outside party that started it: that work goes
    /// on, or ended.
    OwnThread,
}

/// Where a question's outcome goes.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", tag = "to")]
pub enum Back {
    /// The chat of `bot`, or a thread of its, `home`: its fork reads it where it was asked from ([`Question::from`]),
    /// else on the question's own page.
    #[serde(rename_all = "camelCase")]
    Home { home: String, bot: String },
    /// An agent on another computer (its address there): its letter, and the name it is answered under. `asked_in`: what
    /// that computer calls the place it was asked from, which only tells that agent's questions apart.
    #[serde(rename_all = "camelCase")]
    Computer {
        network: String,
        address: String,
        letter: String,
        signed: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        asked_in: Option<String>,
    },
    /// A cloud assistant's or a session's mailbox here, and the address its reply is from.
    #[serde(rename_all = "camelCase")]
    Mailbox { asker: String, mailbox: String, signed: String },
    /// A group another of the user's computers owns, whose row here is `row`: that computer asks how it stands
    /// (`chat::group::across`). It is about the message there at `after`.
    #[serde(rename_all = "camelCase")]
    Group {
        row: String,
        // A turn saved before it was kept stands before all messages.
        #[serde(default)]
        after: i64,
    },
}

impl Back {
    /// To the chat or thread `asker`.
    pub fn to(asker: &BotConfig) -> Self {
        Self::Home { home: asker.id.clone(), bot: asker.owner().to_owned() }
    }

    /// The bot on whose side it was asked, whose limits hold it; none for an outside party.
    pub fn bot(&self) -> Option<&str> {
        match self {
            Self::Home { bot, .. } => Some(bot),
            Self::Computer { .. } | Self::Mailbox { .. } | Self::Group { .. } => None,
        }
    }

    /// The chat or thread that asked; none for an outside party.
    pub fn home(&self) -> Option<&str> {
        match self {
            Self::Home { home, .. } => Some(home),
            Self::Computer { .. } | Self::Mailbox { .. } | Self::Group { .. } => None,
        }
    }
}

/// How far a question under way got.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct UnderWay {
    /// What its recipient said last, and what holds that beside the question's own words ([`Question::held`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub said: Option<String>,
    pub held: Levels,
    /// Whoever asked knows that it is under way.
    pub told: bool,
}

impl UnderWay {
    /// Its recipient said `text`, which others' words hold as `held` says.
    pub fn say(&mut self, text: String, held: Levels) {
        (self.said, self.held) = (Some(text), held);
    }
}

/// A question to an agent that isn't one of this computer's bots or threads.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Letter {
    /// Who it is from, as it was signed: the name its answer comes to, also once its asker goes by another.
    pub signed: String,
    /// The coding agent's session here it went to, the only one whose answer ends it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<ToSession>,
    /// When it stops waiting (ms): no answer may ever come.
    pub until: i64,
    /// The level of the turn that asked, which its computer holds it to.
    #[serde(default)]
    pub level: Access,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ToSession {
    pub key: String,
    pub kind: AgentKind,
}

impl Question {
    pub fn waits(&self) -> bool {
        self.state == State::Waiting
    }

    /// What was asked, as its message says it. Empty when that is gone.
    pub fn text(&self, store: &Store) -> String {
        let asked = store.entry(&self.entry);
        asked.and_then(|e| Some(e.data["text"].as_str()?.to_owned())).unwrap_or_default()
    }

    /// Where it was asked from, as its round tells its askers apart ([`Levels`]).
    pub fn place(&self) -> String {
        let from = self.from.as_ref().filter(|_| self.for_home != ForHome::Asked);
        place(from.map(|from| from.page.as_str()), &self.back, &self.asker)
    }

    /// What others than whoever asked had said on the way to what came of it so far. Of one that failed, whoever asked
    /// reads nothing they said ([`Self::why`]).
    pub fn others(&self) -> Levels {
        match self.state {
            State::Waiting => self.under_way.as_ref().map(|so_far| so_far.held.clone()).unwrap_or_default(),
            State::Answered | State::Passed => self.held.clone(),
            State::Failed => Levels::default(),
        }
    }

    /// Why it failed, for whoever is held to nothing as they hear it: None where that may repeat what others had said
    /// under a ceiling.
    pub fn why(&self) -> Option<&str> {
        let held = self.held.strictest().is_ceiling();
        (!held).then(|| self.detail.as_deref().unwrap_or_default())
    }

    /// The round of `page` it was asked in: there, or from there. None when neither was on that page.
    pub fn asked_in(&self, page: &str) -> Option<i64> {
        match &self.from {
            _ if self.page == page => Some(self.round),
            Some(from) if from.page == page => Some(from.round),
            _ => None,
        }
    }

    /// The level what came of it so far is read at.
    pub fn level(&self) -> Access {
        stricter(self.asked.strictest(), self.others().strictest())
    }

    /// Whether its answer is on its way back to the page it was asked from.
    pub fn returns(&self) -> bool {
        self.from.is_some() && !self.waits() && !self.heard
    }

    /// Whether anything about it is still to come: its answer, whoever asked hearing it, or the thread that waits for it
    /// having what its fork made of it.
    pub fn is_open(&self) -> bool {
        self.waits() || !self.heard || self.waiter.is_some()
    }

    /// The status it has in a letter to another computer, a mailbox and a list of what runs.
    pub(crate) fn status(&self) -> RequestStatus {
        match self.state {
            State::Waiting if self.begun => RequestStatus::Sent,
            State::Waiting => RequestStatus::Queued,
            State::Answered | State::Passed => RequestStatus::Completed,
            State::Failed if self.reason.is_some_and(Reason::cancels) => RequestStatus::Cancelled,
            State::Failed => RequestStatus::Failed,
        }
    }

    /// How it stands for its recipient, in its message's `data.request.to`.
    fn stands(&self) -> Value {
        let mut to = json!({"id": self.recipient, "state": self.word()});
        if let Some(detail) = &self.detail {
            to["detail"] = detail.as_str().into();
        }
        to
    }
}

/// The `data.request` of the message that asks `asked`: whom, each with how it stands, and how all of it does (one that
/// waits comes first, then one that failed).
fn request(asked: &[Question]) -> Value {
    let to: Vec<Value> = asked.iter().map(Question::stands).collect();
    let newest = |of: State| asked.iter().rfind(|q| q.state == of);
    let all = [State::Waiting, State::Failed, State::Answered, State::Passed].into_iter().find_map(newest);
    let (Some(first), Some(all)) = (asked.first(), all) else { return Value::Null };
    let mut request = json!({"id": first.id, "from": first.asker, "to": to, "state": all.word()});
    if let Some(detail) = &all.detail {
        request["detail"] = detail.as_str().into();
    }
    request
}

/// Where `asker` asks something from: a `page` here, or, asked from no page, its own chat or thread, or what
/// another computer calls it.
pub fn place(page: Option<&str>, back: &Back, asker: &str) -> String {
    match (page, back) {
        (Some(page), _) => page.to_owned(),
        // An outside app's thread asks in the app's name.
        (None, Back::Home { home, .. }) => home.clone(),
        // Under its agent's address, so it is never taken for a place here.
        (None, Back::Computer { address, asked_in: Some(there), .. }) => format!("{address} {there}"),
        (None, _) => asker.to_owned(),
    }
}

impl Round {
    pub fn side(&self, member: &str) -> SideState {
        self.sides.get(member).cloned().unwrap_or_default()
    }

    /// The strictest anything said or read in it was held to.
    pub fn level(&self) -> Access {
        self.levels.strictest()
    }

    /// Its sides whose homes are owed something still, with just that.
    fn owing(&self) -> BTreeMap<String, SideState> {
        let owing = self.sides.iter().filter(|(_, state)| !state.owed.is_empty());
        let just = |state: &SideState| SideState {
            owed: state.owed.clone(),
            // What its next fork hands on tells of that too.
            answers: state.answers,
            ..SideState::default()
        };
        owing.map(|(side, state)| (side.clone(), just(state))).collect()
    }

    /// Whether a home is owed something of it still.
    pub fn owes(&self) -> bool {
        self.sides.values().any(|state| !state.owed.is_empty())
    }
}

/// Reads column `at` of a row, JSON written by [`Change`].
fn read<T: DeserializeOwned>(row: &Row<'_>, at: usize) -> rusqlite::Result<T> {
    let text: String = row.get(at)?;
    serde_json::from_str(&text).map_err(|error| rusqlite::Error::FromSqlConversionFailure(at, Type::Text, error.into()))
}

/// Every row `sql` picks that reads as `T`; one that doesn't is logged and left out, so it holds up no other.
fn all<T: DeserializeOwned>(c: &Connection, sql: &str, params: impl rusqlite::Params) -> rusqlite::Result<Vec<T>> {
    let mut st = c.prepare_cached(sql)?;
    let rows = st.query_map(params, |row| Ok(read::<T>(row, 0)))?.collect::<rusqlite::Result<Vec<_>>>()?;
    let kept = rows.into_iter().filter_map(|row| {
        row.inspect_err(|error| tracing::error!(error = format!("{error:#}"), "a round's row doesn't read")).ok()
    });
    Ok(kept.collect())
}

fn open_round(c: &Connection, page: &str) -> Result<Option<Round>> {
    Ok(all(c, "SELECT data FROM rounds WHERE page = ?1 AND state = 'open'", [page])?.pop())
}

fn round(c: &Connection, page: &str, n: i64) -> Result<Option<Round>> {
    Ok(all(c, "SELECT data FROM rounds WHERE page = ?1 AND n = ?2", params![page, n])?.pop())
}

fn newest_round(c: &Connection, page: &str) -> Result<Option<Round>> {
    Ok(all(c, "SELECT data FROM rounds WHERE page = ?1 ORDER BY n DESC LIMIT 1", [page])?.pop())
}

fn questions_of(c: &Connection, page: &str, n: i64) -> Result<Vec<Question>> {
    let sql = "SELECT data FROM questions WHERE page = ?1 AND round = ?2 ORDER BY asked_at, rowid";
    Ok(all(c, sql, params![page, n])?)
}

fn question(c: &Connection, id: &str) -> Result<Option<Question>> {
    Ok(all(c, "SELECT data FROM questions WHERE id = ?1", [id])?.pop())
}

fn open_questions(c: &Connection) -> Result<Vec<Question>> {
    Ok(all(c, "SELECT data FROM questions WHERE open = 1 ORDER BY asked_at, rowid", [])?)
}

impl Store {
    /// The page's open round.
    pub fn open_round(&self, page: &str) -> Result<Option<Round>> {
        open_round(&self.db.locked(), page)
    }

    /// Every open round.
    pub fn open_rounds(&self) -> Result<Vec<Round>> {
        Ok(all(&self.db.locked(), "SELECT data FROM rounds WHERE state = 'open' ORDER BY page", [])?)
    }

    /// Every round that is open, or has something asked there that waits.
    pub fn rounds_going_on(&self) -> Result<Vec<Round>> {
        let sql = "SELECT data FROM rounds WHERE state = 'open' OR EXISTS(SELECT 1 FROM questions q
             WHERE q.open = 1 AND q.page = rounds.page AND q.round = rounds.n
               AND json_extract(q.data, '$.state') = 'waiting') ORDER BY page, n";
        Ok(all(&self.db.locked(), sql, [])?)
    }

    /// The newest `limit` rounds of the page that are over, oldest first.
    pub fn rounds_over(&self, page: &str, limit: i64) -> Result<Vec<Round>> {
        let sql = "SELECT data FROM rounds WHERE page = ?1 AND state <> 'open' ORDER BY n DESC LIMIT ?2";
        let mut rounds: Vec<Round> = all(&self.db.locked(), sql, params![page, limit])?;
        rounds.reverse();
        Ok(rounds)
    }

    /// The questions that wait, or whose asker hasn't heard how they ended, oldest first.
    pub fn open_questions(&self) -> Result<Vec<Question>> {
        open_questions(&self.db.locked())
    }

    /// A workflow returns to its initiating chat. A task keeps its place until delivery.
    pub fn workflow_waiters(&self) -> Result<Vec<String>> {
        let db = self.db.locked();
        let mut stmt = db.prepare("SELECT DISTINCT home FROM workflow_returns")?;
        Ok(stmt.query_map([], |row| row.get(0))?.collect::<rusqlite::Result<_>>()?)
    }

    /// Whether a question or workflow still owes this thread an answer.
    pub fn has_waiter(&self, thread: &str) -> Result<bool> {
        let sql = "SELECT EXISTS(SELECT 1 FROM questions WHERE open = 1 AND json_extract(data, '$.waiter') = ?1)
            OR EXISTS(SELECT 1 FROM workflow_returns WHERE home=?1)";
        Ok(self.db.locked().query_row(sql, [thread], |r| r.get(0))?)
    }

    /// The page's newest round, open or over.
    pub fn newest_round(&self, page: &str) -> Result<Option<Round>> {
        newest_round(&self.db.locked(), page)
    }

    /// The page's round `n`, open or over.
    pub fn round(&self, page: &str, n: i64) -> Result<Option<Round>> {
        round(&self.db.locked(), page, n)
    }

    pub fn question(&self, id: &str) -> Result<Option<Question>> {
        question(&self.db.locked(), id)
    }

    /// What was asked in round `n` of the page, oldest first.
    pub fn questions_of(&self, page: &str, n: i64) -> Result<Vec<Question>> {
        questions_of(&self.db.locked(), page, n)
    }

    /// Runs `step` in one transaction: all it wrote is kept, or none. What it answered, and what the clients should
    /// hear of it.
    pub fn change_rounds<T>(&self, step: impl FnOnce(&mut Change<'_>) -> Result<T>) -> Result<(T, News)> {
        self.with_immediate(|tx| {
            let mut change = Change::on(tx);
            let out = step(&mut change)?;
            Ok((out, change.news))
        })
    }
}

/// What a [`Change`] did that the clients show.
#[derive(Default)]
pub struct News {
    pub shown: Vec<Shown>,
    /// The pages that are held to another level than before by the round that is open there, or where somebody else
    /// answers now.
    pub releveled: Vec<String>,
}

/// An entry a [`Change`] wrote.
pub struct Shown {
    pub entry: Entry,
    /// It is new, not one that changed.
    pub added: bool,
}

/// One step of a round being written.
pub struct Change<'a> {
    tx: &'a Transaction<'a>,
    news: News,
}

impl<'a> Change<'a> {
    /// A step in a transaction of the caller's own (`store::schema`), which tells no client of it.
    pub(super) fn on(tx: &'a Transaction<'a>) -> Self {
        Self { tx, news: News::default() }
    }
}

impl Change<'_> {
    pub fn open_round(&self, page: &str) -> Result<Option<Round>> {
        open_round(self.tx, page)
    }

    /// The page's newest round, open or over.
    pub fn newest_round(&self, page: &str) -> Result<Option<Round>> {
        newest_round(self.tx, page)
    }

    /// The page's open round, which `opener` opens when none is, held by `levels` too; and whether it was opened here,
    /// from what is said on the page next. It takes along what the last one still owes a home, and how many replies there
    /// were since the user wrote.
    pub fn join(&mut self, page: &str, opener: &str, levels: &Levels) -> Result<(Round, bool)> {
        if let Some(round) = self.open_round(page)? {
            return Ok((self.hold(round, levels)?, false));
        }
        let n =
            self.tx.query_row("SELECT COALESCE(MAX(n), 0) + 1 FROM rounds WHERE page = ?1", [page], |r| r.get(0))?;
        let since = self.last_seq(page)?;
        let last = self.newest_round(page)?;
        let round = Round {
            page: page.to_owned(),
            n,
            opener: opener.to_owned(),
            state: RoundState::Open,
            levels: levels.clone(),
            since,
            topic: None,
            conclusions: Vec::new(),
            work: None,
            divider: Some(self.divider(page, n)?),
            sides: last.as_ref().map(Round::owing).unwrap_or_default(),
            panels: Vec::new(),
            spoke: None,
            replies: last.as_ref().map_or(0, |last| last.replies),
            limited: last.is_some_and(|last| last.limited),
        };
        self.save_round(&round)?;
        Ok((round, true))
    }

    /// `round`, held by `levels` too.
    pub fn hold(&mut self, mut round: Round, levels: &Levels) -> Result<Round> {
        let before = round.levels.clone();
        round.levels.join(levels);
        if round.levels != before {
            self.save_round(&round)?;
        }
        Ok(round)
    }

    /// Something asked in round `n` of `round`'s page came back into `round`, with what held that round where it is
    /// over: it was asked, and may be answered, in the words said there. `asked`: what its own words carried, for a round
    /// nothing is kept of.
    pub fn came_back(&mut self, round: Round, n: i64, asked: &Levels) -> Result<Round> {
        if n == round.n {
            return Ok(round);
        }
        let then = self::round(self.tx, &round.page, n)?.map(|then| then.levels);
        self.hold(round, then.as_ref().unwrap_or(asked))
    }

    pub fn save_round(&mut self, round: &Round) -> Result<()> {
        let of = |open: &Round| (open.level(), open.sides.values().any(|side| side.own_row), open.answering());
        let held = |c: &Self| anyhow::Ok(c.open_round(&round.page)?.as_ref().map(of).unwrap_or_default());
        let before = held(self)?;
        self.tx.execute(
            "INSERT INTO rounds(page, n, state, data) VALUES(?1, ?2, ?3, ?4)
             ON CONFLICT(page, n) DO UPDATE SET state = ?3, data = ?4",
            params![round.page, round.n, round.state.word(), serde_json::to_string(round)?],
        )?;
        if held(self)? != before {
            self.news.releveled.push(round.page.clone());
        }
        self.show(&round.page, round.n)
    }

    /// Changes where `member` stands in the page's round `n`, while that is there.
    pub fn side(
        &mut self,
        page: &str,
        n: i64,
        member: &str,
        edit: impl FnOnce(&mut Round, &mut SideState),
    ) -> Result<()> {
        let Some(mut round) = round(self.tx, page, n)? else { return Ok(()) };
        let mut side = round.sides.remove(member).unwrap_or_default();
        edit(&mut round, &mut side);
        round.sides.insert(member.to_owned(), side);
        self.save_round(&round)
    }

    /// The page's round `n`, open or over.
    pub fn round(&self, page: &str, n: i64) -> Result<Option<Round>> {
        round(self.tx, page, n)
    }

    pub fn question(&self, id: &str) -> Result<Option<Question>> {
        question(self.tx, id)
    }

    pub fn open_questions(&self) -> Result<Vec<Question>> {
        open_questions(self.tx)
    }

    /// What thread `home` waited for and its fork on `page` has read is on its way to it, or never comes: it waits for
    /// none of that any more. Whether it did.
    pub fn has_come(&mut self, page: &str, home: &str) -> Result<bool> {
        let read = |q: &Question| {
            q.waiter.as_deref() == Some(home) && q.heard && q.from.as_ref().is_some_and(|from| from.page == page)
        };
        let come: Vec<Question> = self.open_questions()?.into_iter().filter(read).collect();
        let any = !come.is_empty();
        for mut question in come {
            question.waiter = None;
            self.save(&question)?;
        }
        Ok(any)
    }

    /// Saves `question`, and shows where it stands on its message and its capsules. One whose page was deleted goes once
    /// nothing is to come of it ([`Self::forget`]).
    pub fn save(&mut self, question: &Question) -> Result<()> {
        if !question.is_open() && self.is_gone(&question.page)? {
            self.tx.execute("DELETE FROM questions WHERE id = ?1", [&question.id])?;
            return Ok(());
        }
        self.tx.execute(
            "INSERT INTO questions(id, page, round, asked_at, open, data) VALUES(?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(id) DO UPDATE SET open = ?5, data = ?6",
            params![
                question.id,
                question.page,
                question.round,
                question.asked_at,
                question.is_open(),
                serde_json::to_string(question)?
            ],
        )?;
        let request = request(&self.asked_in_one(question)?);
        self.edit(&question.entry, |data| {
            let changed = data["request"] != request;
            data["request"] = request;
            changed
        })?;
        self.show(&question.page, question.round)
    }

    /// The questions that `question`'s message asks, itself included: one for each of its recipients.
    pub fn asked_in_one(&self, question: &Question) -> Result<Vec<Question>> {
        let mut asked = questions_of(self.tx, &question.page, question.round)?;
        asked.retain(|q| q.entry == question.entry);
        Ok(asked)
    }

    /// Changes entry `id` where `edit` says it did; one that is gone stays gone.
    pub fn edit(&mut self, id: &str, edit: impl FnOnce(&mut Value) -> bool) -> Result<()> {
        let sql = format!("SELECT {ENTRY_COLS} FROM entries WHERE id = ?1");
        let Some(mut entry) = self.tx.query_row(&sql, [id], row_entry).optional()? else { return Ok(()) };
        if edit(&mut entry.data) {
            let updated = Store::write_entries_kv(self.tx, &[(entry.id, entry.data)], &[], &[], &[])?;
            self.news.shown.extend(updated.into_iter().map(|entry| Shown { entry, added: false }));
        }
        Ok(())
    }

    /// Lets `edit` change each entry of `chat` whose data has `id` at `path`.
    pub fn edit_where(&mut self, chat: &str, path: &str, id: &str, edit: impl Fn(&mut Value) -> bool) -> Result<()> {
        let sql = "SELECT id FROM entries WHERE bot_id = ?1 AND instr(data, ?3) > 0 AND json_extract(data, ?2) = ?3";
        let ids: Vec<String> = {
            let mut st = self.tx.prepare_cached(sql)?;
            st.query_map(params![chat, path, id], |row| row.get(0))?.collect::<rusqlite::Result<_>>()?
        };
        ids.iter().try_for_each(|id| self.edit(id, &edit))
    }

    /// The newest turn of `chat`.
    pub fn max_turn(&self, chat: &str) -> Result<i64> {
        let sql = "SELECT COALESCE(MAX(turn), 0) FROM entries WHERE bot_id = ?1";
        Ok(self.tx.query_row(sql, [chat], |r| r.get(0))?)
    }

    /// The newest entry of `chat` (its `seq`).
    pub fn last_seq(&self, chat: &str) -> Result<i64> {
        let sql = "SELECT COALESCE(MAX(seq), 0) FROM entries WHERE bot_id = ?1";
        Ok(self.tx.query_row(sql, [chat], |r| r.get(0))?)
    }

    /// Adds an entry to `lane` on `turn`; its id. Refused once the chat was deleted.
    pub fn add(&mut self, lane: &Lane, kind: EntryKind, turn: i64, data: &Value) -> Result<String> {
        let id = uuid::Uuid::new_v4().to_string();
        let entry = insert(self.tx, &id, lane, kind, turn, data)?;
        self.news.shown.push(Shown { entry, added: true });
        Ok(id)
    }

    /// Sets the `set` kv rows, deletes the `delete` ones and writes the `put` durable rows with the rest.
    pub fn keep(&self, set: &[(String, String)], delete: &[String], put: &[Put]) -> Result<()> {
        Store::write_entries_kv(self.tx, &[], delete, set, put).map(drop)
    }

    /// The page was deleted: its rounds go with it, and so does what was asked there, once whoever asked heard that no
    /// answer comes.
    pub fn forget(&mut self, page: &str) -> Result<()> {
        self.leads_nowhere(page)?;
        self.tx.execute("DELETE FROM rounds WHERE page = ?1", [page])?;
        self.tx.execute("DELETE FROM questions WHERE page = ?1 AND open = 0", [page])?;
        Ok(())
    }

    fn is_gone(&self, page: &str) -> Result<bool> {
        let sql = "SELECT EXISTS(SELECT 1 FROM bots WHERE id = ?1 AND deleted = 1)";
        Ok(self.tx.query_row(sql, [page], |r| r.get(0))?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::tests::temp_store;
    use anyhow::anyhow;

    impl Question {
        /// Bot `asker` asked `recipient` in the first round of `page`, and nobody took it up yet.
        pub fn for_test(id: &str, recipient: &str) -> Self {
            Self {
                id: id.to_owned(),
                page: "page".to_owned(),
                round: 1,
                entry: String::new(),
                asker: "asker".to_owned(),
                from: None,
                for_home: ForHome::No,
                recipient: recipient.to_owned(),
                name: recipient.to_owned(),
                state: State::Waiting,
                reason: None,
                detail: None,
                serves: None,
                via: Via::ToBot,
                lead: None,
                back: Back::Home { home: "asker".to_owned(), bot: "asker".to_owned() },
                asked: Levels::default(),
                hops: 1,
                depth: 1,
                waiter: None,
                begun: false,
                under_way: None,
                answer: None,
                held: Levels::default(),
                heard: false,
                letter: None,
                asked_at: 0,
                ended_at: None,
            }
        }
    }

    fn asked(id: &str, page: &str, round: i64, entry: &str) -> Question {
        Question { page: page.into(), round, entry: entry.into(), ..Question::for_test(id, "b") }
    }

    #[test]
    fn a_groups_turn_saved_before_its_place_was_kept_is_still_read() {
        let saved: Back = serde_json::from_value(json!({"to": "group", "row": "g"})).unwrap();
        assert_eq!(saved, Back::Group { row: "g".into(), after: 0 });
    }

    #[test]
    fn a_page_has_one_open_round_which_only_gets_stricter() {
        let store = temp_store();
        let before = store.insert_entry(&Lane::main("p"), EntryKind::Agent, 1, &json!({"text": "hi"})).unwrap().seq;
        let join = |opener: &str, level| {
            let levels = Levels::from(opener, level);
            let ((round, opened), news) = store.change_rounds(|c| c.join("p", opener, &levels)).unwrap();
            (round, opened, news.releveled)
        };
        let (first, opened, releveled) = join("a", Access::Allow);
        assert!(opened && first.n == 1 && first.since == before && first.opener == "a");
        assert!(releveled.is_empty(), "held as far as before");
        let (_, opened, releveled) = join("b", Access::Ask);
        assert!(!opened, "the next words join it");
        assert_eq!(releveled, ["p"], "the clients draw the level it is held to now");
        let (held, _, releveled) = join("a", Access::Auto);
        assert_eq!((held.n, held.level()), (1, Access::Ask), "and never loosen it");
        assert_eq!(releveled, Vec::<String>::new());
        assert_eq!(store.open_round("p").unwrap().unwrap().level(), Access::Ask);

        let ((), news) = store
            .change_rounds(|c| {
                let mut round = c.open_round("p")?.unwrap();
                round.state = RoundState::Settled;
                c.save_round(&round)
            })
            .unwrap();
        assert_eq!(news.releveled, ["p"], "over, it holds nothing");
        assert!(store.open_round("p").unwrap().is_none());
        let (next, opened, _) = join("user", Access::Allow);
        assert!(opened && next.n == 2 && next.level() == Access::Allow, "the next starts from the rules again");
        assert_eq!(store.rounds_over("p", 5).unwrap().iter().map(|r| r.n).collect::<Vec<_>>(), [1]);
        assert_eq!(store.open_rounds().unwrap().len(), 1);
    }

    #[test]
    fn a_question_shows_where_it_stands_on_its_message_divider_and_capsules_in_the_same_write() {
        let store = temp_store();
        let page = Lane::main("p");
        let to = json!({"id": "p", "name": "Ada"});
        let (entry, News { shown, .. }) = store
            .change_rounds(|c| {
                let (round, _) = c.join("p", "a", &Levels::default())?;
                let entry = c.add(&page, EntryKind::Agent, 1, &json!({"text": "look", "author": "a"}))?;
                c.capsule("b", &records::of_round("p", round.n), "p", 1, &to)?;
                c.save(&Question { asker: "a".into(), ..asked("q", "p", round.n, &entry) })?;
                Ok(entry)
            })
            .unwrap();
        assert_eq!(shown.iter().filter(|s| s.added).count(), 3, "the divider, the message and the capsule");
        let link = store.record("b", &records::of_round("p", 1)).unwrap().unwrap().capsule.unwrap();
        let divider = store.open_round("p").unwrap().unwrap().divider.unwrap();
        let state = |id: &str, at: &str| store.entry(id).unwrap().data.pointer(at).cloned();
        let shows = |word: &str| {
            for (id, at) in [(&entry, "/request/state"), (&divider, "/round/state"), (&link, "/conversation/state")] {
                assert_eq!(state(id, at), Some(json!(word)), "{at}");
            }
        };
        shows("waiting");
        assert_eq!(state(&link, "/conversationAnchor"), Some(json!(divider)), "it leads to its round");

        let end = |edit: fn(&mut Question)| {
            store
                .change_rounds(|c| {
                    let mut question = c.question("q")?.unwrap();
                    edit(&mut question);
                    c.save(&question)
                })
                .unwrap()
        };
        end(|q| (q.state, q.reason, q.detail) = (State::Failed, Some(Reason::Stopped), Some("Stopped.".into())));
        shows("stopped");
        assert_eq!(state(&entry, "/request/detail"), Some(json!("Stopped.")));
        assert_eq!(store.open_questions().unwrap().len(), 1, "open until whoever asked heard it");
        let ((), quiet) = end(|q| q.heard = true);
        assert!(quiet.shown.is_empty(), "nothing the clients see changed");
        assert!(store.open_questions().unwrap().is_empty());
        assert_eq!(store.questions_of("p", 1).unwrap().len(), 1, "and kept for the record");
    }

    /// A task tried again gets another thread, on another page: its capsule leads there, not to where the last one was.
    #[test]
    fn a_capsule_that_goes_to_another_page_leaves_its_old_place() {
        let store = temp_store();
        let id = records::of_work("t");
        let leads = |page: &str| {
            let to = json!({"id": page, "name": "Build", "work": true});
            store.change_rounds(|c| c.capsule("a", &id, page, 1, &to)).unwrap();
            store.entry(&store.record("a", &id).unwrap().unwrap().capsule.unwrap()).unwrap().data
        };
        let ((), _) = store
            .change_rounds(|c| {
                let (mut round, _) = c.join("p", "a", &Levels::default())?;
                round.work = Some(Reported { task: String::new(), title: "Build".into(), failed: false });
                c.save_round(&round)
            })
            .unwrap();
        let divider = store.open_round("p").unwrap().unwrap().divider;
        assert_eq!(leads("p")["conversationAnchor"], json!(divider), "where its report came");
        let again = leads("p2");
        assert_eq!((&again["conversation"]["id"], &again["conversationAnchor"]), (&json!("p2"), &json!(null)));
    }

    #[test]
    fn a_step_that_fails_leaves_nothing_behind() {
        let store = temp_store();
        let page = Lane::main("p");
        let failed = store.change_rounds(|c| {
            let (round, _) = c.join("p", "a", &Levels::default())?;
            let entry = c.add(&page, EntryKind::Agent, 1, &json!({"text": "look"}))?;
            c.save(&asked("q", "p", round.n, &entry))?;
            Err::<(), _>(anyhow!("the capsule couldn't be written"))
        });
        assert!(failed.is_err());
        assert!(store.open_round("p").unwrap().is_none());
        assert!(store.question("q").unwrap().is_none());
        assert_eq!(store.last_seq("p"), 0);
    }

    #[test]
    fn a_row_that_doesnt_read_holds_up_no_other() {
        let store = temp_store();
        store.change_rounds(|c| c.save(&asked("good", "p", 1, "e"))).unwrap();
        let broken = "INSERT INTO questions(id, page, round, asked_at, open, data) VALUES('bad', 'p', 1, 0, 1, '{}')";
        store.db.locked().execute(broken, []).unwrap();
        let ids: Vec<String> = store.open_questions().unwrap().into_iter().map(|q| q.id).collect();
        assert_eq!(ids, ["good"]);
    }

    /// What a fork asked on about waits for the answer to that, and nothing else does. What the fork hands on stands for
    /// all it read in that round, not for what came before.
    #[test]
    fn a_home_is_owed_a_matter_until_all_of_it_is_there() {
        let said = |text: &str| Said::of(text.into(), Access::Allow, 1).unwrap();
        let hears = |side: &mut SideState, open: &[&str]| {
            let open: Vec<_> = open.iter().map(|id| asked(id, "p", 1, "e")).collect();
            side.goes_home(&open).into_iter().map(|owed| owed.said.text).collect::<Vec<_>>()
        };
        let mut side = SideState::default();
        side.owe(1, "p#1".into(), &["colour".into()], said("Red."));
        side.asks_on(1, "which red");
        side.owe(1, "p#1".into(), &["size".into()], said("Big."));
        assert_eq!(hears(&mut side, &["which red"]), ["Big."]);
        assert_eq!(hears(&mut side.clone(), &[]), ["Red."], "no more of it comes");
        side.owe(2, "p#1".into(), &["which red".into()], said("Crimson."));
        let mut told = side.clone();
        told.hands_on(1);
        assert_eq!(hears(&mut told, &[]), ["Red.\n\nCrimson."], "said in an earlier round");
        side.hands_on(2);
        assert_eq!(hears(&mut side, &[]), Vec::<String>::new(), "its fork had read all of it");
    }
}
