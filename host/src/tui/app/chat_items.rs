//! A chat's rows: the entries it draws, a routine's runs in a row as one line, and so the talks in a row that are over
//! and brought nothing, and the answered approvals with nothing between them. In a group and on a conversation's page,
//! what led to an answer is one line under it.

use std::collections::{HashMap, HashSet};

use super::{Entry, Kind};

/// One chat row.
#[derive(Debug)]
pub enum Item<'a> {
    Entry(&'a Entry),
    /// A capsule: one round of a conversation, or work handed out.
    Conversation(&'a Entry),
    Talks(Talks<'a>),
    /// Answered approvals with nothing between them. Never empty, oldest first.
    Requests(Vec<&'a Entry>),
    Steps(Steps<'a>),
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

/// The one line under an answer that what led to it folds into. Open, the steps show under it.
#[derive(Debug)]
pub struct Steps<'a> {
    answer: &'a Entry,
    pub rows: Vec<&'a Entry>,
    pub open: bool,
}

impl Steps<'_> {
    /// What a pick or a click names the line by, and `App::opened` has it under: no entry's id.
    pub fn id(&self) -> String {
        steps_id(self.answer)
    }
}

fn steps_id(answer: &Entry) -> String {
    format!("steps/{}", answer.id)
}

/// What each side did in each turn, for the line under that turn's answer. Several work at once, so the steps between two
/// answers may be anyone's, and what a side asks on the way is in no turn of its own.
#[derive(Default)]
struct Led<'a>(HashMap<(&'a str, i64), Vec<&'a Entry>>);

impl<'a> Led<'a> {
    /// Takes `e` in, if it is a step of someone's.
    fn step(&mut self, e: &'a Entry) {
        if let Some(author) = e.data["author"].as_str().filter(|_| e.is_working_step()) {
            self.0.entry((author, e.turn)).or_default().push(e);
        }
    }

    /// The steps of its turn that led to `answer`; those of a turn that ended without one are left out.
    fn to(&mut self, answer: &'a Entry, opened: &HashSet<String>) -> Option<Steps<'a>> {
        let author = answer.data["author"].as_str().filter(|_| answer.is_final())?;
        let rows = self.0.remove(&(author, answer.turn))?;
        Some(Steps { answer, rows, open: opened.contains(&steps_id(answer)) })
    }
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
        Item::Conversation(_) | Item::Talks(_) | Item::Requests(_) | Item::Steps(_) => return false,
    };
    if last.routine_run() != Some(routine) {
        return false;
    }
    *item = Item::Runs { last: e, count: count + 1 };
    true
}

/// What this terminal shows of a chat beside what is said in it.
#[derive(Clone, Copy, Default)]
pub struct Shows {
    /// Routines' run lines (Show routine runs).
    pub routine_runs: bool,
    /// The line of what led to each answer: with Show thinking details on, where more than one bot answers.
    pub steps: bool,
}

/// Adds `e` to the answered approvals at the end of `out`, or starts their line; false when `e` is none.
fn joins_requests<'a>(out: &mut Vec<Item<'a>>, e: &'a Entry) -> bool {
    if !e.settled_request() {
        return false;
    }
    match out.last_mut() {
        Some(Item::Requests(run)) => run.push(e),
        _ => out.push(Item::Requests(vec![e])),
    }
    true
}

/// The chat's rows, in order; steps don't break them. `opened`: the lines that stand for other rows the user opened.
pub fn group<'a>(entries: &[&'a Entry], shows: Shows, opened: &HashSet<String>) -> Vec<Item<'a>> {
    let mut rows = vec![];
    let mut led = Led::default();
    for &e in entries {
        if shows.steps {
            led.step(e);
        }
        if !is_visible(e) || (!shows.routine_runs && e.is_routine_status()) {
            continue;
        }
        if e.capsule() {
            rows.push(Item::Conversation(e));
        } else if !joins_requests(&mut rows, e) && !joins_runs(&mut rows, e) {
            rows.push(Item::Entry(e));
        }
        rows.extend(led.to(e, opened).map(Item::Steps));
    }
    let talk = |row: &Item<'a>| if let Item::Conversation(e) = row { Some(*e) } else { None };
    fold_talks(rows, opened, talk, Item::Talks)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const RUNS: Shows = Shows { routine_runs: true, steps: false };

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
            group(&refs, Shows { routine_runs: shown, steps: false }, &HashSet::new())
                .iter()
                .map(|item| {
                    let e = match item {
                        Item::Entry(e) | Item::Runs { last: e, .. } | Item::Conversation(e) => e,
                        Item::Talks(talks) => talks.first,
                        Item::Requests(run) => run[0],
                        Item::Steps(steps) => steps.answer,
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
        let counts: Vec<usize> = group(&refs, RUNS, &HashSet::new())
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
                Item::Requests(run) => format!("{} requests", run.len()),
                Item::Steps(steps) => format!("{} steps", steps.rows.len()),
            };
            group(&refs, RUNS, opened).iter().map(name).collect()
        };
        assert_eq!(rows(&HashSet::new()), ["2 more", "brought", "1 more", "said", "open", "work"]);
        let opened = HashSet::from(["talks/quiet".to_owned()]);
        assert_eq!(rows(&opened), ["2 more", "quiet", "passed", "brought", "1 more", "said", "open", "work"]);
    }

    #[test]
    fn what_led_to_each_of_two_answers_at_once_is_one_line_under_its_own() {
        let entry = |id: &str, turn, author: &str, kind, data: serde_json::Value| {
            let mut data = data;
            data["author"] = author.into();
            Entry { id: id.into(), seq: 0, turn, kind, data, created_at: 0 }
        };
        let tool = |id, turn, author| entry(id, turn, author, Kind::Tool, json!({"bookkeeping": false}));
        let says = |id, turn, author, text| entry(id, turn, author, Kind::Agent, json!({"text": text, "final": true}));
        let entries = [
            tool("passed", 1, "b"),
            tool("a1", 2, "a"),
            tool("b1", 3, "b"),
            tool("a2", 2, "a"),
            // Asks on the way, outside its turn: the steps stay with the answer.
            says("a asks", 0, "a", "Which day?"),
            says("b says", 3, "b", "Friday."),
            says("a says", 2, "a", "Monday."),
            says("b again", 4, "b", "Then Monday."),
        ];
        let refs: Vec<&Entry> = entries.iter().collect();
        let rows = |shows, opened: &HashSet<String>| -> Vec<String> {
            let name = |item: &Item<'_>| match item {
                Item::Entry(e) => e.id.clone(),
                Item::Steps(line) => {
                    let steps: Vec<&str> = line.rows.iter().map(|e| e.id.as_str()).collect();
                    format!("{}{}", if line.open { "open: " } else { "" }, steps.join(" "))
                }
                other => format!("{other:?}"),
            };
            group(&refs, shows, opened).iter().map(name).collect()
        };
        let steps = Shows { routine_runs: true, steps: true };
        assert_eq!(rows(steps, &HashSet::new()), ["a asks", "b says", "b1", "a says", "a1 a2", "b again"]);
        let opened = HashSet::from(["steps/a says".to_owned()]);
        assert_eq!(rows(steps, &opened), ["a asks", "b says", "b1", "a says", "open: a1 a2", "b again"]);
        assert_eq!(rows(RUNS, &HashSet::new()), ["a asks", "b says", "a says", "b again"], "with thinking details off");
    }

    #[test]
    fn answered_approvals_are_one_row_until_something_comes_between_them() {
        let entry = |kind, data| Entry { id: String::new(), seq: 0, turn: 0, kind, data, created_at: 0 };
        let approval = |status: &str| entry(Kind::Permission, json!({"status": status}));
        let entries = [
            approval("answered"),
            entry(Kind::Tool, json!({"title": "npm test"})),
            approval("expired"),
            entry(Kind::Agent, json!({"text": "Done", "final": true})),
            approval("answered"),
            entry(
                Kind::Notice,
                json!({"text": "Review it", "conversation": {"id": "dex", "name": "Dex", "state": "waiting"}}),
            ),
            approval("answered"),
            approval("pending"),
        ];
        let refs: Vec<&Entry> = entries.iter().collect();
        let rows: Vec<usize> = group(&refs, RUNS, &HashSet::new())
            .iter()
            .map(|item| if let Item::Requests(run) = item { run.len() } else { 0 })
            .collect();
        assert_eq!(rows, [2, 0, 1, 0, 1, 0], "a step isn't in the chat; one that waits is a card");
    }
}
