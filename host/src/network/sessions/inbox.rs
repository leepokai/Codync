//! Reading a mailbox without losing mail: a read returns its letters with a `cursor`, and they stay until a later read
//! acknowledges it (docs/plans/cloud-assistant-addresses.md §2). A letter returned but never acknowledged (the answer
//! never reached its reader: a dropped cloud call, an MCP server that died) comes back once more, marked `again`, and
//! goes a day after that. A session's own MCP server acknowledges each read as soon as it wrote the result; a cloud
//! assistant passes the cursor back with its next read, and a read it made without one is acknowledged by its next.

use super::{DAY_MS, Mail, Sessions, kept_for, load, load_mail, save_mail};
use crate::LockExt;
use crate::store::{Store, now_ms};
use anyhow::Result;
use serde::{Deserialize, Serialize};

/// How long a returned letter waits for its read's acknowledgment before it counts as unread again.
const UNACKED_GRACE_MS: i64 = 60 * 1000;

impl Mail {
    /// Waiting to be read at `now` (Unix ms): what `unread` counts and hooks tell of. Never returned by a read, or
    /// returned a while ago by one that still waits for its acknowledgment (its reader never got it: the next read
    /// returns it again); not one a read returned just now, nor one the next read acknowledges anyway.
    pub fn unread(&self, now: i64) -> bool {
        self.handed.as_ref().is_none_or(|h| !h.implicit && !self.again && now - h.at >= UNACKED_GRACE_MS)
    }
}

/// Drops `over` letters from a full mailbox, oldest first: those already read (only their acknowledgment waits),
/// then unread ones. The ids of the letters dropped unread.
pub(super) fn make_room(waiting: &mut Vec<Mail>, over: usize) -> Vec<String> {
    let mut read = 0;
    waiting.retain(|m| {
        let drop = read < over && m.handed.is_some();
        read += usize::from(drop);
        !drop
    });
    waiting.drain(..over - read).map(|m| m.id).collect()
}

/// The read that returned a letter.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Handed {
    pub cursor: String,
    pub at: i64,
    /// Made without a cursor by a reader that acknowledges by passing one back (the cloud): any later read
    /// acknowledges it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub implicit: bool,
}

/// Which letters a read returns.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Only<'a> {
    All,
    /// Bots' replies to the mailbox's own requests (`read_replies`).
    Replies,
    /// The reply to one request.
    Request(&'a str),
}

/// What a read asks for.
#[derive(Clone, Copy, Debug)]
pub struct Read<'a> {
    /// The cursors of earlier reads it acknowledges (`check_inbox`'s `cursor`; the cloud's names one per computer,
    /// comma-separated, and a cursor this mailbox never gave is ignored).
    pub acks: Option<&'a str>,
    pub only: Only<'a>,
    /// At most this many letters, and this many bytes of bodies (the first letter always fits).
    pub max: usize,
    pub max_bytes: usize,
    /// The reader passes cursors back itself (the cloud), rather than its MCP server acknowledging for it.
    pub cursors_back: bool,
}

/// What a read returned, and what it did to the mailbox.
#[derive(Debug, Default)]
pub struct Taken {
    pub letters: Vec<Mail>,
    /// What the next read passes back to acknowledge these; `None` when none were returned.
    pub cursor: Option<String>,
    /// Letters left for a later read (past `max` or `max_bytes`).
    pub more: usize,
    pub acked: usize,
    /// Returned a second time (`again`).
    pub redelivered: usize,
    /// Gone unacknowledged after a day, or unread past its time (`expire`).
    pub dropped: usize,
}

impl Sessions {
    /// Reads the mailbox at `key` as `read` asks.
    pub fn read(&self, store: &Store, key: &str, read: &Read<'_>) -> Result<Taken> {
        let taken = {
            let _one = self.lock.locked();
            let keep_ms = load(store).get(key).and_then(|s| kept_for(s.kind));
            let mut all = load_mail(store);
            let Some(waiting) = all.get_mut(key) else { return Ok(Taken::default()) };
            let taken = settle(waiting, read, keep_ms, now_ms());
            if waiting.is_empty() {
                all.remove(key);
            }
            if taken.acked + taken.dropped > 0 || taken.cursor.is_some() {
                save_mail(store, &all)?;
            }
            taken
        };
        Ok(taken)
    }

    /// Acknowledges the read `cursor` of the mailbox at `key` (its MCP server, once it wrote that read's result);
    /// how many letters that let go.
    pub fn ack(&self, store: &Store, key: &str, cursor: &str) -> Result<usize> {
        let _one = self.lock.locked();
        let mut all = load_mail(store);
        let Some(waiting) = all.get_mut(key) else { return Ok(0) };
        let before = waiting.len();
        waiting.retain(|m| m.handed.as_ref().is_none_or(|h| h.cursor != cursor));
        let acked = before - waiting.len();
        if waiting.is_empty() {
            all.remove(key);
        }
        if acked > 0 {
            save_mail(store, &all)?;
        }
        Ok(acked)
    }
}

/// Lets go of the letters past their time at `now`: returned twice and still unacknowledged a day after, or unread
/// for longer than `keep_ms` (`kept_for`). How many went. Every read, letter and count does this first, so an
/// abandoned mailbox keeps no more than its limits allow.
pub(super) fn expire(waiting: &mut Vec<Mail>, keep_ms: Option<i64>, now: i64) -> usize {
    let before = waiting.len();
    waiting.retain(|m| match &m.handed {
        Some(h) if m.again => now - h.at < DAY_MS,
        _ => keep_ms.is_none_or(|keep| now - m.at < keep),
    });
    before - waiting.len()
}

/// `read` on one mailbox's letters at `now`: acknowledges, drops what is past its time, then returns what is due.
fn settle(waiting: &mut Vec<Mail>, read: &Read<'_>, keep_ms: Option<i64>, now: i64) -> Taken {
    let acks: Vec<&str> = read.acks.unwrap_or_default().split(',').map(str::trim).filter(|c| !c.is_empty()).collect();
    let before = waiting.len();
    waiting.retain(|m| m.handed.as_ref().is_none_or(|h| !h.implicit && !acks.contains(&h.cursor.as_str())));
    let acked = before - waiting.len();
    let dropped = expire(waiting, keep_ms, now);
    let cursor = uuid::Uuid::new_v4().simple().to_string();
    // A read with no cursor, from a reader that passes them back, is acknowledged by its next read.
    let implicit = read.cursors_back && acks.is_empty();
    let mut taken = Taken { acked, dropped, ..Taken::default() };
    let mut bytes = 0;
    for m in waiting.iter_mut().filter(|m| wanted(m, read.only)) {
        // Returned before and still unacknowledged: once more, then it waits out its day.
        if m.handed.is_some() && m.again {
            continue;
        }
        let full =
            taken.letters.len() >= read.max || (!taken.letters.is_empty() && bytes + m.body.len() > read.max_bytes);
        if full {
            taken.more += 1;
            continue;
        }
        if m.handed.is_some() {
            m.again = true;
            taken.redelivered += 1;
        }
        m.handed = Some(Handed { cursor: cursor.clone(), at: now, implicit });
        bytes += m.body.len();
        taken.letters.push(m.clone());
    }
    if !taken.letters.is_empty() {
        taken.cursor = Some(cursor);
    }
    taken
}

fn wanted(m: &Mail, only: Only<'_>) -> bool {
    match only {
        Only::All => true,
        Only::Replies => m.status.is_some(),
        Only::Request(id) => m.status.is_some() && m.reply_to.as_deref() == Some(id),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::chat::team::RequestStatus;

    /// A session's mailbox: no limit on unread letters.
    fn settle(waiting: &mut Vec<Mail>, read: &Read<'_>, now: i64) -> Taken {
        super::settle(waiting, read, None, now)
    }

    fn letter(id: &str, body: &str) -> Mail {
        Mail { id: id.into(), from: "x".into(), body: body.into(), at: 0, ..Mail::default() }
    }

    fn read(acks: Option<&str>, cursors_back: bool) -> Read<'_> {
        Read { acks, only: Only::All, max: 20, max_bytes: 1000, cursors_back }
    }

    fn ids(t: &Taken) -> Vec<&str> {
        t.letters.iter().map(|m| m.id.as_str()).collect()
    }

    #[test]
    fn letters_stay_until_their_read_is_acknowledged() {
        let mut box_ = vec![letter("1", "a"), letter("2", "b")];
        let first = settle(&mut box_, &read(None, true), 10);
        assert_eq!(ids(&first), ["1", "2"]);
        let cursor = first.cursor.clone().unwrap();
        // Passing it back lets them go; a cursor this mailbox never gave changes nothing.
        box_.push(letter("3", "c"));
        let second = settle(&mut box_, &read(Some(&format!("elsewhere,{cursor}")), true), 20);
        assert_eq!((second.acked, ids(&second)), (2, vec!["3"]));
        assert_eq!(box_.len(), 1, "the new one waits for its own acknowledgment");
    }

    #[test]
    fn an_unacknowledged_read_comes_back_once_then_goes_after_a_day() {
        let mut box_ = vec![letter("1", "a")];
        // Its answer was lost: the reader passes the cursor of the read before, which names none of these.
        let lost = settle(&mut box_, &read(Some("older"), true), 0);
        let again = settle(&mut box_, &read(Some("older"), true), 1);
        assert_eq!((again.redelivered, again.letters[0].again), (1, true));
        assert_ne!(again.cursor, lost.cursor);
        assert!(settle(&mut box_, &read(Some("older"), true), 2).letters.is_empty(), "not a third time");
        assert_eq!(settle(&mut box_, &read(None, false), DAY_MS + 1).dropped, 1);
        assert!(box_.is_empty());
        // A reader that comes back days later still gets a lost read once more.
        let mut box_ = vec![letter("1", "a")];
        settle(&mut box_, &read(Some("older"), true), 0);
        assert_eq!(settle(&mut box_, &read(Some("older"), true), 3 * DAY_MS).redelivered, 1);
    }

    #[test]
    fn a_read_without_a_cursor_is_acknowledged_by_the_next() {
        let mut box_ = vec![letter("1", "a")];
        settle(&mut box_, &read(None, true), 0);
        assert_eq!(settle(&mut box_, &read(None, true), 1).acked, 1);
        // A session's reads wait for its MCP server's acknowledgment instead.
        let mut box_ = vec![letter("1", "a")];
        settle(&mut box_, &read(None, false), 0);
        assert_eq!(settle(&mut box_, &read(None, false), 1).redelivered, 1);
    }

    #[test]
    fn a_letter_read_but_never_acknowledged_counts_as_unread_again_after_a_while() {
        let mut box_ = vec![letter("1", "a")];
        settle(&mut box_, &read(Some("older"), true), 0);
        assert!(!box_[0].unread(1), "just returned");
        assert!(box_[0].unread(UNACKED_GRACE_MS), "its reader never got it: the next read returns it");
        let mut box_ = vec![letter("1", "a")];
        settle(&mut box_, &read(None, true), 0);
        assert!(!box_[0].unread(DAY_MS), "the next read acknowledges it anyway");
    }

    #[test]
    fn a_full_mailbox_drops_letters_already_read_first() {
        let mut box_ = vec![letter("1", "a"), letter("2", "b"), letter("3", "c")];
        box_[1].handed = Some(Handed { cursor: "c".into(), at: 0, implicit: false });
        assert!(make_room(&mut box_, 1).is_empty(), "the read one went, delivered");
        assert_eq!(make_room(&mut box_, 1), ["1"], "then the oldest unread");
        assert_eq!(box_.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["3"]);
    }

    #[test]
    fn a_read_stops_at_its_limits_and_says_more() {
        let mut box_: Vec<Mail> = (0..5).map(|n| letter(&n.to_string(), &"x".repeat(400))).collect();
        let t = settle(&mut box_, &read(None, false), 0);
        assert_eq!((t.letters.len(), t.more), (2, 3), "1000 bytes hold two");
        let big = Read { max: 1, max_bytes: 1, ..read(None, false) };
        assert_eq!(settle(&mut box_, &big, 0).letters.len(), 1, "the first always fits");
    }

    #[test]
    fn letters_past_their_time_go_without_a_read() {
        let mut box_ = vec![letter("old", "a"), Mail { at: 5, ..letter("new", "b") }];
        assert_eq!(expire(&mut box_, None, 100), 0, "a session's unread letters wait");
        assert_eq!(expire(&mut box_, Some(10), 12), 1, "a cloud assistant's go past their time");
        assert_eq!(super::settle(&mut box_, &read(None, false), Some(10), 15).dropped, 1, "a read drops them too");
    }

    #[test]
    fn replies_are_read_apart() {
        let reply = Mail { status: Some(RequestStatus::Completed), reply_to: Some("r1".into()), ..letter("2", "done") };
        let mut box_ = vec![letter("1", "hi"), reply];
        let only = |only| Read { only, ..read(None, false) };
        assert!(settle(&mut box_.clone(), &only(Only::Request("r2")), 0).letters.is_empty());
        assert_eq!(ids(&settle(&mut box_.clone(), &only(Only::Request("r1")), 0)), ["2"]);
        assert_eq!(ids(&settle(&mut box_, &only(Only::Replies), 0)), ["2"]);
    }
}
