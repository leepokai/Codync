//! Tasks that come from elsewhere than the bot's own `add_task`: a run of one of its routines, and a thread the user
//! starts. They wait and start like any task, so the chat stays free and they count under `maxThreads`. A run's result
//! takes no turn of the bot's: its last message is the routine's message in the chat, as a run in the chat posted it.

use super::tasks::{self, FolderKind, Setup, Source, Status, Task};
use super::{Failure, MAX_BRIEF, MAX_TITLE, NOT_STARTED, dispatch, end, ended, prompts};
use crate::analytics::errors::host_error;
use crate::analytics::{self, Event};
use crate::hub::Hub;
use crate::routines;
use crate::store::{BotConfig, EntryKind, Lane, Store};
use anyhow::{Context as _, Result, bail, ensure};
use codync_network::Access;
use serde_json::json;
use std::sync::Arc;

/// Where the task thread `cfg` works on came from; the bot's own for anything that isn't a thread.
pub fn source_of(store: &Store, cfg: &BotConfig) -> Source {
    if !cfg.is_thread() {
        return Source::Bot;
    }
    super::task_of(store, cfg).map(|task| task.source).unwrap_or_default()
}

/// The ceiling thread `cfg`'s turns are held to: an outside app's works at the level it was given, kept on its task
/// across restarts (`Allow` for anything else). Auto only where the OS sandbox holds its agent
/// (`sandbox::app_thread`) or the user let its bot's app threads run outside it: elsewhere its turns run at Ask, where
/// the user approves each of its requests.
pub fn access_of(hub: &Hub, cfg: &BotConfig) -> Access {
    ceiling_of(hub, cfg).0
}

/// [`access_of`], and whether it was held to Ask for want of the sandbox.
pub fn ceiling_of(hub: &Hub, cfg: &BotConfig) -> (Access, bool) {
    let Some(by) = super::external::of_thread(&hub.store, cfg) else { return (Access::Allow, false) };
    let given = by.level.ceiling();
    if given != Access::Auto {
        // Only Auto depends on the sandbox: the folder and agent checks behind it are skipped.
        return (given, false);
    }
    let unheld = crate::sandbox::app_thread(&hub.store, cfg).is_some_and(|app| app.unheld);
    (if unheld { Access::Ask } else { given }, unheld)
}

/// `work_added` for a task that came from `source`.
fn added(hub: &Hub, source: &Source) {
    let properties = json!({"outcome": "added", "after": false, "source": source.kind()});
    analytics::capture(hub, Event::WorkAdded, properties.as_object().cloned().unwrap_or_default());
}

/// Puts `task` last in `bot`'s box.
fn put(hub: &Hub, bot: &str, mut task: Task) -> Result<()> {
    tasks::change(hub, bot, |tasks| {
        task.order = tasks::last(tasks);
        tasks.push(task);
        Ok(())
    })
}

/// A run of `bot`'s routine `routine` (named `name`) waits in its box. Its prompt is written when it starts, from
/// the routine as it is then. A run already there isn't added twice.
pub fn add_routine(hub: &Arc<Hub>, bot: &str, routine: &str, run: &str, name: &str) -> Result<()> {
    let known = |task: &Task| matches!(&task.source, Source::Routine { run: r, .. } if r == run);
    if !tasks::load(&hub.store, bot).iter().any(known) {
        let source = Source::Routine { id: routine.to_owned(), run: run.to_owned() };
        added(hub, &source);
        put(hub, bot, Task { source, ..Task::waiting(&title(name), "", None, None, 0) })?;
    }
    dispatch(hub, bot);
    Ok(())
}

/// Where how the last thread the user started on this computer starts is kept ([`start_of`]), for analytics alone. Never
/// under `work.`, where every key is a bot's box (`tasks::bots`) and goes at the next start when no such bot lives.
const LAST_START: &str = "user.lastStart";

/// How a thread of the user's with `cfg` starts on `setup`, of what the apps open the next one with: with whom, the folder
/// it works in, the place it asks for, and the agent, login and model it runs on. Its approvals are its own.
fn start_of(cfg: &BotConfig, setup: &Setup) -> String {
    let run = setup.over(&crate::agent::fallback::threads(cfg));
    let on = (&run.backend, &run.login_profile, &run.model, &run.model_options);
    // One that names no folder, here or on another computer, works in its bot's default one (`Task::folder`).
    let default = setup.remote.is_none().then(|| crate::agent::workspace::work_folder(cfg));
    json!([cfg.id, setup.cwd.as_deref().or(default), setup.remote, setup.place, on]).to_string()
}

/// A thread the user starts with `bot` themselves (`startThread`): `text`, their first message, waits in its box as
/// a task of its own, named by its first line, and starts when a place is free. `setup`: what its thread runs with
/// in place of the bot's own, checked as a bot's setup is. Answers the task's id.
pub fn add_thread(hub: &Arc<Hub>, bot: &str, text: &str, uploads: &[String], setup: Setup) -> Result<String> {
    add_thread_by(hub, bot, text, uploads, setup, None)
}

/// [`add_thread`], for the outside app `by` when one starts it (`external`).
pub(super) fn add_thread_by(
    hub: &Arc<Hub>,
    bot: &str,
    text: &str,
    uploads: &[String],
    mut setup: Setup,
    by: Option<&super::external::StartedBy>,
) -> Result<String> {
    let changes =
        (setup.model.is_some(), setup.approval.is_some(), setup.workflow.is_some(), setup.login_profile.is_some());
    let place = setup.place;
    let cfg = hub.store.bot(bot)?.filter(|row| !row.deleted).map(|row| row.config);
    let plain = cfg.as_ref().is_some_and(|cfg| cfg.plain);
    // The user's own thread without a bot (not an outside app's) is the one the next starts on.
    let users_plain = plain && by.is_none();
    // How the user's own starts; none of one beside a workflow, which the apps open no other as.
    let start = cfg.as_ref().filter(|_| by.is_none() && setup.workflow.is_none()).map(|cfg| start_of(cfg, &setup));
    // Whether it starts on what the last one did (the apps' first pick).
    let last_choice = if users_plain {
        Some(super::plain::is_last(&hub.store, &setup))
    } else {
        start.as_ref().map(|start| hub.store.kv_get(LAST_START).as_ref() == Some(start))
    };
    let outcome = |outcome: &str, folder: Option<FolderKind>| {
        let properties = json!({
            "outcome": outcome, "after": false, "source": Source::User.kind(),
            "folder": folder, "model": changes.0, "approval": changes.1, "workflow": changes.2, "login": changes.3, "bot": !plain,
            "files": !uploads.is_empty(), "place": place, "mcp": by.is_some(), "lastChoice": last_choice,
        });
        analytics::capture(hub, Event::WorkAdded, properties.as_object().cloned().unwrap_or_default());
    };
    let text = text.trim();
    // A workflow's chat works in that workflow's own folder unless the user picked another.
    if let Some(workflow) = setup.workflow.as_deref().filter(|_| setup.cwd.is_none()) {
        uuid::Uuid::parse_str(workflow).context("a workflow's id")?;
        ensure!(crate::workflows::exists(&hub.store, workflow)?, "unknown workflow");
        let dir = crate::agent::workspace::workflow_path(workflow);
        std::fs::create_dir_all(&dir).context("creating the workflow's folder")?;
        setup.cwd = Some(dir.to_string_lossy().into_owned());
    }
    let checked = (|| {
        let Some(cfg) = cfg.as_ref().filter(|cfg| !cfg.is_thread() && !cfg.is_group()) else { bail!("unknown bot") };
        ensure!(
            (!text.is_empty() || !uploads.is_empty()) && text.len() <= MAX_BRIEF,
            "a thread starts with a message of at most {MAX_BRIEF} bytes"
        );
        ensure!(!cfg.plain || setup.backend.is_some(), "a thread without a bot names its agent");
        let full = |cwd: &str| std::path::Path::new(cwd).is_absolute();
        ensure!(setup.cwd.as_deref().is_none_or(full), "a thread's folder is a full path");
        if let Some(remote) = setup.remote.as_mut() {
            crate::remote_work::folder::check(hub, &cfg.id, remote)?;
            // A worktree asked for is made there; the thread runs in the bot's folder here.
            remote.worktree = setup.place == Some(super::worktree::PlaceChoice::Worktree);
            remote.made = None;
            setup.place = Some(super::worktree::PlaceChoice::Here);
        }
        setup.model.as_ref().map_or(Ok(()), tasks::Model::check)?;
        if let Some(workflow) = &setup.workflow {
            ensure!(crate::workflows::exists(&hub.store, workflow)?, "unknown workflow");
        }
        // As its thread will run it (`dispatch`): with Thread settings on on the threads' agent.
        let run = setup.over(&crate::agent::fallback::threads(cfg));
        let login = crate::agent::login_profiles::of_bot(&hub.store, &run.backend, &run);
        ensure!(run.login_profile.as_deref() == login, "unknown login profile");
        crate::hub::validate(&run)?;
        // Its files, as they were uploaded to the bot (`upload`).
        crate::chat::uploads::resolve_all(&crate::chat::uploads::root(cfg), uploads)
    })();
    let files: Vec<serde_json::Value> = match checked {
        Ok(files) => files,
        Err(error) => {
            outcome("invalid", None);
            return Err(error);
        }
    };
    // Files alone are named by the first of them.
    let named =
        title(if text.is_empty() { files.first().and_then(|f| f["name"].as_str()).unwrap_or_default() } else { text });
    let mut task = Task {
        source: Source::User,
        setup,
        files,
        started_by: by.cloned(),
        ..Task::waiting(&named, text, None, None, 0)
    };
    let id = task.id.clone();
    // A thread without a bot works in a folder of its own unless the user picked one.
    if plain && task.setup.cwd.is_none() {
        let dir = super::plain::own_folder(&id)?;
        std::fs::create_dir_all(&dir).context("creating the thread's own folder")?;
        task.setup.cwd = Some(dir.to_string_lossy().into_owned());
    }
    let folder = match cfg
        .as_ref()
        .map(|cfg| task.existing_folder(cfg).map(|folder| FolderKind::of(cfg, &folder)))
        .transpose()
    {
        Ok(folder) => folder,
        Err(error) => {
            outcome("invalid", None);
            return Err(error);
        }
    };
    if let Err(error) = put(hub, bot, task.clone()) {
        super::plain::forget_folders(std::slice::from_ref(&task));
        return Err(error);
    }
    if users_plain {
        super::plain::remember(&hub.store, &task.setup);
    }
    if let Some(Err(error)) = start.map(|start| hub.store.kv_set(LAST_START, &start)) {
        tracing::warn!(error = format!("{error:#}"), "couldn't keep how the user's last thread starts");
    }
    outcome("added", folder);
    dispatch(hub, bot);
    Ok(id)
}

/// A row's title from `text`: its first line, as long as a title may be.
fn title(text: &str) -> String {
    let line = text.lines().map(str::trim).find(|line| !line.is_empty()).unwrap_or("Request");
    line.chars().take(MAX_TITLE).collect()
}

/// A routine was paused, deleted or changed: runs of it that waited in the box and were cancelled leave it.
pub fn routines_changed(hub: &Arc<Hub>, bot: &str) {
    dispatch(hub, bot);
}

/// Whether what a waiting `task` came from no longer wants it: its run was cancelled (the routine paused or
/// deleted). Never one that goes on in its thread: its run began.
pub(super) fn withdrawn(hub: &Hub, task: &Task) -> bool {
    match &task.source {
        Source::Bot | Source::User => false,
        Source::Routine { .. } if task.waits_in_thread() => false,
        Source::Routine { run, .. } => !hub.routines.waits(run),
    }
}

/// What the dispatcher does with a task it was about to start.
pub(super) enum Begin {
    Go,
    /// Not now: it stays waiting.
    Later,
    /// It left the box: its source no longer wants it.
    Gone,
}

/// Whether waiting `task` can't start now, whatever seats are free: the host is stopping (a routine run stays queued
/// for the next start), or a run of its routine is under way that isn't its own.
pub(super) fn held(hub: &Hub, task: &Task) -> bool {
    let behind = |run: &str| !task.waits_in_thread() && hub.routines.waits_its_turn(run);
    matches!(&task.source, Source::Routine { run, .. } if hub.routines.stopping() || behind(run))
}

/// A thread is about to take `task`: its source is told, and a routine run gets its prompt and its line in the chat.
pub(super) fn begin(hub: &Hub, bot: &str, task: &mut Task) -> Result<Begin> {
    match &task.source {
        Source::Bot | Source::User => {}
        // The host is stopping: the run stays queued for the next start. Or a run of its routine has started.
        Source::Routine { .. } if held(hub, task) => {
            return Ok(Begin::Later);
        }
        Source::Routine { run, .. } => {
            let Some(prepared) = hub.routines.begin(hub, bot, run)? else { return Ok(Begin::Gone) };
            // Its folder went since it was saved: the run fails and says so, rather than work somewhere else.
            if let Some(folder) = prepared.folder.as_deref().filter(|f| !std::path::Path::new(f).is_dir()) {
                let detail = routines::could_not_start(format!("its folder {folder} is gone"));
                let ran = routines::Ran { timed_out: false, thread: None };
                hub.routines.complete(hub, run, routines::Status::Failed, Some(detail), None, &ran)?;
                return Ok(Begin::Gone);
            }
            task.brief = prepared.prompt;
            task.setup.cwd = prepared.folder;
        }
    }
    Ok(Begin::Go)
}

/// `thread` took a routine run: when the routine's time limit passes it is stopped and the run fails.
pub(super) fn watch(hub: &Arc<Hub>, bot: &str, thread: &str, task: &Task) {
    let Source::Routine { run, .. } = &task.source else { return };
    // Unit tests drive the dispatcher without a runtime.
    let Ok(runtime) = tokio::runtime::Handle::try_current() else { return };
    let (limit, weak, bot, thread) =
        (hub.routines.timeout(run), Arc::downgrade(hub), bot.to_owned(), thread.to_owned());
    let its_task = task.id.clone();
    runtime.spawn(async move {
        tokio::time::sleep(limit).await;
        let Some(hub) = weak.upgrade() else { return };
        match tasks::change(&hub, &bot, |tasks| Ok(time_out(tasks, &its_task, &thread))) {
            Ok(Some(task)) => {
                ended(&hub, &bot, &task);
                // Its turn's end clears the thread away.
                let _ = hub.stop_bot(&thread);
                dispatch(&hub, &bot);
            }
            // It ended in time.
            Ok(None) => {}
            Err(error) => host_error!(&hub, "couldn't end a run past its limit", error: &error, thread),
        }
    });
}

/// Ends the routine run `task`, which `thread` took, as past its time limit. None when it ended in time: the thread
/// may be on a task that followed the run by now, or on the run reopened by a message since (`restarted`), which the
/// limit isn't for.
fn time_out(tasks: &mut [Task], task: &str, thread: &str) -> Option<Task> {
    let run = tasks.iter_mut().find(|i| i.id == task && i.under_way() && !i.restarted)?;
    // Also while it waits for a place to go on in.
    (run.status, run.paused) = (Status::Working, false);
    end(tasks, thread, super::Outcome::timed_out())
}

/// Thread `cfg` resumes the turn a host restart cut off: a routine run's time limit counts again from here.
pub(super) fn resumed(hub: &Arc<Hub>, cfg: &BotConfig) {
    if let (Some(bot), Some(task)) = (cfg.thread_of.as_deref(), super::task_of(&hub.store, cfg)) {
        watch(hub, bot, &cfg.id, &task);
    }
}

/// Whether `task` is a routine's run that ended and was reopened since by a message to its thread (`thread::reopen`,
/// the only thing that marks a run `restarted`: a run is never started again after a crash): its result went to its
/// routine at its first end, and what it comes to now is reported to the bot's chat, as the bot's own work is.
pub(super) fn run_over(task: &Task) -> bool {
    task.source.is_routine() && task.restarted
}

/// Sends what `task` (ended, or stopped while it waited) came to where its source reads it. Whether it arrived:
/// if not, its report stays for the next host start.
pub(super) fn deliver(hub: &Hub, bot: &str, task: &Task) -> bool {
    match &task.source {
        Source::Bot | Source::User => true,
        Source::Routine { run, .. } => routine_result(hub, bot, task, run)
            .inspect_err(|error| host_error!(hub, "couldn't save a run's result", error: &error, run))
            .is_ok(),
    }
}

/// A routine run's end as its routine records it: the reply goes in the chat in the turn the run's line took, and
/// the run's outcome is saved, which alerts, retries or offers a retry as for a run in the chat.
fn routine_result(hub: &Hub, bot: &str, task: &Task, run: &str) -> Result<()> {
    use routines::Status as Run;
    let outcome = task.report.as_ref().map(|report| &report.outcome);
    let (status, detail, text) = match (task.status, task.failure, outcome) {
        (Status::Stopped, ..) | (.., None) => (Run::Cancelled, Some(routines::STOPPED_BY_USER.to_owned()), None),
        (_, _, Some(Ok(text))) => {
            let told = task.report.as_ref().map_or(&[][..], |report| report.told.as_slice());
            (
                Run::Succeeded,
                None,
                Some(text.clone()).filter(|text| !text.is_empty()).map(|t| prompts::run_result(t, told)),
            )
        }
        (_, Some(Failure::TimedOut), Some(Err(_))) => (Run::Failed, Some(routines::TIMED_OUT.to_owned()), None),
        (_, Some(Failure::Restart | Failure::Lost), Some(Err(why))) => (Run::Interrupted, Some(why.clone()), None),
        (_, Some(Failure::Start), Some(Err(why))) => {
            (Run::Failed, Some(routines::could_not_start(why.strip_prefix(NOT_STARTED).unwrap_or(why))), None)
        }
        (_, _, Some(Err(why))) => (Run::Failed, Some(why.clone()), None),
    };
    if let Some(text) = &text {
        let line = hub.store.entry(&routines::notice_id(run));
        let turn = line.map_or_else(|| hub.store.max_turn(bot), |line| line.turn);
        let data = json!({"text": text, "final": true, "author": bot});
        // Once: a host restart between this and the run's saved outcome sends the result again.
        hub.add_entry_once(&routines::reply_id(run), &Lane::main(bot), EntryKind::Agent, turn, &data)?;
    }
    let ran = routines::Ran { timed_out: task.failure == Some(Failure::TimedOut), thread: task.thread.as_deref() };
    hub.routines.complete(hub, run, status, detail, text, &ran)
}

/// Try again on an ended `task` that isn't the bot's own: a routine runs again, as a new run and a new task.
pub(super) fn run_again(hub: &Arc<Hub>, bot: &str, task: &Task) -> Result<()> {
    match &task.source {
        Source::Bot | Source::User => Ok(()),
        Source::Routine { id, run } => {
            let again = hub.routines.run_again(hub, bot, id, run)?;
            tasks::change(hub, bot, |tasks| {
                tasks.retain(|i| i.id != task.id);
                Ok(())
            })?;
            hub.routines.put_in_box(hub, &again)
        }
    }
}

/// At host start, once every box is picked up: a run that the box no longer holds is told so. One that waited is
/// queued again; one that ran is interrupted, which retries it or offers a retry as its routine's rules say.
pub(super) fn settle_runs(hub: &Arc<Hub>) {
    for (bot, run, waits) in hub.routines.boxed_runs() {
        let tasks = tasks::load(&hub.store, &bot);
        let of_run = |task: &&Task| matches!(&task.source, Source::Routine { run: r, .. } if *r == run);
        let held = match tasks.iter().find(of_run) {
            Some(task) if waits => task.status == Status::Waiting,
            Some(task) => task.under_way(),
            None => false,
        };
        if held {
            continue;
        }
        let settled = if waits {
            hub.routines.unbox(&hub.store, &run)
        } else {
            let ran = routines::Ran { timed_out: false, thread: None };
            hub.routines.complete(hub, &run, routines::Status::Interrupted, Some(super::CUT_OFF.into()), None, &ran)
        };
        if let Err(error) = settled {
            host_error!(hub, "couldn't settle a routine run the box lost", error: &error, run);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Store;

    #[test]
    fn a_rows_title_is_the_first_line_cut_to_a_titles_length() {
        assert_eq!(title("\n  Review the diff \nand report"), "Review the diff");
        assert_eq!(title(&"x".repeat(200)).chars().count(), MAX_TITLE);
        assert_eq!(title("  \n"), "Request");
    }

    fn model(id: &str) -> tasks::Model {
        tasks::Model { id: Some(id.into()), options: std::collections::BTreeMap::new() }
    }

    #[test]
    fn a_users_thread_starts_as_the_last_one_with_the_same_bot_folder_place_and_model() {
        use super::super::worktree::PlaceChoice;
        let ada = crate::chat::calls::context::tests::bot("ada", "Ada", "/ada");
        let last = Setup { cwd: Some("/site".into()), model: Some(model("sonnet")), ..Setup::default() };
        let same = |cfg: &BotConfig, setup: &Setup| start_of(cfg, setup) == start_of(&ada, &last);
        assert!(same(&ada, &last.clone()));
        let approval = Some(tasks::Approval { mode: Some("plan".into()) });
        assert!(same(&ada, &Setup { approval, ..last.clone() }), "its approvals are its own");
        let (backend, login_profile) = (Some("claude".into()), Some(String::new()));
        assert!(same(&ada, &Setup { backend, login_profile, ..last.clone() }), "its bot's agent and login, named");
        assert!(!same(&BotConfig { id: "bea".into(), ..ada.clone() }, &last), "another bot");
        for other in [
            Setup { cwd: None, ..last.clone() },
            Setup { place: Some(PlaceChoice::Worktree), ..last.clone() },
            Setup { model: Some(model("opus")), ..last.clone() },
            Setup { backend: Some("codex".into()), ..last.clone() },
        ] {
            assert!(!same(&ada, &other), "{other:?}");
        }
    }

    #[test]
    fn a_users_thread_that_names_no_folder_starts_as_the_last_one_only_in_the_same_default_folder() {
        let ada = |projects: &[&str]| BotConfig {
            projects: projects.iter().copied().map(str::to_owned).collect(),
            ..crate::chat::calls::context::tests::bot("ada", "Ada", "/ada")
        };
        let none = Setup::default();
        let named = |cwd: &str| Setup { cwd: Some(cwd.to_owned()), ..Setup::default() };
        let last = start_of(&ada(&["/site"]), &none);
        assert_ne!(start_of(&ada(&["/shop", "/site"]), &none), last, "its bot's default project is another one now");
        assert_ne!(start_of(&ada(&[]), &none), last, "its bot has no project any more");
        assert_eq!(start_of(&ada(&["/site", "/shop"]), &none), last, "the same default project");
        assert_eq!(start_of(&ada(&["/site"]), &named("/site")), last, "the default project, named");
        assert_eq!(start_of(&ada(&["/shop", "/site"]), &named("/site")), last, "the last one's, now no default");
        assert_eq!(start_of(&ada(&[]), &named("/ada")), start_of(&ada(&[]), &none), "its bot's own folder, named");
        let there = Setup { remote: crate::remote_work::folder::parse("vps:/srv/app"), ..Setup::default() };
        assert_eq!(start_of(&ada(&["/shop"]), &there), start_of(&ada(&["/site"]), &there), "one on another computer");
    }

    /// The bot `b1` and the box of threads without one, `box`, near their agent's usage limit with a thread at work: one
    /// more waits for that one, so what a test starts there runs no agent.
    fn at_work() -> Arc<Hub> {
        use super::super::steer::tests::{near_the_limit, working};
        let box_ = [working("w", 1, "bot")];
        let (hub, cfg) = near_the_limit(1, &box_);
        hub.store.save_bot(&BotConfig { id: "box".into(), plain: true, hidden: true, ..cfg }).expect("saved");
        hub.store.kv_set(&tasks::key("box"), &serde_json::to_string(&box_).expect("json")).expect("saved");
        hub
    }

    fn on(id: &str) -> Setup {
        let cwd = Some(crate::chat::calls::context::tests::folder());
        Setup { backend: Some("claude".into()), cwd, model: Some(model(id)), ..Setup::default() }
    }

    /// `work_added`'s `outcome` and `lastChoice` of every thread started on `hub`, in order.
    fn said(hub: &Hub) -> serde_json::Value {
        let added = hub.analytics.take_events().into_iter().filter(|event| event["event"] == "work_added");
        added.map(|event| json!([event["properties"]["outcome"], event["properties"]["lastChoice"]])).collect()
    }

    #[test]
    fn a_thread_with_a_bot_says_whether_it_starts_as_the_users_last_one_did() {
        let hub = at_work();
        let started = [
            ("b1", "sonnet", false),
            ("b1", "sonnet", true),
            ("b1", "opus", false),
            ("b1", "opus", true),
            // One without a bot goes by the last one without a bot, and is what a bot's after it is compared with.
            ("box", "opus", false),
            ("b1", "opus", false),
            ("box", "opus", true),
        ];
        for (bot, id, _) in started {
            add_thread(&hub, bot, "Look at the build", &[], on(id)).expect("started");
        }
        assert_eq!(said(&hub), started.iter().map(|(.., last)| json!(["added", last])).collect::<serde_json::Value>());
    }

    #[test]
    fn an_apps_thread_one_beside_a_workflow_and_a_refused_one_never_count_as_the_users_last() {
        use super::super::external::{StartedBy, launch};
        let hub = at_work();
        let users = |setup: Setup| add_thread(&hub, "b1", "Look at the build", &[], setup);
        users(on("sonnet")).expect("the user's first");

        let level = crate::chat::team::control::Level::Ask;
        let app = StartedBy { client: "a".into(), label: "App a".into(), level, from: "app:a".into(), limit: None };
        launch(&hub, "b1", "Look at the build", on("opus"), &app).expect("an app's");
        users(on("sonnet")).expect("as the user's first");

        let made = hub.workflows.create(&hub, "News", None, None, None, None).expect("a workflow");
        let workflow = made["workflow"]["id"].as_str().map(str::to_owned);
        assert!(workflow.is_some(), "{made}");
        users(Setup { workflow, ..on("opus") }).expect("one beside it");
        users(on("sonnet")).expect("as the user's first");

        users(Setup { cwd: Some("site".into()), ..on("opus") }).expect_err("its folder is no full path");
        users(on("sonnet")).expect("as the user's first");

        let (first, silent, same) = (json!(["added", false]), json!(["added", null]), json!(["added", true]));
        let refused = json!(["invalid", false]);
        let expected = json!([first, silent, same, silent, same, refused, same]);
        assert_eq!(said(&hub), expected, "each of the user's after the first starts as it did");
    }

    #[test]
    fn how_the_users_last_thread_starts_is_still_known_after_the_host_restarts() {
        let hub = crate::chat::calls::context::tests::hub();
        hub.store.kv_set(LAST_START, "as it was").expect("kept");
        super::super::restore(&hub);
        assert_eq!(hub.store.kv_get(LAST_START).as_deref(), Some("as it was"));
        assert!(tasks::bots(&hub.store).is_empty(), "nor is it a bot's box, which the daily look writes anew");
    }

    #[test]
    fn a_runs_time_limit_ends_the_run_and_never_the_task_that_followed_it() {
        let task = |id: &str, status: &str, source: serde_json::Value| -> Task {
            serde_json::from_value(json!({"id": id, "title": id, "brief": "x", "status": status, "order": 1,
                "createdAt": 0, "thread": "t1", "source": source}))
            .expect("a task")
        };
        let run = json!({"kind": "routine", "id": "r", "run": "run"});
        let mut late = [task("a", "working", run.clone())];
        let ended = time_out(&mut late, "a", "t1").expect("the run ends");
        assert_eq!((ended.status, ended.failure), (Status::Failed, Some(Failure::TimedOut)));

        // The run finished early and its thread went on to a task that follows it.
        let mut early = [task("a", "done", run.clone()), task("b", "working", json!({"kind": "bot"}))];
        assert!(time_out(&mut early, "a", "t1").is_none());
        assert_eq!(early[1].status, Status::Working);

        // It waits for a place to go on in, which it gave up while it waited for an answer.
        let mut paused = [Task { paused: true, ..task("a", "waiting", run.clone()) }];
        let ended = time_out(&mut paused, "a", "t1").expect("the run ends");
        assert_eq!((ended.status, ended.failure), (Status::Failed, Some(Failure::TimedOut)));

        // It finished in time and a message reopened it: the first round's limit doesn't end the follow-up.
        let mut reopened = [Task { restarted: true, ..task("a", "working", run) }];
        assert!(time_out(&mut reopened, "a", "t1").is_none());
        assert_eq!(reopened[0].status, Status::Working);
    }

    #[tokio::test]
    async fn a_run_an_older_host_left_running_in_the_chat_is_interrupted_at_host_start() {
        let hub = crate::chat::calls::context::tests::hub();
        let routine = json!({"id": "r", "botId": "b1", "name": "Check", "instruction": "x", "triggers": [],
            "enabled": true, "createdAt": 0, "updatedAt": 0, "nextRuns": [], "webhookKey": "k", "deleted": false});
        let run = json!({"id": "run", "routineId": "r", "botId": "b1", "status": "recovering", "createdAt": 0,
            "finishedAt": null, "detail": null, "event": null, "deliveryId": null});
        let state = json!({"routines": [routine], "runs": [run]});
        hub.store.kv_set("routines.v1", &state.to_string()).expect("saved");
        hub.routines.restore(&hub.store).expect("restored");

        // No task in the box holds it.
        settle_runs(&hub);
        let state: serde_json::Value =
            serde_json::from_str(&hub.store.kv_read("routines.v1").expect("read").expect("state")).expect("json");
        assert_eq!(
            (&state["runs"][0]["status"], &state["runs"][0]["detail"]),
            (&json!("interrupted"), &json!(super::super::CUT_OFF))
        );
    }

    #[tokio::test]
    async fn a_runs_result_notes_what_the_user_wrote_to_it_while_it_ran() {
        let hub = crate::chat::calls::context::tests::hub();
        hub.store.save_bot(&crate::chat::calls::context::tests::bot("b1", "Mika", "/nowhere")).expect("saved");
        let routine = json!({"id": "r", "botId": "b1", "name": "Digest", "instruction": "x", "triggers": [],
            "enabled": true, "createdAt": 0, "updatedAt": 0, "nextRuns": [], "webhookKey": "k", "deleted": false});
        let run = json!({"id": "run", "routineId": "r", "botId": "b1", "status": "running", "createdAt": 0,
            "finishedAt": null, "detail": null, "event": null, "deliveryId": null, "boxed": true});
        let state = json!({"routines": [routine], "runs": [run]});
        hub.store.kv_set("routines.v1", &state.to_string()).expect("saved");
        hub.routines.restore(&hub.store).expect("restored");
        let task: Task = serde_json::from_value(json!({"id": "t", "title": "Digest", "brief": "x", "status": "done",
            "order": 1, "createdAt": 0, "thread": "t1", "source": {"kind": "routine", "id": "r", "run": "run"},
            "report": {"task": "t", "title": "Digest", "outcome": {"Ok": "Three new issues."}, "hops": 0,
                "told": ["skip staging"]}}))
        .expect("a task");

        assert!(!run_over(&task), "its result goes to its routine");
        assert!(deliver(&hub, "b1", &task));
        assert!(!run_over(&task), "a run over in its routine but never reopened still isn't the chat's");
        let reopened = Task { restarted: true, ..task };
        assert!(run_over(&reopened), "reopened by a message, it reports to the bot's chat");
        let posted = hub.store.entry(&routines::reply_id("run")).expect("its result in the chat");
        let text = posted.data["text"].as_str().unwrap_or_default();
        assert!(text.ends_with("Three new issues.") && text.contains("> skip staging"), "{text}");
    }

    #[test]
    fn a_bots_own_work_is_its_source_outside_a_thread() {
        let store = Store::open(std::path::Path::new(":memory:")).expect("a store");
        let plain = crate::chat::calls::context::tests::bot("b1", "Mika", "/nowhere");
        assert_eq!(source_of(&store, &plain), Source::Bot);
    }
}
