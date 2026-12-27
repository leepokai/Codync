//! What an audited run writes: each file's new content, and the lines it adds to and takes out of `MEMORY.md`.
//! It only reads the store; the caller writes the files and what goes with them.

use rusqlite::Connection;

use super::{Layer, Merge, Message, MoveOut, Plan, Snapshot, message, notes, organize};
use crate::check::{Refusal, Warning};
use crate::files::{self, Fact, MAIN};
use crate::store::{self, fingerprint};

/// A file a run writes: its new content over what the run saw.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edit {
    /// The bot whose folder holds it; `None` for the shared one.
    pub bot: Option<String>,
    pub name: String,
    /// `None`: there was no file.
    pub before: Option<String>,
    pub after: String,
}

/// A line a run adds to or takes out of a layer's `MEMORY.md`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub bot: Option<String>,
    pub text: String,
    /// An added line: the transcript id it was learned from.
    pub message: Option<String>,
    /// A review's rewrite: the fact it replaces, whose writer it keeps.
    pub rewrites: Option<Fact>,
}

/// What an audited run writes. Notes come first, so a note takes a line before `MEMORY.md` loses it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Edits {
    pub files: Vec<Edit>,
    pub added: Vec<Line>,
    pub removed: Vec<Line>,
    /// Lines it put under a heading, as they were.
    pub filed: Vec<Filed>,
}

/// A line of a bot's `MEMORY.md` that went under a heading.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Filed {
    pub bot: Option<String>,
    pub topic: String,
    pub text: String,
}

/// Turns an audited plan into each file's new content. An add the user had forgotten, learned from a message whose
/// memory was forgotten, already in memory, or past the cap is dropped here, with why, and so is a review whose
/// rewrite the user had forgotten. A line moves into a note only when its note takes it and `MEMORY.md` loses it.
pub fn edits(
    conn: &Connection,
    snapshot: &Snapshot,
    plan: &Plan,
    messages: &[Message],
) -> store::Result<(Edits, Vec<String>)> {
    let mut notes = notes::edits(conn, snapshot, plan, messages)?;
    let (mut main, mut rejected, mut stuck) = (Edits::default(), Vec::new(), Vec::new());
    for layer in &snapshot.layers {
        let moved: Vec<&MoveOut> = notes.moved.iter().filter(|m| m.shared == layer.shared).collect();
        match main_edit(conn, snapshot, layer, plan, &moved, messages, &mut rejected)? {
            Some(edits) => {
                main.files.extend(edits.files);
                main.added.extend(edits.added);
                main.removed.extend(edits.removed);
                main.filed.extend(edits.filed);
            }
            None if !moved.is_empty() => stuck.push(layer.shared),
            None => {}
        }
    }
    if !stuck.is_empty() {
        // A line its MEMORY.md keeps doesn't go into a note as well.
        let (stay, go): (Vec<MoveOut>, Vec<MoveOut>) =
            plan.move_out.iter().cloned().partition(|m| stuck.contains(&m.shared));
        rejected.extend(stay.iter().map(|m| format!("move \"{}\": {MAIN} wasn't changed", m.line)));
        notes = notes::edits(conn, snapshot, &Plan { move_out: go, ..plan.clone() }, messages)?;
    }
    notes.rejected.append(&mut rejected);
    notes.files.append(&mut main.files);
    Ok((Edits { files: notes.files, ..main }, notes.rejected))
}

/// A layer's `MEMORY.md` after the run (`moved`: its lines a note took, each topic left as one line pointing to its
/// note), with the lines it gains and loses. `None` when the run changes no line of it (it never only respells one,
/// a final line break say) or the change fails the checks.
fn main_edit(
    conn: &Connection,
    snapshot: &Snapshot,
    layer: &Layer,
    plan: &Plan,
    moved: &[&MoveOut],
    messages: &[Message],
    rejected: &mut Vec<String>,
) -> store::Result<Option<Edits>> {
    let bot = snapshot.layer_bot(layer.shared);
    let line = |text: &str, message: Option<String>, rewrites: Option<Fact>| Line {
        bot: bot.map(str::to_owned),
        text: text.to_owned(),
        message,
        rewrites,
    };
    let before = layer.content.as_deref();
    let mut lines: Vec<String> = before.unwrap_or_default().lines().map(str::to_owned).collect();
    let mut removed = Vec::new();
    for remove in plan.remove.iter().filter(|r| r.shared == layer.shared) {
        removed.extend(take_out(&mut lines, &remove.line));
    }
    for moved in moved {
        removed.extend(take_out(&mut lines, &moved.line));
    }
    let (replaced, pointers) = notes::point(conn, snapshot, layer, moved, &mut lines)?;
    removed.extend(replaced);
    let mut added: Vec<Line> = pointers.iter().map(|text| line(text, None, None)).collect();
    for review in plan.review.iter().filter(|r| r.shared == layer.shared) {
        let Some(fact) = snapshot.fact(layer.shared, &review.line) else { continue };
        // A review's own rewrite is already in the past tense: rewriting it again each day would only churn.
        if store::marked(conn, bot, &reviewed_mark(&review.line))? {
            continue;
        }
        let text = review.text.trim();
        if store::forgotten(conn, bot, text)? {
            rejected.push(format!("review \"{}\": the user had \"{text}\" forgotten", review.line));
            continue;
        }
        // Rewritten where it is, so it stays under its heading.
        if let Some(at) = find(&lines, &review.line) {
            removed.push(std::mem::replace(&mut lines[at], format!("- {text}")));
            added.push(line(text, fact.message.clone(), Some(fact.clone())));
        }
    }
    let passes = |lines: &[String]| held(files::check_change(bot, MAIN, before, &joined(lines), true)).is_ok();
    for merge in plan.merge.iter().filter(|m| m.shared == layer.shared) {
        if store::forgotten(conn, bot, &merge.text)? {
            rejected.push(format!("merge into \"{}\": the user had it forgotten", merge.text));
            continue;
        }
        let Some((merged, gone)) = merged(&lines, merge).filter(|(merged, _)| passes(merged)) else {
            rejected.push(format!("merge into \"{}\": it couldn't be made", merge.text));
            continue;
        };
        let source = merge.lines.iter().find_map(|l| snapshot.fact(layer.shared, l)?.message.clone());
        lines = merged;
        removed.extend(gone);
        added.push(line(&merge.text, source, None));
    }
    let mut filed = Vec::new();
    // Only a bot's own MEMORY.md has headings: the shared one is about the user, not their topics of work.
    for filing in plan.file.iter().filter(|_| !layer.shared) {
        // Filed once: a line the user takes back out of its heading stays where they put it.
        if store::marked(conn, bot, &filed_mark(&filing.line))? {
            continue;
        }
        let top = lines.iter().position(|l| organize::starts_section(l)).unwrap_or(lines.len());
        let Some(at) = find(&lines[..top], &filing.line) else { continue };
        let mut next = lines.clone();
        // As it is written, its own list marker too.
        let written = next.remove(at).trim().to_owned();
        let text = store::unmarked(&written).to_owned();
        let topic = organize::place(&mut next, &filing.topic, written);
        if passes(&next) {
            lines = next;
            filed.push(Filed { bot: bot.map(str::to_owned), topic, text });
        }
    }
    for add in plan.add.iter().filter(|a| a.shared == layer.shared) {
        let text = add.text.trim();
        let source = message(messages, &add.message);
        let why = if find(&lines, text).is_some() {
            Some("memory already has it")
        } else if forgotten(conn, snapshot, bot, text, source)? {
            Some("the user had it forgotten")
        } else {
            None
        };
        if let Some(why) = why {
            rejected.push(format!("add \"{text}\": {why}"));
            continue;
        }
        if !add_line(&mut lines, layer.shared, &add.topic, text, passes) {
            let why = held(files::check_change(bot, MAIN, before, &joined(&with(&lines, text)), true)).err();
            rejected.push(format!("add \"{text}\": {}", why.unwrap_or("no room")));
            continue;
        }
        added.push(line(text, source.map(|m| m.id.clone()), None));
    }
    if removed.is_empty() && added.is_empty() && filed.is_empty() {
        return Ok(None);
    }
    let after = joined(&lines);
    if let Err(why) = held(files::check_change(bot, MAIN, before, &after, true)) {
        rejected.push(format!("{MAIN}: {why}"));
        return Ok(None);
    }
    Ok(Some(Edits {
        files: vec![Edit { bot: bot.map(str::to_owned), name: MAIN.to_owned(), before: layer.content.clone(), after }],
        added,
        removed: removed.iter().map(|l| line(store::unmarked(l), None, None)).collect(),
        filed,
    }))
}

/// Adds `- text` to `lines` when the result passes: in a bot's own `MEMORY.md` under its topic's heading (a file with
/// no heading yet takes it as it is when a heading doesn't fit), in the shared one at the end.
pub(super) fn add_line(
    lines: &mut Vec<String>,
    shared: bool,
    topic: &str,
    text: &str,
    passes: impl Fn(&[String]) -> bool,
) -> bool {
    if !shared {
        let mut next = lines.clone();
        organize::place(&mut next, topic, format!("- {text}"));
        if passes(&next) {
            *lines = next;
            return true;
        }
        if lines.iter().any(|l| l.starts_with('#')) {
            return false;
        }
    }
    let next = with(lines, text);
    let ok = passes(&next);
    if ok {
        *lines = next;
    }
    ok
}

fn with(lines: &[String], text: &str) -> Vec<String> {
    lines.iter().cloned().chain([format!("- {text}")]).collect()
}

/// `lines` with the merge's lines replaced, where the first of them was, by its text; and the lines taken out.
/// `None` when one of them is gone, or its text is already there (another merge of the run wrote it).
fn merged(lines: &[String], merge: &Merge) -> Option<(Vec<String>, Vec<String>)> {
    let own = |l: &String| fingerprint(l) == fingerprint(&merge.text);
    if find(lines, &merge.text).is_some() && !merge.lines.iter().any(own) {
        return None;
    }
    let mut at = merge.lines.iter().map(|l| find(lines, l)).collect::<Option<Vec<_>>>()?;
    at.sort_unstable();
    let first = *at.first()?;
    let mut next = lines.to_vec();
    let mut gone: Vec<String> = at.iter().rev().map(|&i| next.remove(i)).collect();
    gone.reverse();
    next.insert(first, format!("- {}", merge.text));
    Some((next, gone))
}

/// A line went under a heading (filed, or added there) of the `MEMORY.md` a run wrote (`content`): later runs leave
/// it where it is. One the run left under no heading (a merge of loose lines, a rewrite in place) is still to file.
pub fn mark_filed(conn: &Connection, bot: Option<&str>, content: &str, line: &str) -> store::Result<()> {
    let wanted = fingerprint(line);
    if organize::unfiled(content).into_iter().any(|loose| fingerprint(loose) == wanted) {
        return Ok(());
    }
    store::mark(conn, bot, std::iter::once(filed_mark(line)))
}

fn filed_mark(line: &str) -> String {
    format!("filed:{}", fingerprint(line))
}

/// A review's rewrite (`line`) was written: later reviews leave it alone.
pub fn mark_reviewed(conn: &Connection, bot: Option<&str>, line: &str) -> store::Result<()> {
    store::mark(conn, bot, std::iter::once(reviewed_mark(line)))
}

/// Whether the user had `text` forgotten in a layer, or the memory learned from the message it cites (`source`).
pub(super) fn forgotten(
    conn: &Connection,
    snapshot: &Snapshot,
    layer: Option<&str>,
    text: &str,
    source: Option<&Message>,
) -> store::Result<bool> {
    if let Some(message) = source
        && store::spent(conn, &snapshot.bot, &message.id)?
    {
        return Ok(true);
    }
    store::forgotten(conn, layer, text)
}

/// Where the line saying `line` is in `lines`.
fn find(lines: &[String], line: &str) -> Option<usize> {
    let wanted = fingerprint(line);
    lines.iter().position(|l| !l.trim().is_empty() && fingerprint(l) == wanted)
}

/// Takes the line saying `line` out of `lines`.
fn take_out(lines: &mut Vec<String>, line: &str) -> Option<String> {
    find(lines, line).map(|at| lines.remove(at))
}

pub(super) fn joined(lines: &[String]) -> String {
    let text = lines.join("\n");
    let text = text.trim_start_matches('\n');
    if text.trim().is_empty() { String::new() } else { format!("{}\n", text.trim_end()) }
}

/// A mark on a line a time review wrote, which the review leaves alone afterwards.
fn reviewed_mark(line: &str) -> String {
    format!("reviewed:{}", fingerprint(line))
}

/// A dreaming change as the checks take it: dreaming keeps memory within the sizes a bot is only warned about, as it
/// is what tidies it, so a warning holds its change back like a refusal.
pub(super) fn held(checked: Result<Vec<Warning>, Refusal>) -> Result<(), &'static str> {
    match checked {
        Err(refusal) => Err(refusal.message()),
        Ok(warnings) => match warnings.first() {
            None => Ok(()),
            Some(Warning::Full) => Err("no room"),
            Some(Warning::LongLine) => Err("a line too long for MEMORY.md"),
            Some(Warning::LongNote) => Err("the note is full: start another in its folder"),
            Some(Warning::NoDescription) => Err("the note has no description"),
        },
    }
}
