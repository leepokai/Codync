//! A chat's rows: the entries it draws, a routine's runs in a row as one.

use super::{Entry, Kind};

/// The longest pause within one line of a routine's runs: over an hour, so an hourly routine's runs, which start a
/// moment more or less than an hour apart, stay together.
const ROUTINE_RUN_GAP_MS: i64 = 65 * 60_000;

/// One chat row: an entry, or two or more runs of one routine in a row.
#[derive(Debug)]
pub enum Item<'a> {
    Entry(&'a Entry),
    /// `last` has the routine's current name.
    Runs {
        last: &'a Entry,
        count: usize,
    },
}

/// Whether the chat draws this entry (the rest is trace, and memory and context bookkeeping).
fn is_visible(e: &Entry) -> bool {
    match e.kind {
        Kind::Notice => !e.is_silent_notice(),
        Kind::User | Kind::Permission | Kind::Decision => true,
        _ => e.is_final(),
    }
}

/// Adds `e` to the line of the same routine's runs at the end of `out`, if there is one and the pause since is at most
/// [`ROUTINE_RUN_GAP_MS`].
fn joins_runs<'a>(out: &mut [Item<'a>], e: &'a Entry) -> bool {
    let Some(routine) = e.routine_run() else { return false };
    let Some(item) = out.last_mut() else { return false };
    let (last, count) = match item {
        Item::Entry(last) => (*last, 1),
        Item::Runs { last, count } => (*last, *count),
    };
    if last.routine_run() != Some(routine) || e.created_at - last.created_at > ROUTINE_RUN_GAP_MS {
        return false;
    }
    *item = Item::Runs { last: e, count: count + 1 };
    true
}

/// The chat's rows, in order; trace entries neither break nor appear in them.
pub fn group<'a>(entries: &[&'a Entry]) -> Vec<Item<'a>> {
    let mut out = vec![];
    for &e in entries {
        if is_visible(e) && !joins_runs(&mut out, e) {
            out.push(Item::Entry(e));
        }
    }
    out
}
