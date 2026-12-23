//! A chat's rows: the entries it draws, a routine's runs in a row as one, and so the requests in a row in one
//! conversation between bots and the answered approvals with nothing between them.

use super::{Entry, Kind};

/// One chat row: an entry, two or more runs of one routine in a row, or the requests in a row in one conversation.
#[derive(Debug)]
pub enum Item<'a> {
    Entry(&'a Entry),
    /// Never empty, oldest first.
    Conversation(Vec<&'a Entry>),
    /// Answered approvals with nothing between them. Never empty, oldest first.
    Requests(Vec<&'a Entry>),
    /// `last` has the routine's current name.
    Runs {
        last: &'a Entry,
        count: usize,
    },
}

/// Where a conversation's capsule leads.
#[derive(Debug)]
pub struct Lead {
    /// The first entry of its run, which a pick or a click names it by.
    pub entry: String,
    pub conversation: Option<String>,
    /// The message of its page it opens at: the one that has what it settled on, else where its run begins there.
    pub anchor: Option<String>,
    /// It settled, so what it settled on shows whole.
    pub concluded: bool,
}

impl Lead {
    /// None for no entries.
    pub fn of(run: &[&Entry]) -> Option<Self> {
        let (first, last) = (run.first()?, run.last()?);
        let anchor = |e: &&Entry| e.data["conversationAnchor"].as_str().map(str::to_owned);
        let concluded = last.data["conclusion"].is_object();
        Some(Self {
            entry: first.id.clone(),
            conversation: last.conversation().map(str::to_owned),
            anchor: concluded.then_some(last).and_then(anchor).or_else(|| run.iter().find_map(anchor)),
            concluded,
        })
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
        Item::Conversation(_) | Item::Requests(_) => return false,
    };
    if last.routine_run() != Some(routine) {
        return false;
    }
    *item = Item::Runs { last: e, count: count + 1 };
    true
}

/// Whether `e` belongs in the capsule of `run`, the messages in a row before it: it leads to the same conversation.
/// What a conversation settled on ends its capsule: a later message there starts another.
pub(super) fn joins(run: &[&Entry], e: &Entry) -> bool {
    e.conversation().is_some()
        && run.first().is_some_and(|first| first.conversation() == e.conversation())
        && run.last().is_some_and(|last| !last.data["conclusion"].is_object())
}

/// Adds `e` to its conversation's capsule at the end of `out`, or starts one; false when `e` leads to no conversation.
fn joins_conversation<'a>(out: &mut Vec<Item<'a>>, e: &'a Entry) -> bool {
    if !e.capsule() {
        return false;
    }
    match out.last_mut() {
        Some(Item::Conversation(run)) if joins(run, e) => run.push(e),
        _ => out.push(Item::Conversation(vec![e])),
    }
    true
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

/// The chat's rows, in order; steps neither break nor appear in them, and neither do routines' run lines
/// unless `routine_runs` (Show routine runs).
pub fn group<'a>(entries: &[&'a Entry], routine_runs: bool) -> Vec<Item<'a>> {
    let mut out = vec![];
    for &e in entries {
        if is_visible(e)
            && (routine_runs || !e.is_routine_status())
            && !joins_conversation(&mut out, e)
            && !joins_requests(&mut out, e)
            && !joins_runs(&mut out, e)
        {
            out.push(Item::Entry(e));
        }
    }
    out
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
            group(&refs, shown)
                .iter()
                .map(|item| {
                    let e = match item {
                        Item::Entry(e) | Item::Runs { last: e, .. } => e,
                        Item::Conversation(run) | Item::Requests(run) => &run[0],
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
        let counts: Vec<usize> = group(&refs, true)
            .iter()
            .map(|item| match item {
                Item::Runs { count, .. } => *count,
                Item::Entry(_) | Item::Conversation(_) | Item::Requests(_) => 1,
            })
            .collect();
        assert_eq!(counts, [13, 1, 1]);
    }

    #[test]
    fn requests_in_a_row_in_one_conversation_are_one_row() {
        let asked = |conversation: &str| Entry {
            id: String::new(),
            seq: 0,
            turn: 0,
            kind: Kind::Notice,
            data: json!({"text": "Review it", "conversation": {"id": conversation, "name": "Dex", "status": "sent"}}),
            created_at: 0,
        };
        let mut relay = asked("dex");
        relay.kind = Kind::User;
        assert!(relay.conversation().is_none());
        relay.data["from"] = "host".into();
        assert_eq!(relay.conversation(), Some("dex"));
        let entries = [asked("dex"), relay, asked("owen"), asked("dex")];
        let refs: Vec<&Entry> = entries.iter().collect();
        let runs: Vec<usize> = group(&refs, true)
            .iter()
            .map(|item| match item {
                Item::Conversation(run) => run.len(),
                Item::Entry(_) | Item::Runs { .. } | Item::Requests(_) => 0,
            })
            .collect();
        assert_eq!(runs, [2, 1, 1]);

        // What it settled on is the capsule's last line.
        let mut settled = asked("dex");
        settled.data =
            json!({"text": "Settled", "conclusion": {"conversation": "dex", "from": "Dex", "text": "Fine."}});
        let entries = [asked("dex"), settled, asked("dex")];
        let refs: Vec<&Entry> = entries.iter().collect();
        assert_eq!(group(&refs, true).len(), 2);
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
            entry(Kind::Notice, json!({"text": "Review it", "conversation": {"id": "dex", "name": "Dex"}})),
            approval("answered"),
            approval("pending"),
        ];
        let refs: Vec<&Entry> = entries.iter().collect();
        let rows: Vec<usize> =
            group(&refs, true).iter().map(|item| if let Item::Requests(run) = item { run.len() } else { 0 }).collect();
        assert_eq!(rows, [2, 0, 1, 0, 1, 0], "a step isn't in the chat; one that waits is a card");
    }
}
