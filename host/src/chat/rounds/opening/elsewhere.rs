//! Turns in a group across computers. What one of a side on another computer reads (`chat::group::across::members`): the
//! newest messages as data ([`data`]), which that computer checks and makes its own prompt of
//! (`chat::group::across::prompt`). And how a bot here talks in such a group of another computer ([`how`]).

use super::{FROM_GROUP, LINE_CHARS, Past, TALK, Told};
use crate::chat::group::across::files::Named;
use crate::chat::group::{self, HISTORY_LINES, WITHHELD};
use crate::chat::team::{conclusion, conversation};
use crate::hub::Hub;
use crate::store::rounds::Round;
use crate::store::{Entry, EntryKind};
use codync_agent::acp::truncate;
use serde_json::{Value, json};

/// The most of all the messages, in bytes: a call holds far more, but a turn reads them each time.
const MAX_BYTES: usize = 64 * 1024;

/// How `name` talks in the group its turn is for, whose computer sends what is said there with each turn.
// interface-text-ok: the agent reads it
pub(super) fn how(name: &str) -> String {
    format!(
        "You are {name}, here to talk for your own chat, in a group on another of the user's computers.\n{TALK}\n\
         {FROM_GROUP}\nYou may answer from what you know of your own chat with the user: share what is needed there and \
         no more."
    )
}

/// The messages `told`'s turn answers.
fn asked<'a>(told: &Told<'a>) -> &'a [String] {
    told.question.map_or(told.words, |question| std::slice::from_ref(&question.entry))
}

/// `lines`, before which `before` more were said, with what the turn answers in its place however much was said since:
/// its computer takes no turn without it. It reads the newest [`HISTORY_LINES`], so the oldest others give way.
pub(super) fn with_asked(hub: &Hub, told: &Told<'_>, mut lines: Vec<Entry>, mut before: i64) -> (Vec<Entry>, i64) {
    let asked = asked(told);
    let missing = asked.iter().filter(|id| lines.iter().all(|e| e.id != **id));
    let missing: Vec<Entry> = missing.filter_map(|id| hub.store.entry(id)).collect();
    if missing.is_empty() {
        return (lines, before);
    }
    before -= i64::try_from(missing.len()).unwrap_or(i64::MAX);
    lines.extend(missing);
    lines.sort_by_key(|e| e.seq);
    while lines.len() > usize::try_from(HISTORY_LINES).unwrap_or(usize::MAX) {
        lines.remove(lines.iter().position(|e| !asked.contains(&e.id)).unwrap_or(0));
        before += 1;
    }
    (lines, before.max(0))
}

/// What `told`'s side reads of `lines`, before which `before` more were said. `rounds`: the page's before this one.
pub(super) fn data(
    hub: &Hub,
    told: &Told<'_>,
    lines: &[Entry],
    before: i64,
    rounds: &[Round],
    past: &mut Past,
) -> String {
    let asks = |e: &Entry| asked(told).contains(&e.id);
    let mut withheld = 0;
    let mut messages: Vec<Value> = Vec::new();
    for e in lines {
        let hold = (e.seq <= told.round.since && !asks(e)).then(|| past.hold_of(hub, rounds, e));
        let reads = group::covers(hold, e);
        withheld += usize::from(!reads);
        messages.push(message(hub, told, e, hold.map(|_| LINE_CHARS), reads, asks(e)));
    }
    group::count_withheld(hub, withheld);
    // The oldest go first where they are too long together, never what the turn answers.
    let mut size: usize = messages.iter().map(size_of).sum();
    let mut dropped = 0;
    messages.retain(|message| {
        let goes = size > MAX_BYTES && message["asks"] != true;
        if goes {
            size -= size_of(message);
            dropped += 1;
        }
        !goes
    });
    // Where the turn stands among what that computer shows of the group.
    let at = lines.iter().filter(|e| asks(e)).map(|e| e.seq).max().unwrap_or(told.round.since);
    let panel = told.words.last().and_then(|words| told.round.panel(words));
    let with: Vec<Value> = group::members(hub, told.talk)
        .iter()
        .filter(|side| side.id != told.me.id)
        .map(|side| json!({"name": conversation::seen(hub, told.talk, told.me, &side.id), "about": side.description}))
        .collect();
    json!({
        "about": told.talk.description, "with": with, "messages": messages, "earlier": before + dropped, "at": at,
        "apart": panel.is_some_and(|panel| panel.is_apart(&told.me.id)),
        "last": panel.is_some_and(|panel| panel.last.as_deref() == Some(&told.me.id)),
    })
    .to_string()
}

fn size_of(message: &Value) -> usize {
    message["text"].as_str().map_or(0, str::len)
}

/// One message, its words left out where the turn may not read them (`reads`), and cut after `clip`.
fn message(hub: &Hub, told: &Told<'_>, e: &Entry, clip: Option<usize>, reads: bool, asks: bool) -> Value {
    let author = e.data["author"].as_str().unwrap_or_default();
    let words = e.data["text"].as_str().unwrap_or_default();
    let by_user = e.kind == EntryKind::User.as_str();
    let text = match clip {
        _ if !reads => WITHHELD.to_owned(),
        _ if by_user => words.to_owned(),
        Some(clip) => truncate(&conclusion::outward(words), clip),
        None => conclusion::outward(words),
    };
    let from = match author {
        _ if by_user => "user".to_owned(),
        author if author == told.me.id => format!("{} (you)", told.me.name),
        author => conversation::seen(hub, told.talk, told.me, author),
    };
    let mut message = json!({"from": from, "text": text, "asks": asks});
    if reads && let Some(quoted) = e.data["replyTo"]["text"].as_str() {
        message["quotes"] = quoted.into();
    }
    if reads && by_user {
        // That computer fetches them for its bot.
        message["files"] = json!(Named::of(&e.data["attachments"]));
    }
    message
}
