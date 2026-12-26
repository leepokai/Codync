//! Step 23: what a round leaves behind is its record (`store::rounds::records`,
//! docs/features/conversations/records.md). A host before put a capsule in both sides' chats for each question, kept a
//! round's conclusions beside its last message, and what a home hadn't read of them under keys of their own. In one
//! transaction, once that host stopped (`Store::take_over`):
//!
//! - a message and a capsule say how they stand in the one set of states ([`states`]);
//! - a conclusion that was shown in a home is a capsule as any other ([`shown`]), and one shown beside a message of its
//!   page is an entry of its own behind it ([`cards`]);
//! - each home has one record for a round and one for each piece of work it handed out ([`records`]), with what it hasn't
//!   read ([`waiting`]);
//! - what a side had handed on in a round that is still open waits for its home ([`said`]);
//! - such a round has its divider before its first message ([`dividers`]), and a capsule says whose mark it shows
//!   ([`marks`]).

use super::super::rounds::records::{How, News, Record, of_round, of_work};
use super::super::rounds::{Change, Concluded, Question, Said};
use super::super::{EntryKind, Lane, group_chat_member, next_rev};
use crate::access::{Level, stricter};
use crate::chat::group::chats;
use anyhow::Result;
use codync_network::Access;
use rusqlite::{Connection, OptionalExtension, Params, Transaction, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// Where a conclusion waited for its home: by the fork that handed it on, its round and the round's last message, or by
/// the bot whose chat it came to by itself and the task or question it was of.
pub(super) const WAITING: &str = "conversation.conclusion.";
/// Where a page's conclusions were kept, by the page and the message they showed beside.
const CARDS: &str = "conversation.cards.";

/// A conclusion as it waited for its home.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Conclusion {
    pub conversation: String,
    pub from: String,
    #[serde(default)]
    pub topic: Option<String>,
    pub text: String,
    pub level: Access,
    #[serde(default)]
    pub work: bool,
    #[serde(default)]
    pub hops: u8,
}

/// `said`, which the fork of `member` handed on in round `n` of `page`, waits for its home as any conclusion that did,
/// for the next step ([`waiting`]). `title`: the task whose report it had read.
pub(super) fn waits(c: &Connection, page: &str, member: &str, n: i64, title: Option<&str>, said: &Said) -> Result<()> {
    let config = setup(c, page)?.unwrap_or_default();
    let mut members = config["members"].as_array().into_iter().flatten().filter_map(Value::as_str);
    let other = members.find(|other| *other != member).map(|other| setup(c, other)).transpose()?.flatten();
    let work = other.as_ref().is_some_and(|other| other["threadOf"] == member);
    let peer = config["conversation"]["peer"]["name"].as_str();
    let name = peer.or_else(|| other.as_ref().unwrap_or(&config)["name"].as_str());
    let conclusion = Conclusion {
        conversation: page.to_owned(),
        from: title.filter(|_| work).or(name).unwrap_or_default().to_owned(),
        topic: said.topic.clone(),
        text: said.text.clone(),
        level: said.level,
        work,
        hops: said.hops,
    };
    let key = format!("{WAITING}{}#{n}#{}", chats::id(page, member), uuid::Uuid::new_v4());
    c.execute("INSERT INTO kv(k, v) VALUES(?1, ?2)", [key, serde_json::to_string(&conclusion)?])?;
    Ok(())
}

fn pairs(c: &Connection, sql: &str, with: impl Params) -> Result<Vec<(String, String)>> {
    let mut st = c.prepare(sql)?;
    Ok(st.query_map(with, |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?)
}

/// Writes `data` on entry `id`, which the clients read again; what it says is no newer than it was.
fn rewrite(c: &Connection, id: &str, data: &Value) -> Result<()> {
    c.execute(
        "UPDATE entries SET data = json_set(?2, '$.contentRev', COALESCE(json_extract(data, '$.contentRev'), rev)),
           rev = ?3 WHERE id = ?1",
        params![id, data.to_string(), next_rev(c)?],
    )?;
    Ok(())
}

pub(super) fn migrate(tx: &Transaction<'_>) -> Result<()> {
    states(tx)?;
    let shown = shown(tx)?;
    said(tx)?;
    let mut c = Change::on(tx);
    dividers(tx, &mut c)?;
    records(tx, &mut c)?;
    waiting(tx, &c, shown)?;
    cards(tx, &mut c)?;
    marks(tx)?;
    tx.execute("INSERT INTO kv(k, v) VALUES('schema', '23') ON CONFLICT(k) DO UPDATE SET v = '23'", [])?;
    Ok(())
}

/// The state that `status` was the word for: of a request, or of work handed out.
fn state(status: &Value, work: bool) -> &'static str {
    match status.as_str() {
        Some("queued" | "sent") => "waiting",
        Some("completed") if work => "done",
        Some("completed") => "answered",
        Some("cancelled") => "stopped",
        _ => "failed",
    }
}

fn states(tx: &Transaction<'_>) -> Result<()> {
    let rows = pairs(
        tx,
        "SELECT id, data FROM entries WHERE json_valid(data)
           AND (json_type(data, '$.request.status') = 'text' AND json_type(data, '$.request.from') = 'text'
                OR json_type(data, '$.conversation.status') = 'text')",
        [],
    )?;
    for (id, data) in rows {
        let mut data: Value = serde_json::from_str(&data)?;
        if let Some(request) = data["request"].as_object_mut()
            && request.contains_key("from")
            && let Some(status) = request.remove("status")
        {
            request.insert("state".into(), state(&status, false).into());
        }
        // What a thread was told brought it something: an answer, which opens at the message it answers, or its bot's
        // words, which nobody answers and which open at their copy on the page, if they say where. That host called both
        // `incoming`.
        let told = data["from"] == "host";
        let answers = data["conversationAnchor"].as_str().is_some_and(|at| !at.starts_with("exchange:"));
        if let Some(to) = data["conversation"].as_object_mut() {
            let handed_out = to.get("lead").is_some_and(|lead| lead == "handedOut");
            if told {
                to.insert("brought".into(), true.into());
            }
            if let Some(status) = to.remove("status").filter(|_| !told || answers) {
                to.insert("state".into(), state(&status, handed_out).into());
            }
            to.remove("lead");
            to.remove("incoming");
            if handed_out {
                to.insert("work".into(), true.into());
            }
        }
        rewrite(tx, &id, &data)?;
    }
    Ok(())
}

/// Whether page `id` is still there.
fn is_there(c: &Connection, id: &str) -> Result<bool> {
    let sql = "SELECT EXISTS(SELECT 1 FROM bots WHERE id = ?1 AND deleted = 0)";
    Ok(c.query_row(sql, [id], |r| r.get(0))?)
}

/// A conclusion that was shown in a home: its entry there, the page it is of and its words.
struct Shown {
    entry: String,
    home: String,
    page: String,
    text: String,
}

/// What a home was shown of a conclusion leads to its page as its other capsules do, and shows the words by itself only
/// where that page is gone. Answers what each one showed.
fn shown(tx: &Transaction<'_>) -> Result<Vec<Shown>> {
    let mut all = Vec::new();
    let rows = pairs(
        tx,
        "SELECT id, data FROM entries WHERE json_valid(data)
           AND json_type(data, '$.conclusion.from') = 'text' AND json_type(data, '$.conclusion.text') = 'text'",
        [],
    )?;
    for (id, data) in rows {
        let mut data: Value = serde_json::from_str(&data)?;
        let Some(conclusion) = data.as_object_mut().and_then(|data| data.remove("conclusion")) else { continue };
        let word = |key: &str| conclusion[key].as_str().unwrap_or_default().to_owned();
        if let Some(home) = home_of(tx, &id)? {
            all.push(Shown { entry: id.clone(), home, page: word("conversation"), text: word("text") });
        }
        let page = conclusion["conversation"].as_str().filter(|page| !page.is_empty());
        let page = page.map(|page| Ok::<_, anyhow::Error>(is_there(tx, page)?.then_some(page))).transpose()?.flatten();
        let state = if conclusion["failed"] == true { "failed" } else { "answered" };
        let mut to = json!({
            "id": page, "name": conclusion["from"], "state": state, "level": conclusion["level"], "brought": true,
        });
        if conclusion["topic"].is_string() {
            to["topic"] = conclusion["topic"].clone();
        }
        if page.is_none() {
            to["words"] = conclusion["text"].clone();
        }
        if data["conversationAnchor"].is_null() && conclusion["anchor"].is_string() {
            data["conversationAnchor"] = conclusion["anchor"].clone();
        }
        data["conversation"] = to;
        rewrite(tx, &id, &data)?;
    }
    Ok(all)
}

/// What a side had handed on in a round that is still open goes home now, and stands for what it had read there.
fn said(tx: &Transaction<'_>) -> Result<()> {
    // A page has one open round at most.
    for (page, round) in pairs(tx, "SELECT page, data FROM rounds WHERE state = 'open'", [])? {
        // One that doesn't read is left out wherever a round is read.
        let Ok(mut round) = serde_json::from_str::<Value>(&round) else { continue };
        let n = round["n"].as_i64().unwrap_or_default();
        let mut concluded = Vec::new();
        for (member, side) in round["sides"].as_object_mut().into_iter().flatten() {
            let said = side.as_object_mut().and_then(|side| side.remove("said"));
            let said = said.and_then(|said| serde_json::from_value::<Vec<Said>>(said).ok()).unwrap_or_default();
            if said.is_empty() {
                continue;
            }
            let title = side["reported"]["title"].as_str().map(str::to_owned);
            for said in said {
                waits(tx, &page, member, n, title.as_deref(), &said)?;
                concluded.push(json!(Concluded { by: member.clone(), text: said.text, level: said.stamp }));
            }
            if let Some(owed) = side["owed"].as_array_mut() {
                owed.retain(|owed| owed["round"] != n);
            }
        }
        if concluded.is_empty() {
            continue;
        }
        match round["conclusions"].as_array_mut() {
            Some(before) => before.extend(concluded),
            None => round["conclusions"] = concluded.into(),
        }
        tx.execute("UPDATE rounds SET data = ?2 WHERE page = ?1 AND state = 'open'", [&page, &round.to_string()])?;
    }
    Ok(())
}

/// Each round that is still open shows where it began: before its first message.
fn dividers(tx: &Transaction<'_>, c: &mut Change<'_>) -> Result<()> {
    for (page, _) in pairs(tx, "SELECT page, state FROM rounds WHERE state = 'open'", [])? {
        let Some(mut round) = c.open_round(&page)? else { continue };
        let divider = match round.divider.take() {
            Some(divider) => divider,
            None => c.divider(&page, round.n)?,
        };
        let first = "SELECT turn FROM entries WHERE bot_id = ?1 AND seq > ?2 AND id <> ?3 ORDER BY seq LIMIT 1";
        let first: Option<i64> = tx.query_row(first, params![page, round.since, divider], |r| r.get(0)).optional()?;
        if let Some(turn) = first {
            tx.execute("UPDATE entries SET turn = ?2 WHERE id = ?1", params![divider, turn])?;
        }
        move_behind(tx, &page, round.since, std::slice::from_ref(&divider))?;
        // Where its sides stand on the page moved along.
        let Some(mut round) = c.open_round(&page)? else { continue };
        round.divider = Some(divider);
        c.save_round(&round)?;
    }
    Ok(())
}

/// Where a capsule of round `n` of `page` opens it: at its divider, or at `entry` where it has none.
fn opens_at(tx: &Connection, page: &str, n: i64, entry: &str) -> Result<String> {
    let sql = "SELECT json_extract(data, '$.divider') FROM rounds WHERE page = ?1 AND n = ?2";
    let divider: Option<String> = tx.query_row(sql, params![page, n], |r| r.get(0)).optional()?.flatten();
    Ok(divider.unwrap_or_else(|| entry.to_owned()))
}

/// The setup of row `id`, when it is there.
fn setup(tx: &Connection, id: &str) -> Result<Option<Value>> {
    let sql = "SELECT config FROM bots WHERE id = ?1 AND json_valid(config)";
    let config: Option<String> = tx.query_row(sql, [id], |r| r.get(0)).optional()?;
    Ok(config.map(|config| serde_json::from_str(&config)).transpose()?)
}

/// A capsule names the bot on the other side of its page, or whose thread that is, where that is one of this computer's.
fn marks(tx: &Transaction<'_>) -> Result<()> {
    let sql = "SELECT id, bot_id FROM entries WHERE json_valid(data)
                 AND json_type(data, '$.conversation.id') = 'text' AND json_type(data, '$.conversation.bot') IS NULL";
    for (id, home) in pairs(tx, sql, [])? {
        let data: String = tx.query_row("SELECT data FROM entries WHERE id = ?1", [&id], |r| r.get(0))?;
        let mut data: Value = serde_json::from_str(&data)?;
        let Some(page) = data["conversation"]["id"].as_str().map(|page| setup(tx, page)).transpose()?.flatten() else {
            continue;
        };
        if !page["conversation"]["peer"].is_null() {
            continue;
        }
        let members = page["members"].as_array().into_iter().flatten().filter_map(Value::as_str);
        let Some(other) = members.into_iter().find(|member| *member != home) else { continue };
        let owner = setup(tx, other)?.and_then(|other| Some(other["threadOf"].as_str()?.to_owned()));
        data["conversation"]["bot"] = owner.unwrap_or_else(|| other.to_owned()).into();
        rewrite(tx, &id, &data)?;
    }
    Ok(())
}

/// The capsule `entry` of `home`, which record `id` of it on `page` has from now on. One that it had before gives way.
fn take_in(c: &Change<'_>, tx: &Connection, home: &str, id: &str, page: &str, entry: &str) -> Result<()> {
    let mut record = c.record(home, id)?.unwrap_or_else(|| Record::new(home, id));
    page.clone_into(&mut record.page);
    if let Some(before) = record.capsule.replace(entry.to_owned()).filter(|before| before != entry) {
        let data: String = tx.query_row("SELECT data FROM entries WHERE id = ?1", [&before], |r| r.get(0))?;
        let mut data: Value = serde_json::from_str(&data)?;
        data["removed"] = true.into();
        rewrite(tx, &before, &data)?;
    }
    c.save_record(&record)
}

/// The home entry `id` is in, while it is there.
fn home_of(tx: &Connection, id: &str) -> Result<Option<String>> {
    Ok(tx.query_row("SELECT bot_id FROM entries WHERE id = ?1", [id], |r| r.get(0)).optional()?)
}

/// Each home's capsules of a round's questions become one, the newest, and so does that of each piece of work.
fn records(tx: &Transaction<'_>, c: &mut Change<'_>) -> Result<()> {
    for (id, data) in pairs(tx, "SELECT id, data FROM questions ORDER BY asked_at, rowid", [])? {
        // One that doesn't read is left out wherever a question is read, and holds up no start.
        let read = serde_json::from_str::<Value>(&data).and_then(|kept| {
            let question: Question = serde_json::from_value(kept.clone())?;
            Ok((kept, question))
        });
        let (kept, question) = match read {
            Ok(read) => read,
            Err(error) => {
                tracing::warn!(id, error = format!("{error:#}"), "a question doesn't read");
                continue;
            }
        };
        let record = of_round(&question.page, question.round);
        for link in kept["links"].as_array().into_iter().flatten().filter_map(Value::as_str) {
            if let Some(home) = home_of(tx, link)? {
                take_in(c, tx, &home, &record, &question.page, link)?;
                let data: String = tx.query_row("SELECT data FROM entries WHERE id = ?1", [link], |r| r.get(0))?;
                let mut data: Value = serde_json::from_str(&data)?;
                data["conversationAnchor"] = opens_at(tx, &question.page, question.round, &question.entry)?.into();
                rewrite(tx, link, &data)?;
            }
        }
        // Its message and its round's capsules say its state.
        c.save(&question)?;
    }
    for (key, tasks) in pairs(tx, "SELECT k, v FROM kv WHERE substr(k, 1, 5) = 'work.' AND json_valid(v)", [])? {
        let mut tasks: Vec<Value> = serde_json::from_str(&tasks).unwrap_or_default();
        let mut any = false;
        for task in tasks.iter_mut().filter_map(Value::as_object_mut) {
            let Some(capsule) = task.remove("capsule") else { continue };
            any = true;
            let (Some(capsule), Some(id)) = (capsule.as_str(), task.get("id").and_then(Value::as_str)) else {
                continue;
            };
            let page = "SELECT json_extract(data, '$.conversation.id') FROM entries WHERE id = ?1";
            let page: Option<String> = tx.query_row(page, [capsule], |r| r.get(0)).optional()?.flatten();
            if let Some((home, page)) = home_of(tx, capsule)?.zip(page) {
                take_in(c, tx, &home, &of_work(id), &page, capsule)?;
            }
        }
        if any {
            tx.execute("UPDATE kv SET v = ?2 WHERE k = ?1", [key, serde_json::to_string(&tasks)?])?;
        }
    }
    Ok(())
}

/// What waited for a home is in the record of the round or the work it came of, to be read at once.
fn waiting(tx: &Transaction<'_>, c: &Change<'_>, mut shown: Vec<Shown>) -> Result<()> {
    let rows = "SELECT k, v FROM kv WHERE substr(k, 1, length(?1)) = ?1 ORDER BY k";
    for (key, text) in pairs(tx, rows, [WAITING])? {
        tx.execute("DELETE FROM kv WHERE k = ?1", [&key])?;
        // One from before there were rounds has none: it is of its page's first (`into_rounds`).
        let of = key.strip_prefix(WAITING).and_then(|of| of.split_once('#'));
        let of = of.map(|(by, of)| (by, of.rsplit_once('#').map_or("1", |(of, _)| of)));
        let (Some((by, what)), Ok(said)) = (of, serde_json::from_str::<Conclusion>(&text)) else {
            tracing::warn!("a conclusion that waited for its home doesn't read");
            continue;
        };
        let (home, id) = match (group_chat_member(by), what.parse()) {
            (Some(home), Ok(n)) => (home, of_round(&said.conversation, n)),
            _ => (by, of_work(what)),
        };
        if !is_there(tx, home)? {
            continue;
        }
        // The notice that showed it is its capsule. An outcome that came as it was had none: the round's own stays.
        let of = |shown: &Shown| shown.home == home && shown.page == said.conversation && shown.text == said.text;
        if let Some(at) = shown.iter().rposition(of) {
            take_in(c, tx, home, &id, &said.conversation, &shown.swap_remove(at).entry)?;
        }
        // It may repeat what others had said in its round.
        let round = what.parse().ok().map(|n| c.round(&said.conversation, n)).transpose()?.flatten();
        let level = round.map_or(said.level, |round| stricter(said.level, round.level()));
        let mut record = c.record(home, &id)?.unwrap_or_else(|| Record::new(home, &id));
        said.conversation.clone_into(&mut record.page);
        let news = News::new(How::Now, &said.from, said.text, level);
        record.news.push(News { topic: said.topic, work: said.work, hops: said.hops, ..news });
        c.save_record(&record)?;
    }
    Ok(())
}

/// Each conclusion that showed beside a message of its page is an entry right behind it.
fn cards(tx: &Transaction<'_>, c: &mut Change<'_>) -> Result<()> {
    let rows = "SELECT k, v FROM kv WHERE substr(k, 1, length(?1)) = ?1 ORDER BY k";
    for (key, cards) in pairs(tx, rows, [CARDS])? {
        tx.execute("DELETE FROM kv WHERE k = ?1", [&key])?;
        let Some((page, beside)) = key.strip_prefix(CARDS).and_then(|of| of.split_once('.')) else { continue };
        let at = "SELECT seq, turn, data FROM entries WHERE id = ?1 AND bot_id = ?2";
        let at = tx.query_row(at, [beside, page], |r| Ok((r.get(0)?, r.get(1)?, r.get::<_, String>(2)?)));
        let Some((seq, turn, data)) = at.optional()? else { continue };
        let mut data: Value = serde_json::from_str(&data)?;
        if let Some(data) = data.as_object_mut() {
            data.remove("hasReports");
        }
        rewrite(tx, beside, &data)?;
        let mut added = Vec::new();
        for card in serde_json::from_str::<Vec<Value>>(&cards).unwrap_or_default() {
            let level = Level::parse(card["level"].as_str().unwrap_or("allow")).unwrap_or(Level::Ask);
            let conclusion = json!({
                "home": card["home"], "to": card["to"], "topic": card["topic"], "text": card["text"],
                "level": level.word(),
            });
            let data = json!({"text": "", "style": "info", "conclusion": conclusion});
            added.push(c.add(&Lane::main(page), EntryKind::Notice, turn, &data)?);
        }
        move_behind(tx, page, seq, &added)?;
    }
    Ok(())
}

/// The entries `added` at the end of `page` go right behind the one at `seq`: what was said after it takes the later
/// places, and what a round knows of its page by place moves along.
fn move_behind(tx: &Transaction<'_>, page: &str, seq: i64, added: &[String]) -> Result<()> {
    if added.is_empty() {
        return Ok(());
    }
    let sql = "SELECT seq, id FROM entries WHERE bot_id = ?1 AND seq > ?2 ORDER BY seq";
    let later: Vec<(i64, String)> = tx
        .prepare(sql)?
        .query_map(params![page, seq], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let said = || later.iter().filter(|(_, id)| !added.contains(id));
    let order: Vec<&String> = added.iter().chain(said().map(|(_, id)| id)).collect();
    // Below zero until each has its place: no two may have the same.
    for (id, (place, _)) in order.iter().zip(&later) {
        tx.execute("UPDATE entries SET seq = -?2 WHERE id = ?1", params![id, place])?;
    }
    tx.execute("UPDATE entries SET seq = -seq WHERE bot_id = ?1 AND seq < 0", [page])?;
    let places: Vec<(i64, i64)> = said().zip(&later[added.len()..]).map(|((was, _), (now, _))| (*was, *now)).collect();
    for (_, id) in said() {
        let data: String = tx.query_row("SELECT data FROM entries WHERE id = ?1", [id], |r| r.get(0))?;
        rewrite(tx, id, &serde_json::from_str(&data)?)?;
    }
    // The newest place at or before `was` is where all up to it are now.
    let now = |was: i64| {
        let last = places.iter().rfind(|(before, _)| *before <= was).map(|(_, now)| *now);
        last.unwrap_or(was)
    };
    let rounds = pairs(tx, "SELECT CAST(n AS TEXT), data FROM rounds WHERE page = ?1", [page])?;
    for (n, data) in rounds {
        let mut round: Value = serde_json::from_str(&data)?;
        if let Some(since) = round["since"].as_i64() {
            round["since"] = now(since).into();
        }
        for side in round["sides"].as_object_mut().into_iter().flat_map(serde_json::Map::values_mut) {
            if let Some(read) = side["read"].as_i64() {
                side["read"] = now(read).into();
            }
        }
        let sql = "UPDATE rounds SET data = ?3 WHERE page = ?1 AND n = CAST(?2 AS INTEGER)";
        tx.execute(sql, [page, &n, &round.to_string()])?;
    }
    Ok(())
}
