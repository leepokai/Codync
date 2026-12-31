//! What a round leaves behind, where it shows (docs/features/conversations/records.md): the divider on its page
//! ([`Change::show`]), and in each home that took part one capsule ([`Record`]), which work handed out has too. A
//! record also holds what its home hasn't read of it: what its fork handed on, or the outcome as it came. All of it
//! changes in the step that changes the round.

use super::{Change, Question, Reason, Reported, Round, RoundState, State};
use crate::LockExt;
use crate::access::{Level, stricter};
use crate::store::entries::{ENTRY_COLS, row_entry};
use crate::store::{EntryKind, Lane, Store, next_rev};
use anyhow::Result;
use codync_network::Access;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// `records_unread`: what a home has to read is looked for at each of its turns.
pub(in crate::store) const TABLES: &str = "
    CREATE TABLE IF NOT EXISTS records(
        home TEXT NOT NULL, id TEXT NOT NULL, page TEXT NOT NULL, unread INTEGER NOT NULL, reading INTEGER NOT NULL,
        data TEXT NOT NULL,
        PRIMARY KEY(home, id)) WITHOUT ROWID;
    CREATE INDEX IF NOT EXISTS records_id ON records(id);
    CREATE INDEX IF NOT EXISTS records_page ON records(page);
    CREATE INDEX IF NOT EXISTS records_unread ON records(home) WHERE unread = 1;";

/// How many earlier rounds' records a fork reads as it enters one.
pub const CARRIED: i64 = 5;

/// One talk, or one piece of handed-out work, as a home has it: a bot's chat or a thread.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Record {
    pub home: String,
    /// Which talk or work it is ([`of_round`], [`of_work`]).
    pub id: String,
    /// The page it leads to; empty when there is none.
    pub page: String,
    /// Its capsule's entry in the home's chat or thread.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capsule: Option<String>,
    /// What the home hasn't read to the end of a turn, oldest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub news: Vec<News>,
    /// The newest outcome that came as it was, for the capsule to show once its page is gone: no round has it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub came: Option<String>,
}

impl Record {
    pub fn new(home: &str, id: &str) -> Self {
        Self {
            home: home.to_owned(),
            id: id.to_owned(),
            page: String::new(),
            capsule: None,
            news: Vec::new(),
            came: None,
        }
    }
}

/// Something a home is to read, once.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct News {
    pub id: String,
    pub how: How,
    /// Whose talk it is of, as the home names them, or the task's title.
    pub from: String,
    /// What `search_history` reads its page by.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub topic: Option<String>,
    pub text: String,
    /// What the home reads it at.
    pub level: Access,
    /// It is of the bot's own work, whose report the user waits for.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub work: bool,
    /// How far into its chain it is (`limit::hops`).
    #[serde(default)]
    pub hops: u8,
    /// It answers what the home, a thread, asked in a turn of its own: what holds the turn that reads it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answers: Option<Holds>,
    /// A turn of the home has it, and hasn't ended.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reading: bool,
    /// The user stopped the home before it was read: it begins no turn there, and goes with the next one.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub stopped: bool,
}

impl News {
    /// `text` from `from`, at `level`, which nobody has read.
    pub fn new(how: How, from: &str, text: String, level: Access) -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            how,
            from: from.to_owned(),
            at: None,
            topic: None,
            text,
            level,
            work: false,
            hops: 0,
            answers: None,
            reading: false,
            stopped: false,
        }
    }

    /// Whether it wakes its home.
    pub const fn wakes(&self) -> bool {
        self.how.wakes() && !self.stopped
    }
}

/// What holds the turn of a thread that reads the answer to its own question, as a message of whoever answered would.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Holds {
    /// What the turn carries on.
    pub level: Access,
    /// This computer's own row holds it too, as that is when the turn begins.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub own_row: bool,
}

/// How something comes home.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum How {
    /// Its fork handed it on: with the home's next turn of any kind.
    Quiet,
    /// Its fork handed it on, to be read at once.
    Now,
    /// Its fork handed on nothing: the outcome as it came, at once.
    Original,
    /// Its fork couldn't read it: the outcome as it came, at once.
    Failed,
}

impl How {
    /// Whether it is to be read at once.
    pub const fn wakes(self) -> bool {
        !matches!(self, Self::Quiet)
    }

    /// Whether these are the words its fork wrote.
    pub const fn by_fork(self) -> bool {
        matches!(self, Self::Quiet | Self::Now)
    }
}

/// The record of round `n` of `page`.
pub fn of_round(page: &str, n: i64) -> String {
    format!("{page}#{n}")
}

/// The page and number of the round that record `id` is of ([`of_round`]); none for work.
fn round_of(id: &str) -> Option<(&str, i64)> {
    let (page, n) = id.rsplit_once('#')?;
    Some((page, n.parse().ok()?))
}

/// The record of task `task`.
pub fn of_work(task: &str) -> String {
    format!("task:{task}")
}

/// Where the work a record is of stands, beside a question's states.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Work {
    Waiting,
    Done,
    Failed,
    Stopped,
}

impl Work {
    const fn word(self) -> &'static str {
        match self {
            Self::Waiting => "waiting",
            Self::Done => "done",
            Self::Failed => "failed",
            Self::Stopped => "stopped",
        }
    }
}

impl State {
    /// The one set of states, in the tools and on every client.
    pub const fn word(self) -> &'static str {
        match self {
            Self::Waiting => "waiting",
            Self::Answered => "answered",
            Self::Passed => "passed",
            Self::Failed => "failed",
        }
    }
}

impl Question {
    /// Where it stands, as the clients say it: one that the user stopped didn't fail.
    pub(super) fn word(&self) -> &'static str {
        match (self.state, self.reason) {
            (State::Failed, Some(Reason::Stopped)) => Work::Stopped.word(),
            (state, _) => state.word(),
        }
    }
}

/// Where a round of `asked` stands: as the newest question of whoever opened it does, and `waiting` while any of
/// theirs waits; for one that a report opened, as that work ended. None where nobody asked anything.
pub fn stands(round: &Round, asked: &[Question]) -> Option<&'static str> {
    if let Some(Reported { failed, .. }) = &round.work {
        return Some(if *failed { Work::Failed } else { Work::Done }.word());
    }
    let theirs = asked.iter().any(|q| q.asker == round.opener);
    let of: Vec<&Question> = asked.iter().filter(|q| !theirs || q.asker == round.opener).collect();
    let state = if of.iter().any(|q| q.waits()) { State::Waiting } else { of.last()?.state };
    Some(if state == State::Waiting { state.word() } else { of.last()?.word() })
}

/// How what each side was last asked in a round of `asked` stands, by whom it was asked of.
fn stands_each(asked: &[Question]) -> Value {
    asked.iter().map(|q| (q.recipient.clone(), Value::from(q.word()))).collect::<serde_json::Map<_, _>>().into()
}

/// One of several sides of a capsule, `to`, goes by `name` now. Whether that changed it.
fn rename_one(to: &mut Value, side: &str, name: &str) -> bool {
    let all = to.get_mut("with").and_then(Value::as_array_mut);
    let Some(one) = all.and_then(|all| all.iter_mut().find(|one| one["id"] == side && one["name"] != name)) else {
        return false;
    };
    one["name"] = name.into();
    let names: Vec<&str> = to["with"].as_array().into_iter().flatten().filter_map(|one| one["name"].as_str()).collect();
    // interface-text-ok: the names of those who talk there
    to["name"] = names.join(", ").into();
    true
}

fn rows(c: &Connection, sql: &str, with: impl rusqlite::Params) -> Result<Vec<Record>> {
    Ok(super::all(c, sql, with)?)
}

impl Store {
    /// The records of `home` with something it hasn't read.
    pub fn unread_records(&self, home: &str) -> Result<Vec<Record>> {
        rows(&self.db.locked(), UNREAD, [home])
    }

    /// The homes that have something to read.
    pub fn homes_with_news(&self) -> Result<Vec<String>> {
        let c = self.db.locked();
        let mut st = c.prepare("SELECT DISTINCT home FROM records WHERE unread = 1")?;
        Ok(st.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)
    }

    /// The homes a turn of which had something to read and hasn't ended.
    pub fn homes_reading(&self) -> Result<Vec<String>> {
        let c = self.db.locked();
        let mut st = c.prepare("SELECT DISTINCT home FROM records WHERE reading = 1")?;
        Ok(st.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)
    }

    /// `home`'s record `id`.
    pub fn record(&self, home: &str, id: &str) -> Result<Option<Record>> {
        record(&self.db.locked(), home, id)
    }
}

const READING: &str = "SELECT data FROM records WHERE home = ?1 AND reading = 1";

/// In the order their capsules came, which is that of their news.
const UNREAD: &str = "SELECT data FROM records WHERE home = ?1 AND unread = 1
    ORDER BY (SELECT seq FROM entries WHERE id = json_extract(records.data, '$.capsule')), id";

fn record(c: &Connection, home: &str, id: &str) -> Result<Option<Record>> {
    Ok(rows(c, "SELECT data FROM records WHERE home = ?1 AND id = ?2", [home, id])?.pop())
}

impl Change<'_> {
    pub fn record(&self, home: &str, id: &str) -> Result<Option<Record>> {
        record(self.tx, home, id)
    }

    /// Every home's record `id`.
    fn records(&self, id: &str) -> Result<Vec<Record>> {
        rows(self.tx, "SELECT data FROM records WHERE id = ?1", [id])
    }

    pub fn save_record(&self, record: &Record) -> Result<()> {
        let (reading, unread): (Vec<&News>, Vec<&News>) = record.news.iter().partition(|news| news.reading);
        self.tx.execute(
            "INSERT INTO records(home, id, page, unread, reading, data) VALUES(?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(home, id) DO UPDATE SET page = ?3, unread = ?4, reading = ?5, data = ?6",
            params![
                record.home,
                record.id,
                record.page,
                !unread.is_empty(),
                !reading.is_empty(),
                serde_json::to_string(record)?
            ],
        )?;
        Ok(())
    }

    /// `home`'s capsule of record `id` on `page`, which `to` (`data.conversation`: `id`, `name`, a thread's `app` or
    /// `work`) says who it is with: put on `turn` when it has none, else it stays where it is and leads there, to where
    /// that page has it.
    pub fn capsule(&mut self, home: &str, id: &str, page: &str, turn: i64, to: &Value) -> Result<()> {
        let mut record = self.record(home, id)?.unwrap_or_else(|| Record::new(home, id));
        page.clone_into(&mut record.page);
        if let Some(entry) = &record.capsule {
            let opens_at = json!({"conversationAnchor": self.opens_at(&record)?});
            self.edit(entry, |data| put(&mut data["conversation"], to) | put(data, &opens_at))?;
        } else {
            record.capsule = Some(self.add_capsule(&record, turn, to.clone(), false)?);
        }
        self.save_record(&record)
    }

    fn add_capsule(&mut self, record: &Record, turn: i64, mut to: Value, brought: bool) -> Result<String> {
        // The user reads a group themselves: what a home has of it is no news to them.
        let brought = brought && to["group"] != true;
        if brought {
            to["brought"] = true.into();
        }
        let data = json!({
            "text": line(&to), "style": "info", "conversation": to, "conversationAnchor": self.opens_at(record)?,
        });
        let id = self.add(&Lane::main(&record.home), EntryKind::Notice, turn, &data)?;
        if brought {
            self.is_news(&id)?;
        }
        Ok(id)
    }

    /// The entry of its page that a capsule of `record` opens it at: the divider of its round, or of the newest one for
    /// work, whose report opened that.
    fn opens_at(&self, record: &Record) -> Result<Option<String>> {
        let round = match round_of(&record.id) {
            Some((page, n)) => super::round(self.tx, page, n)?,
            None => self.newest_round(&record.page)?.filter(|round| round.work.is_some()),
        };
        Ok(round.and_then(|round| round.divider))
    }

    /// What entry `id` says is new now, whatever changes on it later (`entries::CONTENT_REV`).
    fn is_news(&mut self, id: &str) -> Result<()> {
        let rev = next_rev(self.tx)?;
        self.tx.execute(
            "UPDATE entries SET rev = ?2, data = json_set(data, '$.contentRev', ?2) WHERE id = ?1",
            params![id, rev],
        )?;
        let sql = format!("SELECT {ENTRY_COLS} FROM entries WHERE id = ?1");
        let entry = self.tx.query_row(&sql, [id], row_entry).optional()?;
        if let (Some(entry), Some(shown)) = (entry, self.news.shown.iter_mut().rfind(|s| s.entry.id == id)) {
            shown.entry = entry;
        }
        Ok(())
    }

    /// `news` comes to `home` in its record `id` on `page`: it waits to be read, and the capsule moves to the newest
    /// spot, as the one of that talk there still is.
    pub fn bring(&mut self, home: &str, id: &str, page: &str, to: &Value, news: News) -> Result<()> {
        let mut record = self.record(home, id)?.unwrap_or_else(|| Record::new(home, id));
        page.clone_into(&mut record.page);
        if !news.how.by_fork() {
            record.came = Some(news.text.clone());
        }
        record.news.push(news);
        self.move_capsule(&mut record, to.clone())?;
        self.save_record(&record)?;
        self.show_record(id)
    }

    /// [`Self::show`], for the round that record `id` is of. A task shows as it changes.
    fn show_record(&mut self, id: &str) -> Result<()> {
        match round_of(id) {
            Some((page, n)) => self.show(page, n),
            None => Ok(()),
        }
    }

    /// What `home` was handed as `text` in a record of `page` is to be read at once, where it wasn't yet.
    pub fn sooner(&mut self, home: &str, page: &str, text: &str) -> Result<()> {
        for mut record in rows(self.tx, "SELECT data FROM records WHERE home = ?1 AND page = ?2", [home, page])? {
            let mut waits =
                record.news.iter_mut().filter(|news| news.how == How::Quiet && news.text == text).peekable();
            if waits.peek().is_some() {
                waits.for_each(|news| news.how = How::Now);
                self.save_record(&record)?;
            }
        }
        Ok(())
    }

    /// The user stopped `home`: what waits to be read there wakes it no more, nor does what the stopped turn has, which
    /// a host that stops before that is over leaves unread.
    pub fn stop_home(&mut self, home: &str) -> Result<()> {
        let sql = "SELECT data FROM records WHERE home = ?1 AND (unread = 1 OR reading = 1)";
        for mut record in rows(self.tx, sql, [home])? {
            for news in record.news.iter_mut().filter(|news| news.wakes()) {
                news.stopped = true;
            }
            self.save_record(&record)?;
        }
        Ok(())
    }

    /// The capsule of `record` goes to the newest spot of its home, as it stands and with what `to` has of it.
    fn move_capsule(&mut self, record: &mut Record, mut to: Value) -> Result<()> {
        if let Some(entry) = record.capsule.take() {
            let mut was = Value::Null;
            self.edit(&entry, |data| {
                was = data["conversation"].clone();
                give_way(data)
            })?;
            for (key, value) in was.as_object().into_iter().flatten() {
                if to.get(key).is_none_or(Value::is_null) {
                    to[key] = value.clone();
                }
            }
        }
        if let Some(strictest) = record.news.iter().map(|news| news.level).reduce(stricter) {
            hold(&mut to, strictest);
        }
        let turn = self.max_turn(&record.home)? + 1;
        record.capsule = Some(self.add_capsule(record, turn, to, true)?);
        Ok(())
    }

    /// Entry `posted` of a thread, which it reads as words, is the capsule of its record `id` from now on, in place of
    /// the one it had. The thread has the news in `heard` with it.
    pub fn posted(&mut self, home: &str, id: &str, page: &str, posted: &str, heard: &[String]) -> Result<()> {
        let mut record = self.record(home, id)?.unwrap_or_else(|| Record::new(home, id));
        page.clone_into(&mut record.page);
        if let Some(before) = record.capsule.replace(posted.to_owned()).filter(|before| before != posted) {
            self.edit(&before, give_way)?;
        }
        record.news.retain(|news| !heard.contains(&news.id));
        let opens_at = self.opens_at(&record)?;
        self.edit(posted, |data| {
            data["conversationAnchor"] = opens_at.into();
            true
        })?;
        self.save_record(&record)?;
        self.show_record(id)
    }

    /// A turn of `home` has the news `ids`.
    pub fn reading(&mut self, home: &str, ids: &[String]) -> Result<()> {
        for mut record in rows(self.tx, UNREAD, [home])? {
            for news in record.news.iter_mut().filter(|news| ids.contains(&news.id)) {
                news.reading = true;
            }
            self.save_record(&record)?;
        }
        Ok(())
    }

    /// The turn of `home` that read is over: it has the news (`read`), or a later turn reads it. Answers what it was.
    pub fn read_over(&mut self, home: &str, read: bool) -> Result<Vec<News>> {
        let mut had = Vec::new();
        for mut record in rows(self.tx, READING, [home])? {
            for news in record.news.iter_mut().filter(|news| news.reading) {
                news.reading = false;
                had.push(news.clone());
            }
            if read {
                record.news.retain(|news| !had.iter().any(|h| h.id == news.id));
            }
            self.save_record(&record)?;
        }
        Ok(had)
    }

    /// `home` is gone: its records go with it. Answers what it hadn't read.
    pub fn forget_home(&mut self, home: &str) -> Result<Vec<News>> {
        let records = rows(self.tx, "SELECT data FROM records WHERE home = ?1", [home])?;
        self.tx.execute("DELETE FROM records WHERE home = ?1", [home])?;
        Ok(records.into_iter().flat_map(|record| record.news).collect())
    }

    /// The divider of `page`'s round `n`, which opens now: its record ([`Self::show`]), and the topics and states of the
    /// records its forks read as they enter it.
    pub(in crate::store) fn divider(&mut self, page: &str, n: i64) -> Result<String> {
        let sql = "SELECT data FROM rounds WHERE page = ?1 AND state <> 'open' ORDER BY n DESC LIMIT ?2";
        let mut before: Vec<Round> = super::all(self.tx, sql, params![page, CARRIED])?;
        before.reverse();
        let mut carries = Vec::new();
        for round in &before {
            let state = stands(round, &super::questions_of(self.tx, page, round.n)?);
            carries.push(json!({"n": round.n, "topic": title(round), "state": state}));
        }
        let turn = self.max_turn(page)? + 1;
        let mut data = json!({"text": "", "style": "round", "round": {"n": n, "carries": carries}});
        // In a group each message of the user's opens one: it shows once it has something to say.
        let sql = "SELECT json_extract(config, '$.conversation') IS NULL FROM bots WHERE id = ?1";
        if self.tx.query_row(sql, [page], |r| r.get(0)).optional()?.unwrap_or(false) {
            (data["round"]["quiet"], data["removed"]) = (true.into(), true.into());
        }
        self.add(&Lane::main(page), EntryKind::Notice, turn, &data)
    }

    /// The divider and the capsules of round `n` of `page` say where it stands now.
    pub(super) fn show(&mut self, page: &str, n: i64) -> Result<()> {
        let Some(round) = super::round(self.tx, page, n)? else { return Ok(()) };
        let asked = super::questions_of(self.tx, page, n)?;
        let state = stands(&round, &asked);
        let level = Level::of(round.level()).word();
        // What isn't known yet stays unsaid, so what a capsule was made with stands.
        let mut shows = json!({"level": level, "states": stands_each(&asked)});
        if let Some(topic) = &round.topic {
            shows["topic"] = topic.as_str().into();
        }
        if let Some(state) = state {
            shows["state"] = state.into();
        }
        let id = of_round(page, n);
        self.show_on(&id, &shows)?;
        let Some(divider) = &round.divider else { return Ok(()) };
        // As strict as the strictest of its capsules, so the two never say different things.
        let mut shows = json!({
            "state": state, "level": level, "open": round.state == RoundState::Open, "work": round.work.is_some(),
        });
        if let Some(topic) = title(&round) {
            shows["topic"] = topic.into();
        }
        for capsule in self.records(&id)?.into_iter().filter_map(|record| record.capsule) {
            let sql = "SELECT json_extract(data, '$.conversation.level') FROM entries WHERE id = ?1";
            let held: Option<String> = self.tx.query_row(sql, [capsule], |r| r.get(0)).optional()?.flatten();
            if let Some(held) = held.as_deref().and_then(Level::parse) {
                hold(&mut shows, held.access());
            }
        }
        self.edit(divider, |data| {
            let mut changed = put(&mut data["round"], &shows);
            if data["round"]["quiet"] == true && data["removed"] == true && !data["round"]["topic"].is_null() {
                data.as_object_mut().map(|data| data.remove("removed"));
                changed = true;
            }
            changed
        })
    }

    /// The round of record `id` had no topic, and what was handed on after it names one: its capsules and its divider
    /// show it. What later rounds read of it stays as it was, since those words may be held to more than it is.
    pub fn name(&mut self, id: &str, topic: &str) -> Result<()> {
        let Some((page, n)) = round_of(id) else { return Ok(()) };
        let Some(round) = super::round(self.tx, page, n)?.filter(|round| title(round).is_none()) else { return Ok(()) };
        let shows = json!({"topic": topic});
        self.show_on(id, &shows)?;
        let Some(divider) = &round.divider else { return Ok(()) };
        self.edit(divider, |data| put(&mut data["round"], &shows))
    }

    /// The capsules of task `task` say how its work stands, and its `title`.
    pub fn show_work(&mut self, task: &str, title: &str, work: Work) -> Result<()> {
        self.show_on(&of_work(task), &json!({"state": work.word(), "title": title}))
    }

    /// Task `task` goes by `title` now: its capsules, what a home is still to read of it, and the rounds its reports
    /// opened or were read in, with their dividers.
    pub fn rename_work(&mut self, task: &str, title: &str) -> Result<()> {
        let id = of_work(task);
        self.show_on(&id, &json!({"title": title}))?;
        for mut record in self.records(&id)? {
            record.news.iter_mut().filter(|news| news.work).for_each(|news| title.clone_into(&mut news.from));
            self.save_record(&record)?;
        }
        // The ones that name it anywhere: no index has it, and a rename is rare.
        let sql = "SELECT data FROM rounds WHERE instr(data, ?1) > 0";
        let rounds: Vec<Round> = super::all(self.tx, sql, [json!(task).to_string()])?;
        for mut round in rounds {
            let sides = round.sides.values_mut().flat_map(|side| {
                side.reported.iter_mut().chain(side.owed.iter_mut().filter_map(|owed| owed.report.as_mut()))
            });
            let named = round.work.iter_mut().chain(sides).filter(|report| report.task == task);
            named.for_each(|report| title.clone_into(&mut report.title));
            self.save_round(&round)?;
        }
        Ok(())
    }

    /// The other side of `page` goes by `name` to `home` now, of `several` there the one with that id: its capsules there,
    /// and what it is still to read.
    pub fn rename_side(&mut self, home: &str, page: &str, several: Option<&str>, name: &str) -> Result<()> {
        for mut record in rows(self.tx, "SELECT data FROM records WHERE home = ?1 AND page = ?2", [home, page])? {
            if let Some(capsule) = &record.capsule {
                self.edit(capsule, |data| {
                    let to = &mut data["conversation"];
                    let changed = match several {
                        Some(side) => rename_one(to, side, name),
                        None => put(to, &json!({"name": name})),
                    };
                    if changed && data["from"] != "host" {
                        data["text"] = line(&data["conversation"]).into();
                    }
                    changed
                })?;
            }
            if several.is_none() {
                record.news.iter_mut().for_each(|news| name.clone_into(&mut news.from));
            }
            self.save_record(&record)?;
        }
        Ok(())
    }

    fn show_on(&mut self, id: &str, shows: &Value) -> Result<()> {
        for entry in self.records(id)?.into_iter().filter_map(|record| record.capsule) {
            self.edit(&entry, |data| {
                let to = &mut data["conversation"];
                // A capsule with somebody else than its thread goes by their name.
                let mut shows = shows.clone();
                let states = shows.as_object_mut().and_then(|shows| shows.remove("states")).unwrap_or_default();
                let each = to.get_mut("with").and_then(Value::as_array_mut).into_iter().flatten();
                let mut changed = false;
                for one in each {
                    let state = one["id"].as_str().map(|id| &states[id]).filter(|state| state.is_string());
                    if let Some(state) = state.filter(|state| **state != one["state"]) {
                        one["state"] = state.clone();
                        changed = true;
                    }
                }
                if let Some(title) = shows.as_object_mut().and_then(|shows| shows.remove("title"))
                    && to["work"] == true
                {
                    shows["name"] = title;
                }
                // What its home was brought may be held to more than the round.
                if let (Some(held), Some(_)) = (level(to), level(&shows)) {
                    hold(&mut shows, held);
                }
                changed |= put(to, &shows);
                // Words a thread was given stay as it read them.
                if changed && data["from"] != "host" {
                    data["text"] = line(&data["conversation"]).into();
                }
                changed
            })?;
        }
        Ok(())
    }

    /// The page is deleted: a capsule that led there shows by itself what its home was handed there.
    pub(super) fn leads_nowhere(&mut self, page: &str) -> Result<()> {
        for mut record in rows(self.tx, "SELECT data FROM records WHERE page = ?1", [page])? {
            // What came of work is in the rounds its reports opened.
            let of = round_of(&record.id).map(|(_, n)| n);
            let sql = "SELECT data FROM rounds WHERE page = ?1 ORDER BY n";
            let rounds: Vec<Round> = super::all(self.tx, sql, [page])?;
            let handed = rounds.into_iter().filter(|round| of.is_none_or(|n| round.n == n)).flat_map(|r| r.conclusions);
            let handed = handed.filter(|c| c.by == record.home).map(|c| c.text);
            let words: Vec<String> = handed.chain(record.came.take()).collect();
            record.page.clear();
            self.save_record(&record)?;
            let Some(entry) = &record.capsule else { continue };
            self.edit(entry, |data| {
                data["conversation"]["id"] = Value::Null;
                if !words.is_empty() {
                    data["conversation"]["words"] = words.join("\n\n").into();
                }
                data["conversationAnchor"] = Value::Null;
                true
            })?;
        }
        Ok(())
    }
}

/// What a round's divider names it by: the work whose report opened it, else its topic.
fn title(round: &Round) -> Option<&str> {
    round.work.as_ref().map(|work| work.title.as_str()).or(round.topic.as_deref())
}

/// Puts each of `fields` in `to`; whether that changed any.
fn put(to: &mut Value, fields: &Value) -> bool {
    let mut changed = false;
    for (key, value) in fields.as_object().into_iter().flatten() {
        if to.get(key).unwrap_or(&Value::Null) != value {
            to[key] = value.clone();
            changed = true;
        }
    }
    changed
}

/// The level `shows` is at, once it says one.
fn level(shows: &Value) -> Option<Access> {
    Level::parse(shows["level"].as_str()?).map(Level::access)
}

/// `shows` is held to `by` too.
fn hold(shows: &mut Value, by: Access) {
    let held = level(shows).map_or(by, |level| stricter(level, by));
    shows["level"] = Level::of(held).word().into();
}

/// A capsule in one line, for a bot's row in the list and an app that draws none: who, the topic and the state.
fn line(to: &Value) -> String {
    let part = |key: &str| to[key].as_str().filter(|part| !part.is_empty());
    let parts = [part("name"), part("topic")];
    parts.into_iter().flatten().collect::<Vec<_>>().join(" · ")
}

/// A capsule that a newer one replaces isn't shown any more. Words a thread reads stay said: its queue, its history and
/// the sessions after it still have them.
fn give_way(data: &mut Value) -> bool {
    data["removed"] = true.into();
    if data["relay"] == true {
        data["replaced"] = true.into();
    }
    true
}

impl Change<'_> {
    /// Consume a pending result in the transaction which adds its record.
    /// A deleted run or one being retried no longer has a result to send.
    pub fn take_workflow_result(&self, run: &str, home: &str) -> Result<bool> {
        Ok(self.tx.execute(
            "DELETE FROM workflow_returns WHERE run_id=?1 AND home=?2
            AND EXISTS(SELECT 1 FROM workflow_runs WHERE id=?1 AND status IN ('done','failed','stopped'))",
            [run, home],
        )? == 1)
    }

    /// Stopping a task must not leave the next task on its thread waiting for this run.
    pub fn detach_workflows(&self, thread: &str) -> Result<()> {
        self.tx.execute("DELETE FROM workflow_returns WHERE home=?1", [thread])?;
        Ok(())
    }
}
