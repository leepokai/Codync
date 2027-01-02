//! Step 22: the pages of two sides run in rounds (`store::rounds`, docs/features/conversations.md#rounds). A host before
//! kept a request on its message, whose turn it was in memory, and a page of its own for each level a pair was held to.
//! In one transaction, once that host stopped (`Store::take_over`):
//!
//! - every message of a page that was held as a whole keeps that level by itself, and a pair's pages become one, so what
//!   is read there later is read no more freely than before ([`hold_messages`], [`merge`]);
//! - what was under way goes on or ends as a restart leaves it ([`go_on`]): a request that hadn't started is asked again,
//!   one whose turn or work is still there waits for it, any other ends and whoever asked hears so;
//! - what a side had handed on is in a round, and still reaches its home;
//! - a report nobody has read yet says when it was made ([`date_reports`]);
//! - the side rows and keys that rounds replace go ([`drop_old`]). Messages from before have no round.

use super::super::bots::drop_kept;
use super::super::entries::{ENTRY_COLS, row_entry};
use super::super::rounds::records::of_round;
use super::super::rounds::{
    Back, Cause, Change, Concluded, ForHome, Lead, Levels, Place, Question, Reason, Reported, Round, RoundState,
    Running, Said, SideState, State, UnderWay, Via,
};
use super::super::{Entry, EntryKind, INTERRUPTED, Lane, group_chat_member, is_side_id, next_rev, now_ms};
use super::into_homes::thread_of;
use super::into_records::{Conclusion, WAITING, waits};
use crate::access::{Level, stricter};
use crate::chat::team::conclusion::outward;
use crate::chat::team::{RequestStatus, query_prompt};
use crate::chat::uploads;
use crate::chat::work::level::{FIELD, stamp};
use crate::chat::work::names::{FROM, Signed};
use anyhow::Result;
use codync_network::Access;
use rusqlite::{Connection, OptionalExtension, Params, Transaction, params};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashSet};

/// Where an answer waited for whoever asked, by its question's message.
const RELAYING: &str = "reply.relaying.";
/// How far what others had told a side's session is held, by its fork.
const OTHERS: &str = "conversation.others.";

/// A side's chat for a page.
fn fork_of(page: &str, member: &str) -> String {
    crate::chat::group::chats::id(page, member)
}

/// The two columns of each row `sql` picks.
pub(super) fn pairs(c: &Connection, sql: &str, with: impl Params) -> Result<Vec<(String, String)>> {
    let mut st = c.prepare(sql)?;
    Ok(st.query_map(with, |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?)
}

/// The kv rows whose key starts with `prefix`.
fn kept(c: &Connection, prefix: &str) -> Result<Vec<(String, String)>> {
    pairs(c, "SELECT k, v FROM kv WHERE substr(k, 1, length(?1)) = ?1 ORDER BY k", [prefix])
}

fn kept_at(c: &Connection, key: &str) -> Result<Option<String>> {
    Ok(c.query_row("SELECT v FROM kv WHERE k = ?1", [key], |r| r.get(0)).optional()?)
}

/// The setup of row `id`, when it is there.
fn setup(c: &Connection, id: &str) -> Result<Option<Value>> {
    let row = "SELECT config FROM bots WHERE id = ?1 AND deleted = 0 AND json_valid(config)";
    let config: Option<String> = c.query_row(row, [id], |r| r.get(0)).optional()?;
    Ok(config.map(|text| serde_json::from_str(&text)).transpose()?)
}

fn level(word: Option<&str>) -> Access {
    // A word this host doesn't know is Ask.
    word.map_or(Access::Allow, |word| Level::parse(word).map_or(Access::Ask, Level::ceiling))
}

/// A page as the host before kept it.
struct Page {
    id: String,
    members: Vec<String>,
    /// The other side when it isn't one of this computer's.
    peer: Option<Peer>,
    /// The level the page was held to as a whole.
    floor: Option<Access>,
    made: i64,
    /// A side of it is in a turn its agent's shim runs on with.
    speaks: bool,
    /// How far what others had told each side is held, by member, also in an exchange that is over.
    told: BTreeMap<String, Access>,
    /// How far the exchange that goes on there is held by what no message of it says ([`unsaid`]).
    unsaid: Access,
}

struct Peer {
    id: String,
    name: String,
    /// The network and the cloud assistant it is reached through: another one's page is another page.
    through: Value,
}

impl Page {
    fn is_peer(&self, id: &str) -> bool {
        self.peer.as_ref().is_some_and(|peer| peer.id == id)
    }

    /// Whether `request` on `entry` came from an agent elsewhere, whose wait for it ended with the last host. An app's
    /// thread here asks on the app's page with a bot, and waits here.
    fn asked_elsewhere(&self, entry: &Entry, request: &Request) -> bool {
        self.is_peer(&request.from) && entry.data[FROM].is_null() && !request.relaying
    }
}

fn pages(c: &Connection) -> Result<Vec<Page>> {
    let rows = pairs(
        c,
        "SELECT id, config FROM bots WHERE deleted = 0 AND json_valid(config)
           AND json_type(config, '$.conversation') = 'object' ORDER BY rowid",
        [],
    )?;
    let page = |(id, config): (String, String)| {
        let config: Value = serde_json::from_str(&config)?;
        let talk = &config["conversation"];
        let word = |v: &Value| v.as_str().unwrap_or_default().to_owned();
        let peer = talk["peer"].as_object().map(|peer| {
            let rule = peer.get("rule").unwrap_or(&Value::Null);
            Peer {
                id: word(&talk["peer"]["id"]),
                name: word(&talk["peer"]["name"]),
                through: json!([rule["network"], rule["cloud"]]),
            }
        });
        let mut members: Vec<String> = serde_json::from_value(config["members"].clone()).unwrap_or_default();
        members.sort();
        let speaking = speaking(c, &id, &members)?;
        let speaks = !speaking.is_empty();
        let floor = talk["floor"].as_str().map(|word| level(Some(word)));
        let told = |member: &String| {
            let told = kept_at(c, &format!("{OTHERS}{}", fork_of(&id, member)))?;
            Ok((member.clone(), level(told.as_deref())))
        };
        let told = members.iter().map(told).collect::<Result<BTreeMap<_, _>>>()?;
        let unsaid = unsaid(c, &id, &told, &speaking)?;
        Ok(Page {
            id,
            members,
            peer,
            made: config["createdAt"].as_i64().unwrap_or_default(),
            speaks,
            told,
            // Its messages say its floor from now on ([`hold_messages`]). A turn that runs on may be on none of them.
            unsaid: floor.filter(|_| speaks).map_or(unsaid, |floor| stricter(unsaid, floor)),
            floor,
        })
    };
    rows.into_iter().map(page).collect()
}

/// The strictest of what others had told those who talk on page `id` in the exchange that goes on there: its sides'
/// sessions, in earlier turns of theirs (`told`), and whoever asked something there. A session starts over with each
/// exchange, and one ends at the page's boundary, but a side that is still in a turn has the one it began that with.
fn unsaid(
    c: &Connection,
    id: &str,
    told: &BTreeMap<String, Access>,
    speaking: &BTreeMap<String, Speaking>,
) -> Result<Access> {
    let ended = kept_at(c, &format!("conversation.boundary.{id}"))?;
    let mut held = Access::Allow;
    for (member, told) in told {
        let started = kept_at(c, &format!("conversation.started.{}", fork_of(id, member)))?;
        if started == ended || speaking.contains_key(member) {
            held = stricter(held, *told);
        }
    }
    let since: i64 = ended.and_then(|seq| seq.parse().ok()).unwrap_or_default();
    let asked = pairs(
        c,
        "SELECT id, json_extract(data, '$.request.others') FROM entries
           WHERE bot_id = ?1 AND seq > ?2 AND json_valid(data) AND json_type(data, '$.request.others') = 'text'",
        params![id, since],
    )?;
    Ok(asked.iter().map(|(_, word)| level(Some(word))).fold(held, stricter))
}

/// Moves every page of two sides of the database to rounds. Answers the pages that went into others with all their files,
/// whose own folders can go once this is written.
pub(super) fn migrate(tx: &Transaction<'_>) -> Result<Vec<String>> {
    let before = pages(tx)?;
    let all: HashSet<String> = before.iter().map(|page| page.id.clone()).collect();
    for page in &before {
        hold_messages(tx, page)?;
    }
    let (kept, moved) = merge(tx, before)?;
    let mut speaking = HashSet::new();
    for page in kept {
        speaking.extend(go_on(tx, &page)?);
    }
    // A thread's question to its bot was in the last host's memory alone.
    tx.execute(
        "UPDATE entries SET data = json_set(data, '$.conversation.status', 'failed')
           WHERE kind = 'notice' AND json_valid(data) AND json_extract(data, '$.conversation.lead') = 'asked'
             AND json_extract(data, '$.conversation.status') IN ('queued', 'sent')",
        [],
    )?;
    drop_old(tx, &all, &speaking)?;
    date_reports(tx)?;
    tx.execute("INSERT INTO kv(k, v) VALUES('schema', '22') ON CONFLICT(k) DO UPDATE SET v = '22'", [])?;
    Ok(moved)
}

/// Each message of `page` says by itself how far it is held: as far as the page was as a whole, and what was asked also
/// as far as what others had told whoever asked it. So does what a turn that runs on has said so far, which it may end
/// with. The user's own words hold nothing.
fn hold_messages(c: &Connection, page: &Page) -> Result<()> {
    let floor = page.floor.unwrap_or_default();
    let said = pairs(
        c,
        "SELECT id, data FROM entries WHERE bot_id = ?1 AND kind <> 'user' AND json_valid(data)
           AND (kind = 'agent' OR json_extract(data, '$.final') = 1 OR json_type(data, '$.exchange') = 'text')
           AND (?2 OR json_type(data, '$.request.others') = 'text')",
        params![page.id, floor.is_ceiling()],
    )?;
    for (id, data) in said {
        let mut data: Value = serde_json::from_str(&data)?;
        let levels = [level(data[FIELD].as_str()), level(data["request"]["others"].as_str())];
        stamp(&mut data, levels.into_iter().fold(floor, stricter));
        c.execute("UPDATE entries SET data = ?2 WHERE id = ?1", [&id, &data.to_string()])?;
    }
    if page.floor.is_some() {
        c.execute("UPDATE bots SET config = json_remove(config, '$.conversation.floor') WHERE id = ?1", [&page.id])?;
    }
    Ok(())
}

/// One page for each set of participants takes the others in: one a side still speaks on, since its agent's shim knows
/// that side by its page, else the one that wasn't held as a whole, else the oldest. Answers the pages left, and those
/// that went into them with all their files.
fn merge(c: &Connection, pages: Vec<Page>) -> Result<(Vec<Page>, Vec<String>)> {
    let mut sets: Vec<Vec<Page>> = Vec::new();
    let of = |page: &Page| (page.members.clone(), page.peer.as_ref().map(|p| (p.id.clone(), p.through.clone())));
    for page in pages {
        match sets.iter_mut().find(|set| of(&set[0]) == of(&page)) {
            Some(set) => set.push(page),
            None => sets.push(vec![page]),
        }
    }
    let (mut kept, mut moved) = (Vec::new(), Vec::new());
    for mut set in sets {
        set.sort_by_key(|page| (!page.speaks, page.floor.is_some(), page.made));
        let mut main = set.remove(0);
        for other in set {
            main.unsaid = stricter(main.unsaid, other.unsaid);
            for (member, told) in other.told {
                // A turn that runs on takes over nothing that was kept for its side's session on another page.
                drop_kept(c, &fork_of(&other.id, &member))?;
                main.told.entry(member).and_modify(|held| *held = stricter(*held, told)).or_insert(told);
            }
            if bring_files(c, &other.id, &main.id)? {
                moved.push(other.id.clone());
            }
            move_into(c, &other.id, &main.id)?;
        }
        kept.push(main);
    }
    Ok((kept, moved))
}

/// Copies the files sent on page `from` to page `to`, whose folder they are looked for in from now on. False when one
/// couldn't be: it may be gone already, which keeps no host from starting.
fn bring_files(c: &Connection, from: &str, to: &str) -> Result<bool> {
    let sent = pairs(
        c,
        "SELECT id, json_extract(data, '$.attachments') FROM entries
           WHERE bot_id = ?1 AND json_valid(data) AND json_type(data, '$.attachments') = 'array'",
        [from],
    )?;
    let (old, new) = (uploads::data_root(from), uploads::data_root(to));
    let mut all = true;
    for (entry, files) in sent {
        for file in serde_json::from_str::<Vec<Value>>(&files)? {
            if let Err(error) = uploads::copy(&old, &new, &file) {
                all = false;
                let error = format!("{error:#}");
                tracing::warn!(entry, error, "couldn't bring a sent file to the page its message is on now");
            }
        }
    }
    Ok(all)
}

/// Everything on page `from` goes to page `to`, in the order it was said, and all that led to the one leads to the
/// other.
fn move_into(c: &Connection, from: &str, to: &str) -> Result<()> {
    let turns = {
        let sql = "SELECT bot_id, turn FROM entries WHERE bot_id IN (?1, ?2) GROUP BY bot_id, turn ORDER BY MIN(seq)";
        let mut st = c.prepare(sql)?;
        let rows = st.query_map([from, to], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?;
        rows.collect::<rusqlite::Result<Vec<_>>>()?
    };
    // Both counted their turns from 1: one count for all of them, below zero until each has its number.
    for ((page, turn), n) in turns.iter().zip(1_i64..) {
        c.execute("UPDATE entries SET turn = -?3 WHERE bot_id = ?1 AND turn = ?2", params![page, turn, n])?;
    }
    renumber_running(c, to, &turns)?;
    c.execute("UPDATE entries SET bot_id = ?2, turn = -turn WHERE bot_id IN (?1, ?2)", [from, to])?;
    // Its id, a UUID, stands for nothing else: capsules, conclusions, copies of tasks and what leads to them, the boxes
    // and the follow-ups.
    for (table, column) in [("entries", "data"), ("kv", "v"), ("thread_archive", "data")] {
        let named = format!("UPDATE {table} SET {column} = replace({column}, ?1, ?2) WHERE instr({column}, ?1) > 0");
        c.execute(&named, [from, to])?;
    }
    // A side may have something ready on both.
    c.execute(
        "UPDATE kv SET k = replace(k, ?1, ?2) || '#' || rowid WHERE k GLOB 'conversation.ready.*' AND instr(k, ?1) > 0",
        [from, to],
    )?;
    for (table, column) in [("entries", "id"), ("kv", "k")] {
        let named =
            format!("UPDATE OR IGNORE {table} SET {column} = replace({column}, ?1, ?2) WHERE instr({column}, ?1) > 0");
        c.execute(&named, [from, to])?;
    }
    // Its topic, where the other has one.
    c.execute("DELETE FROM kv WHERE instr(k, ?1) > 0", [from])?;
    c.execute(
        "UPDATE bots SET read_rev = MAX(read_rev, (SELECT read_rev FROM bots WHERE id = ?1)),
           config = CASE WHEN json_type(config, '$.conversation.origin') IS NULL
             THEN json_patch(config, (SELECT json_object('conversation',
                 json_object('origin', json_extract(config, '$.conversation.origin'))) FROM bots WHERE id = ?1))
             ELSE config END
           WHERE id = ?2",
        [from, to],
    )?;
    c.execute("UPDATE bots SET deleted = 1, session_id = NULL, rev = ?2 WHERE id = ?1", params![from, next_rev(c)?])?;
    Ok(())
}

/// A turn of `page`'s that runs on in its agent's shim goes on under the number it has among `turns` now, the next one
/// where nothing was said in it yet.
fn renumber_running(c: &Connection, page: &str, turns: &[(String, i64)]) -> Result<()> {
    let rows = "SELECT key, value FROM durable
                  WHERE kind = 'actor' AND substr(key, 1, length(?1)) = ?1 AND json_valid(value)";
    for (chat, text) in pairs(c, rows, [fork_of(page, "")])? {
        let mut kept: Value = serde_json::from_str(&text)?;
        let Some(turn) = kept["turn"].as_i64() else { continue };
        let before = turns.iter().position(|(of, n)| of == page && *n == turn).unwrap_or(turns.len());
        kept["turn"] = json!(before + 1);
        c.execute("UPDATE durable SET value = ?2 WHERE kind = 'actor' AND key = ?1", [&chat, &kept.to_string()])?;
    }
    Ok(())
}

/// A request as the host before kept it on its message (`data.request`).
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Request {
    id: String,
    from: String,
    to: String,
    status: RequestStatus,
    #[serde(default)]
    hops: u8,
    /// The page it was asked from.
    #[serde(default)]
    origin: Option<String>,
    #[serde(default)]
    links: Vec<String>,
    /// Whoever asked hasn't heard how it ended.
    #[serde(default)]
    relaying: bool,
    #[serde(default)]
    detail: Option<String>,
    /// How far its outcome is held, and what others had said on the way to it, until whoever asked has heard it.
    #[serde(default)]
    held: Access,
    #[serde(default)]
    held_others: Access,
    /// The routine run that asked, from a host before 2.64.3.
    #[serde(default)]
    run: Option<String>,
}

/// The requests of `page` nobody heard the end of, with their messages, oldest first.
fn left(c: &Connection, page: &Page) -> Result<Vec<(Entry, Request)>> {
    let sql = format!(
        "SELECT {ENTRY_COLS} FROM entries WHERE bot_id = ?1 AND kind = 'agent' AND json_valid(data)
           AND (json_extract(data, '$.request.status') IN ('queued', 'sent')
                OR json_extract(data, '$.request.relaying') = 1) ORDER BY seq"
    );
    let entries = c.prepare(&sql)?.query_map([&page.id], row_entry)?.collect::<rusqlite::Result<Vec<_>>>()?;
    let read = |entry: Entry| {
        let request = serde_json::from_value(entry.data["request"].clone());
        let request = request.inspect_err(|error| {
            tracing::warn!(entry = entry.id, error = format!("{error:#}"), "a request doesn't read");
        });
        Some((entry, request.ok()?))
    };
    Ok(entries.into_iter().filter_map(read).collect())
}

/// The turn a side was in, which its agent's shim runs on with (the `actor` row of a host before,
/// `agent::shim::kept`).
#[derive(Deserialize)]
struct Speaking {
    delivery: Delivery,
    hops: u8,
    shown: i64,
    /// What held it: the words it read, those and its page together, and this computer's own row.
    read: Level,
    carried: Level,
    row: Level,
    started: i64,
    /// The answer it reads, for the chat that asked when the turn hands on nothing.
    #[serde(default)]
    fallback: Option<String>,
}

/// What that turn answers (the request's id), or what it reads the answer to (its message).
#[derive(Deserialize)]
enum Delivery {
    Request(String),
    Reply(String),
}

/// The turns of `page`'s sides, by member.
fn speaking(c: &Connection, page: &str, members: &[String]) -> Result<BTreeMap<String, Speaking>> {
    let mut sides = BTreeMap::new();
    for member in members {
        let row = "SELECT value FROM durable WHERE kind = 'actor' AND version = 6 AND key = ?1";
        let row: Option<String> = c.query_row(row, [fork_of(page, member)], |r| r.get(0)).optional()?;
        let kept = row.and_then(|text| serde_json::from_str::<Value>(&text).ok());
        let side = kept.and_then(|kept| serde_json::from_value(kept["side"].clone()).ok());
        if let Some(side) = side {
            sides.insert(member.clone(), side);
        }
    }
    Ok(sides)
}

/// Where `member` stands in its page's round `n`, and what it had handed on when the page wasn't quiet yet or in the
/// turn it is still in (`turn`).
fn side(c: &Connection, page: &Page, member: &str, turn: Option<&Speaking>, n: i64) -> Result<(SideState, Vec<Said>)> {
    let fork = fork_of(&page.id, member);
    let word = |of: &Value| of.as_str().map(str::to_owned);
    // Its home hears words at `held`. The page keeps them at the level of others' words in them, `read` and what others
    // had told it before.
    let said = |text: &Value, topic: &Value, (held, read), hops| {
        let said = Said::of(word(text).unwrap_or_default(), held, hops)?;
        Some(Said { topic: word(topic), stamp: stricter(read, page.unsaid), ..said })
    };
    let (mut side, mut handed) = (SideState::default(), Vec::new());
    let about = of_round(&page.id, n);
    let ready = format!("conversation.ready.{fork}");
    // Its own, and those of the pages that went into this one ([`move_into`]).
    let own = |key: &str| key.strip_prefix(&ready).is_some_and(|rest| rest.is_empty() || rest.starts_with('#'));
    for (_, text) in kept(c, &ready)?.iter().filter(|(key, _)| own(key)) {
        let Ok(ready) = serde_json::from_str::<Value>(text) else { continue };
        let hops = ready["hops"].as_u64().and_then(|hops| u8::try_from(hops).ok()).unwrap_or_default();
        let held = level(ready["held"].as_str());
        let words = said(&ready["text"][0], &ready["topic"], (held, held), hops);
        let report =
            word(&ready["title"]).map(|title| Reported { task: String::new(), title, failed: ready["failed"] == true });
        // Else a report's own words, or an answer's, stand in.
        match (words, &report) {
            (Some(words), _) if ready["text"][1] == true => handed.push(words),
            (Some(words), Some(report)) => side.owe_report(n, about.clone(), words, report.clone()),
            (Some(words), None) => side.owe(n, about.clone(), &[], words),
            (None, _) => {}
        }
        side.reported = report.or(side.reported);
    }
    if let Some(turn) = turn {
        let held = stricter(turn.carried.ceiling(), turn.row.ceiling());
        let draft = kept_at(c, &format!("conversation.draft.{fork}"))?;
        let draft = draft.and_then(|text| serde_json::from_str::<Value>(&text).ok());
        if let Some(draft) = draft.filter(|draft| draft["started"] == turn.started) {
            let of = &draft["submission"];
            if let Some(words) = said(&of["text"], &of["topic"], (held, turn.read.ceiling()), turn.hops) {
                handed.push(words);
            }
        }
        let (why, question) = match &turn.delivery {
            Delivery::Request(id) => (Cause::Question, Some(id.clone())),
            Delivery::Reply(asked) => {
                if asked_at_home(c, asked)?
                    && let Some(answer) = turn.fallback.clone().and_then(|text| Said::of(text, held, turn.hops))
                {
                    side.owe(n, about.clone(), &[], answer);
                }
                (Cause::Answers, None)
            }
        };
        // Its session knows what it was asked, not what the page is: its next turn says that.
        (side.turns, side.read) = (1, turn.shown);
        side.own_row = turn.row.ceiling().is_ceiling();
        side.turn = Some(Running::of(why, question, turn.hops));
    }
    Ok((side, handed))
}

/// Whether the request on message `asked` came from its asker's own chat, not from another page.
fn asked_at_home(c: &Connection, asked: &str) -> Result<bool> {
    let origin =
        "SELECT json_extract(data, '$.request.origin') IS NULL FROM entries WHERE id = ?1 AND json_valid(data)";
    Ok(c.query_row(origin, [asked], |r| r.get(0)).optional()?.unwrap_or_default())
}

/// Puts what `page` had under way in a round, for the host that starts now to go on with (`chat::rounds::restore`), and
/// what waits for a home in the record of one that is over. Answers the forks that are still in a turn.
fn go_on(tx: &Transaction<'_>, page: &Page) -> Result<Vec<String>> {
    let mut c = Change::on(tx);
    let last = c.last_seq(&page.id)?;
    record_waiting(&mut c, tx, page, last)?;

    let (elsewhere, asked): (Vec<_>, Vec<_>) =
        left(tx, page)?.into_iter().partition(|(entry, request)| page.asked_elsewhere(entry, request));
    for (entry, request) in &elsewhere {
        nobody_waits(&mut c, page, entry, request)?;
    }
    let speaking = speaking(tx, &page.id, &page.members)?;
    let n = c.newest_round(&page.id)?.map_or(1, |record| record.n + 1);
    let (mut sides, mut handed) = (BTreeMap::new(), Vec::new());
    for member in &page.members {
        let (side, said) = side(tx, page, member, speaking.get(member), n)?;
        let title = side.reported.as_ref().map(|report| report.title.clone());
        handed.extend(said.into_iter().map(|said| (member, title.clone(), said)));
        if side != SideState::default() {
            sides.insert(member.clone(), side);
        }
    }
    if asked.is_empty() && sides.is_empty() && handed.is_empty() {
        return Ok(vec![]);
    }
    let since = asked.first().map_or(last, |(entry, _)| entry.seq - 1);
    let opener = asked
        .first()
        .map(|(_, request)| &request.from)
        .or_else(|| sides.keys().next())
        .or_else(|| handed.first().map(|(member, ..)| *member));
    let held = pairs(
        tx,
        "SELECT id, COALESCE(json_extract(data, '$.level'), 'allow') FROM entries
           WHERE bot_id = ?1 AND seq > ?2 AND kind <> 'user' AND json_valid(data)",
        params![page.id, since],
    )?;
    let held = held.iter().map(|(_, word)| level(Some(word))).chain(speaking.values().map(|turn| turn.read.ceiling()));
    // The host before didn't keep whose words held a page: they all count as others'.
    let levels = Levels::of_others(held.fold(page.unsaid, stricter));
    let (mut round, _) = c.join(&page.id, opener.map_or("", String::as_str), &levels)?;
    // The host before gave whoever the user wrote to their turns. Only a side in a turn has what came in since to read.
    for member in &page.members {
        let side = sides.entry(member.clone()).or_default();
        if side.turn.is_none() {
            side.read = last;
        }
    }
    (round.since, round.sides) = (since, sides);
    for (member, title, said) in handed {
        waits(tx, &page.id, member, round.n, title.as_deref(), &said)?;
        round.conclusions.push(Concluded { by: member.clone(), text: said.text, level: said.stamp });
    }
    c.save_round(&round)?;
    // The newest first: work its recipient handed out since is for that one, and an older one waits for none of it.
    for (entry, request) in asked.iter().rev() {
        let mut question = question(tx, page, round.n, entry, request)?;
        // Its asker's turn runs on with the answer.
        question.heard =
            speaking.values().any(|turn| matches!(&turn.delivery, Delivery::Reply(brings) if *brings == entry.id));
        if question.waits() {
            let goes_on = if question.begun {
                let runs =
                    round.side(&question.recipient).turn.is_some_and(|t| t.question.as_ref() == Some(&question.id));
                let works = give_work(tx, page, &question)?;
                question.under_way = (works && !runs).then(UnderWay::default);
                runs || works
            } else {
                // A letter is gone with the host that waited for it, and so is the session a sibling thread answers from.
                question.via != Via::ToThread && !page.is_peer(&question.recipient)
            };
            if goes_on {
                // Whoever works on it had been told that, and may repeat it in a later round too.
                question.asked.join(&Levels::of_others(page.unsaid));
            } else {
                interrupted(&mut c, &mut question)?;
            }
        }
        c.save(&question)?;
        // The next step has them.
        let links = json!(request.links).to_string();
        let kept = "UPDATE questions SET data = json_set(data, '$.links', json(?2)) WHERE id = ?1";
        tx.execute(kept, [&question.id, &links])?;
    }
    Ok(speaking.keys().map(|member| fork_of(&page.id, member)).collect())
}

/// What `page` concluded and its homes haven't read is in the record of a round, the page's first.
fn record_waiting(c: &mut Change<'_>, tx: &Transaction<'_>, page: &Page, last: i64) -> Result<()> {
    let read = |(key, text): (String, String)| {
        let fork = key.strip_prefix(WAITING)?.split_once('#')?.0;
        let conclusion: Conclusion = serde_json::from_str(&text).ok()?;
        let by = group_chat_member(fork)?.to_owned();
        // It may repeat what others had told that side.
        let level = stricter(conclusion.level, page.told.get(&by).copied().unwrap_or_default());
        Some((conclusion.topic, Concluded { by, text: conclusion.text, level }))
    };
    let waiting = kept(tx, &format!("{WAITING}{}", fork_of(&page.id, "")))?;
    let (topics, conclusions): (Vec<_>, Vec<_>) = waiting.into_iter().filter_map(read).unzip();
    let Some(first) = conclusions.first() else { return Ok(()) };
    c.save_round(&Round {
        page: page.id.clone(),
        n: 1,
        opener: first.by.clone(),
        state: RoundState::Settled,
        levels: Levels::of_others(conclusions.iter().map(|c| c.level).fold(Access::Allow, stricter)),
        since: last,
        // Theirs, not the page's: that may be of a talk held further than they are.
        topic: topics.into_iter().flatten().next(),
        conclusions,
        work: None,
        divider: None,
        sides: BTreeMap::new(),
        panels: Vec::new(),
        spoke: None,
        replies: 0,
        limited: false,
    })
}

/// `request`, which nobody here waits for, ended with the last host: its message and capsules say so.
fn nobody_waits(c: &mut Change<'_>, page: &Page, entry: &Entry, request: &Request) -> Result<()> {
    let failed = json!(RequestStatus::Failed);
    c.edit(&entry.id, |data| {
        data["request"] = json!({
            "id": request.id, "from": request.from, "to": request.to, "status": failed, "detail": INTERRUPTED,
        });
        true
    })?;
    for link in &request.links {
        c.edit(link, |data| {
            data["conversation"]["status"] = failed.clone();
            true
        })?;
    }
    why_not(c, &page.id)
}

/// `question` ended with the last host, and whoever asked hears so from this one.
fn interrupted(c: &mut Change<'_>, question: &mut Question) -> Result<()> {
    question.state = State::Failed;
    question.reason = Some(Reason::Restart);
    question.detail = Some(INTERRUPTED.to_owned());
    question.ended_at = Some(now_ms());
    question.lead = None;
    why_not(c, &question.page)
}

/// The page says why no answer comes.
fn why_not(c: &mut Change<'_>, page: &str) -> Result<()> {
    let line = json!({"text": INTERRUPTED, "style": "error"});
    c.add(&Lane::main(page), EntryKind::Notice, c.max_turn(page)?, &line).map(drop)
}

/// `request` on `entry` as a question of round `n` of `page`.
fn question(c: &Connection, page: &Page, n: i64, entry: &Entry, request: &Request) -> Result<Question> {
    let asker = asker(c, entry, request)?;
    let (from, to) = (setup(c, &request.from)?, setup(c, &request.to)?);
    let name = |setup: Option<&Value>, id: &str| setup.and_then(|s| s["name"].as_str()).unwrap_or(id).to_owned();
    // What whoever asked calls it, as the capsule there does: a thread by its task.
    let mut called = None;
    for link in &request.links {
        let capsule: Option<String> = c
            .query_row(
                "SELECT json_extract(data, '$.conversation.name') FROM entries
               WHERE id = ?1 AND json_valid(data) AND json_extract(data, '$.conversation.incoming') IS NOT 1",
                [link],
                |r| r.get(0),
            )
            .optional()?
            .flatten();
        called = called.or(capsule);
    }
    let text = entry.data["text"].as_str().unwrap_or_default();
    // A bot asks about its thread's finished work.
    let finished = asker.is_none() && to.as_ref().is_some_and(|to| to["threadOf"] == request.from.as_str());
    let lead = if finished {
        Lead::Words { prompt: query_prompt(text, Access::Allow) }
    } else {
        let peer = page.peer.as_ref().filter(|peer| peer.id == request.from).map(|peer| peer.name.clone());
        let name = peer.unwrap_or_else(|| name(from.as_ref(), &request.from));
        Lead::Request { who: Signed::who(asker.as_ref(), &name), name, handle: request.from.clone() }
    };
    let (state, reason) = match request.status {
        RequestStatus::Queued | RequestStatus::Sent => (State::Waiting, None),
        RequestStatus::Completed => (State::Answered, None),
        RequestStatus::Failed => (State::Failed, Some(Reason::Error)),
        RequestStatus::Cancelled => (State::Failed, Some(Reason::Stopped)),
    };
    // A thread asked under its bot's name; one that is gone has nobody else to hear the answer.
    let home = asker.as_ref().map(|asker| thread_of(c, &asker.bot_id, &asker.task_id)).transpose()?.flatten();
    let home = home.unwrap_or_else(|| request.from.clone());
    let answer = if state == State::Answered { kept_at(c, &format!("{RELAYING}{}", entry.id))? } else { None };
    Ok(Question {
        id: request.id.clone(),
        page: page.id.clone(),
        round: n,
        entry: entry.id.clone(),
        asker: request.from.clone(),
        // Round 0 is what was before there were any.
        from: request
            .origin
            .as_ref()
            .map(|origin| Place { page: origin.clone(), round: if *origin == page.id { n } else { 0 } }),
        for_home: ForHome::No,
        recipient: request.to.clone(),
        name: called.unwrap_or_else(|| name(to.as_ref(), &request.to)),
        state,
        reason,
        detail: request.detail.clone(),
        serves: None,
        via: if finished {
            Via::OwnThread
        } else if is_side_id(&request.to) {
            Via::ToThread
        } else {
            Via::ToBot
        },
        depth: 1,
        lead: (request.status == RequestStatus::Queued).then_some(lead),
        hops: request.hops,
        waiter: asker.as_ref().map(|asker| waiting_thread(c, asker)).transpose()?.flatten(),
        back: Back::Home { home, bot: request.from.clone() },
        asked: Levels::of_others(level(entry.data[FIELD].as_str())),
        begun: request.status != RequestStatus::Queued,
        under_way: None,
        answer: answer.map(|text| outward(&text)),
        held: Levels::of_others(stricter(request.held, request.held_others)),
        heard: false,
        letter: None,
        asked_at: entry.created_at,
        ended_at: (state != State::Waiting).then_some(entry.updated_at),
    })
}

/// The thread that asked `request`, if one did.
fn asker(c: &Connection, entry: &Entry, request: &Request) -> Result<Option<Signed>> {
    let Some(run) = &request.run else { return Ok(serde_json::from_value(entry.data[FROM].clone()).ok()) };
    let title = tasks(c, &request.from)?.iter().find(|t| t["id"] == run.as_str()).map(|t| t["title"].clone());
    let title = title.and_then(|title| title.as_str().map(str::to_owned)).unwrap_or_default();
    Ok(Some(Signed { task_id: run.clone(), title, bot_id: request.from.clone(), app: None }))
}

/// `bot`'s box.
pub(super) fn tasks(c: &Connection, bot: &str) -> Result<Vec<Value>> {
    let tasks = kept_at(c, &format!("work.{bot}"))?.and_then(|text| serde_json::from_str(&text).ok());
    Ok(tasks.unwrap_or_default())
}

/// `asker`'s thread, while it works on the task it asked for: it waits for the answer.
fn waiting_thread(c: &Connection, asker: &Signed) -> Result<Option<String>> {
    let tasks = tasks(c, &asker.bot_id)?;
    let task = tasks.iter().find(|t| t["id"] == asker.task_id.as_str() && t["status"] == "working");
    Ok(task.and_then(|task| task["thread"].as_str().map(str::to_owned)))
}

/// The work `question`'s recipient handed out on `page` since it was asked, and hasn't heard the end of, is for it.
/// Whether there is any.
fn give_work(c: &Connection, page: &Page, question: &Question) -> Result<bool> {
    let mut tasks = tasks(c, &question.recipient)?;
    let mut any = false;
    for task in &mut tasks {
        let open = matches!(task["status"].as_str(), Some("waiting" | "working")) || task["report"].is_object();
        let since = task["createdAt"].as_i64().is_some_and(|at| at >= question.asked_at);
        if open && since && task["chat"]["group"]["id"] == page.id.as_str() && task["question"].is_null() {
            task["question"] = question.id.as_str().into();
            if task["report"].is_object() {
                task["report"]["question"] = question.id.as_str().into();
            }
            any = true;
        }
    }
    if any {
        let box_ = Value::Array(tasks).to_string();
        c.execute("UPDATE kv SET v = ?2 WHERE k = ?1", [format!("work.{}", question.recipient), box_])?;
    }
    Ok(any)
}

/// Reports are told apart by when they were made (`work::Report`). A task in a box has one at most, made as it ended,
/// and its line on a page goes by that time too.
fn date_reports(c: &Connection) -> Result<()> {
    for (key, box_) in kept(c, "work.")? {
        let Ok(mut tasks) = serde_json::from_str::<Vec<Value>>(&box_) else { continue };
        let mut any = false;
        for task in tasks.iter_mut().filter(|task| task["report"].is_object()) {
            let made = [&task["endedAt"], &task["createdAt"]].into_iter().find_map(Value::as_i64).unwrap_or_default();
            task["report"]["at"] = made.into();
            any = true;
        }
        if any {
            c.execute("UPDATE kv SET v = ?2 WHERE k = ?1", [key, Value::Array(tasks).to_string()])?;
        }
    }
    Ok(())
}

/// The side rows of `pages`, apart from those still `speaking`, and what the last host kept of whose turn it was. A
/// fork starts afresh each round now.
fn drop_old(c: &Connection, pages: &HashSet<String>, speaking: &HashSet<String>) -> Result<()> {
    let forks = pairs(c, "SELECT id, id FROM bots WHERE id GLOB 'groupchat-*'", [])?;
    let of_page = |fork: &str| crate::chat::group::chats::group_id(fork).is_some_and(|page| pages.contains(page));
    for (fork, _) in forks.iter().filter(|(fork, _)| of_page(fork)) {
        if speaking.contains(fork) {
            c.execute("DELETE FROM kv WHERE k = ?1", [format!("group.chat.turns.{fork}")])?;
        } else {
            drop_kept(c, fork)?;
            // An agent of its that runs on is stopped before any other starts, since no row names it (`shim::kept`).
            c.execute("DELETE FROM durable WHERE kind IN ('turn', 'actor') AND key = ?1", [fork])?;
            c.execute("DELETE FROM bots WHERE id = ?1", [fork])?;
        }
    }
    for old in ["started", "settled", "ready", "draft", "boundary", "ceiling", "others"] {
        c.execute("DELETE FROM kv WHERE k GLOB ?1", [format!("conversation.{old}.*")])?;
    }
    c.execute("DELETE FROM kv WHERE substr(k, 1, length(?1)) = ?1", [RELAYING])?;
    // Left by side rows that went before.
    for of_fork in ["conversation.fork.", "conversation.fork_note_due.", "group.chat.turns."] {
        c.execute(
            "DELETE FROM kv WHERE substr(k, 1, length(?1)) = ?1
               AND substr(k, length(?1) + 1) NOT IN (SELECT id FROM bots WHERE deleted = 0)",
            [of_fork],
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::LockExt;
    use crate::agent::shim::left_running;
    use crate::store::Store;
    use crate::store::rounds::Owed;
    use crate::store::rounds::records::How;
    use std::path::{Path, PathBuf};

    /// Two bots' page, and the one a held talk opened beside it.
    const PAGE: &str = "11111111-1111-4111-8111-111111111111";
    const HELD: &str = "22222222-2222-4222-8222-222222222222";

    /// A database as the host before left it.
    struct Before(PathBuf, Store);

    impl Before {
        fn new() -> Self {
            let dir = std::env::temp_dir().join(format!("codync-test-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&dir).expect("a folder");
            let path = dir.join("t.db");
            let store = Store::open(&path).expect("a store");
            let before = Self(path, store);
            before.bot("a", &json!({"name": "Ada"})).bot("b", &json!({"name": "Bo"}))
        }

        fn run(&self, sql: &str, with: impl Params) -> &Self {
            self.1.db.locked().execute(sql, with).expect(sql);
            self
        }

        fn bot(self, id: &str, setup: &Value) -> Self {
            let mut config = json!({"id": id, "backend": "claude", "cwd": "/nowhere"});
            config.as_object_mut().expect("a setup").extend(setup.as_object().expect("a setup").clone());
            let row = "INSERT INTO bots(id, rev, config, session_id) VALUES(?1, 1, ?2, 'sid')";
            self.run(row, [id, &config.to_string()]);
            self
        }

        fn page(self, id: &str, made: i64, members: &[&str], talk: &Value) -> Self {
            let page = json!({"name": "Ada ⇄ Bo", "kind": "group", "members": members, "createdAt": made,
                "conversation": talk});
            members.iter().fold(self.bot(id, &page), |db, side| {
                let owner = side.strip_prefix("thread-of-").unwrap_or(side);
                db.bot(&fork_of(id, side), &json!({"name": "side", "threadOf": owner}))
            })
        }

        fn say(&self, id: &str, chat: &str, (kind, turn): (&str, i64), data: &Value) -> &Self {
            let row = "INSERT INTO entries(id, bot_id, rev, kind, turn, data, created_at, updated_at)
                         VALUES(?1, ?2, 1, ?3, ?4, ?5, 1000 * (SELECT COUNT(*) FROM entries), 1)";
            self.run(row, params![id, chat, kind, turn, data.to_string()])
        }

        fn keep(&self, key: &str, value: &Value) -> &Self {
            let text = value.as_str().map_or_else(|| value.to_string(), str::to_owned);
            self.run("INSERT INTO kv(k, v) VALUES(?1, ?2)", [key, &text])
        }

        /// `bot`'s side of `page` is in its turn 2, whose agent runs on in its shim.
        fn speaks(&self, page: &str, bot: &str, delivery: &Value) -> &Self {
            self.runs_on(page, bot, &json!({"delivery": delivery}))
        }

        /// [`Self::speaks`], with what else that host kept of the turn.
        fn runs_on(&self, page: &str, bot: &str, more: &Value) -> &Self {
            let mut side = json!({"group": page, "hops": 2, "shown": 1, "read": "auto", "carried": "auto",
                "row": "allow", "started": 7});
            side.as_object_mut().expect("a turn").extend(more.as_object().expect("fields").clone());
            let row = "INSERT INTO durable(kind, key, version, value) VALUES('actor', ?1, 6, ?2)";
            self.run(row, [fork_of(page, bot), json!({"side": side, "turn": 2}).to_string()])
        }

        /// The next host starts on it.
        fn opened(self) -> Store {
            self.opened_from("21")
        }

        /// [`Self::opened`], from the step that host knew.
        fn opened_from(self, step: &str) -> Store {
            self.run("UPDATE kv SET v = ?1 WHERE k = 'schema'", [step]).stops()
        }

        /// The host before stops, and the next one starts.
        fn stops(&self) -> Store {
            start(&self.0)
        }
    }

    fn start(path: &Path) -> Store {
        let store = Store::open(path).expect("opened");
        store.take_over().expect("upgraded");
        store
    }

    fn said(text: &str) -> Value {
        json!({"text": text, "final": true, "author": "a"})
    }

    fn asked(id: &str, status: &str, more: &Value) -> Value {
        let mut request = json!({"id": id, "from": "a", "to": "b", "status": status, "hops": 1, "links": []});
        request.as_object_mut().expect("a request").extend(more.as_object().expect("fields").clone());
        json!({"text": "How is the build?", "final": true, "author": "a", "request": request})
    }

    fn found(store: &Store, id: &str) -> Entry {
        store.entry(id).unwrap_or_else(|| panic!("no {id}"))
    }

    #[test]
    fn a_pairs_pages_become_one_and_each_message_stays_held_as_its_page_was() {
        let db = Before::new().page(HELD, 1, &["a", "b"], &json!({"floor": "auto", "origin": "t"}));
        let db = db.page(PAGE, 2, &["b", "a"], &json!({}));
        db.say("old", HELD, ("agent", 1), &said("held"))
            .say("free", PAGE, ("agent", 1), &said("free"))
            .say("asks", HELD, ("agent", 2), &json!({"text": "x", "final": true, "author": "b", "level": "ask"}))
            .say("odd", HELD, ("agent", 2), &json!({"text": "x", "final": true, "author": "b", "level": "later"}))
            .say("user", HELD, ("user", 3), &json!({"text": "mine"}))
            .say(&format!("exchange:{HELD}:report:t"), HELD, ("notice", 4), &json!({"text": "r", "exchange": "report"}))
            .say(
                "capsule",
                "a",
                ("notice", 1),
                &json!({"text": "Asked", "conversation": {"id": HELD, "name": "Bo"},
                "conversationAnchor": format!("exchange:{HELD}:report:t")}),
            );
        db.keep(&format!("conversation.topic.{HELD}"), &json!("Held"))
            .keep(&format!("conversation.topic.{PAGE}"), &json!("Build"))
            .keep(&format!("conversation.cards.{HELD}.old"), &json!([{"home": "a", "text": "card"}]))
            .keep("work.b", &json!([{"id": "t", "status": "done", "chat": {"group": {"id": HELD, "name": "x"}}}]))
            .keep(
                &format!("conversation.conclusion.{}#4", fork_of(HELD, "a")),
                &json!({"conversation": HELD, "from": "Bo", "text": "Green.", "level": "auto"}),
            );
        let store = db.opened();

        let page = |id: &str| store.bot(id).expect("read").expect("a row");
        assert!(page(HELD).deleted && !page(PAGE).deleted, "the page that wasn't held takes the other in");
        assert_eq!(page(PAGE).config.conversation.expect("a page").origin.as_deref(), Some("t"));
        let rows = store.history(PAGE, i64::MAX, 20).expect("read");
        let ids: Vec<&str> = rows.iter().map(|e| e.id.as_str()).collect();
        let copy = format!("exchange:{PAGE}:report:t");
        assert_eq!(ids[..1], ["old"]);
        assert_eq!(rows[1].data["conclusion"]["text"], "card", "right behind the message it showed beside");
        assert_eq!(ids[2..], ["free", "asks", "odd", "user", &copy], "in the order they were said");
        assert_eq!(rows.iter().map(|e| e.turn).collect::<Vec<_>>(), [1, 1, 2, 3, 3, 4, 5]);
        let levels: Vec<Option<&str>> = rows.iter().map(|e| e.data[FIELD].as_str()).collect();
        assert_eq!(levels, [Some("auto"), None, None, Some("ask"), Some("ask"), None, Some("auto")]);

        let capsule = found(&store, "capsule").data;
        assert_eq!(
            (capsule["conversation"]["id"].as_str(), capsule["conversationAnchor"].as_str()),
            (Some(PAGE), Some(copy.as_str()))
        );
        assert_eq!(store.kv_get(&format!("conversation.topic.{PAGE}")).as_deref(), Some("Build"));
        assert_eq!(store.kv_prefix("conversation.cards."), [""; 0]);
        assert!(store.kv_get("work.b").expect("a box").contains(PAGE));
        let left = store.kv_prefix("").into_iter().filter(|key| key.contains(HELD)).collect::<Vec<_>>();
        assert!(left.is_empty(), "{left:?}");

        let record = store.rounds_over(PAGE, 5).expect("read").pop().expect("a record");
        assert_eq!((record.n, record.conclusions.len(), record.level()), (1, 1, Access::Auto));
        assert_eq!((record.conclusions[0].by.as_str(), record.conclusions[0].text.as_str()), ("a", "Green."));
        let kept = store.record("a", &of_round(PAGE, 1)).expect("read").expect("it still wakes its home");
        assert_eq!((kept.page.as_str(), kept.news[0].text.as_str(), kept.news[0].how), (PAGE, "Green.", How::Now));
        assert!(store.open_rounds().expect("read").is_empty(), "nothing was under way");
    }

    /// A home was shown each conclusion as a notice. One that still waits is the capsule of its own round, whoever else of
    /// that name was heard before; an outcome that came as it was had none.
    #[test]
    fn what_waits_takes_the_notice_that_showed_it_and_no_other() {
        let notice = |text: &str| json!({"text": "Settled", "conclusion": {"conversation": PAGE, "from": "Bo", "text": text, "level": "allow"}});
        for (waits, capsule) in [("Green.", Some("green")), ("As it came.", None)] {
            let db = Before::new().page(PAGE, 1, &["a", "b"], &json!({}));
            db.say("green", "a", ("notice", 1), &notice("Green.")).say("blue", "a", ("notice", 2), &notice("Blue."));
            let waiting = json!({"conversation": PAGE, "from": "Bo", "text": waits, "level": "allow"});
            db.keep(&format!("{WAITING}{}#4", fork_of(PAGE, "a")), &waiting);
            let store = db.opened();
            let record = store.record("a", &of_round(PAGE, 1)).expect("read").expect("a record");
            assert_eq!((record.capsule.as_deref(), record.news[0].text.as_str()), (capsule, waits));
            for shown in ["green", "blue"] {
                assert!(found(&store, shown).data["removed"].is_null(), "{waits}: {shown}");
            }
        }
    }

    /// A question that doesn't read is left out, as everywhere else: the host still starts.
    #[test]
    fn a_question_that_doesnt_read_holds_up_no_start() {
        let db = Before::new().page(PAGE, 1, &["a", "b"], &json!({}));
        db.say("fresh", PAGE, ("agent", 1), &asked("fresh", "queued", &json!({})));
        db.run("UPDATE kv SET v = '21' WHERE k = 'schema'", []).stops();
        db.run("INSERT INTO questions SELECT 'odd', page, round, asked_at, open, '{}' FROM questions", [])
            .run("UPDATE kv SET v = '22' WHERE k = 'schema'", []);
        let store = db.stops();
        assert_eq!(store.kv_get("schema"), Some(crate::store::SCHEMA.to_string()));
        assert!(store.question("fresh").expect("read").is_some());
    }

    /// The apps ask the page a message is on for the files sent with it, and its sides read them there.
    #[test]
    fn files_sent_on_a_page_are_with_the_one_it_went_into() {
        let fresh = || uuid::Uuid::new_v4().to_string();
        let sent = |id: &str| json!({"text": "read this", "attachments": [{"id": id, "name": "plan.txt", "size": 6}]});
        // Pages no other test has: a page's files are in the folder of its id, which each merge of that page clears.
        let (page, held) = (fresh(), fresh());
        let (old, new) = (uploads::data_root(&held), uploads::data_root(&page));
        for one_is_gone in [true, false] {
            let db = Before::new().page(&held, 1, &["a", "b"], &json!({"floor": "auto"}));
            let db = db.page(&page, 2, &["a", "b"], &json!({}));
            let plan = fresh();
            uploads::append(&old, &plan, "plan.txt", 0, b"Friday", true).expect("uploaded");
            db.say("with", &held, ("user", 1), &sent(&plan));
            if one_is_gone {
                db.say("without", &held, ("user", 2), &sent(&fresh()));
            }
            db.opened();
            assert_eq!(uploads::read(&new, &plan, 0, 10).expect("with its message"), (b"Friday".to_vec(), 6));
            assert_eq!(old.exists(), one_is_gone, "what couldn't be brought isn't thrown away");
        }
        std::fs::remove_dir_all(new).expect("clean up");
    }

    /// What its agent says next lands in the turn it is in, also where that turn said nothing yet.
    #[test]
    fn a_turn_that_runs_on_goes_on_under_the_number_it_has_on_the_page_now() {
        for said_something in [true, false] {
            let db = Before::new().page(HELD, 1, &["a", "b"], &json!({"floor": "auto"}));
            let db = db.page(PAGE, 2, &["a", "b"], &json!({}));
            db.say("one", HELD, ("agent", 1), &said("one")).say("two", HELD, ("agent", 2), &said("two"));
            db.say("asks", PAGE, ("agent", 1), &asked("r", "sent", &json!({})));
            if said_something {
                db.say("so far", PAGE, ("agent", 2), &json!({"text": "Looking", "author": "b"}));
            }
            db.speaks(PAGE, "b", &json!({"Request": "r"}));
            let store = db.opened();
            let kept = "SELECT json_extract(value, '$.turn') FROM durable WHERE kind = 'actor' AND key = ?1";
            let turn: i64 = store.db.locked().query_row(kept, [fork_of(PAGE, "b")], |r| r.get(0)).expect("kept");
            assert_eq!(turn, 4, "after two on the other page and one here");
            if said_something {
                assert_eq!(found(&store, "so far").turn, turn);
            }
        }
    }

    /// The host before gave the user's words their turns as they came. Only what was written during a turn that still
    /// runs is new, to the side in it.
    #[test]
    fn what_the_user_wrote_before_is_answered_no_second_time() {
        for speaks in [false, true] {
            let db = Before::new().page(PAGE, 1, &["a", "b"], &json!({}));
            db.say("asks", PAGE, ("agent", 1), &asked("r", if speaks { "sent" } else { "queued" }, &json!({})));
            db.say("mine", PAGE, ("user", 2), &json!({"text": "And the docs?"}));
            if speaks {
                db.speaks(PAGE, "b", &json!({"Request": "r"}));
            }
            let store = db.opened();
            let round = store.open_round(PAGE).expect("read").expect("a round");
            let wrote = found(&store, "mine").seq;
            assert!(round.since < wrote, "it is of the round");
            assert_eq!((round.side("a").read < wrote, round.side("b").read < wrote), (false, speaks));
        }
    }

    /// A pair may have been held in every talk it had: the page goes on, and what was said there stays held.
    #[test]
    fn a_page_that_is_the_only_one_of_its_pair_is_held_no_more_but_what_was_said_there_is() {
        let db = Before::new().page(HELD, 1, &["a", "b"], &json!({"floor": "someday"}));
        db.say("old", HELD, ("agent", 1), &said("held"));
        let store = db.opened();
        assert!(!store.bot(HELD).expect("read").expect("a row").deleted);
        let floor: Option<String> = store
            .db
            .locked()
            .query_row("SELECT json_extract(config, '$.conversation.floor') FROM bots WHERE id = ?1", [HELD], |r| {
                r.get(0)
            })
            .expect("read");
        assert_eq!(floor, None);
        assert_eq!(found(&store, "old").data[FIELD], "ask", "a level that doesn't read is Ask");
    }

    #[test]
    fn requests_under_way_go_on_where_a_restart_would_have_left_them() {
        let db = Before::new().page(PAGE, 1, &["a", "b"], &json!({}));
        let db = db.page(HELD, 1, &["b"], &json!({"peer": {"id": "rev@laptop", "name": "Rev on laptop"}}));
        let capsule = |incoming: bool, name: &str| json!({"text": "x", "conversation": {"id": PAGE, "name": name, "incoming": incoming, "status": "sent"}});
        db.say("before", PAGE, ("agent", 1), &said("hi"))
            .say("link", "a", ("notice", 1), &capsule(false, "Bo the builder"))
            .say("worked", PAGE, ("agent", 2), &asked("worked", "sent", &json!({"links": ["link"]})))
            .say("lost", PAGE, ("agent", 3), &asked("lost", "sent", &json!({})))
            .say("spoken", PAGE, ("agent", 4), &asked("spoken", "sent", &json!({})))
            .say("fresh", PAGE, ("agent", 5), &asked("fresh", "queued", &json!({"origin": HELD})))
            .say("told", PAGE, ("agent", 6), &asked("told", "completed", &json!({"relaying": true, "held": "ask"})))
            .say("reads", PAGE, ("agent", 7), &asked("reads", "completed", &json!({"relaying": true})))
            .say("away", HELD, ("agent", 1), &asked("away", "sent", &json!({"from": "rev@laptop"})))
            .say("sent", HELD, ("agent", 2), &asked("sent", "sent", &json!({"from": "b", "to": "rev@laptop"})));
        // `worked`'s task was handed out before `lost` was asked.
        db.keep(
            "work.b",
            &json!([
                {"id": "t", "status": "working", "createdAt": 2000, "chat": {"group": {"id": PAGE, "name": "x"}}},
                {"id": "u", "status": "working", "createdAt": 9000},
                {"id": "v", "status": "done", "createdAt": 9000, "chat": {"group": {"id": PAGE, "name": "x"}}},
                {"id": "w", "status": "done", "createdAt": 1000, "endedAt": 1500, "report": {"task": "w", "hops": 1}},
                {"id": "x", "status": "done", "createdAt": 2000, "chat": {"group": {"id": PAGE, "name": "x"}},
                    "report": {"task": "x", "outcome": {"Ok": "Green."}, "hops": 1}},
            ]),
        )
        .keep("reply.relaying.told", &json!("Green."))
        .speaks(PAGE, "a", &json!({"Reply": "reads"}))
        .speaks(PAGE, "b", &json!({"Request": "spoken"}));
        let store = db.opened();

        let question = |id: &str| store.question(id).expect("read").unwrap_or_else(|| panic!("no {id}"));
        let shown = |id: &str| found(&store, id).data["request"]["state"].clone();
        let round = store.open_round(PAGE).expect("read").expect("open");
        let before_it = found(&store, "worked").seq - 2;
        assert_eq!((round.n, round.since, round.opener.as_str()), (1, before_it, "a"), "from the oldest one on");

        let worked = question("worked");
        assert!(worked.waits() && worked.begun && worked.under_way.is_some());
        assert_eq!(worked.name, "Bo the builder", "as its asker's capsule names it");
        let divider = found(&store, round.divider.as_deref().expect("it shows where it began"));
        assert_eq!(divider.seq, round.since + 1, "right before its first message");
        let link = found(&store, "link").data;
        assert_eq!(link["conversationAnchor"], divider.id.as_str());
        assert_eq!((&link["conversation"]["bot"], &link["conversation"]["state"]), (&json!("b"), &json!("waiting")));
        let tasks: Value = serde_json::from_str(&store.kv_get("work.b").expect("a box")).expect("a box");
        assert_eq!(
            (&tasks[0]["askedFrom"][0]["question"], &tasks[1]["askedFrom"], &tasks[2]["askedFrom"]),
            (&json!("worked"), &Value::Null, &Value::Null)
        );
        assert_eq!(tasks[3]["report"]["at"], 1500, "what nobody has read yet was made as its task ended");
        let questions =
            |task: &Value| (task["askedFrom"][0]["question"].clone(), task["report"]["from"]["question"].clone());
        assert_eq!(questions(&tasks[3]), (Value::Null, Value::Null));
        assert_eq!(questions(&tasks[4]), (json!("worked"), json!("worked")), "and was made for it");

        let lost = question("lost");
        assert_eq!((lost.state, lost.reason, lost.heard), (State::Failed, Some(Reason::Restart), false));
        assert_eq!(lost.detail.as_deref(), Some(INTERRUPTED), "whoever asked hears why");
        assert_eq!(shown("lost"), "failed");

        let spoken = question("spoken");
        assert!(spoken.waits() && spoken.begun);
        let side = round.side("b");
        let turn = side.turn.expect("the turn its agent runs on with");
        assert_eq!(
            (turn.why, turn.question.as_deref(), turn.cut, turn.hops),
            (Cause::Question, Some("spoken"), false, 2)
        );
        assert_eq!((side.read, side.opened, round.level()), (1, false, Access::Auto));

        let fresh = question("fresh");
        assert!(fresh.waits() && !fresh.begun);
        assert_eq!(fresh.from, Some(Place { page: HELD.into(), round: 0 }));
        let lead = Lead::Request { who: "Another Codync bot, Ada,".into(), name: "Ada".into(), handle: "a".into() };
        assert_eq!(fresh.lead, Some(lead), "asked again as it was");

        let told = question("told");
        let held = Levels::of_others(Access::Ask);
        assert_eq!((told.state, told.answer.as_deref(), told.held), (State::Answered, Some("Green."), held));
        assert!(!told.heard && store.kv_get("reply.relaying.told").is_none());
        assert!(question("reads").heard, "the turn it was in runs on");

        assert!(store.question("away").expect("read").is_none(), "nobody waits for it here");
        assert_eq!(shown("away"), "failed");
        let sent = question("sent");
        assert_eq!((sent.reason, sent.back), (Some(Reason::Restart), Back::Home { home: "b".into(), bot: "b".into() }));
        let lines = |page: &str| {
            let rows = store.history(page, i64::MAX, 30).expect("read");
            rows.iter().filter(|e| e.data["text"] == INTERRUPTED).count()
        };
        assert_eq!((lines(PAGE), lines(HELD)), (1, 2), "each page says so");
    }

    /// That host showed a capsule for each question: a chat has one for all that the round asked, the newest.
    #[test]
    fn a_chat_has_one_capsule_for_all_that_a_round_asked() {
        let db = Before::new().page(PAGE, 1, &["a", "b"], &json!({}));
        let capsule = |name: &str| json!({"text": "x", "conversation": {"id": PAGE, "name": name, "status": "sent"}});
        for (n, turn) in [("1", 1), ("2", 2)] {
            let links = [format!("a{n}"), format!("b{n}")];
            db.say(&links[0], "a", ("notice", turn), &capsule("Bo"))
                .say(&links[1], "b", ("notice", turn), &capsule("Ada"))
                .say(n, PAGE, ("agent", turn), &asked(n, "queued", &json!({"links": links})));
        }
        let store = db.opened();
        let round = store.open_round(PAGE).expect("read").expect("open");
        for home in ["a", "b"] {
            let shown = store.history(home, i64::MAX, 10).expect("read");
            assert_eq!(shown.iter().map(|e| e.id.clone()).collect::<Vec<_>>(), [format!("{home}2")]);
            let record = store.record(home, &of_round(PAGE, round.n)).expect("read").expect("one");
            assert_eq!(record.capsule.as_deref(), Some(shown[0].id.as_str()));
            assert!(record.news.is_empty(), "nothing came of it yet");
        }
    }

    /// A client folds the talks that brought nothing: what a thread was told is none of them.
    #[test]
    fn what_a_thread_was_told_brought_it_something() {
        let db = Before::new().page(PAGE, 1, &["a", "b"], &json!({}));
        // As that host wrote them: `incoming` on each, and only an answer opens at a message.
        let told = |status: &str, anchor: Option<&str>| {
            let to = json!({"id": PAGE, "name": "Ada", "status": status, "incoming": true});
            json!({"text": "x", "from": "host", "conversation": to, "conversationAnchor": anchor})
        };
        let brief = format!("exchange:{PAGE}:assignment:t");
        db.say("brief", "b", ("user", 1), &told("completed", Some(&brief)))
            .say("later", "b", ("user", 2), &told("completed", None))
            .say("answered", "b", ("user", 3), &told("completed", Some("m1")))
            .say("failed", "b", ("user", 4), &told("failed", Some("m2")))
            .say("stopped", "b", ("user", 5), &told("cancelled", Some("m3")));
        // What it asked and still waits for.
        let asks =
            json!({"text": "x", "conversation": {"id": PAGE, "name": "Ada", "status": "sent", "incoming": false}});
        db.say("asks", "b", ("notice", 6), &asks).say(
            "q",
            PAGE,
            ("agent", 1),
            &json!({"text": "Which one?", "author": "b", "request": {
                "id": "q", "from": "b", "to": "a", "status": "queued", "hops": 1, "links": ["asks"]}}),
        );
        db.say("m3", PAGE, ("agent", 2), &asked("m3", "cancelled", &json!({})));
        let store = db.opened();
        assert_eq!(store.entry("m3").expect("there").data["request"]["state"], "stopped", "as the message itself says");
        let to = |id: &str| store.entry(id).expect("there").data["conversation"].clone();
        for (id, state) in [
            ("brief", Value::Null),
            ("later", Value::Null),
            ("answered", json!("answered")),
            ("failed", json!("failed")),
            ("stopped", json!("stopped")),
        ] {
            assert_eq!((&to(id)["brought"], &to(id)["state"]), (&json!(true), &state), "{id}");
        }
        assert_eq!((&to("asks")["brought"], &to("asks")["state"]), (&Value::Null, &json!("waiting")));
    }

    /// A 2.64.3 host (step 18) wrote one shape of capsule, never `from` the host and with no place it opens at; an answer
    /// it told a thread names no page.
    #[test]
    fn what_a_2_64_3_host_showed_of_a_talk_says_how_it_ended() {
        let states = [("completed", "answered"), ("failed", "failed"), ("cancelled", "stopped"), ("queued", "waiting")];
        let db = Before::new();
        db.run("UPDATE bots SET config = json_set(config, '$.threadOf', 'a') WHERE id = 'b'", []);
        let db =
            db.bot(PAGE, &json!({"name": "Ada and Cy", "kind": "group", "members": ["a", "c"], "conversation": {}}));
        let db = db.bot("c", &json!({"name": "Cy"}));
        for ((status, _), turn) in states.iter().zip(1..) {
            let mut links = Vec::new();
            for (chat, name, incoming) in [("a", "Cy", false), ("b", "Cy", false), ("c", "Ada", true)] {
                let link = format!("{status}-{chat}");
                let to = json!({"id": PAGE, "name": name, "status": status, "incoming": incoming});
                db.say(&link, chat, ("notice", turn), &json!({"text": "x", "style": "info", "conversation": to}));
                links.push(link);
            }
            let request = json!({"id": status, "from": "a", "to": "c", "status": status, "hops": 1, "links": links});
            let message = json!({"text": "x", "final": true, "author": "a", "request": request});
            db.say(status, PAGE, ("agent", turn), &message);
        }
        let told = json!({"text": "Green.", "from": "host", "botReply": true});
        db.say("told", "b", ("user", 9), &told);
        let store = db.opened_from("18");
        let data = |id: &str| store.entry(id).expect("there").data;
        for (status, state) in states {
            assert_eq!(data(status)["request"]["state"], state, "{status}: the message");
            for chat in ["a", "b", "c"] {
                assert_eq!(data(&format!("{status}-{chat}"))["conversation"]["state"], state, "{status}: {chat}");
            }
        }
        assert_eq!((&data("told")["text"], &data("told")["conversation"]), (&json!("Green."), &Value::Null));
    }

    /// What a side's turn ended with, ready for its home once its page was quiet. `more`: what else that says of it.
    fn ready(text: &str, submitted: bool, more: &Value) -> Value {
        let mut ready = json!({"topic": null, "title": null, "through": 1, "text": [text, submitted],
            "submissions": 1, "held": "allow", "hops": 1, "report": !submitted, "failed": false});
        ready.as_object_mut().expect("fields").extend(more.as_object().expect("fields").clone());
        ready
    }

    #[test]
    fn what_a_side_had_ready_waits_in_an_open_round_for_its_home() {
        let db = Before::new().page(PAGE, 1, &["a", "b"], &json!({}));
        db.say("m", PAGE, ("agent", 1), &said("hi"));
        let green = json!({"topic": "Build", "held": "auto", "hops": 3, "title": "Export", "failed": true});
        db.keep(&format!("conversation.ready.{}", fork_of(PAGE, "a")), &ready("Green.", true, &green));
        let store = db.opened();
        let round = store.open_round(PAGE).expect("read").expect("open");
        assert_eq!(round.side("b").owed, [] as [Owed; 0]);
        let side = round.side("a");
        assert_eq!(side.owed, [], "its own words, not the other side's");
        let record = store.record("a", &of_round(PAGE, 1)).expect("read").expect("a record");
        let news = &record.news[0];
        assert_eq!((news.how, news.from.as_str(), news.topic.as_deref()), (How::Now, "Bo", Some("Build")));
        assert_eq!((news.text.as_str(), news.level, news.hops), ("Green.", Access::Auto, 3));
        assert_eq!(round.conclusions[0].text, "Green.");
        assert_eq!(
            side.reported,
            Some(Reported { task: String::new(), title: "Export".into(), failed: true }),
            "the report it read"
        );
    }

    /// A pair's pages each settled by themselves: what a side had ready on more than one of them all goes home.
    #[test]
    fn what_a_side_had_ready_on_each_page_of_its_pair_is_kept() {
        let db = Before::new().page(PAGE, 1, &["a", "b"], &json!({}));
        let db = db.page(HELD, 2, &["a", "b"], &json!({"floor": "auto"}));
        let on = |page: &str, side: &str| format!("conversation.ready.{}", fork_of(page, side));
        db.keep(&on(PAGE, "a"), &ready("Green.", true, &json!({})))
            .keep(&on(HELD, "a"), &ready("Blue.", true, &json!({"held": "auto"})))
            .keep(&on(PAGE, "b"), &ready("Built: 42.", false, &json!({"title": "Build"})))
            .keep(&on(HELD, "b"), &ready("Bo replied: 7.", false, &json!({"held": "auto"})));
        let store = db.opened();
        let round = store.open_round(PAGE).expect("read").expect("open");
        assert_eq!(kept(&store, "a"), [("Blue.", Access::Auto), ("Green.", Access::Allow)].map(own));
        let side = round.side("b");
        let build = Some(Reported { task: String::new(), title: "Build".into(), failed: false });
        let report = Owed { report: build, ..owed(words("Built: 42.", Access::Allow, 1)) };
        assert_eq!(side.owed, [report, owed(words("Bo replied: 7.", Access::Auto, 1))]);
        assert_eq!(side.reported.map(|report| report.title).as_deref(), Some("Build"));
        assert_eq!(store.kv_prefix("conversation.ready."), [""; 0]);
    }

    /// An agent's shim knows its side by the page: the page a turn runs on takes its pair's others in, held or not.
    #[test]
    fn a_page_with_a_turn_under_way_takes_its_pairs_others_in() {
        let db = Before::new().page(PAGE, 1, &["a", "b"], &json!({}));
        let db = db.page(HELD, 2, &["a", "b"], &json!({"floor": "auto"}));
        db.say("free", PAGE, ("agent", 1), &said("free"))
            .say("asks", HELD, ("agent", 1), &asked("asks", "sent", &json!({})))
            .speaks(HELD, "b", &json!({"Request": "asks"}));
        let store = db.opened();
        let row = |id: &str| store.bot(id).expect("read");
        assert!(row(PAGE).expect("a page").deleted && !row(HELD).expect("a page").deleted);
        assert!(row(&fork_of(HELD, "b")).is_some(), "its fork is there for its agent");
        let turn = store.open_round(HELD).expect("read").expect("open").side("b").turn.expect("a turn");
        assert_eq!((turn.why, turn.question.as_deref()), (Cause::Question, Some("asks")));
        let asks = store.question("asks").expect("read").expect("asked");
        assert!(asks.waits());
        assert_eq!(asks.level(), Access::Auto, "its answer is read no freer than it was asked");
        let rows = store.history(HELD, i64::MAX, 20).expect("read");
        let said = rows.iter().filter(|e| e.data["round"].is_null());
        let levels: Vec<_> = said.map(|e| (e.id.as_str(), e.data[FIELD].as_str())).collect();
        assert_eq!(levels, [("free", None), ("asks", Some("auto"))], "each held as it was");
    }

    /// What was kept for a side's session on the other page, such as one parked under another agent, is none of the turn
    /// that runs on: that session may know more than was said here.
    #[test]
    fn a_turn_that_runs_on_takes_over_nothing_of_its_sides_session_on_another_page() {
        let db = Before::new().page(PAGE, 1, &["a", "b"], &json!({}));
        let db = db.page(HELD, 2, &["a", "b"], &json!({"floor": "ask"}));
        let kept = |key: &str, page: &str| key.replace('_', &fork_of(page, "b"));
        let keys = ["fallback.on._", "fallback.session._.codex", "conversation.fork._", "background.hold._"];
        db.speaks(PAGE, "b", &json!({"Reply": "elsewhere"}))
            .keep(&kept("fallback.session._.claude", PAGE), &json!("s"));
        for key in keys {
            db.keep(&kept(key, HELD), &json!("held"));
        }
        let store = db.opened();
        let taken: Vec<_> = keys.iter().filter(|key| store.kv_get(&kept(key, PAGE)).is_some()).collect();
        assert!(taken.is_empty(), "{taken:?}");
        assert!(store.kv_get(&kept("fallback.session._.claude", PAGE)).is_some(), "its own is there");
    }

    /// Of a pair's two turns that run on, the one on the page that goes can't: its agent's shim knows that side by its
    /// page. No row is left for a host to wait for it by, and its question ends as one a restart cut off.
    #[test]
    fn a_turn_whose_page_goes_ends_with_the_host_before() {
        let db = Before::new().page(PAGE, 1, &["a", "b"], &json!({}));
        let db = db.page(HELD, 2, &["a", "b"], &json!({"floor": "ask"}));
        db.say("free", PAGE, ("agent", 1), &asked("free", "sent", &json!({})))
            .say("held", HELD, ("agent", 1), &asked("held", "sent", &json!({})))
            .speaks(PAGE, "b", &json!({"Request": "free"}))
            .speaks(HELD, "b", &json!({"Request": "held"}));
        let store = db.opened();
        assert_eq!([PAGE, HELD].map(|page| left_running(&store, &fork_of(page, "b"))), [true, false]);
        let ends = |id: &str| store.question(id).expect("read").expect("asked").reason;
        assert_eq!((ends("free"), ends("held")), (None, Some(Reason::Restart)));
    }

    /// A side's session, or work it handed out, may repeat what others told it in an earlier turn of the exchange. The
    /// next exchange starts a new session, which was told nothing, once the turn is over that the old one is in.
    #[test]
    fn what_a_side_had_been_told_holds_what_goes_on_there() {
        for (ended, began, speaks, holds) in [
            (None, None, false, true),
            (Some("1"), Some("1"), false, true),
            (Some("1"), None, false, false),
            (Some("1"), Some("0"), false, false),
            (Some("1"), Some("0"), true, true),
        ] {
            let db = Before::new().page(PAGE, 1, &["a", "b"], &json!({}));
            db.say("hi", PAGE, ("agent", 1), &said("hi"));
            db.say("works", PAGE, ("agent", 2), &asked("works", "sent", &json!({})));
            let task = json!({"id": "t", "status": "working", "createdAt": 9000, "chat": {"group": {"id": PAGE}}});
            db.keep("work.b", &json!([task]));
            let side = fork_of(PAGE, "b");
            db.keep(&format!("{OTHERS}{side}"), &json!("auto"));
            for (key, exchange) in [(format!("boundary.{PAGE}"), ended), (format!("started.{side}"), began)] {
                if let Some(exchange) = exchange {
                    db.keep(&format!("conversation.{key}"), &json!(exchange));
                }
            }
            if speaks {
                let free = json!({"delivery": {"Reply": "elsewhere"}, "read": "allow", "carried": "allow"});
                db.runs_on(PAGE, "b", &free);
            }
            let store = db.opened();
            let held = if holds { Access::Auto } else { Access::Allow };
            let works = store.question("works").expect("read").expect("asked");
            assert!(works.waits() && works.under_way.is_some());
            let case = format!("{ended:?} {began:?} {speaks}");
            assert_eq!(works.level(), held, "{case}: what its work comes to, in whatever round");
            assert_eq!(store.open_round(PAGE).expect("read").expect("open").level(), held, "{case}");
        }
    }

    /// Whoever asked may have repeated what others had told them. That holds their message for good, whoever answers,
    /// whoever reads the answer, and what goes on in the same exchange, also once that question is over.
    #[test]
    fn a_question_is_held_as_what_others_had_told_whoever_asked_it() {
        let on_its_way = json!({"others": "auto", "relaying": true});
        for (ended, goes_on) in [(None, Access::Ask), (Some("2"), Access::Auto)] {
            let db = Before::new().page(PAGE, 1, &["a", "b"], &json!({}));
            db.say("hi", PAGE, ("agent", 1), &said("hi"))
                .say("over", PAGE, ("agent", 2), &asked("over", "completed", &json!({"others": "ask"})))
                .say("fresh", PAGE, ("agent", 3), &asked("fresh", "queued", &json!({"others": "auto"})))
                .say("told", PAGE, ("agent", 4), &asked("told", "completed", &on_its_way));
            if let Some(entry) = ended {
                db.keep(&format!("conversation.boundary.{PAGE}"), &json!(entry));
            }
            let store = db.opened();
            let rows = store.history(PAGE, i64::MAX, 9).expect("read");
            let said = rows.iter().filter(|e| e.data["round"].is_null());
            let levels: Vec<Option<&str>> = said.map(|e| e.data[FIELD].as_str()).collect();
            assert_eq!(levels, [None, Some("ask"), Some("auto"), Some("auto")]);
            let level = |id: &str| store.question(id).expect("read").expect("asked").level();
            assert_eq!((level("fresh"), level("told")), (goes_on, Access::Auto), "{ended:?}");
            assert_eq!(store.open_round(PAGE).expect("read").expect("open").level(), goes_on, "{ended:?}");
        }
    }

    /// Whoever asked reads an answer on its way to them as strictly as what others said on the way to it, and why none
    /// comes only where that holds nobody.
    #[test]
    fn an_outcome_on_its_way_is_held_as_what_others_said_in_it() {
        for (level, held) in [("auto", Access::Auto), ("allow", Access::Allow)] {
            let db = Before::new().page(PAGE, 1, &["a", "b"], &json!({}));
            let outcome = json!({"relaying": true, "held": "allow", "heldOthers": level, "detail": "It broke."});
            db.say("told", PAGE, ("agent", 1), &asked("told", "completed", &outcome))
                .say("failed", PAGE, ("agent", 2), &asked("failed", "failed", &outcome))
                .keep(&format!("{RELAYING}told"), &json!("Green."));
            let store = db.opened();
            let question = |id: &str| store.question(id).expect("read").expect("asked");
            assert_eq!((question("told").level(), question("told").answer.as_deref()), (held, Some("Green.")));
            assert_eq!(question("failed").why(), (level == "allow").then_some("It broke."));
        }
    }

    /// Its round keeps it as what others had told that side is, and its home reads it no more freely.
    #[test]
    fn what_a_side_handed_on_is_kept_as_what_it_had_been_told() {
        let db = Before::new().page(PAGE, 1, &["a", "b"], &json!({}));
        for side in ["a", "b"] {
            db.keep(&format!("{OTHERS}{}", fork_of(PAGE, side)), &json!("ask"));
        }
        let draft = json!({"started": 7, "submission": {"text": "Blue."}});
        db.keep(&format!("conversation.ready.{}", fork_of(PAGE, "a")), &ready("Green.", true, &json!({})))
            .keep(&format!("conversation.draft.{}", fork_of(PAGE, "b")), &draft)
            .runs_on(PAGE, "b", &json!({"delivery": {"Reply": "elsewhere"}, "read": "allow"}));
        let store = db.opened();
        let round = store.open_round(PAGE).expect("read").expect("open");
        let levels: Vec<_> = round.conclusions.iter().map(|said| (said.by.as_str(), said.level)).collect();
        assert_eq!(levels, [("a", Access::Ask), ("b", Access::Ask)]);
        assert_eq!(
            (kept(&store, "a"), kept(&store, "b")),
            ([("Green.", Access::Ask)].map(own).to_vec(), [("Blue.", Access::Ask)].map(own).to_vec())
        );
    }

    /// So is what waits for a home, though that exchange is over by now, and on another of the pair's pages.
    #[test]
    fn a_conclusion_on_its_way_is_kept_as_what_its_side_had_been_told() {
        let db = Before::new().page(PAGE, 1, &["a", "b"], &json!({})).page(HELD, 2, &["a", "b"], &json!({}));
        for (page, told) in [(PAGE, "auto"), (HELD, "ask")] {
            db.keep(&format!("conversation.boundary.{page}"), &json!("1"));
            db.keep(&format!("{OTHERS}{}", fork_of(page, "a")), &json!(told));
        }
        let concluded =
            json!({"conversation": HELD, "from": "Bo", "topic": "Colours", "text": "Red.", "level": "allow"});
        db.keep(&format!("{WAITING}{}#1", fork_of(HELD, "a")), &concluded)
            .keep(&format!("conversation.topic.{PAGE}"), &json!("Build"));
        let store = db.opened();
        let record = store.rounds_over(PAGE, 1).expect("read").pop().expect("a record");
        assert_eq!(kept(&store, "a"), [("Red.", Access::Ask)].map(own));
        assert_eq!((record.conclusions[0].level, record.level()), (Access::Ask, Access::Ask));
        assert_eq!(record.topic.as_deref(), Some("Colours"), "as it was named itself");
    }

    /// The user's row for messages between this computer's bots holds such a turn, and that side's next ones there.
    #[test]
    fn a_turn_that_runs_on_under_this_computers_own_row_stays_under_it() {
        for (row, under_it) in [("ask", true), ("allow", false)] {
            let db = Before::new().page(PAGE, 1, &["a", "b"], &json!({}));
            db.runs_on(PAGE, "a", &json!({"delivery": {"Reply": "elsewhere"}, "row": row}));
            let round = db.opened().open_round(PAGE).expect("read").expect("open");
            assert_eq!((round.side("a").own_row, round.side("b").own_row), (under_it, false));
        }
    }

    /// Nothing may have been said since such a turn began, on a page that was held, or that takes one in whose side had
    /// been told something.
    #[test]
    fn a_turn_that_runs_on_is_held_as_its_page_was() {
        for (floor, told) in [(json!({"floor": "ask"}), None), (json!({}), Some("ask"))] {
            let db = Before::new().page(PAGE, 1, &["a", "b"], &floor);
            let db = db.page(HELD, 2, &["a", "b"], &json!({"floor": "auto"}));
            db.speaks(PAGE, "a", &json!({"Reply": "elsewhere"}));
            if let Some(told) = told {
                db.keep(&format!("{OTHERS}{}", fork_of(HELD, "b")), &json!(told));
            }
            let round = db.opened().open_round(PAGE).expect("read").expect("open");
            assert!(round.side("a").turn.is_some());
            assert_eq!(round.level(), Access::Ask, "{floor}");
        }
    }

    /// `codync-host install` opens the database while the host before still serves: what that one writes until it stops
    /// is moved too.
    #[test]
    fn what_the_host_before_writes_until_it_stops_is_moved_too() {
        let db = Before::new().page(PAGE, 1, &["a", "b"], &json!({"floor": "auto"}));
        db.say("m", PAGE, ("agent", 1), &said("hi")).run("UPDATE kv SET v = '21' WHERE k = 'schema'", []);
        drop(Store::open(&db.0).expect("opened by the installer"));
        db.say("late", PAGE, ("agent", 2), &said("late"))
            .say("writing", PAGE, ("agent", 2), &json!({"text": "so far", "final": false, "author": "a"}))
            .keep(&format!("conversation.ready.{}", fork_of(PAGE, "a")), &ready("Green.", true, &json!({})));
        let store = db.stops();
        assert_eq!(found(&store, "late").data[FIELD], "auto");
        assert_eq!(found(&store, "writing").data[FIELD], "auto", "its turn may run on and end with it");
        assert_eq!(kept(&store, "a"), [("Green.", Access::Allow)].map(own));
        assert_eq!(store.kv_get("schema"), Some(crate::store::SCHEMA.to_string()));
    }

    /// A host from before pages had a floor keeps the levels of its words beside them, also of those it writes until it
    /// stops.
    #[test]
    fn levels_the_host_before_kept_beside_its_words_until_it_stopped_count_too() {
        for (floor, late, held) in [(None, "auto", "auto"), (Some("auto"), "ask", "ask"), (Some("ask"), "auto", "ask")]
        {
            let talk = floor.map_or_else(|| json!({}), |floor| json!({"floor": floor}));
            let db = Before::new().page(PAGE, 1, &["a", "b"], &talk);
            db.say("m", PAGE, ("agent", 1), &asked("q", "completed", &json!({"level": late}))).say(
                "answer",
                PAGE,
                ("agent", 1),
                &said("hi"),
            );
            assert_eq!(found(&db.opened_from("18"), "answer").data[FIELD], held, "{floor:?}, {late}");
            let brought = Before::new().page(PAGE, 1, &["a", "b"], &talk);
            brought.say("m", PAGE, ("agent", 1), &said("hi"));
            brought.keep(&format!("conversation.ceiling.{PAGE}.elsewhere"), &json!(late));
            assert_eq!(found(&brought.opened_from("18"), "m").data[FIELD], held, "{floor:?}, {late}");
        }
    }

    fn words(text: &str, level: Access, hops: u8) -> Said {
        Said::of(text.into(), level, hops).expect("words")
    }

    /// `said`, an answer, as a page's first round owes it a home.
    fn owed(said: Said) -> Owed {
        Owed { said, round: 1, about: of_round(PAGE, 1), report: None, asked_on: vec![] }
    }

    /// What waits for `home` of the page's first round, and at which level it is read there, in the words' order.
    fn kept(store: &Store, home: &str) -> Vec<(String, Access)> {
        let record = store.record(home, &of_round(PAGE, 1)).expect("read").expect("a record");
        let mut kept: Vec<_> = record.news.into_iter().map(|news| (news.text, news.level)).collect();
        kept.sort_by(|a, b| a.0.cmp(&b.0));
        kept
    }

    fn own((text, level): (&str, Access)) -> (String, Access) {
        (text.to_owned(), level)
    }

    /// What a side handed on in the turn it is still in goes home, and so does what it had ready before.
    #[test]
    fn a_draft_of_the_turn_that_runs_on_goes_home_with_what_was_ready() {
        let db = Before::new().page(PAGE, 1, &["a", "b"], &json!({}));
        let draft = |started: i64| json!({"started": started, "submission": {"text": "Green."}});
        let ready = json!({"through": 1, "text": ["It builds.", true], "held": "allow", "hops": 1, "report": false});
        db.keep(&format!("conversation.draft.{}", fork_of(PAGE, "a")), &draft(7))
            .keep(&format!("conversation.ready.{}", fork_of(PAGE, "a")), &ready)
            .keep(&format!("conversation.draft.{}", fork_of(PAGE, "b")), &draft(6))
            .speaks(PAGE, "a", &json!({"Reply": "m"}))
            .speaks(PAGE, "b", &json!({"Request": "gone"}));
        let store = db.opened();
        let round = store.open_round(PAGE).expect("read").expect("open");
        assert_eq!(kept(&store, "a"), [("Green.", Access::Auto), ("It builds.", Access::Auto)].map(own));
        assert_eq!(round.side("a").turn.map(|turn| turn.why), Some(Cause::Answers));
        assert!(store.record("b", &of_round(PAGE, 1)).expect("read").is_none(), "an earlier turn's");
    }

    /// A chat asked and its side was reading the held answer: the chat still hears it, whatever that turn hands on. What
    /// another page asked is that page's.
    #[test]
    fn a_chat_is_owed_the_answer_its_side_was_reading() {
        for (more, hears) in [
            (json!({"relaying": true}), vec![owed(words("Bo replied: Green.", Access::Auto, 2))]),
            (json!({"relaying": true, "origin": PAGE}), vec![]),
        ] {
            let db = Before::new().page(PAGE, 1, &["a", "b"], &json!({}));
            db.say("q", PAGE, ("agent", 1), &asked("q", "completed", &more));
            db.runs_on(PAGE, "a", &json!({"delivery": {"Reply": "q"}, "fallback": "Bo replied: Green."}));
            let store = db.opened();
            assert_eq!(store.open_round(PAGE).expect("read").expect("open").side("a").owed, hears);
        }
    }

    #[test]
    fn side_rows_and_keys_that_rounds_replace_go() {
        let db = Before::new().page(PAGE, 1, &["a", "b"], &json!({}));
        let room = json!({"name": "Crew", "kind": "group", "members": ["a"]});
        let db = db.bot("room", &room).bot(&fork_of("room", "a"), &json!({"name": "Ada", "threadOf": "a"}));
        let (runs, rests, rooms) = (fork_of(PAGE, "a"), fork_of(PAGE, "b"), fork_of("room", "a"));
        for fork in [&runs, &rests, &rooms, &fork_of("gone", "a")] {
            db.keep(&format!("conversation.fork.{fork}"), &json!("sid"))
                .keep(&format!("group.chat.turns.{fork}"), &json!("2"));
        }
        for old in ["started", "settled", "boundary", "ceiling", "draft", "others"] {
            db.keep(&format!("conversation.{old}.x"), &json!("1"));
        }
        db.keep(&format!("context.{rests}.sid"), &json!("told"))
            .say("ask", "a", ("notice", 1), &json!({"conversation": {"id": PAGE, "lead": "asked", "status": "sent"}}))
            .speaks(PAGE, "a", &json!({"Reply": "m"}));
        let store = db.opened();
        let there = |id: &str| store.bot(id).expect("read").is_some();
        assert!(there(&runs) && !there(&rests) && there(&rooms), "a fork still in a turn keeps its session");
        let mut keys = store.kv_prefix("conversation.");
        keys.extend(store.kv_prefix("group.chat."));
        keys.extend(store.kv_prefix("context."));
        keys.sort();
        let kept = [format!("conversation.fork.{runs}"), format!("conversation.fork.{rooms}")];
        assert_eq!(keys, kept);
        assert_eq!(found(&store, "ask").data["conversation"]["state"], "failed", "nobody holds that question any more");
        assert_eq!(store.kv_get("schema"), Some(crate::store::SCHEMA.to_string()));
    }

    /// Every message on a page of `CODYNC_UPGRADE_DB`, a copy of a real database at an older schema, stays at least as
    /// strict as it was with its page's level, and what named a page that went names the one it went into.
    #[test]
    #[ignore = "runs on a copy of a real database: CODYNC_UPGRADE_DB=<path>"]
    fn a_real_database_upgrades_and_reads_no_looser() {
        let path = PathBuf::from(std::env::var("CODYNC_UPGRADE_DB").expect("CODYNC_UPGRADE_DB"));
        let (before, was) = {
            let c = Connection::open(&path).expect("open");
            let version = kept_at(&c, "schema").expect("read");
            assert!(version.expect("a schema").parse::<i64>().expect("a number") < 22, "an older database");
            let floors = pages(&c).expect("pages");
            let mut was = Vec::new();
            for page in &floors {
                for (id, word) in pairs(
                    &c,
                    "SELECT id, COALESCE(json_extract(data, '$.level'), 'allow') FROM entries
                    WHERE bot_id = ?1 AND kind = 'agent' AND json_extract(data, '$.final') = 1",
                    [&page.id],
                )
                .expect("read")
                {
                    was.push((id, stricter(level(Some(&word)), page.floor.unwrap_or_default())));
                }
            }
            (floors, was)
        };
        let started = std::time::Instant::now();
        let store = start(&path);
        println!("upgraded in {:?}: {} pages, {} messages", started.elapsed(), before.len(), was.len());
        for (id, held) in &was {
            let now = level(found(&store, id).data[FIELD].as_str());
            assert_eq!(stricter(now, *held), now, "{id} reads at {now:?}, was {held:?}");
        }
        let c = store.db.locked();
        let after = pages(&c).expect("pages");
        let gone: Vec<&Page> = before.iter().filter(|page| after.iter().all(|now| now.id != page.id)).collect();
        println!("{} pages went into others; {} rounds are open", gone.len(), {
            let open = "SELECT COUNT(*) FROM rounds WHERE state = 'open'";
            c.query_row(open, [], |r| r.get::<_, i64>(0)).expect("read")
        });
        for page in gone {
            for (table, column) in [("entries", "data"), ("entries", "id"), ("kv", "k"), ("kv", "v")] {
                let named = format!("SELECT COUNT(*) FROM {table} WHERE instr({column}, ?1) > 0");
                assert_eq!(
                    c.query_row(&named, [&page.id], |r| r.get::<_, i64>(0)).expect("read"),
                    0,
                    "{table}.{column}"
                );
            }
        }
        let sides = pairs(&c, "SELECT id, id FROM bots WHERE id GLOB 'groupchat-*' AND deleted = 0", []).expect("read");
        let of_pages = sides.iter().filter(|(id, _)| after.iter().any(|page| id.contains(&page.id))).count();
        println!("{of_pages} side rows of pages are left (forks still in a turn)");
    }
}
