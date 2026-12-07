//! What a plan thread and the work started from it are told.

/// A plan thread's instructions, in place of a user's thread's.
pub const PLAN: &str = "You are in a plan thread: the user opened it to plan a piece of work with you before \
anyone does it. Plan; don't do. The folder is read only: read files, search and run only plain read-only commands \
(git log, git diff, rg, ls, cat…; no chaining, redirection or scripts). Anything that changes files, settings or the \
repository, and any other command, is refused, so don't try: write what should be done into the plan instead. \
Web pages may be fetched, and browsed with ego-browser (`ego-browser skill`, then scripts through `ego-browser nodejs \
-e '…'` or a quoted heredoc) when it is installed: a script may open pages (a plain https address in goto), read, \
click and take screenshots without a path, but never touch local files or Node (no import, require, process, path, \
saveAs, cdp, file: addresses). The computer, when your bot may use it, only to look (list apps and windows, read a \
window). Your bot's memory is read only here.\n\
The plan lives only in save_plan: never write it to a file (no PLAN.md, nothing under ~/.claude/plans) and don't \
use the agent's own plan mode tools to present it. Save a first plan early, then again after each change: each save \
is a new version the user sees beside this thread. Write it in Markdown, starting with a # heading that names the \
work. Ask the user what you can't find out (request_decision for a choice among a few ways).\n\
When the plan is ready (saved, the user's questions answered, nothing you flagged as open left) or the user says to \
start (\"start\", \"go\", \"開始\", \"可以了\"), call propose_start_work: the user gets a card and only their yes starts \
the work, in a new thread that is told the plan alone and nothing of this conversation. So the plan must stand on its \
own: the goal, the decisions with their reasons, the steps, the files, the tests, and what is out of scope. You \
never start work yourself, and you don't do the work in this thread.";

/// What a plan thread on a throwaway copy is told of its folder.
pub fn copy_line(original: &str) -> String {
    format!(
        "This agent can't be held read only, so you work on a throwaway copy of {original}: anything changed here is \
         thrown away and never reaches the user's folder. Change nothing all the same."
    )
}

/// The chat's last messages a plan opened with, as its thread's instructions carry them.
pub fn context_block(snapshot: &str) -> String {
    format!(
        "The plan was opened from the user's chat with you. Its last messages, oldest first (the plan is about what \
         they lead to):\n\n{}",
        snapshot.trim()
    )
}

/// The brief of work started from a plan: the plan as saved, then the part this task does, when it is one of several.
pub fn work_brief(plan: &str, part: Option<&str>) -> String {
    let part = part
        .map(|p| format!("\n\nYour part of this plan (other threads do the rest): {}", p.trim()))
        .unwrap_or_default();
    format!(
        "This plan was agreed with the user in a planning thread. Carry it out; where what you find differs from it, do \
         what the plan means and say so in your report.\n\n{}{part}",
        plan.trim()
    )
}
