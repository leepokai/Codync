//! The index of notes an opening carries: each note a bot sees, with its description and size, within
//! [`INDEX_BUDGET`].

use std::collections::BTreeMap;

use rusqlite::Connection;

use super::{DEPTH_MAX, FILE_CAP, File, MAIN, layer};
use crate::check;
use crate::store::Result;
use crate::tokens;

/// The most the index of notes takes of an opening, in estimated tokens. Past it, the index lists each folder's count
/// and the notes changed last; the bot finds the rest with `read_memory` and `search_memory`.
pub const INDEX_BUDGET: usize = 1_000;

/// What each folder of notes holds, as the opening and dreaming tell it: a folder per topic of work, Claude Code's
/// kinds inside it.
pub const KINDS: &str = "a folder per topic of work the user gives the bot (one of its projects, named after the \
project's folder, or any other kind of work: job-applications/, trip-kyoto/), holding that topic's decisions.md \
(decisions with their reasons, problems met and how they were solved, where the work stands), feedback/ (how the \
user wants that work done, one note per point: the rule, then a Why: line and a How to apply: line) and reference/ \
(where things are: links, dashboards, documents); at the top, feedback/ and reference/ for what holds across \
topics. A note goes in the topic it belongs to: an existing topic folder when one fits, else a new one. A bot's own \
memory keeps only the work; what is about the user as a person (who they are, their people, health, preferences \
outside the work) goes only in the memory all their bots share, in folders about them (people/family.md, \
health/allergies.md)";

/// The notes an opening lists: the live ones of each layer the bot sees. `MEMORY.md` is in the opening itself.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Index {
    /// The bot the opening is for.
    pub owner: String,
    /// `None` when the bot doesn't use the shared layer.
    pub yours: Option<Vec<File>>,
    pub bot: Vec<File>,
}

pub fn index(conn: &Connection, bot: &str, shared: bool) -> Result<Index> {
    let notes = |bot: Option<&str>| -> Result<Vec<File>> {
        Ok(layer(conn, bot)?.into_iter().filter(|f| !f.deleted && f.name != MAIN).collect())
    };
    Ok(Index { owner: bot.to_owned(), yours: if shared { Some(notes(None)?) } else { None }, bot: notes(Some(bot))? })
}

impl Index {
    /// The section of the opening, with each layer's folder as `folder` names it. Notes over their cap are marked;
    /// past `INDEX_BUDGET` the list is cut short as `listing` says.
    ///
    /// `focus`: the topic folder a session works in (its project's); past the budget, its notes are listed first.
    pub fn render(&self, folder: impl Fn(Option<&str>) -> String, focus: Option<&str>) -> String {
        let mut lines = vec![format!(
            "# Notes\n\nOne topic each, the detail MEMORY.md points to, in folders up to {DEPTH_MAX} deep: {KINDS}. \
             Read a note when its topic comes up. Each starts with frontmatter whose description: line says when to \
             read it; names are lowercase-with-dashes."
        )];
        let budget = INDEX_BUDGET / if self.yours.is_some() { 2 } else { 1 };
        if let Some(yours) = &self.yours {
            lines.push(format!("\n## Shared with the user's other bots, in {}\n", folder(None)));
            lines.extend(listing(yours, budget, focus));
        }
        lines.push(format!("\n## This bot's own, in {}\n", folder(Some(&self.owner))));
        lines.extend(listing(&self.bot, budget, focus));
        lines.join("\n")
    }
}

/// A layer's notes within `budget` tokens: every one when they fit; else each topic folder's count, then the notes of
/// the `focus` topic, then the others changed last, as many as fit.
pub fn listing(files: &[File], budget: usize, focus: Option<&str>) -> Vec<String> {
    if files.is_empty() {
        return vec!["(none yet)".into()];
    }
    let all: Vec<String> = files.iter().map(index_line).collect();
    if tokens::estimate(&all.join("\n")) <= budget {
        return all;
    }
    let mut folders: BTreeMap<&str, usize> = BTreeMap::new();
    for file in files {
        *folders.entry(file.name.split_once('/').map_or("", |(folder, _)| folder)).or_default() += 1;
    }
    let mut lines: Vec<String> = folders
        .iter()
        .map(|(folder, n)| if folder.is_empty() { format!("- {n} at the top") } else { format!("- {folder}/: {n}") })
        .collect();
    lines.insert(0, format!("{} notes, too many to list here. By folder:", files.len()));
    lines.push(if focus.is_some() { "This topic's, then changed last:" } else { "Changed last:" }.into());
    // ponytail: "used lately" is the last change; track reads if notes read often but never changed get lost.
    let mut recent: Vec<&File> = files.iter().collect();
    let focus = focus.map(|slug| format!("{slug}/"));
    let ahead = |f: &File| focus.as_deref().is_some_and(|prefix| f.name.starts_with(prefix));
    recent.sort_by_key(|f| (!ahead(f), std::cmp::Reverse(f.updated_at)));
    let mut used = tokens::estimate(&lines.join("\n"));
    let mut shown = 0;
    for file in recent {
        let line = index_line(file);
        used += tokens::estimate(&line);
        if used > budget {
            break;
        }
        lines.push(line);
        shown += 1;
    }
    lines.push(format!(
        "({} more: read_memory without a file lists them all, search_memory finds their lines.)",
        files.len() - shown
    ));
    lines
}

fn index_line(file: &File) -> String {
    let about = match &file.description {
        Some(text) => match check::content(text) {
            Ok(()) => text.clone(),
            Err(refusal) => format!("(description withheld: {refusal})"),
        },
        None => "(no description: give it one saying when to read it)".into(),
    };
    let size = if file.tokens > FILE_CAP {
        format!("{} tokens, past the recommended {FILE_CAP}: condense or split it", file.tokens)
    } else {
        format!("{} tokens", file.tokens)
    };
    format!("- {}: {about} ({size})", file.name)
}
