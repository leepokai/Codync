//! What keeps `MEMORY.md` in order as the bot works: a bot's own lines sit under `## <topic>` headings, the ones
//! under none are filed (`file`), and lines saying the same thing become one (`merge`). Neither loses anything of the
//! user's: filing moves a line as it is and only once, and a merge never takes a line the user wrote.

use serde::Deserialize;

use super::notes::points_to;
use super::{Plan, Snapshot};
use crate::files;
use crate::store::{fingerprint, unmarked};
use crate::{check, tokens};

/// The most lines one run files under headings. Filing changes no text, so it doesn't count toward `MAX_CHANGES`.
const MAX_FILED: usize = 60;

/// Names the heading for what holds across topics already goes by; a file that has one keeps it.
const GENERAL: [&str; 8] = ["通用", "general", "一般", "全般", "공통", "일반", "common", "allgemein"];

/// A line of the bot's `MEMORY.md` under no heading, and the topic it belongs to (empty: across topics).
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct Filing {
    pub line: String,
    #[serde(default)]
    pub topic: String,
}

/// Lines that say one thing, and the one line that replaces them. A single line is only given its `→ path`.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct Merge {
    pub lines: Vec<String>,
    #[serde(default)]
    pub shared: bool,
    pub text: String,
}

/// A `## ` heading's name.
fn heading(line: &str) -> Option<&str> {
    line.trim().strip_prefix("## ").map(str::trim)
}

/// The `## ` headings of a file, in order.
pub(super) fn headings(content: &str) -> Vec<&str> {
    content.lines().filter_map(heading).collect()
}

/// Whether `line` starts a topic's section: a `## ` (or deeper) heading. A `# ` title above them is the document's.
pub(super) fn starts_section(line: &str) -> bool {
    line.trim_start().starts_with("##")
}

/// The facts under no heading: those above the file's first section, a title's included. A frontmatter's lines
/// aren't facts.
pub(super) fn unfiled(content: &str) -> Vec<&str> {
    let facts = files::facts(content);
    let top = content.lines().take_while(|l| !starts_section(l));
    top.map(unmarked).filter(|l| facts.contains(l)).collect()
}

/// The topic a pointer to `note` belongs under: the note's topic folder; empty (across topics) for a note at the top
/// or in the `feedback/` and `reference/` there.
pub(super) fn topic_of(note: &str) -> &str {
    match note.split_once('/') {
        Some((folder, _)) if folder != "feedback" && folder != "reference" => folder,
        _ => "",
    }
}

/// The heading `line` goes under for `topic`: the file's own spelling of it when it has one, the topic when it is a
/// folder name, else the one for what holds across topics, in the script the line (or the file) is written in.
fn heading_for(lines: &[String], topic: &str, line: &str) -> String {
    let wanted = topic.trim().trim_start_matches('#').trim().to_lowercase();
    let existing = |is: &dyn Fn(&str) -> bool| {
        lines.iter().filter_map(|l| heading(l)).find(|h| is(&h.to_lowercase())).map(str::to_owned)
    };
    if !wanted.is_empty() && !GENERAL.contains(&wanted.as_str()) {
        if let Some(found) = existing(&|h| h == wanted) {
            return found;
        }
        if !wanted.contains('/') && files::valid_folder(&wanted) {
            return wanted;
        }
    }
    existing(&|h| GENERAL.contains(&h)).unwrap_or_else(|| {
        let written = || std::iter::once(line).chain(lines.iter().map(String::as_str)).flat_map(str::chars);
        let has = |from: char, to: char| written().any(|c| (from..=to).contains(&c));
        let name = if has('\u{3040}', '\u{30ff}') {
            "全般"
        } else if has('\u{ac00}', '\u{d7af}') {
            "공통"
        } else if has('\u{4e00}', '\u{9fff}') {
            "通用"
        } else {
            "General"
        };
        name.to_owned()
    })
}

/// Puts `line` at the end of `topic`'s section, starting the section at the end of the file when there is none.
/// Returns the heading it went under.
pub(super) fn place(lines: &mut Vec<String>, topic: &str, line: String) -> String {
    let name = heading_for(lines, topic, &line);
    let lower = name.to_lowercase();
    if let Some(at) = lines.iter().position(|l| heading(l).is_some_and(|h| h.to_lowercase() == lower)) {
        let ends = |l: &String| l.starts_with("# ") || l.starts_with("## ");
        let end = lines[at + 1..].iter().position(ends).map_or(lines.len(), |n| at + 1 + n);
        let last = lines[at..end].iter().rposition(|l| !l.trim().is_empty()).map_or(at, |n| at + n);
        lines.insert(last + 1, line);
    } else {
        if lines.last().is_some_and(|l| !l.trim().is_empty()) {
            lines.push(String::new());
        }
        lines.push(format!("## {name}"));
        lines.push(line);
    }
    name
}

/// Keeps the filings and merges the rules allow into `kept`, and says why the others were dropped. `room`: how many
/// more changes this run may make (each merge is one); `spare`: how many more lines it may take out.
pub(super) fn audit(
    snapshot: &Snapshot,
    filings: Vec<Filing>,
    merges: Vec<Merge>,
    mut room: usize,
    mut spare: usize,
    kept: &mut Plan,
    rejected: &mut Vec<String>,
) {
    let own = snapshot.layer(false).and_then(|l| l.content.as_deref()).unwrap_or_default();
    let loose: Vec<String> = unfiled(own).into_iter().map(fingerprint).collect();
    kept.file = filings.into_iter().filter(|f| loose.contains(&fingerprint(&f.line))).take(MAX_FILED).collect();
    for mut merge in merges {
        merge.shared &= snapshot.shared;
        merge.text = unmarked(&merge.text).into();
        let verdict = mergeable(snapshot, &merge).and_then(|()| {
            let left = room.checked_sub(1).ok_or("the run already makes as many changes as it may")?;
            let cost = merge.lines.len() - 1;
            spare = spare.checked_sub(cost).ok_or("the run already takes out a quarter of the lines")?;
            room = left;
            Ok(())
        });
        match verdict {
            Ok(()) => kept.merge.push(merge),
            Err(why) => rejected.push(format!("merge into \"{}\": {why}", merge.text)),
        }
    }
}

fn mergeable(snapshot: &Snapshot, merge: &Merge) -> Result<(), &'static str> {
    let mut seen = Vec::new();
    let mut size = 0;
    for line in &merge.lines {
        let fact = snapshot.fact(merge.shared, line).ok_or("no such line in MEMORY.md")?;
        if fact.author.wants_quote() {
            return Err("the user wrote one of the lines");
        }
        let print = fingerprint(&fact.text);
        if seen.contains(&print) {
            return Err("it names a line twice");
        }
        seen.push(print);
        size += tokens::estimate(&fact.text);
    }
    check::text(&merge.text).map_err(check::Refusal::message)?;
    // Written a second time, the line already there (the user's, maybe) would become dreaming's.
    if snapshot.fact(merge.shared, &merge.text).is_some() && !seen.contains(&fingerprint(&merge.text)) {
        return Err("MEMORY.md already has that line");
    }
    let to = points_to(&merge.text);
    if merge.lines.iter().filter_map(|l| points_to(l)).any(|note| to != Some(note)) {
        // A single line may have its path corrected: the note it named has to be gone.
        let broken = |l: &String| points_to(l).is_some_and(|n| snapshot.note(merge.shared, n).is_none());
        if merge.lines.len() > 1 || !merge.lines.iter().all(broken) {
            return Err("it would lose a pointer to a note");
        }
    }
    match merge.lines.as_slice() {
        [] => Err("it names no line"),
        // One line keeps its words: only where it points may change, to a note that exists.
        [line] => {
            let words = |l: &str| fingerprint(unmarked(l).rsplit_once(" → ").map_or(unmarked(l), |(w, _)| w));
            let exists = to.is_some_and(|note| snapshot.note(merge.shared, note).is_some());
            if words(line) != words(&merge.text) || !exists || fingerprint(line) == fingerprint(&merge.text) {
                return Err("a single line only gains a pointer to a note that exists");
            }
            Ok(())
        }
        _ if to.is_some_and(|note| snapshot.note(merge.shared, note).is_none()) => Err("it points to no such note"),
        // A merge shortens: it can't bring in much more than the lines said.
        _ if tokens::estimate(&merge.text) > size + 20 => Err("it says more than the lines it replaces"),
        _ => Ok(()),
    }
}
