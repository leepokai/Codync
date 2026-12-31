//! The pull request a task's thread is tied to (`work[].pr`): the newest for its worktree's branch (an open one first)
//! while the worktree is there, else the first GitHub pull request link its report gives, else one its thread announced
//! (its messages, `gh pr create`'s output; newest first), else the one it was tied to before. A candidate `gh` can't
//! find is passed over for the next. Looked up with the user's own `gh`, so its login is theirs; a computer without
//! `gh`, signed out or on another forge shows none. Kept on the task, so it outlives the host, and looked up again when
//! its thread's turns end and, at most once a minute, while an app shows the thread (`refreshThreadPr`).

use super::tasks::{self, Task};
use crate::LockExt as _;
use crate::analytics::{self, Event};
use crate::hub::Hub;
use crate::store::{Entry, EntryKind, Store};
use anyhow::{Context as _, Result, anyhow, bail};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

/// What `gh` is asked for, for one pull request.
const FIELDS: &str = "number,url,state,isDraft,statusCheckRollup,reviewDecision,updatedAt";
/// How long `gh` may take before it is stopped.
const GH_LIMIT: Duration = Duration::from_secs(20);
/// How much of its transcript, newest first, a thread's link is looked for in.
const SCANNED: i64 = 300;
/// How many links a look tries at most, best first, besides the one it had.
const LINKS_TRIED: usize = 4;
/// The least time between two looks for a thread an app shows (`refreshThreadPr`).
pub const SHOWN_EVERY: Duration = Duration::from_mins(1);
/// A thread's turn ended: it is looked up whatever the last look was, since that turn may have just opened it.
pub const TURN_EVERY: Duration = Duration::ZERO;

static LINK: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"https://github\.com/[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+/pull/[0-9]+").expect("a valid pattern")
});

/// Where a pull request stands, as GitHub colours it.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "camelCase")]
pub enum State {
    Open,
    Draft,
    Merged,
    Closed,
}

/// Its checks, all told: one failing fails them, else one still running keeps them pending.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "camelCase")]
pub enum Checks {
    Passing,
    Failing,
    Pending,
}

/// Its reviews, as GitHub decides them.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "camelCase")]
#[expect(clippy::enum_variant_names, reason = "GitHub's own words, on the wire")]
pub enum Review {
    Approved,
    ChangesRequested,
    ReviewRequired,
}

/// A thread's pull request (`work[].pr`).
#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Pull {
    pub number: u64,
    pub url: String,
    pub state: State,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checks: Option<Checks>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review: Option<Review>,
}

/// What a thread's pull request is looked up by.
#[derive(Clone, PartialEq, Eq, Debug)]
enum Look {
    /// A link: the one it reported, or the one it had.
    Link { url: String, reported: bool },
    /// Its worktree's branch, in that worktree.
    Branch { dir: String, branch: String },
}

impl Look {
    /// `source` of `thread_pr_checked`.
    fn source(&self) -> &'static str {
        match self {
            Self::Link { reported: true, .. } => "reported",
            Self::Link { reported: false, .. } => "known",
            Self::Branch { .. } => "branch",
        }
    }
}

/// Why a look found nothing to show, as `thread_pr_checked`'s `outcome`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Missed {
    /// `gh` isn't on this computer.
    NoGh,
    /// `gh` isn't signed in.
    SignedOut,
    /// The repository isn't on GitHub.
    NotGitHub,
    /// Anything else `gh` said.
    Failed,
}

impl Missed {
    fn name(self) -> &'static str {
        match self {
            Self::NoGh => "no_gh",
            Self::SignedOut => "signed_out",
            Self::NotGitHub => "not_github",
            Self::Failed => "failed",
        }
    }

    /// What `gh`'s complaint means.
    fn of(said: &str) -> Self {
        let said = said.to_lowercase();
        if said.contains("gh auth login") || said.contains("not logged") || said.contains("authentication") {
            Self::SignedOut
        } else if said.contains("none of the git remotes")
            || said.contains("no git remotes")
            || said.contains("not a git repository")
        {
            Self::NotGitHub
        } else {
            Self::Failed
        }
    }
}

/// How a look ended, kept per thread so `thread_pr_checked` fires only when it changes.
#[derive(Clone, PartialEq, Eq, Debug)]
enum Outcome {
    Found(State),
    None,
    Missed(Missed),
}

impl Outcome {
    fn name(&self) -> &'static str {
        match self {
            Self::Found(_) => "found",
            Self::None => "none",
            Self::Missed(missed) => missed.name(),
        }
    }
}

/// What the host remembers of each thread's looks while it runs: when the last began and how the last ended.
#[derive(Default)]
pub struct Looks(std::sync::Mutex<std::collections::HashMap<String, LookState>>);

/// One thread's looks: when the last began, which one that is, and how the last that counted ended.
struct LookState {
    at: Instant,
    generation: u64,
    outcome: Option<Outcome>,
}

/// How a look's end counts.
#[derive(Debug, PartialEq, Eq)]
struct Ended {
    /// No look of the thread began after it: what it found may be saved.
    latest: bool,
    /// It ended otherwise than the last look that counted (`thread_pr_checked`).
    changed: bool,
}

impl Looks {
    /// Whether thread `id` may be looked up now, `every` after its last look began; if so, that look begins now, and
    /// this is its generation.
    fn begin(&self, id: &str, every: Duration) -> Option<u64> {
        let mut looks = self.0.locked();
        let look = looks.entry(id.to_owned()).or_insert(LookState { at: Instant::now(), generation: 0, outcome: None });
        if look.generation > 0 && look.at.elapsed() < every {
            return None;
        }
        look.at = Instant::now();
        look.generation += 1;
        Some(look.generation)
    }

    /// Thread `id`'s look `generation` ended `outcome`. A look that a later one overtook counts for nothing: it
    /// saves nothing, so an older answer never replaces a newer one.
    fn ended(&self, id: &str, generation: u64, outcome: Outcome) -> Ended {
        let mut looks = self.0.locked();
        let Some(look) = looks.get_mut(id).filter(|look| look.generation == generation) else {
            return Ended { latest: false, changed: false };
        };
        let changed = look.outcome.as_ref() != Some(&outcome);
        look.outcome = Some(outcome);
        Ended { latest: true, changed }
    }
}

/// Looks thread `thread` of `bot` up again, in the background, unless it was `every` ago or less.
pub fn refresh(hub: &Arc<Hub>, bot: &str, thread: &str, every: Duration) {
    let Ok(runtime) = tokio::runtime::Handle::try_current() else { return };
    let Some(generation) = hub.work.pulls.begin(thread, every) else { return };
    let (hub, bot, thread) = (hub.clone(), bot.to_owned(), thread.to_owned());
    runtime.spawn(async move { look_up(&hub, &bot, &thread, generation).await });
}

/// `refreshThreadPr`: an app shows thread `thread` of `bot`. It is looked up again unless it was a minute ago or
/// less, and the answer is its pull request as saved then (none: it has none). The bot's `work` carries it too, but an
/// older thread's row isn't there: the app shows this one.
pub async fn shown(hub: &Arc<Hub>, bot: &str, thread: &str) -> Option<Pull> {
    if let Some(generation) = hub.work.pulls.begin(thread, SHOWN_EVERY) {
        look_up(hub, bot, thread, generation).await;
    }
    let (hub, bot, thread) = (hub.clone(), bot.to_owned(), thread.to_owned());
    tokio::task::spawn_blocking(move || task_of(&hub.store, &bot, &thread)?.pull).await.ok().flatten()
}

/// The task thread `thread` of `bot`'s works or worked on last: in its box, else (an older thread's) in the archive.
fn task_of(store: &Store, bot: &str, thread: &str) -> Option<Task> {
    latest(&tasks::load(store, bot), thread).or_else(|| super::archive::last_of(store, bot, thread))
}

async fn look_up(hub: &Arc<Hub>, bot: &str, thread: &str, generation: u64) {
    let found = {
        let (hub, bot, thread) = (hub.clone(), bot.to_owned(), thread.to_owned());
        tokio::task::spawn_blocking(move || {
            let task = task_of(&hub.store, &bot, &thread)?;
            let looks = targets(&task, announced(&hub.store, &thread));
            Some((task.id, task.pull, looks))
        })
        .await
        .ok()
        .flatten()
    };
    let Some((task, had, looks)) = found else { return };
    let Some(first) = looks.first() else { return };
    let (mut found, mut missed) = (None, None);
    for look in &looks {
        match fetch(look).await {
            Ok(Some(pull)) => {
                found = Some((look, pull));
                break;
            }
            Ok(None) => {}
            // No other candidate fares better.
            Err(stop @ (Missed::NoGh | Missed::SignedOut)) => {
                missed = Some(stop);
                break;
            }
            Err(other) => {
                missed.get_or_insert(other);
            }
        }
    }
    let (outcome, source, pull) = match (found, missed) {
        (Some((look, pull)), _) => (Outcome::Found(pull.state), look.source(), Some(pull)),
        (None, Some(missed)) => (Outcome::Missed(missed), first.source(), had.clone()),
        (None, None) => (Outcome::None, first.source(), None),
    };
    let ended = hub.work.pulls.ended(thread, generation, outcome.clone());
    if !ended.latest {
        return;
    }
    if ended.changed {
        let properties = json!({"outcome": outcome.name(), "source": source, "state": pull.as_ref().map(|p| p.state)});
        analytics::capture(hub, Event::ThreadPrChecked, properties.as_object().cloned().unwrap_or_default());
    }
    if pull != had {
        save(hub, bot, &task, pull);
    }
}

/// Task `id` of `bot`'s is tied to `pull` now, in its box (its bot's clients hear) or in the archive (an older
/// thread: the next list of older threads has it). Under the box's lock, so a task brought back meanwhile isn't
/// archived again.
fn save(hub: &Hub, bot: &str, id: &str, pull: Option<Pull>) {
    let saved = tasks::change(hub, bot, |tasks| {
        if let Some(task) = tasks.iter_mut().find(|t| t.id == id) {
            task.pull = pull;
            return Ok(true);
        }
        let Some(data) = hub.store.archived_task(bot, id)? else { return Ok(false) };
        let mut task: Task = serde_json::from_str(&data)?;
        task.pull = pull;
        // One statement that never inserts: a task deleted meanwhile stays deleted.
        hub.store.update_archived_task(bot, id, &serde_json::to_string(&task)?)?;
        Ok(false)
    });
    match saved {
        Ok(true) => hub.emit_bot(bot),
        Ok(false) => {}
        Err(error) => {
            tracing::warn!(bot, task = id, error = format!("{error:#}"), "couldn't save a thread's pull request");
        }
    }
}

/// The task of `tasks` thread `thread` works or worked on last.
fn latest(tasks: &[Task], thread: &str) -> Option<Task> {
    let mine = tasks.iter().filter(|t| t.thread.as_deref() == Some(thread));
    mine.max_by_key(|t| (!t.status.ended(), t.started_at)).cloned()
}

/// The pull request links thread `thread` announced, newest first: in its messages and in `gh pr create`'s output,
/// not in what its other tools read, ran or edited.
fn announced(store: &Store, thread: &str) -> Vec<String> {
    let entries = store.history(thread, i64::MAX, SCANNED).unwrap_or_default();
    let creates = |e: &Entry| e.data["title"].as_str().is_some_and(|t| t.contains("gh pr create"));
    let said = entries.iter().rev().filter_map(|e| {
        if e.kind == EntryKind::Agent.as_str() {
            e.data["text"].as_str()
        } else if e.kind == EntryKind::Tool.as_str() && creates(e) {
            e.data["output"].as_str()
        } else {
            None
        }
    });
    said.flat_map(links).collect()
}

/// The pull request links in `text`, in its order.
fn links(text: &str) -> Vec<String> {
    LINK.find_iter(text).map(|m| m.as_str().to_owned()).collect()
}

/// What `task`'s pull request is looked up by, best first: its worktree's branch while the worktree is there (the
/// pull request whose head is its own), the links its report gives, then those its thread announced (`announced`),
/// then the one it had.
fn targets(task: &Task, announced: Vec<String>) -> Vec<Look> {
    let mut looks = Vec::new();
    if let Some(worktree) = task.worktree.as_ref().filter(|w| w.left.there()) {
        looks.push(Look::Branch { dir: worktree.path.clone(), branch: worktree.branch.clone() });
    }
    let mut urls: Vec<String> = Vec::new();
    for url in task.result.as_deref().map(links).unwrap_or_default().into_iter().chain(announced) {
        if urls.len() < LINKS_TRIED && !urls.contains(&url) {
            urls.push(url);
        }
    }
    let had = task.pull.as_ref().filter(|p| !urls.contains(&p.url));
    looks.extend(urls.into_iter().map(|url| Look::Link { url, reported: true }));
    looks.extend(had.map(|p| Look::Link { url: p.url.clone(), reported: false }));
    looks
}

/// Asks `gh`. `Ok(None)`: there is no pull request to show.
async fn fetch(look: &Look) -> Result<Option<Pull>, Missed> {
    let gh = codync_agent::backends::which("gh").ok_or(Missed::NoGh)?;
    let said = match look {
        Look::Link { url, .. } => gh_json(&gh, None, &["pr", "view", url, "--json", FIELDS]).await,
        Look::Branch { dir, branch } => {
            let args = ["pr", "list", "--head", branch, "--state", "all", "--limit", "10", "--json", FIELDS];
            gh_json(&gh, Some(dir), &args).await
        }
    };
    let said = said.map_err(|error| {
        let error = format!("{error:#}");
        tracing::debug!(error, "couldn't look up a thread's pull request");
        Missed::of(&error)
    })?;
    Ok(match said {
        Value::Array(pulls) => pick(&pulls),
        pull => parse(&pull),
    })
}

/// Runs `gh <args>` (in `dir`, else the host's own folder) and reads what it printed as JSON.
async fn gh_json(gh: &std::path::Path, dir: Option<&str>, args: &[&str]) -> Result<Value> {
    let mut cmd = tokio::process::Command::new(gh);
    if let Some(dir) = dir {
        cmd.current_dir(dir);
    }
    // Never a prompt, an update notice or a pager: nobody is there to answer one.
    cmd.env("GH_PROMPT_DISABLED", "1")
        .env("GH_NO_UPDATE_NOTIFIER", "1")
        .env("GH_PAGER", "")
        .env("NO_COLOR", "1")
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true)
        .args(args);
    let out = tokio::time::timeout(GH_LIMIT, cmd.output()).await.map_err(|_| anyhow!("gh took too long"))?;
    let out = out.context("starting gh")?;
    if !out.status.success() {
        bail!("gh failed: {}", String::from_utf8_lossy(&out.stderr).trim());
    }
    serde_json::from_slice(&out.stdout).context("reading gh's answer")
}

/// Of a branch's pull requests (`gh pr list`), the one to show: the newest open one, else the newest.
fn pick(pulls: &[Value]) -> Option<Pull> {
    let updated = |p: &&Value| p["updatedAt"].as_str().unwrap_or_default().to_owned();
    let open = pulls.iter().filter(|p| p["state"] == "OPEN").max_by_key(updated);
    parse(open.or_else(|| pulls.iter().max_by_key(updated))?)
}

/// One pull request as `gh --json` gives it.
fn parse(pull: &Value) -> Option<Pull> {
    let state = match (pull["state"].as_str()?, pull["isDraft"] == true) {
        ("OPEN", true) => State::Draft,
        ("OPEN", false) => State::Open,
        ("MERGED", _) => State::Merged,
        ("CLOSED", _) => State::Closed,
        _ => return None,
    };
    let review = match pull["reviewDecision"].as_str() {
        Some("APPROVED") => Some(Review::Approved),
        Some("CHANGES_REQUESTED") => Some(Review::ChangesRequested),
        Some("REVIEW_REQUIRED") => Some(Review::ReviewRequired),
        _ => None,
    };
    Some(Pull {
        number: pull["number"].as_u64()?,
        url: pull["url"].as_str()?.to_owned(),
        state,
        checks: checks(pull["statusCheckRollup"].as_array().map_or(&[], Vec::as_slice)),
        review,
    })
}

/// Its checks all told; none when it has none.
fn checks(rollup: &[Value]) -> Option<Checks> {
    let each = rollup.iter().map(|check| {
        // A check run has a status and, once completed, a conclusion; a commit status has a state.
        let word = check["conclusion"].as_str().filter(|c| !c.is_empty()).or(check["state"].as_str());
        match (check["status"].as_str(), word) {
            (Some(status), _) if status != "COMPLETED" => Checks::Pending,
            (_, Some("SUCCESS" | "NEUTRAL" | "SKIPPED")) => Checks::Passing,
            (_, Some("PENDING" | "EXPECTED") | None) => Checks::Pending,
            _ => Checks::Failing,
        }
    });
    let all: Vec<Checks> = each.collect();
    [Checks::Failing, Checks::Pending, Checks::Passing].into_iter().find(|c| all.contains(c))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pr(state: &str, draft: bool, updated: &str, number: u64) -> Value {
        json!({"number": number, "url": format!("https://github.com/o/r/pull/{number}"), "state": state,
               "isDraft": draft, "updatedAt": updated, "reviewDecision": "", "statusCheckRollup": []})
    }

    #[test]
    fn a_pull_request_reads_its_state_checks_and_review() {
        let mut open = pr("OPEN", false, "2026-01-01T00:00:00Z", 7);
        open["reviewDecision"] = "APPROVED".into();
        open["statusCheckRollup"] = json!([
            {"__typename": "CheckRun", "status": "COMPLETED", "conclusion": "SUCCESS"},
            {"__typename": "StatusContext", "state": "SUCCESS"},
        ]);
        let pull = parse(&open).expect("a pull request");
        assert_eq!(pull.state, State::Open);
        assert_eq!((pull.checks, pull.review), (Some(Checks::Passing), Some(Review::Approved)));
        assert_eq!(parse(&pr("OPEN", true, "", 1)).map(|p| p.state), Some(State::Draft));
        assert_eq!(parse(&pr("MERGED", false, "", 1)).map(|p| p.state), Some(State::Merged));
        assert_eq!(
            parse(&pr("CLOSED", false, "", 1)).map(|p| (p.state, p.checks, p.review)),
            Some((State::Closed, None, None))
        );
        assert_eq!(parse(&json!({"state": "OPEN"})), None, "no number or link: nothing to show");
    }

    #[test]
    fn one_failing_check_fails_them_and_one_running_keeps_them_pending() {
        let run = |status: &str, conclusion: &str| json!({"status": status, "conclusion": conclusion});
        assert_eq!(checks(&[run("COMPLETED", "SUCCESS"), run("COMPLETED", "FAILURE")]), Some(Checks::Failing));
        assert_eq!(checks(&[run("COMPLETED", "SUCCESS"), run("IN_PROGRESS", "")]), Some(Checks::Pending));
        assert_eq!(checks(&[run("COMPLETED", "SKIPPED"), json!({"state": "PENDING"})]), Some(Checks::Pending));
        assert_eq!(checks(&[json!({"state": "ERROR"})]), Some(Checks::Failing));
        assert_eq!(checks(&[run("COMPLETED", "CANCELLED")]), Some(Checks::Failing));
        assert_eq!(checks(&[]), None);
    }

    #[test]
    fn a_branch_shows_its_newest_open_pull_request_else_its_newest() {
        let old_open = pr("OPEN", false, "2026-01-01T00:00:00Z", 1);
        let merged = pr("MERGED", false, "2026-03-01T00:00:00Z", 2);
        let open = pr("OPEN", true, "2026-02-01T00:00:00Z", 3);
        assert_eq!(pick(&[old_open.clone(), merged.clone(), open]).map(|p| p.number), Some(3));
        let closed = pr("CLOSED", false, "2026-01-01T00:00:00Z", 4);
        assert_eq!(pick(&[closed, merged]).map(|p| p.number), Some(2));
        assert_eq!(pick(&[]), None);
    }

    #[test]
    fn a_thread_is_looked_up_by_its_branch_then_its_report_then_its_transcript_then_what_it_had() {
        let link = |n: u64, reported: bool| Look::Link { url: format!("https://github.com/o/r/pull/{n}"), reported };
        let mut task = Task::waiting("t", "b", None, None, 0);
        assert_eq!(targets(&task, vec![]), vec![], "no link and no worktree: nothing to look up");
        task.pull = parse(&pr("OPEN", false, "", 9));
        assert_eq!(targets(&task, vec![]), vec![link(9, false)]);
        let said = vec!["https://github.com/o/r/pull/10".to_owned(), "https://github.com/o/r/pull/9".to_owned()];
        assert_eq!(targets(&task, said.clone()), vec![link(10, true), link(9, true)], "what it had, once");
        task.result =
            Some("Opened https://github.com/o/r/pull/11, which follows https://github.com/o/r/pull/12.".into());
        assert_eq!(
            targets(&task, said.clone()),
            vec![link(11, true), link(12, true), link(10, true), link(9, true)],
            "the report's links in its order first"
        );
        task.worktree = serde_json::from_value(
            json!({"branch": "codync/t", "path": "/w", "cwd": "/w", "base": "abc", "left": "inUse"}),
        )
        .ok();
        let looks = targets(&task, said);
        assert_eq!(looks.first(), Some(&Look::Branch { dir: "/w".into(), branch: "codync/t".into() }));
        assert_eq!(looks.len(), 1 + LINKS_TRIED, "at most LINKS_TRIED links, besides what it had");
    }

    #[test]
    fn only_github_pull_request_links_count() {
        assert_eq!(links("see https://github.com/o/r/issues/3"), Vec::<String>::new());
        assert_eq!(
            links("PR: https://github.com/leepokai/Codync/pull/684)."),
            vec!["https://github.com/leepokai/Codync/pull/684".to_owned()]
        );
        assert_eq!(links("https://gitlab.com/o/r/-/merge_requests/2"), Vec::<String>::new());
    }

    #[test]
    fn gh_complaints_are_told_apart() {
        assert_eq!(Missed::of("To get started with GitHub CLI, please run:  gh auth login"), Missed::SignedOut);
        assert_eq!(
            Missed::of("none of the git remotes configured for this repository point to a known GitHub host"),
            Missed::NotGitHub
        );
        assert_eq!(Missed::of("HTTP 502"), Missed::Failed);
    }

    #[test]
    fn a_thread_is_looked_up_at_most_once_in_its_interval_and_its_outcome_counts_once() {
        let looks = Looks::default();
        let first = looks.begin("t", Duration::from_mins(1)).expect("a first look");
        assert_eq!(looks.begin("t", Duration::from_mins(1)), None, "again too soon");
        assert_eq!(looks.ended("t", first, Outcome::None), Ended { latest: true, changed: true });
        assert_eq!(looks.ended("t", first, Outcome::None), Ended { latest: true, changed: false });
        let older = looks.begin("t", Duration::ZERO).expect("a turn's end always looks");
        let newer = looks.begin("t", Duration::ZERO).expect("and again");
        assert_eq!(looks.ended("t", newer, Outcome::Found(State::Open)), Ended { latest: true, changed: true });
        assert!(!looks.ended("t", older, Outcome::Found(State::Merged)).latest, "an overtaken look saves nothing");
    }

    #[test]
    fn an_older_threads_pull_request_is_saved_in_the_archive_and_a_boxed_ones_in_its_box() {
        use crate::chat::calls::context::tests::{bot, hub};
        let hub = hub();
        hub.store.save_bot(&bot("b1", "Mika", "/nowhere")).expect("saved");
        let task = |id: &str| -> Task {
            serde_json::from_value(json!({"id": id, "title": id, "brief": "b", "status": "done", "order": 1,
                "createdAt": 0, "endedAt": 5, "thread": format!("thread-{id}")}))
            .expect("a task")
        };
        let old = task("old");
        let data = serde_json::to_string(&old).expect("json");
        hub.store.archive_tasks("b1", &[(old.id.clone(), old.thread.clone(), 5, data)]).expect("archived");
        tasks::change(&hub, "b1", |tasks| {
            tasks.push(task("new"));
            Ok(())
        })
        .expect("boxed");
        let merged = parse(&pr("MERGED", false, "", 3));
        save(&hub, "b1", "old", merged.clone());
        save(&hub, "b1", "new", merged.clone());
        let archived: Task =
            serde_json::from_str(&hub.store.archived_task("b1", "old").expect("read").expect("still archived"))
                .expect("a task");
        assert_eq!(archived.pull, merged);
        assert_eq!(tasks::load(&hub.store, "b1").iter().find(|t| t.id == "new").and_then(|t| t.pull.clone()), merged);
        assert!(tasks::load(&hub.store, "b1").iter().all(|t| t.id != "old"), "the archived one stays out of the box");
    }

    #[test]
    fn the_wire_names_it_in_camel_case() {
        let pull = Pull {
            number: 5,
            url: "u".into(),
            state: State::Merged,
            checks: Some(Checks::Passing),
            review: Some(Review::ChangesRequested),
        };
        assert_eq!(
            serde_json::to_value(&pull).ok(),
            Some(
                json!({"number": 5, "url": "u", "state": "merged", "checks": "passing", "review": "changesRequested"})
            )
        );
    }
}
