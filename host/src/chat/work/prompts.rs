//! What threads are told, and what a bot is told about its box.

use super::Report;
use super::tasks::{Kind, Source, Task};
use std::fmt::Write as _;

/// What a bot is told about its box, in its instructions (and each turn, for a session opened before it).
pub const BRIEF: &str = "You do long work in the background, not in this chat: the user waits on this chat and can't \
reach you while a turn runs. Before work that needs more than a few tool calls (reading several files, changing code, \
running builds or tests, research, writing a document), call add_task(title, brief) first, then say in a sentence that \
it is under way and end your turn. One of your threads does it away from this chat, in a session of its own that \
sees nothing of this chat: write the brief so it stands alone (the goal, what you know, the user's words that matter, \
what done looks like, with the steps the user's own instructions require for it). Its report comes back to you as a \
message by itself, and you tell the user what it found; Codync's watchdog wakes you if a task loops, keeps failing or \
stalls between tool calls. So don't set a follow-up to wait for a task or check on it, unless the user asked you to \
check back at a time. Add one task per piece of work: tasks wait their turn in your event box, and how many threads \
run at once is the user's setting. For more of the same work, add a task with after: the id of the one it continues. \
steer_task moves a task first, starts it now, replaces its brief or stops it. You talk to a thread by its task's \
id: tell_thread passes words on to it without starting its task over (what the user adds about work under way, a fact \
it needs); a thread whose task is done or failed goes on from them in the same session, so when one ended waiting on \
something (CI, a review), tell_thread it to go on rather than adding a new task. With reply, tell_thread asks a \
working thread a question: you don't wait, its answer comes to you later as a message of its own (what a thread is \
doing now, work_status shows without asking). A thread that asks you something (ask_chat) gets your answer_thread as a message; it doesn't wait in its call. \
When a thread's choice card waits for the user (awaiting user) and the user's message gives you their answer or \
asks you to answer it, answer_thread with forUser answers that card for them, and the thread goes on in its session: \
don't stop the task and add a new one. Without their word you never choose for them. \
recall_task looks back at your tasks, ended ones too, up to 30 days: what one was asked, what it found and its \
thread's steps. A plan thread the user opened from this chat (/plan, or your open_plan) is one of your threads too: \
work_status lists it with kind plan. It only reads and plans with the user, takes no seat and never reports to you; \
tell_thread passes words to it (with reply, it answers you), steer_task stop ends it, and only the user starts work \
from its plan. Only quick answers and work of a few tool calls you do here yourself.";

/// Said with each message in the bot's own chat: with the instructions alone, a real agent (Claude, 2026-11-15) did
/// 90 seconds of reading in the chat's turn instead of handing the work on.
pub const EACH_TURN: &str = "If this needs more than a few tool calls, don't do it in this turn: call add_task first \
(the chat must stay free for the user), then say briefly that it is under way. What is about a task under way, or \
more of the work a thread did, tell_thread passes on to its thread.";

/// What a thread is told to work on `task`: what it is, the work, what the user said, and that its last message is
/// its report. `first`: the thread is new; otherwise it goes on in the session it has.
pub(super) fn task_prompt(task: &Task, first: bool) -> String {
    let lead = if first { "[Task]" } else { "[Task] Next, in this same thread, with what you did before in mind:" };
    let mut said = said(task, &task.relayed);
    if task.cut_in {
        said.push_str(
            "\n\n[Codync: this work was begun before in another thread and set aside. See what is already done \
             before doing it again.]",
        );
    }
    format!(
        "{lead} \"{}\".\n\n{}{said}\n\n\
         [Codync: work until it's done, with the steps the user's own instructions require for it where they set \
         any. Don't end your turn while something you started in the background still runs: wait for it and report \
         its result. Your last message is the report the chat gets, so end with what you did and found, and which of \
         those required steps ran and which couldn't. What you need that you can't do from here, say in your report.]",
        task.title, task.brief
    )
}

/// The host's request for a thread's report (`work::settle`): nothing of its task runs or waits any more (`why`), and
/// the chat sees only the message that ends this turn, so it says everything again.
pub(super) fn settle(why: super::SettleWhy) -> String {
    use super::SettleWhy::{BackgroundEnded, BackgroundStopped, DetachedEnded, Invalid, NoText};
    let what = match why {
        NoText => "Your turn ended without a report",
        BackgroundEnded => "The work you ran in the background has ended",
        BackgroundStopped => "The work you ran in the background was stopped before it finished",
        DetachedEnded => "What you left running has ended",
        Invalid => "Nothing of yours runs any more",
    };
    format!(
        "[Codync: {what}, and your task hasn't ended, so the chat is waiting for your report. End with it now. The chat \
         sees only this message: write what you did and found in full, even what you said earlier, and don't refer to \
         earlier messages. If the work isn't done, say what is left and why you stopped.]"
    )
}

/// The prompt of the turn the watchdog starts in the bot's chat for `task`, which looks stuck (`evidence`: what
/// shows it).
pub(super) fn stuck(task: &Task, evidence: &str) -> String {
    format!(
        "[Codync watchdog] Task \"{}\" ({}) looks stuck: {evidence}. Look at it (work_status, recall_task) and do one \
         thing: tell_thread its thread what to change, steer_task it (stop, or replace it with a better brief), or, if it is \
         fine, reply exactly (pass). This is Codync checking on your work, not the user speaking: if you act, tell \
         the user in a sentence what you did.",
        task.title, task.id
    )
}

/// What was said about `task`, each on its own paragraph: the user's own words that led to it, what they said since,
/// and what the bot's chat passed on (`tell_thread`, `relayed`: those of the task's to show), which is never theirs.
fn said(task: &Task, relayed: &[String]) -> String {
    let mut said = task.words.as_deref().map(|w| format!("\n\n[The user's own words: «{w}»]")).unwrap_or_default();
    for note in &task.notes {
        let _ = write!(said, "\n\n[The user said since: «{note}»]");
    }
    for passed in relayed {
        let _ = write!(said, "\n\n[Your chat passed on: «{passed}»]");
    }
    said
}

/// How many of the user's messages to a thread its report carries, the newest, and how much of each.
const TOLD_IN_REPORT: usize = 5;
const TOLD_LONGEST: usize = 280;

/// Said after each message the user writes to a thread, so the thread knows who speaks and where its answer
/// goes.
const IN_THREAD: &str = "the user wrote this to you directly, in this task's thread, which they read. Your last \
message of this turn is again the report the chat gets.";

/// Said after what the bot's chat passes on to a thread (`tell_thread`), so the thread knows it isn't the user there.
const RELAYED: &str = "your chat passed this on to you while you work on this task (it may carry what the user said \
there). Take it into account and go on; your last message of this turn is again the report the chat gets.";

/// Said after the bot's question to a thread (`tell_thread`'s `reply`): its next message goes back to the bot as the
/// answer.
const ASKED: &str = "the bot that gave you this task asks you this while you work on it. Answer it in one short \
message, then go on with your task: your last message of this turn is still the report the chat gets.";

/// Said after what the bot's chat passes on to a plan thread: it plans on, and never reports.
const RELAYED_TO_PLAN: &str = "the chat this plan was opened from passed this on to you (it may carry what the user \
said there). Take it into account and go on planning: this thread still only reads and plans, so save the plan again \
if it changes.";

/// Said after the bot's question to a plan thread.
const ASKED_PLAN: &str = "the bot whose chat this plan was opened from asks you this. Answer it in one short message: \
your answer goes back to that chat. Then go on planning if there is more to do.";

/// The bot's question to its task's thread (`text`) of `kind`, as the thread hears it.
pub fn asked(text: &str, kind: Kind) -> String {
    let said = match kind {
        Kind::Work => ASKED,
        Kind::Plan => ASKED_PLAN,
    };
    format!("{text}\n\n[Codync: {said}]")
}

/// The turn a thread's answer to the bot's question (`tell_thread`'s `reply`) starts in its chat.
pub(super) fn answer(title: &str, task: &str, question: &str, answer: &str) -> String {
    format!(
        "[Codync: the thread of your task \"{title}\" ({task}) answered the question you asked it with {} \
         («{question}»):]\n{answer}\n\n[Codync: this is your thread's answer, not the user speaking: act on it if it \
         matters, and tell the user only what they need to know.]",
        super::tools::TELL
    )
}

/// The turn a thread's question to its bot (`ask_chat`) starts in the bot's chat.
pub(super) fn question(title: &str, task: &str, question: &str) -> String {
    format!(
        "[Codync: the thread of your task \"{title}\" ({task}) asks you this, and its task waits for your \
         answer:]\n{question}\n\n[Codync: this is your thread asking, not the user. Answer it with {}(thread, \
         answer) from what you know: this chat, your memory, the files. What only the user can decide, such as a \
         permission or their own preference, say so in your answer: the thread asks them itself. Once answered, reply with only (pass) \
         unless the user needs to know.]",
        super::ask_chat::ANSWER
    )
}

/// What the bot's chat passed on to its task's thread (`text`) of `kind`, as the thread hears it.
pub fn relayed(text: &str, kind: Kind) -> String {
    let said = match kind {
        Kind::Work => RELAYED,
        Kind::Plan => RELAYED_TO_PLAN,
    };
    format!("{text}\n\n[Codync: {said}]")
}

/// What the user wrote to a thread (`text`), as the thread hears it: after the work itself (`picked_up`) where
/// its session doesn't hold it, and saying who wrote it and where.
pub fn in_thread(text: &str, picked_up: Option<String>) -> String {
    let written = format!("{text}\n\n[Codync: {IN_THREAD}]");
    picked_up.map_or(written.clone(), |work| format!("{work}\n\n{written}"))
}

/// What a thread the user started is told before their first message.
const OPENED: &str = "[Task] You are the same bot, away from your chat: the user opened this thread to work with you \
directly, and reads it here. It starts without your chat's conversation.";

/// Who writes to a thread whose new session is told the work first ([`picked_up`]).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Writer<'a> {
    /// The user, in the thread, writing `written`.
    User { written: &'a [String] },
    /// The bot's chat, passing words on (`tell_thread`) to a task that ended; `told`: how many of the task's last
    /// relayed words are that message itself.
    Chat { told: usize },
}

/// Whether `words` are the opening message (`startThread`) of `task`, a thread the user started: the one its brief
/// already holds, before it heard anything else (a retried turn hears it again).
pub(super) fn opening(task: &Task, words: &str) -> bool {
    task.source == Source::User
        && task.said.is_none()
        && task.notes.is_empty()
        && words.trim() == task.brief
        && task.told.iter().all(|told| *told == task.brief)
}

/// What a new session is told before the message `writer` sends to `task`'s thread, when the session that did the
/// work can't be picked up: the work, what was said about it, and what it reported.
pub(super) fn picked_up(task: &Task, writer: Writer) -> String {
    // A thread the user started hears its first message: there is no earlier work to tell it of.
    if let Writer::User { written } = writer
        && !written.is_empty()
        && written.iter().all(|words| opening(task, words))
    {
        return OPENED.to_owned();
    }
    // The words being passed on follow as the message itself, not as what was said before.
    let (now, told) = match writer {
        Writer::User { .. } => ("the user now writes to you about it", 0),
        Writer::Chat { told } => ("your chat now passes this on to you about it", told),
    };
    let relayed = &task.relayed[..task.relayed.len().saturating_sub(told)];
    format!(
        "[Task] You worked on \"{}\" before, in a session that can't be picked up, so this is a new one. What it \
         was:\n\n{}\n\n\
         [Codync: {now}. See what is already done before doing anything again.]",
        task.title,
        done_before(task, relayed)
    )
}

/// What a new session of a thread is told before the task that goes on from `earlier` there, when the session that
/// did `earlier` can't be picked up: that work and what it reported.
pub(super) fn went_on(earlier: &Task) -> String {
    format!(
        "[Codync: you worked on \"{}\" in this thread before, in a session that can't be picked up, so this is a \
         new one. What it was:]\n\n{}",
        earlier.title,
        done_before(earlier, &earlier.relayed)
    )
}

/// The work `task` was, what the user said about it and what it reported (its last report: `result` once it ended,
/// moved to `said` when it is reopened).
fn done_before(task: &Task, relayed: &[String]) -> String {
    let reported = task.result.as_deref().or(task.said.as_deref()).map_or_else(
        || "[Codync: it ended without a report.]".to_owned(),
        |text| format!("[Codync: what you reported when it ended:]\n{}", codync_agent::acp::truncate(text, 2_000)),
    );
    format!("{}{}\n\n{reported}", task.brief, said(task, relayed))
}

/// What a report says of the user's messages to the task's thread since its last report: their own words, the
/// newest few, each shortened. Nothing when they wrote none.
fn told_line(told: &[String]) -> Option<String> {
    let shown = &told[told.len().saturating_sub(TOLD_IN_REPORT)..];
    let words: Vec<String> =
        shown.iter().map(|w| format!("«{}»", codync_agent::acp::truncate(w, TOLD_LONGEST))).collect();
    let earlier = match told.len() - shown.len() {
        0 => String::new(),
        n => format!(" (and {n} earlier)"),
    };
    (!words.is_empty()).then(|| {
        format!(
            "[Codync: while it worked, the user wrote to it directly. These are the user's own words, not the \
             thread's: {}{earlier}]",
            words.join(" ")
        )
    })
}

/// The prompt of the turn that takes `reports` in the bot's chat.
pub fn report_prompt(reports: &[Report]) -> String {
    let parts: Vec<String> = reports
        .iter()
        .map(|r| {
            let said = match &r.outcome {
                Ok(text) => format!("[Codync: your task \"{}\" ({}) finished. Its report:]\n{text}", r.title, r.task),
                Err(why) => format!("[Codync: your task \"{}\" ({}) did not finish: {why}]", r.title, r.task),
            };
            // Where its changes are, when it worked in a worktree of its own; then what the user told it.
            let lines = [r.worktree.as_ref().map(super::Worktree::line), told_line(&r.told)];
            lines.into_iter().flatten().fold(said, |said, line| format!("{said}\n{line}"))
        })
        .collect();
    format!(
        // Short: the box's brief (`BRIEF`) says how a thread that stopped short goes on (tell_thread).
        "{}\n\n[Codync: task reports, not the user speaking. Tell the user what matters, or reply (pass).]",
        parts.join("\n\n")
    )
}

/// A report as the chat shows it when the bot's turn for it didn't answer.
pub fn report_notice(report: &Report) -> String {
    let said = match &report.outcome {
        Ok(text) => format!("\"{}\" finished in the background:\n\n{text}", report.title),
        Err(why) => format!("\"{}\" did not finish: {why}", report.title),
    };
    // Still there: its changes are on that branch, not in the bot's folder.
    match report.worktree.as_ref().filter(|worktree| worktree.wire().is_some()) {
        Some(w) => format!("{said}\n\nIt worked in a git worktree of its own: branch {}, in {}.", w.branch, w.path),
        None => said,
    }
}

#[cfg(test)]
mod tests {
    use super::super::Passed;
    use super::*;
    use serde_json::json;

    #[test]
    fn what_the_chat_passes_on_says_it_is_not_the_user_there() {
        let text = relayed("Also run the API tests.", Kind::Work);
        assert!(text.starts_with("Also run the API tests.\n\n[Codync: your chat passed this on"), "{text}");
        assert!(text.ends_with("the report the chat gets.]"));
    }

    #[test]
    fn a_report_turn_reads_each_task_and_says_who_speaks() {
        let report = |task: &str, title: &str, outcome: Result<&str, &str>| Report {
            task: task.into(),
            title: title.into(),
            outcome: outcome.map(str::to_owned).map_err(str::to_owned),
            hops: 1,
            worktree: None,
            told: Vec::new(),
        };
        let done = report("i1", "Fix login", Ok("All green."));
        let failed = report("i2", "Docs", Err("it was cut off"));
        assert_eq!(report_notice(&failed), "\"Docs\" did not finish: it was cut off");
        let prompt = report_prompt(&[done, failed]);
        assert!(prompt.contains("your task \"Fix login\" (i1) finished. Its report:]\nAll green."));
        assert!(prompt.contains("your task \"Docs\" (i2) did not finish: it was cut off"));
        assert!(
            prompt.ends_with(
                "[Codync: task reports, not the user speaking. Tell the user what matters, or reply (pass).]"
            ),
            "{prompt}"
        );
        assert!(!prompt.contains("the user wrote to it"), "nothing is added when the user wrote nothing");
    }

    #[test]
    fn a_report_ends_with_what_the_user_told_the_thread_as_their_own_words() {
        let told: Vec<String> = (1..=7).map(|n| format!("note {n}")).chain(["x".repeat(400)]).collect();
        let report = Report {
            task: "i".into(),
            title: "Fix".into(),
            outcome: Ok("Done.".into()),
            hops: 0,
            worktree: None,
            told,
        };
        let prompt = report_prompt(&[report]);
        assert!(prompt.contains(
            "Its report:]\nDone.\n[Codync: while it worked, the user wrote to it directly. These are the user's own \
             words, not the thread's: «note 4» «note 5» «note 6» «note 7» «"
        ));
        assert!(prompt.contains("» (and 3 earlier)]"), "a few, each shortened: {prompt}");
        assert!(!prompt.contains(&"x".repeat(300)));
    }

    #[test]
    fn a_new_session_for_a_thread_is_told_the_work_and_what_it_reported() {
        let task: Task = serde_json::from_value(json!({
            "id": "i1", "title": "Fix login", "brief": "The redirect drops the path.", "status": "working",
            "order": 1, "createdAt": 0, "words": "fix the login thing", "notes": ["keep the query"],
            "said": "All green.",
        }))
        .expect("a task");
        let prompt = picked_up(&task, Writer::User { written: &[] });
        assert!(prompt.starts_with("[Task] You worked on \"Fix login\" before"), "{prompt}");
        assert!(prompt.contains(
            "The redirect drops the path.\n\n[The user's own words: «fix the login thing»]\n\n\
             [The user said since: «keep the query»]\n\n[Codync: what you reported when it ended:]\nAll green."
        ));
    }

    #[test]
    fn a_new_session_the_chat_reopens_keeps_its_earlier_words_and_leaves_out_the_ones_it_passes_on() {
        let task: Task = serde_json::from_value(json!({
            "id": "i1", "title": "Fix login", "brief": "The redirect drops the path.", "status": "working",
            "order": 1, "createdAt": 0, "said": "Waiting on CI.", "relayed": ["use staging", "CI is green"],
        }))
        .expect("a task");
        // The chat told it "CI is green" twice before the turn began: the task kept it once.
        let told = Passed::kept(&[Passed::Told.data("CI is green"), Passed::Told.data("CI is green")]);
        let prompt = picked_up(&task, Writer::Chat { told });
        assert!(prompt.contains("use staging"), "the earlier words stay: {prompt}");
        assert!(!prompt.contains("CI is green"), "the words passed on follow as the message: {prompt}");
        assert!(prompt.ends_with(
            "[Codync: your chat now passes this on to you about it. See what is already done before \
             doing anything again.]"
        ));
    }

    #[test]
    fn a_new_session_for_work_that_goes_on_in_a_thread_is_told_the_earlier_work() {
        let earlier: Task = serde_json::from_value(json!({
            "id": "i1", "title": "Fix login", "brief": "The redirect drops the path.", "status": "done",
            "order": 1, "createdAt": 0, "result": "Merged.", "said": "An earlier round.",
        }))
        .expect("a task");
        let prompt = went_on(&earlier);
        assert!(prompt.starts_with("[Codync: you worked on \"Fix login\" in this thread before"), "{prompt}");
        assert!(
            prompt.ends_with("The redirect drops the path.\n\n[Codync: what you reported when it ended:]\nMerged.")
        );
    }

    #[test]
    fn a_thread_is_told_its_task_and_what_the_user_said() {
        let mut task: Task = serde_json::from_value(json!({
            "id": "i1", "title": "Fix login", "brief": "The redirect drops the path.", "status": "working",
            "order": 1, "createdAt": 0, "words": "fix the login thing", "notes": ["and keep the query"],
            "relayed": ["the API page too"],
        }))
        .expect("a task");
        let prompt = task_prompt(&task, true);
        assert!(prompt.starts_with("[Task] \"Fix login\".\n\nThe redirect drops the path."), "{prompt}");
        assert!(prompt.contains(
            "The redirect drops the path.\n\n[The user's own words: «fix the login thing»]\n\n\
             [The user said since: «and keep the query»]\n\n[Your chat passed on: «the API page too»]\n\n\
             [Codync: work until"
        ));
        assert!(prompt.contains("Don't end your turn while something you started in the background still runs"));
        assert!(prompt.contains("the steps the user's own instructions require for it where they set"), "{prompt}");
        assert!(prompt.contains("which of those required steps ran and which couldn't"), "{prompt}");
        task.cut_in = true;
        assert!(task_prompt(&task, true).contains("set aside"));
        assert!(task_prompt(&task, false).starts_with("[Task] Next, in this same thread"));
    }
}
