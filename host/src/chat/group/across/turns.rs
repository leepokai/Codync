//! The turns another computer's group gives a bot here. Each is a question on a page of that bot and the group
//! (`chat::team::conversation`), as one from an agent on another computer is, so what it hands out, asks on and puts to
//! the user goes as it does there, also over a restart. The owner names each turn, so asking for one again starts
//! nothing twice, and then asks how it stands ([`wait`]).

use super::files::{self, Which};
use super::prompt::Wanted;
use super::{About, Caller, allowed, done, joining, read, rule, side_id};
use crate::LockExt;
use crate::access::stricter;
use crate::analytics;
use crate::chat::group::chats;
use crate::chat::rounds::{self, Ask, Progress};
use crate::chat::team::conversation::{self, Side};
use crate::chat::team::{limit, runs};
use crate::hub::{BotStatus, Hub};
use crate::store::rounds::{Back, Lead, Levels, Question, Reason, State, Via};
use crate::store::{BotConfig, GroupOwner};
use anyhow::{Result, anyhow, bail, ensure};
use codync_network::Access;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The most turns a group gets here in [`WINDOW`]: nothing here says how often its owner asks.
const MAX_TURNS: usize = 60;
const WINDOW: Duration = Duration::from_hours(1);
/// How long [`wait`] waits for news before it says how things stand anyway: under the 30 s a call has.
const LONGEST: Duration = Duration::from_secs(20);
/// How often it looks meanwhile. A turn's activity changes with every event of its agent; this is often enough to read.
const LOOKS: Duration = Duration::from_millis(500);
/// The longest id of a turn, which its owner makes.
const MAX_ID: usize = 64;

/// How long an owner may be away and still ask how a turn ended: it does for 2 minutes. After that this computer tells it.
const ASKS_FOR: i64 = 3 * 60 * 1000;

/// The turns the groups of other computers have here.
#[derive(Default)]
pub struct Turns {
    /// When each group had its last ones, by its row.
    last: Mutex<HashMap<String, VecDeque<Instant>>>,
    /// Those whose owner was told how they ended.
    told: Mutex<HashSet<String>>,
    /// Those whose files are on their way here, before they begin.
    pub(super) fetching: Mutex<HashSet<String>>,
}

impl Turns {
    /// Counts a turn of group `row` at `now`, unless it had as many as it may.
    fn takes(&self, row: &str, now: Instant) -> bool {
        let mut all = self.last.locked();
        all.retain(|_, turns| turns.back().is_some_and(|last| now.duration_since(*last) < WINDOW));
        let turns = all.entry(row.to_owned()).or_default();
        while turns.front().is_some_and(|first| now.duration_since(*first) >= WINDOW) {
            turns.pop_front();
        }
        let takes = turns.len() < MAX_TURNS;
        if takes {
            turns.push_back(now);
        }
        takes
    }
}

/// What became of a turn asked for here, as analytics counts it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Served {
    Taken,
    Limited,
    Refused,
    /// One that was taken began without a file of the group's: it couldn't be fetched.
    Incomplete,
}

impl Served {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Taken => "taken",
            Self::Limited => "limited",
            Self::Refused => "refused",
            Self::Incomplete => "incomplete",
        }
    }
}

#[derive(Deserialize)]
struct Asked {
    #[serde(flatten)]
    about: About,
    id: String,
    /// The level the owner's round is held to.
    level: Access,
    /// How many handoffs led to it.
    #[serde(default)]
    hops: u8,
    /// Where in the group what it answers is.
    #[serde(default)]
    at: i64,
    #[serde(flatten)]
    wanted: Wanted,
}

/// A turn that was asked for before.
#[derive(Deserialize)]
struct Named {
    #[serde(flatten)]
    about: About,
    id: String,
    /// What the last answer said, for [`wait`]: it waits until something is different.
    #[serde(default)]
    seen: Value,
}

/// Gives the bot its turn: `{taken}`, or `{limited}` where the group had its turns for now.
pub fn turn(hub: &Arc<Hub>, caller: &Caller, args: &Value) -> Result<Value> {
    let served = take(hub, caller, args);
    let outcome = served.as_ref().copied().unwrap_or(Served::Refused);
    analytics::group_remote_turn_served(hub, outcome);
    Ok(match served? {
        Served::Limited => json!({"limited": true}),
        _ => json!({"taken": true}),
    })
}

fn take(hub: &Arc<Hub>, caller: &Caller, args: &Value) -> Result<Served> {
    let Asked { about, id, level, hops, at, wanted } = read(args)?;
    let (row, bot) = allowed(hub, caller, &about)?;
    ensure!((1..=MAX_ID).contains(&id.len()) && wanted.asks_something(), "a turn has an id and something to answer");
    if let Some(question) = hub.store.question(&id)? {
        ensure!(is_of(&question, &row.id, &bot.id), "that turn's id is taken");
        return Ok(Served::Taken);
    }
    if hub.group_turns.fetching.locked().contains(&id) {
        return Ok(Served::Taken);
    }
    let turn = Turn { caller: caller.clone(), about, id, level, hops, at, wanted };
    let place = turn.place(hub)?;
    limit::rounds(hub, &bot, hops).map_err(|why| anyhow!(why))?;
    runs(hub, &bot)?;
    if !hub.group_turns.takes(&row.id, Instant::now()) {
        return Ok(Served::Limited);
    }
    let missing = turn.wanted.missing(&place.root);
    if missing.is_empty() {
        turn.begins(hub, &place)?;
        return Ok(Served::Taken);
    }
    // Its owner waits for a turn, not for this call.
    hub.group_turns.fetching.locked().insert(turn.id.clone());
    let hub = hub.clone();
    tokio::spawn(async move {
        turn.fetches(&hub, &missing).await;
        turn.files_came(&hub);
        if allowed(&hub, &turn.caller, &turn.about).is_err() {
            // What came after it was out of the group.
            files::forget(&place.bot, &place.row.id);
        }
    });
    Ok(Served::Taken)
}

/// A turn this computer took, which begins once its files are here.
struct Turn {
    caller: Caller,
    about: About,
    id: String,
    /// What the owner's round is held to.
    level: Access,
    hops: u8,
    at: i64,
    wanted: Wanted,
}

/// Where a turn runs, as this computer has it now.
struct Place {
    row: BotConfig,
    bot: BotConfig,
    owner: GroupOwner,
    /// What the turn is held to, with the rules here.
    held: Access,
    /// Where the group's files are for the bot.
    root: PathBuf,
}

impl Turn {
    /// Refused where the bot isn't in the group, or the rules here don't let its owner write to it.
    fn place(&self, hub: &Hub) -> Result<Place> {
        let (row, bot) = allowed(hub, &self.caller, &self.about)?;
        // What the network calls that computer now, by which the rules name it.
        let owner = self.caller.owner(&self.about.group);
        let held = stricter(self.level, joining::level(hub, &owner, &bot)?.ceiling());
        let root = files::for_bot(&bot, &row.id);
        Ok(Place { row, bot, owner, held, root })
    }

    /// Brings the files that are `missing` here, for as long as the bot may take the turn.
    async fn fetches(&self, hub: &Hub, missing: &[files::Named]) {
        let mut all = true;
        for file in missing {
            let Ok(Place { owner, root, .. }) = self.place(hub) else { return };
            let which = Which::Upload(&file.id);
            if let Err(error) = files::fetch(hub, (&owner).into(), &owner.group, file, which, &root).await {
                // The prompt says that it isn't here.
                tracing::warn!(error = format!("{error:#}"), "couldn't fetch a file of a group elsewhere");
                all = false;
            }
        }
        if !all {
            analytics::group_remote_turn_served(hub, Served::Incomplete);
        }
    }

    /// Its files are here: it begins, unless it was stopped or its bot is out of the group by now.
    fn files_came(&self, hub: &Hub) {
        // Held until it began: whoever asks for it finds it here or begun.
        let mut fetching = hub.group_turns.fetching.locked();
        if !fetching.remove(&self.id) {
            return;
        }
        match self.place(hub) {
            Ok(place) => {
                if let Err(error) = self.begins(hub, &place) {
                    // Its owner asks for it once more ([`Turned::Unknown`]) and hears why.
                    crate::analytics::errors::host_error!(hub, "couldn't begin a turn of a group elsewhere", error: &error);
                }
            }
            Err(error) => {
                tracing::info!(error = format!("{error:#}"), "a turn of a group elsewhere is no longer wanted");
            }
        }
    }

    fn begins(&self, hub: &Hub, place: &Place) -> Result<()> {
        let Self { id, level, hops, at, wanted, .. } = self;
        let Place { row, bot, owner, held, root } = place;
        // interface-text-ok: a name; a conversation shows its two parts (`peer`) in the app's words
        let name = format!("{} on {}", row.name, owner.computer);
        let (side, rule) = (side_id(&row.id), rule(owner));
        let group = Side::Peer { id: &side, name: &name, rule: &rule };
        let page = conversation::between(hub, bot, group)?;
        let ask = Ask {
            id,
            page: &page.id,
            from: group,
            to: Side::Bot(bot),
            name: &bot.name,
            // What is said in the group is the owner's to keep: the page only says that it is this bot's turn.
            text: &format!("@{}", bot.name),
            via: Via::ToBot,
            lead: Some(Lead::Words {
                prompt: wanted.prompt(&bot.name, &row.name, &side, &owner.computer, *held, root),
            }),
            back: Back::Group { row: row.id.clone(), after: *at },
            signed: None,
            place: None,
            serves: None,
            hops: *hops,
            levels: Levels::of_others(*level),
            waiter: None,
            letter: None,
            cap: None,
        };
        rounds::ask(hub, &ask)?;
        Ok(())
    }
}

/// Whether `question` is a turn of `bot` in the group whose row is `row`.
fn is_of(question: &Question, row: &str, bot: &str) -> bool {
    matches!(&question.back, Back::Group { row: of, .. } if of == row) && question.recipient == bot
}

/// Where a turn is that a call names.
enum Turned {
    /// Its files are on their way.
    Coming,
    Begun(Box<Question>),
    /// Nowhere: it couldn't begin, or this host started again before it did.
    Unknown,
}

/// The turn a call names, of the caller's group and the bot it names.
fn named(hub: &Hub, caller: &Caller, named: &Named) -> Result<Turned> {
    let (row, bot) = allowed(hub, caller, &named.about)?;
    // Before the question, which is there by the time this isn't.
    let fetching = hub.group_turns.fetching.locked().contains(&named.id);
    let question = hub.store.question(&named.id)?.filter(|question| is_of(question, &row.id, &bot.id));
    Ok(match question {
        Some(question) => Turned::Begun(Box::new(question)),
        None if fetching => Turned::Coming,
        None => Turned::Unknown,
    })
}

fn working(activity: &str, needs_you: bool) -> Value {
    json!({"state": "working", "activity": activity, "needsYou": needs_you})
}

/// How a turn stands, once that is different from what the owner has `seen`, or after a while. `{state: unknown}`, at
/// once, for one this computer has not: its owner asks for it again.
pub async fn wait(hub: &Arc<Hub>, caller: &Caller, args: &Value) -> Result<Value> {
    let asked: Named = read(args)?;
    let until = Instant::now() + LONGEST;
    loop {
        // Read again each time: the user may take the bot out meanwhile.
        let question = match named(hub, caller, &asked)? {
            Turned::Unknown => return Ok(json!({"state": "unknown"})),
            Turned::Coming => None,
            Turned::Begun(question) => Some(question),
        };
        let now = question.as_ref().map_or_else(|| Ok(working("", false)), |question| stands(hub, question))?;
        if now != asked.seen || Instant::now() >= until {
            if let Some(question) = question.filter(|_| now["state"] == "ended") {
                hub.group_turns.told.locked().insert(question.id);
            }
            return Ok(now);
        }
        tokio::time::sleep(LOOKS).await;
    }
}

/// `{state: working, activity, needsYou}`, `{state: underWay, text, level}`: only work it handed out is left, or
/// `{state: ended, how, text, level}`. `unsaid` beside a `text` is what of it the group doesn't have yet.
fn stands(hub: &Hub, question: &Question) -> Result<Value> {
    let mut now = match rounds::progress(hub, question)? {
        Progress::Turn => {
            let runtime = hub.runtime(&chats::id(&question.page, &question.recipient));
            let waits = runtime.status == BotStatus::NeedsYou;
            working(&runtime.activity, waits)
        }
        // The group has what it shared before it has its answer.
        _ if is_sharing(hub, question) => working("", false),
        Progress::UnderWay => {
            let said = question.under_way.as_ref().and_then(|so_far| so_far.said.as_deref());
            json!({"state": "underWay", "text": said, "level": question.level()})
        }
        Progress::Over => {
            let (how, text) = match question.state {
                State::Answered => ("answered", question.answer.as_deref()),
                State::Failed if question.reason == Some(Reason::Stopped) => ("stopped", question.why()),
                State::Failed => ("failed", question.why()),
                State::Passed | State::Waiting => ("passed", None),
            };
            json!({"state": "ended", "how": how, "text": text, "level": question.level()})
        }
    };
    if let Some(unsaid) = now["text"].as_str().map(|text| unsaid(hub, question, text)).transpose()?.flatten() {
        now["unsaid"] = unsaid.into();
    }
    Ok(now)
}

/// What is left of `text`, the words of `question`'s turn, without those of the files the bot shared in it, which are in
/// the group already ([`super::writing::shares`]). None: it has none of them.
fn unsaid(hub: &Hub, question: &Question, text: &str) -> Result<Option<String>> {
    let asked = hub.store.entry(&question.entry).map_or(0, |entry| entry.seq);
    let whole = format!("\n\n{text}\n\n");
    let shared = hub.store.shared_after(&question.page, &question.recipient, asked)?;
    let left = shared.iter().fold(whole.clone(), |left, words| left.replacen(&format!("\n\n{words}\n\n"), "\n\n", 1));
    Ok((left != whole).then(|| left.trim().to_owned()))
}

/// `question`, a turn of a group here, is over, at `now`: its owner hears it as a message of the bot's where it no longer
/// waits for it. That is so once it was told that only work is left, or didn't ask for a while.
pub fn ended(hub: &Hub, question: &Question, now: i64) {
    let Back::Group { row, .. } = &question.back else { return };
    let under_way = question.under_way.as_ref().is_some_and(|so_far| so_far.told);
    let asks = question.ended_at.is_none_or(|at| now - at < ASKS_FOR);
    if question.heard || question.waits() || asks && !under_way {
        return;
    }
    let told = hub.group_turns.told.locked().remove(&question.id);
    let text = match question.state {
        State::Answered => question.answer.as_deref(),
        State::Failed if question.reason != Some(Reason::Stopped) => question.why(),
        _ => None,
    };
    let left = text.and_then(|text| {
        unsaid(hub, question, text).unwrap_or_else(|error| {
            tracing::warn!(error = format!("{error:#}"), "couldn't read what a bot shared with a group elsewhere");
            None
        })
    });
    if let Some(text) = left.as_deref().or(text).filter(|text| !text.trim().is_empty() && (under_way || !told)) {
        // What it said before has the turn's own id.
        let id = if under_way { format!("{}:late", question.id) } else { question.id.clone() };
        let failed = question.state == State::Failed;
        super::writing::late(hub, row, &question.recipient, &id, text, question.level(), failed);
    }
    rounds::heard(hub, &question.id);
}

fn is_sharing(hub: &Hub, question: &Question) -> bool {
    matches!(&question.back, Back::Group { row, .. } if super::writing::is_sharing(hub, row, &question.recipient))
}

/// The user stopped the group: what the bot does for it ends, as a Stop on its page ends it.
pub fn stop(hub: &Hub, caller: &Caller, args: &Value) -> Result<Value> {
    let asked: Named = read(args)?;
    match named(hub, caller, &asked)? {
        Turned::Begun(question) => rounds::stop(hub, &question.page),
        Turned::Coming => drop(hub.group_turns.fetching.locked().remove(&asked.id)),
        Turned::Unknown => bail!("no such turn here"),
    }
    Ok(done())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_group_gets_sixty_turns_an_hour_and_each_group_its_own() {
        let turns = Turns::default();
        let start = Instant::now();
        assert!((0..MAX_TURNS).all(|_| turns.takes("a", start)));
        assert!(!turns.takes("a", start + WINDOW / 2), "one more within the hour");
        assert!(turns.takes("b", start + WINDOW / 2), "another group");
        assert!(turns.takes("a", start + WINDOW), "the first ones are over an hour ago");
    }
}
