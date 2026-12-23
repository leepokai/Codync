//! The rounds of every page of two sides, and the questions asked on them
//! (docs/features/conversations.md#data-model): the one record of whose turn it is, what was asked and what became of
//! it. Each step of a round ([`Change`]) is one transaction, so a host that dies leaves it before or after the step,
//! never between. What the clients read of a question (its message's `data.request`, its capsules'
//! `data.conversation.status`) is a copy written with it.

use super::entries::{ENTRY_COLS, SPOKEN, row_entry};
use super::model::{Entry, EntryKind, Lane};
use super::{Put, Store, next_rev, now_ms};
use crate::LockExt;
use crate::access::Level;
use crate::chat::team::RequestStatus;
use crate::chat::work::thread_reply::Asker;
use anyhow::{Result, anyhow, ensure};
use codync_network::AgentKind;
use rusqlite::types::Type;
use rusqlite::{OptionalExtension, Row, Transaction, params};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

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
    /// The strictest anything said or read in it was held to: every later turn of it is held as strictly.
    pub level: Level,
    /// The page's newest entry before it (its `seq`): what comes after belongs to it.
    pub since: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub topic: Option<String>,
    /// What its sides handed their homes, once it is over.
    #[serde(default)]
    pub conclusions: Vec<Concluded>,
    /// Where each side of this computer stands in it, by member.
    #[serde(default)]
    pub sides: BTreeMap<String, SideState>,
    pub opened_at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settled_at: Option<i64>,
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

/// A conclusion in a round's record: whose it was, and the level it was said at.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Concluded {
    pub by: String,
    pub text: String,
    pub level: Level,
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
    /// What it handed its home, each time it did: the home hears all of it once the round is over.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub said: Vec<Said>,
    /// What its home is owed if it hands on nothing: a report's own words, or the answer to what the home asked. Not
    /// what somebody else asked for, which goes to them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub owed: Option<Said>,
    /// The newest report it read there.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reported: Option<Reported>,
    /// The turn it is in, or what its agent still runs in the background after one ([`Cause::Background`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub turn: Option<Running>,
}

impl SideState {
    /// What its home hears of the round: all its fork handed on, else what the home is owed.
    pub fn for_home(&self) -> Option<Said> {
        let said = self.said.iter().cloned().fold(None, |before, next| Some(next.after(before)));
        said.or_else(|| self.owed.clone())
    }
}

/// A report as a side read it: what its home hears goes by that task's name, and says when it didn't finish.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Reported {
    pub title: String,
    #[serde(default)]
    pub failed: bool,
}

/// Words on their way to a side's home.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Said {
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub topic: Option<String>,
    /// The level the turn that said it was held to.
    pub level: Level,
    /// How far into its chain that turn was (`limit::hops`).
    pub hops: u8,
}

impl Said {
    /// `text` as one side's words, unless there are none.
    pub fn of(text: String, level: Level, hops: u8) -> Option<Self> {
        (!text.trim().is_empty()).then_some(Self { text, topic: None, level, hops })
    }

    /// These words behind `before`, which wait for the same home, at the stricter of the two levels.
    pub fn after(self, before: Option<Self>) -> Self {
        let Some(before) = before else { return self };
        Self {
            text: format!("{}\n\n{}", before.text, self.text),
            topic: self.topic.or(before.topic),
            level: self.level.min(before.level),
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
    /// The tasks whose reports it reads.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reports: Vec<String>,
    /// A restart cut it off once already: the next one ends it.
    #[serde(default)]
    pub cut: bool,
    /// Its follow-up's place in its chain.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub follow_up: Option<u32>,
    pub hops: u8,
}

impl Running {
    pub const fn of(why: Cause, question: Option<String>, hops: u8) -> Self {
        Self { why, question, reports: Vec::new(), cut: false, follow_up: None, hops }
    }
}

/// What a side's turn is for.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Cause {
    /// The user wrote on the page.
    User,
    /// It was asked something.
    Question,
    /// What it asked came back.
    Answers,
    /// Work it handed out came back.
    Report,
    /// A follow-up it set came due.
    FollowUp,
    /// What its agent left running in the background there: it runs on, or ended and the turn is about that.
    Background,
}

impl Cause {
    /// The word analytics knows it by.
    pub const fn word(self) -> &'static str {
        match self {
            Self::User => "user",
            Self::Question => "question",
            Self::Answers => "answers",
            Self::Report => "report",
            Self::FollowUp => "followUp",
            Self::Background => "background",
        }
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
    /// The asker's home did, but its answer is held, so the fork on its page reads that: the home is owed it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub for_home: bool,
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
    /// The chain's handoffs so far.
    pub hops: u8,
    /// Its capsules, in its sides' chats and threads.
    #[serde(default)]
    pub links: Vec<String>,
    /// The thread whose task waits for its answer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waiter: Option<String>,
    /// The recipient took it up.
    #[serde(default)]
    pub begun: bool,
    /// Its turn is over and only work or somebody away still stands between it and its answer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub under_way: Option<UnderWay>,
    /// The answer, whole, until whoever asked read it, and the level of the turn it came from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answer: Option<String>,
    #[serde(default = "free")]
    pub held: Level,
    /// Whoever asked heard how it ended.
    #[serde(default)]
    pub heard: bool,
    /// The recipient isn't one of this computer's bots or threads: a letter carries the question.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub letter: Option<Letter>,
    pub asked_at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_at: Option<i64>,
}

const fn free() -> Level {
    Level::Allow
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

impl State {
    pub const fn word(self) -> &'static str {
        match self {
            Self::Waiting => "waiting",
            Self::Answered => "answered",
            Self::Passed => "passed",
            Self::Failed => "failed",
        }
    }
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
    /// Nothing ran for it any more, which no path should leave.
    Lost,
}

impl Reason {
    /// Somebody ended it on purpose, rather than it going wrong.
    pub const fn cancels(self) -> bool {
        matches!(self, Self::Stopped | Self::Over)
    }

    /// Whether the words kept with it (`Question::detail`) may be the recipient's agent's or another computer's. Any
    /// other reason comes with this host's own.
    pub const fn quotes(self) -> bool {
        matches!(self, Self::Error | Self::NotStarted | Self::Refused)
    }

    pub const fn word(self) -> &'static str {
        match self {
            Self::Stopped => "stopped",
            Self::Error => "error",
            Self::NotStarted => "notStarted",
            Self::Restart => "restart",
            Self::Gone => "gone",
            Self::Closed => "closed",
            Self::Over => "over",
            Self::Expired => "expired",
            Self::Refused => "refused",
            Self::Lost => "lost",
        }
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
    /// `send_message` to a bot.
    ToBot,
    /// `send_message` to another thread of the box (`work::peer`), or from outside to one.
    ToThread,
    /// A bot asks about its thread's finished work.
    Finished,
    /// `ask_chat`: a thread asks its bot.
    AskChat,
}

/// Where a question's outcome goes.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", tag = "to")]
pub enum Back {
    /// A bot here: its fork where it asked from ([`Question::from`]), else its chat.
    #[serde(rename_all = "camelCase")]
    Bot { bot: String },
    /// A bot's thread that asked another bot or thread.
    Thread(Asker),
    /// A thread that asked its own bot.
    #[serde(rename_all = "camelCase")]
    Own { bot: String, thread: String, task: String },
    /// An agent on another computer (its address there): its letter, and the name it is answered under.
    #[serde(rename_all = "camelCase")]
    Computer { network: String, address: String, letter: String, signed: String },
    /// A cloud assistant's or a session's mailbox here, and the address its reply is from.
    #[serde(rename_all = "camelCase")]
    Mailbox { asker: String, mailbox: String, signed: String },
}

impl Back {
    /// The bot on whose side it was asked, whose limits hold it; none for an outside party.
    pub fn bot(&self) -> Option<&str> {
        match self {
            Self::Bot { bot } | Self::Own { bot, .. } => Some(bot),
            Self::Thread(asker) => Some(&asker.bot_id),
            Self::Computer { .. } | Self::Mailbox { .. } => None,
        }
    }
}

/// How far a question under way got.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct UnderWay {
    /// What its recipient said last, and the level of the turn that said it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub said: Option<String>,
    pub held: Level,
    /// Whoever asked knows that it is under way.
    pub told: bool,
}

impl Default for UnderWay {
    fn default() -> Self {
        Self { said: None, held: free(), told: false }
    }
}

impl UnderWay {
    /// Its recipient said `text`, on a turn held to `held`.
    pub fn say(&mut self, text: String, held: Level) {
        (self.said, self.held) = (Some(text), held);
    }
}

/// A question to an agent that isn't one of this computer's bots or threads.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Letter {
    /// Its computer couldn't take it yet.
    #[serde(default)]
    pub away: bool,
    /// The coding agent's session here it went to, the only one whose answer ends it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<ToSession>,
    /// When it stops waiting (ms): an agent that isn't a Codync bot may never answer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<i64>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ToSession {
    pub key: String,
    /// The address the letter was signed with, which its answer may name.
    pub signed: String,
    pub kind: AgentKind,
}

impl Question {
    pub fn waits(&self) -> bool {
        self.state == State::Waiting
    }

    /// Whether anything about it is still to come: its answer, or whoever asked hearing it.
    pub fn is_open(&self) -> bool {
        self.waits() || !self.heard
    }

    /// The status its message and capsules show.
    pub(crate) fn status(&self) -> RequestStatus {
        match self.state {
            State::Waiting if self.begun => RequestStatus::Sent,
            State::Waiting => RequestStatus::Queued,
            State::Answered | State::Passed => RequestStatus::Completed,
            State::Failed if self.reason.is_some_and(Reason::cancels) => RequestStatus::Cancelled,
            State::Failed => RequestStatus::Failed,
        }
    }

    /// Its message's `data.request`: none for a thread's question to its own bot, which reads as its words.
    fn shown(&self) -> Option<Value> {
        if self.via == Via::AskChat {
            return None;
        }
        let mut request = json!({"id": self.id, "from": self.asker, "to": self.recipient, "status": self.status()});
        if let Some(detail) = &self.detail {
            request["detail"] = detail.as_str().into();
        }
        Some(request)
    }
}

impl Round {
    pub fn side(&self, member: &str) -> SideState {
        self.sides.get(member).cloned().unwrap_or_default()
    }

    /// Holds the rest of it at least as strictly as `level`.
    pub fn held(&mut self, level: Level) {
        self.level = Level::of(crate::access::stricter(self.level.ceiling(), level.ceiling()));
    }
}

/// Reads column `at` of a row, JSON written by [`Change`].
fn read<T: DeserializeOwned>(row: &Row<'_>, at: usize) -> rusqlite::Result<T> {
    let text: String = row.get(at)?;
    serde_json::from_str(&text).map_err(|error| rusqlite::Error::FromSqlConversionFailure(at, Type::Text, error.into()))
}

/// Every row `sql` picks that reads as `T`; one that doesn't is logged and left out, so it holds up no other.
fn all<T: DeserializeOwned>(
    c: &rusqlite::Connection,
    sql: &str,
    params: impl rusqlite::Params,
) -> rusqlite::Result<Vec<T>> {
    let mut st = c.prepare_cached(sql)?;
    let rows = st.query_map(params, |row| Ok(read::<T>(row, 0)))?.collect::<rusqlite::Result<Vec<_>>>()?;
    let kept = rows.into_iter().filter_map(|row| {
        row.inspect_err(|error| tracing::error!(error = format!("{error:#}"), "a round's row doesn't read")).ok()
    });
    Ok(kept.collect())
}

impl Store {
    /// The page's open round.
    pub fn open_round(&self, page: &str) -> Result<Option<Round>> {
        let c = self.db.locked();
        Ok(all(&c, "SELECT data FROM rounds WHERE page = ?1 AND state = 'open'", [page])?.pop())
    }

    /// Every open round.
    pub fn open_rounds(&self) -> Result<Vec<Round>> {
        Ok(all(&self.db.locked(), "SELECT data FROM rounds WHERE state = 'open' ORDER BY page", [])?)
    }

    pub fn round(&self, page: &str, n: i64) -> Result<Option<Round>> {
        Ok(all(&self.db.locked(), "SELECT data FROM rounds WHERE page = ?1 AND n = ?2", params![page, n])?.pop())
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
        Ok(all(&self.db.locked(), "SELECT data FROM questions WHERE open = 1 ORDER BY asked_at, rowid", [])?)
    }

    pub fn question(&self, id: &str) -> Result<Option<Question>> {
        Ok(all(&self.db.locked(), "SELECT data FROM questions WHERE id = ?1", [id])?.pop())
    }

    /// What was asked in round `n` of the page, oldest first.
    pub fn questions_of(&self, page: &str, n: i64) -> Result<Vec<Question>> {
        let sql = "SELECT data FROM questions WHERE page = ?1 AND round = ?2 ORDER BY asked_at, rowid";
        Ok(all(&self.db.locked(), sql, params![page, n])?)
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
    /// The pages that are held to another level than before, by the round that is open there.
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
        Ok(all(self.tx, "SELECT data FROM rounds WHERE page = ?1 AND state = 'open'", [page])?.pop())
    }

    pub fn round(&self, page: &str, n: i64) -> Result<Option<Round>> {
        Ok(all(self.tx, "SELECT data FROM rounds WHERE page = ?1 AND n = ?2", params![page, n])?.pop())
    }

    /// The page's open round, which `opener` opens when none is, held at least as strictly as `level`; and whether it
    /// was opened here. `since`: the page's newest entry that isn't of it.
    pub fn join(&mut self, page: &str, opener: &str, level: Level, since: i64) -> Result<(Round, bool)> {
        if let Some(mut round) = self.open_round(page)? {
            let before = round.level;
            round.held(level);
            if round.level != before {
                self.save_round(&round)?;
            }
            return Ok((round, false));
        }
        let n =
            self.tx.query_row("SELECT COALESCE(MAX(n), 0) + 1 FROM rounds WHERE page = ?1", [page], |r| r.get(0))?;
        let mut round = Round {
            page: page.to_owned(),
            n,
            opener: opener.to_owned(),
            state: RoundState::Open,
            level: Level::Allow,
            since,
            topic: None,
            conclusions: Vec::new(),
            sides: BTreeMap::new(),
            opened_at: now_ms(),
            settled_at: None,
        };
        round.held(level);
        self.save_round(&round)?;
        Ok((round, true))
    }

    pub fn save_round(&mut self, round: &Round) -> Result<()> {
        let held = |c: &Self| anyhow::Ok(c.open_round(&round.page)?.map_or(Level::Allow, |open| open.level));
        let before = held(self)?;
        self.tx.execute(
            "INSERT INTO rounds(page, n, state, data) VALUES(?1, ?2, ?3, ?4)
             ON CONFLICT(page, n) DO UPDATE SET state = ?3, data = ?4",
            params![round.page, round.n, round.state.word(), serde_json::to_string(round)?],
        )?;
        if held(self)? != before {
            self.news.releveled.push(round.page.clone());
        }
        Ok(())
    }

    /// Changes where `member` stands in the page's round `n`; false when that round is gone.
    pub fn side(&mut self, page: &str, n: i64, member: &str, edit: impl FnOnce(&mut Round, &str)) -> Result<bool> {
        let Some(mut round) = self.round(page, n)? else { return Ok(false) };
        round.sides.entry(member.to_owned()).or_default();
        edit(&mut round, member);
        self.save_round(&round)?;
        Ok(true)
    }

    pub fn question(&self, id: &str) -> Result<Option<Question>> {
        Ok(all(self.tx, "SELECT data FROM questions WHERE id = ?1", [id])?.pop())
    }

    pub fn open_questions(&self) -> Result<Vec<Question>> {
        Ok(all(self.tx, "SELECT data FROM questions WHERE open = 1 ORDER BY asked_at, rowid", [])?)
    }

    /// Saves `question`, and shows where it stands on its message and its capsules.
    pub fn save(&mut self, question: &Question) -> Result<()> {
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
        let status = json!(question.status());
        if let Some(request) = question.shown() {
            self.edit(&question.entry, |data| {
                let changed = data["request"] != request;
                data["request"] = request;
                changed
            })?;
        }
        for link in &question.links {
            self.edit(link, |data| {
                let changed = data["conversation"]["status"] != status || data["conversationAnchor"] != question.entry;
                data["conversation"]["status"] = status.clone();
                data["conversationAnchor"] = question.entry.as_str().into();
                changed
            })?;
        }
        Ok(())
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
        let added = self.tx.execute(
            "INSERT INTO entries(id, bot_id, rev, kind, turn, data, created_at, updated_at)
             SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7
              WHERE NOT EXISTS (SELECT 1 FROM bots WHERE id = ?2 AND deleted = 1)",
            params![id, lane.chat, next_rev(self.tx)?, kind.as_str(), turn, data.to_string(), now_ms()],
        )?;
        ensure!(added == 1, "the chat was deleted");
        let sql = format!("SELECT {ENTRY_COLS} FROM entries WHERE id = ?1");
        let entry = self.tx.query_row(&sql, [&id], row_entry).optional()?.ok_or_else(|| anyhow!("entry not saved"))?;
        self.news.shown.push(Shown { entry, added: true });
        Ok(id)
    }

    /// The last message of `page`, which a round that ends there ends on: tool activity after it is skipped.
    pub fn last_message(&self, page: &str) -> Result<Option<String>> {
        let sql = format!("SELECT id FROM entries WHERE bot_id = ?1 AND {SPOKEN} ORDER BY seq DESC LIMIT 1");
        Ok(self.tx.query_row(&sql, [page], |r| r.get(0)).optional()?)
    }

    /// The kv row `key`.
    pub fn kv(&self, key: &str) -> Result<Option<String>> {
        Ok(self.tx.query_row("SELECT v FROM kv WHERE k = ?1", [key], |r| r.get(0)).optional()?)
    }

    /// Sets the `set` kv rows, deletes the `delete` ones and writes the `put` durable rows with the rest.
    pub fn keep(&self, set: &[(String, String)], delete: &[String], put: &[Put]) -> Result<()> {
        Store::write_entries_kv(self.tx, &[], delete, set, put).map(drop)
    }

    /// The page is gone: its rounds and what was asked there go with it.
    pub fn forget(&self, page: &str) -> Result<()> {
        self.tx.execute("DELETE FROM rounds WHERE page = ?1", [page])?;
        self.tx.execute("DELETE FROM questions WHERE page = ?1", [page])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::tests::temp_store;

    fn asked(id: &str, page: &str, round: i64, entry: &str, links: Vec<String>) -> Question {
        Question {
            id: id.into(),
            page: page.into(),
            round,
            entry: entry.into(),
            asker: "a".into(),
            from: None,
            for_home: false,
            recipient: "b".into(),
            name: "Bo".into(),
            state: State::Waiting,
            reason: None,
            detail: None,
            serves: None,
            via: Via::ToBot,
            lead: None,
            back: Back::Bot { bot: "a".into() },
            hops: 1,
            links,
            waiter: None,
            begun: false,
            under_way: None,
            answer: None,
            held: Level::Allow,
            heard: false,
            letter: None,
            asked_at: 1,
            ended_at: None,
        }
    }

    #[test]
    fn a_page_has_one_open_round_which_only_gets_stricter() {
        let store = temp_store();
        let join = |opener: &str, level| {
            let ((round, opened), news) = store.change_rounds(|c| c.join("p", opener, level, 7)).unwrap();
            (round, opened, news.releveled)
        };
        let (first, opened, releveled) = join("a", Level::Allow);
        assert!(opened && first.n == 1 && first.since == 7 && first.opener == "a");
        assert!(releveled.is_empty(), "held as far as before");
        let (_, opened, releveled) = join("b", Level::Ask);
        assert!(!opened, "the next words join it");
        assert_eq!(releveled, ["p"], "the clients draw the level it is held to now");
        let (held, _, releveled) = join("a", Level::Auto);
        assert_eq!((held.n, held.level), (1, Level::Ask), "and never loosen it");
        assert_eq!(releveled, Vec::<String>::new());
        assert_eq!(store.open_round("p").unwrap().unwrap().level, Level::Ask);

        let ((), news) = store
            .change_rounds(|c| {
                let mut round = c.open_round("p")?.unwrap();
                round.state = RoundState::Settled;
                c.save_round(&round)
            })
            .unwrap();
        assert_eq!(news.releveled, ["p"], "over, it holds nothing");
        assert!(store.open_round("p").unwrap().is_none());
        let (next, opened, _) = join("user", Level::Allow);
        assert!(opened && next.n == 2 && next.level == Level::Allow, "the next starts from the rules again");
        assert_eq!(store.rounds_over("p", 5).unwrap().iter().map(|r| r.n).collect::<Vec<_>>(), [1]);
        assert_eq!(store.open_rounds().unwrap().len(), 1);
    }

    #[test]
    fn a_question_shows_where_it_stands_on_its_message_and_capsules_in_the_same_write() {
        let store = temp_store();
        let (page, chat) = (Lane::main("p"), Lane::main("b"));
        let ((entry, link), News { shown, .. }) = store
            .change_rounds(|c| {
                let entry = c.add(&page, EntryKind::Agent, 1, &json!({"text": "look", "author": "a"}))?;
                let link = c.add(&chat, EntryKind::Notice, 1, &json!({"conversation": {"id": "p"}}))?;
                c.save(&asked("q", "p", 1, &entry, vec![link.clone()]))?;
                Ok((entry, link))
            })
            .unwrap();
        assert_eq!(shown.iter().filter(|s| s.added).count(), 2);
        let status = |id: &str, at: &str| store.entry(id).unwrap().data.pointer(at).cloned();
        assert_eq!(status(&entry, "/request/status"), Some(json!("queued")));
        assert_eq!(status(&link, "/conversation/status"), Some(json!("queued")));
        assert_eq!(status(&link, "/conversationAnchor"), Some(json!(entry)));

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
        assert_eq!(status(&entry, "/request/status"), Some(json!("cancelled")));
        assert_eq!(status(&entry, "/request/detail"), Some(json!("Stopped.")));
        assert_eq!(status(&link, "/conversation/status"), Some(json!("cancelled")));
        assert_eq!(store.open_questions().unwrap().len(), 1, "open until whoever asked heard it");
        let ((), quiet) = end(|q| q.heard = true);
        assert!(quiet.shown.is_empty(), "nothing the clients see changed");
        assert!(store.open_questions().unwrap().is_empty());
        assert_eq!(store.questions_of("p", 1).unwrap().len(), 1, "and kept for the record");
    }

    #[test]
    fn a_step_that_fails_leaves_nothing_behind() {
        let store = temp_store();
        let page = Lane::main("p");
        let failed = store.change_rounds(|c| {
            let (round, _) = c.join("p", "a", Level::Allow, 0)?;
            let entry = c.add(&page, EntryKind::Agent, 1, &json!({"text": "look"}))?;
            c.save(&asked("q", "p", round.n, &entry, vec![]))?;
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
        store.change_rounds(|c| c.save(&asked("good", "p", 1, "e", vec![]))).unwrap();
        let broken = "INSERT INTO questions(id, page, round, asked_at, open, data) VALUES('bad', 'p', 1, 0, 1, '{}')";
        store.db.locked().execute(broken, []).unwrap();
        let ids: Vec<String> = store.open_questions().unwrap().into_iter().map(|q| q.id).collect();
        assert_eq!(ids, ["good"]);
    }
}
