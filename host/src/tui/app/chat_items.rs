//! A chat's rows: the entries it draws, a routine's runs in a row as one line, and so the talks in a row that are over
//! and brought nothing.

use std::collections::HashSet;

use super::{Entry, Kind};

/// One chat row.
#[derive(Debug)]
pub enum Item<'a> {
    Entry(&'a Entry),
    /// A capsule: one round of a conversation, or work handed out.
    Conversation(&'a Entry),
    Talks(Talks<'a>),
    /// Two or more runs of one routine in a row; `last` has the routine's current name.
    Runs {
        last: &'a Entry,
        count: usize,
    },
}

/// The one line talks in a row that are over and brought nothing here fold into. Open, their capsules come after it.
#[derive(Clone, Copy, Debug)]
pub struct Talks<'a> {
    first: &'a Entry,
    pub count: usize,
    pub open: bool,
}

impl Talks<'_> {
    /// What a pick or a click names the line by, and `App::opened` has it under: no entry's id.
    pub fn id(&self) -> String {
        talks_id(self.first)
    }
}

fn talks_id(first: &Entry) -> String {
    format!("talks/{}", first.id)
}

/// `rows` with the talks in a row that are over and brought nothing under one line each time: `talk` is a row's
/// capsule, `line` the row of such a line, `opened` the ones the user opened.
pub(super) fn fold_talks<'a, T>(
    rows: Vec<T>,
    opened: &HashSet<String>,
    talk: impl Fn(&T) -> Option<&'a Entry>,
    line: impl Fn(Talks<'a>) -> T,
) -> Vec<T> {
    let folds = |row: &T| talk(row).filter(|e| e.folds_away());
    let mut out = vec![];
    let mut rows = rows.into_iter().peekable();
    while let Some(row) = rows.next() {
        let Some(first) = folds(&row) else {
            out.push(row);
            continue;
        };
        let mut run = vec![row];
        while let Some(next) = rows.next_if(|row| folds(row).is_some()) {
            run.push(next);
        }
        let open = opened.contains(&talks_id(first));
        out.push(line(Talks { first, count: run.len(), open }));
        if open {
            out.extend(run);
        }
    }
    out
}

/// Where a capsule leads.
#[derive(Debug)]
pub struct Lead {
    /// Its entry.
    pub entry: String,
    pub conversation: Option<String>,
    /// The divider of its round on that page.
    pub anchor: Option<String>,
    /// Something was brought home from it.
    pub brought: bool,
    /// What came of it is in the capsule, for one with no page to open.
    pub words: bool,
}

impl Lead {
    pub fn of(capsule: &Entry) -> Self {
        let link = &capsule.data["conversation"];
        Self {
            entry: capsule.id.clone(),
            conversation: capsule.conversation().map(str::to_owned),
            anchor: capsule.data["conversationAnchor"].as_str().map(str::to_owned),
            brought: link["brought"] == true,
            words: link["words"].is_string(),
        }
    }
}

/// Whether the chat draws this entry (the rest is steps, and memory and context bookkeeping).
fn is_visible(e: &Entry) -> bool {
    match e.kind {
        Kind::Notice => !e.is_silent_notice(),
        Kind::User | Kind::Permission | Kind::Decision => true,
        _ => e.is_final(),
    }
}

/// Adds `e` to the line of the same routine's runs at the end of `out`, if there is one, however long ago its last run
/// was.
fn joins_runs<'a>(out: &mut [Item<'a>], e: &'a Entry) -> bool {
    let Some(routine) = e.routine_run() else { return false };
    let Some(item) = out.last_mut() else { return false };
    let (last, count) = match item {
        Item::Entry(last) => (*last, 1),
        Item::Runs { last, count } => (*last, *count),
        Item::Conversation(_) | Item::Talks(_) => return false,
    };
    if last.routine_run() != Some(routine) {
        return false;
    }
    *item = Item::Runs { last: e, count: count + 1 };
    true
}

/// The chat's rows, in order; steps neither break nor appear in them, and neither do routines' run lines
/// unless `routine_runs` (Show routine runs). `opened`: the lines of folded talks the user opened.
pub fn group<'a>(entries: &[&'a Entry], routine_runs: bool, opened: &HashSet<String>) -> Vec<Item<'a>> {
    let mut rows = vec![];
    for &e in entries {
        if !is_visible(e) || (!routine_runs && e.is_routine_status()) {
            continue;
        }
        if e.capsule() {
            rows.push(Item::Conversation(e));
        } else if !joins_runs(&mut rows, e) {
            rows.push(Item::Entry(e));
        }
    }
    let talk = |row: &Item<'a>| if let Item::Conversation(e) = row { Some(*e) } else { None };
    fold_talks(rows, opened, talk, Item::Talks)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn with_routine_runs_hidden_a_routine_leaves_only_what_the_user_needs() {
        let entry = |kind, data| Entry { id: String::new(), seq: 0, turn: 0, kind, data, created_at: 0 };
        let entries = [
            entry(Kind::Notice, json!({"text": "Created routine: A", "routineId": "a", "style": "info"})),
            entry(Kind::Notice, json!({"text": "Routine · A", "routineId": "a", "runId": "r", "style": "info"})),
            entry(
                Kind::Notice,
                json!({"text": "Trying again", "routineId": "a", "runId": "r", "retry": false, "style": "info"}),
            ),
            entry(
                Kind::Notice,
                json!({"text": "Could not finish", "routineId": "a", "runId": "r", "retry": true, "style": "error"}),
            ),
            entry(Kind::Agent, json!({"text": "Cleaned 3 worktrees", "final": true})),
            // A workflow's line carries a `runId` too, but no routine: it stays.
            entry(
                Kind::Notice,
                json!({"text": "Workflow · Release", "workflowId": "w", "runId": "wr", "stepId": "s", "notice": "workflow"}),
            ),
        ];
        let refs: Vec<&Entry> = entries.iter().collect();
        let texts = |shown| -> Vec<String> {
            group(&refs, shown, &HashSet::new())
                .iter()
                .map(|item| {
                    let e = match item {
                        Item::Entry(e) | Item::Runs { last: e, .. } | Item::Conversation(e) => e,
                        Item::Talks(talks) => talks.first,
                    };
                    e.data["text"].as_str().unwrap_or_default().to_owned()
                })
                .collect()
        };
        assert_eq!(
            texts(false),
            ["Created routine: A", "Could not finish", "Cleaned 3 worktrees", "Workflow · Release"]
        );
        assert_eq!(texts(true).len(), 6);
    }

    #[test]
    fn a_twice_daily_routines_runs_days_apart_are_one_row() {
        const HOUR: i64 = 3_600_000;
        let notice =
            |data, created_at| Entry { id: String::new(), seq: 0, turn: 0, kind: Kind::Notice, data, created_at };
        let run = |at| notice(json!({"text": "Routine · Check in", "routineId": "c", "runId": "r"}), at);
        // 5 PM and 2 AM for six days, then a change to the routine, then one more run.
        let mut entries: Vec<Entry> = (0..13).map(|i| run((i + 1) / 2 * 9 * HOUR + i / 2 * 15 * HOUR)).collect();
        entries.push(notice(json!({"text": "Updated routine: Check in", "routineId": "c"}), 145 * HOUR));
        entries.push(run(150 * HOUR));
        let refs: Vec<&Entry> = entries.iter().collect();
        let counts: Vec<usize> = group(&refs, true, &HashSet::new())
            .iter()
            .map(|item| match item {
                Item::Runs { count, .. } => *count,
                _ => 1,
            })
            .collect();
        assert_eq!(counts, [13, 1, 1]);
    }

    #[test]
    fn talks_that_are_over_and_brought_nothing_are_one_line_that_opens() {
        let talk = |id: &str, link: serde_json::Value| Entry {
            id: id.into(),
            seq: 0,
            turn: 0,
            kind: Kind::Notice,
            data: json!({"text": "", "conversation": link}),
            created_at: 0,
        };
        let step = |kind, data| Entry { id: String::new(), seq: 0, turn: 0, kind, data, created_at: 0 };
        let entries = [
            talk("quiet", json!({"id": "c", "state": "answered"})),
            step(Kind::Tool, json!({"title": "cargo test"})),
            talk("passed", json!({"id": "c", "state": "passed"})),
            talk("brought", json!({"id": "c", "state": "answered", "brought": true})),
            talk("stopped", json!({"id": "d", "state": "stopped"})),
            step(Kind::User, json!({"text": "Go on"})),
            talk("open", json!({"id": "d", "state": "waiting"})),
            talk("work", json!({"id": "e", "state": "done", "work": true})),
        ];
        let refs: Vec<&Entry> = entries.iter().collect();
        let rows = |opened: &HashSet<String>| -> Vec<String> {
            let name = |item: &Item<'_>| match item {
                Item::Entry(_) | Item::Runs { .. } => "said".to_owned(),
                Item::Conversation(e) => e.id.clone(),
                Item::Talks(talks) => format!("{} more", talks.count),
            };
            group(&refs, true, opened).iter().map(name).collect()
        };
        assert_eq!(rows(&HashSet::new()), ["2 more", "brought", "1 more", "said", "open", "work"]);
        let opened = HashSet::from(["talks/quiet".to_owned()]);
        assert_eq!(rows(&opened), ["2 more", "quiet", "passed", "brought", "1 more", "said", "open", "work"]);
    }
}
