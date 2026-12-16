//! Tasks that come from elsewhere than the bot's own `add_task`: a run of one of its routines, and a thread the user
//! starts. They wait and start like any task, so the chat stays free and they count under `maxThreads`. A run's result
//! takes no turn of the bot's: its last message is the routine's message in the chat, as a run in the chat posted it.

use super::tasks::{self, FolderKind, Setup, Source, Status, Task};
use super::{Failure, MAX_BRIEF, MAX_TITLE, NOT_STARTED, dispatch, end, ended, prompts};
use crate::agent::bot::Cmd;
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
/// (`sandbox::Profile::AppThread`): elsewhere its turns run at Ask, where the user approves each of its requests.
pub fn access_of(hub: &Hub, cfg: &BotConfig) -> Access {
    ceiling_of(hub, cfg).0
}

/// [`access_of`], and whether it was held to Ask for want of the sandbox.
pub fn ceiling_of(hub: &Hub, cfg: &BotConfig) -> (Access, bool) {
    let Some(by) = super::external::of_thread(&hub.store, cfg) else { return (Access::Allow, false) };
    let given = by.level.ceiling();
    if given != Access::Auto {
        // Only Auto depends on the sandbox: the folder and agent checks behind the profile are skipped.
        return (given, false);
    }
    // Auto is below Allow: the thread is held.
    let ceiling = unsandboxed(given, crate::sandbox::Profile::with_app(&hub.store, cfg, true));
    (ceiling, ceiling != given)
}

/// `ceiling`, held to Ask when the thread's agent runs outside the OS sandbox (`profile` Off).
fn unsandboxed(ceiling: Access, profile: crate::sandbox::Profile) -> Access {
    if ceiling == Access::Auto && profile == crate::sandbox::Profile::Off { Access::Ask } else { ceiling }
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
    // Whether it starts on what the last one did (the apps' first pick).
    let last_choice = users_plain.then(|| super::plain::is_last(&hub.store, &setup));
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
/// deleted).
pub(super) fn withdrawn(hub: &Hub, task: &Task) -> bool {
    match &task.source {
        Source::Bot | Source::User => false,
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
/// for the next start), or a run of its routine is under way.
pub(super) fn held(hub: &Hub, task: &Task) -> bool {
    matches!(&task.source, Source::Routine { run, .. } if hub.routines.stopping() || hub.routines.waits_its_turn(run))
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
                hub.routines.complete(
                    hub,
                    run,
                    &routines::Completion {
                        status: routines::Status::Failed,
                        detail: Some(detail),
                        text: None,
                        streamed: None,
                    },
                    &ran,
                )?;
                return Ok(Begin::Gone);
            }
            task.brief = prepared.prompt;
            task.setup.cwd = prepared.folder;
        }
    }
    Ok(Begin::Go)
}

/// `thread` took a routine run: when the routine's time limit passes it is stopped and the run fails.
/// The run completes before its cut-off turn finishes closing; [`super::account_streamed`] merges that
/// turn's last streamed segments into the run row when `finish_turn` flushes them.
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
                let _ = hub.send_cmd(&thread, Cmd::Stop);
                dispatch(&hub, &bot);
            }
            // It ended in time.
            Ok(None) => {}
            Err(error) => host_error!(&hub, "couldn't end a run past its limit", thread, error = format!("{error:#}")),
        }
    });
}

/// Ends the routine run `task`, which `thread` took, as past its time limit. None when it ended in time: the thread
/// may be on a task that followed the run by now, or on the run reopened by a message since (`restarted`), which the
/// limit isn't for.
fn time_out(tasks: &mut [Task], task: &str, thread: &str) -> Option<Task> {
    let works = tasks.iter().any(|i| i.id == task && i.status == Status::Working && !i.restarted);
    works.then(|| end(tasks, thread, super::Outcome::timed_out())).flatten()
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
            .inspect_err(|error| host_error!(hub, "couldn't save a run's result", run, error = format!("{error:#}")))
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
        (_, _, Some(Err(why))) => (Run::Failed, Some(routines::did_not_finish(why)), None),
    };
    if let Some(text) = &text {
        let line = hub.store.entry(&routines::notice_id(run));
        let turn = line.map_or_else(|| hub.store.max_turn(bot), |line| line.turn);
        let data = json!({"text": text, "final": true, "author": bot});
        // Once: a host restart between this and the run's saved outcome sends the result again.
        hub.add_entry_once(&routines::reply_id(run), &Lane::main(bot), EntryKind::Agent, turn, &data)?;
    }
    let ran = routines::Ran { timed_out: task.failure == Some(Failure::TimedOut), thread: task.thread.as_deref() };
    hub.routines.complete(
        hub,
        run,
        &routines::Completion { status, detail, text, streamed: task.streamed.clone() },
        &ran,
    )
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
            Some(task) => task.status == Status::Working,
            None => false,
        };
        if held {
            continue;
        }
        let settled = if waits {
            hub.routines.unbox(&hub.store, &run)
        } else {
            let ran = routines::Ran { timed_out: false, thread: None };
            let streamed = tasks.iter().find(of_run).and_then(|task| task.streamed.clone());
            hub.routines.complete(
                hub,
                &run,
                &routines::Completion {
                    status: routines::Status::Interrupted,
                    detail: Some(super::CUT_OFF.into()),
                    text: None,
                    streamed,
                },
                &ran,
            )
        };
        if let Err(error) = settled {
            host_error!(hub, "couldn't settle a routine run the box lost", run, error = format!("{error:#}"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Store;

    #[test]
    fn auto_holds_only_where_the_sandbox_holds_the_agent() {
        use crate::sandbox::Profile;
        assert_eq!(unsandboxed(Access::Auto, Profile::Off), Access::Ask, "outside the sandbox: Ask");
        assert_eq!(unsandboxed(Access::Auto, Profile::AppThread), Access::Auto);
        assert_eq!(unsandboxed(Access::Auto, Profile::PlanReadOnly), Access::Auto, "a plan thread is held too");
        assert_eq!(unsandboxed(Access::Ask, Profile::Off), Access::Ask);
        assert_eq!(unsandboxed(Access::Allow, Profile::Off), Access::Allow, "Allow has no ceiling");
    }

    #[test]
    fn a_rows_title_is_the_first_line_cut_to_a_titles_length() {
        assert_eq!(title("\n  Review the diff \nand report"), "Review the diff");
        assert_eq!(title(&"x".repeat(200)).chars().count(), MAX_TITLE);
        assert_eq!(title("  \n"), "Request");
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
        hub.store.save_bot(&crate::chat::calls::context::tests::bot("b1", "Mika", "/tmp")).expect("saved");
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
        let plain = crate::chat::calls::context::tests::bot("b1", "Mika", "/tmp");
        assert_eq!(source_of(&store, &plain), Source::Bot);
    }

    #[tokio::test]
    async fn a_box_routine_run_keeps_its_result_and_streamed_trace() {
        let hub = crate::chat::calls::context::tests::hub();
        let bot = crate::chat::calls::context::tests::bot("b1", "Mika", "/tmp");
        hub.store.save_bot(&bot).expect("saved");
        let thread = BotConfig { id: "t1".into(), thread_of: Some("b1".into()), ..bot };
        hub.store.save_bot(&thread).expect("saved");
        let routine = json!({"id": "r", "botId": "b1", "name": "Check", "instruction": "x", "triggers": [],
            "enabled": true, "createdAt": 0, "updatedAt": 0, "nextRuns": [], "webhookKey": "k", "deleted": false});
        let run = json!({"id": "run-s1", "routineId": "r", "botId": "b1", "status": "running", "createdAt": 0,
            "startedAt": 1, "finishedAt": null, "detail": null, "event": null, "deliveryId": null});
        hub.store.kv_set("routines.v1", &json!({"routines": [routine], "runs": [run]}).to_string()).expect("saved");
        hub.routines.restore(&hub.store).expect("restored");
        let task = json!({"id": "task-s1", "title": "Check", "brief": "x", "status": "working", "order": 1,
            "createdAt": 0, "startedAt": 1, "thread": "t1",
            "source": {"kind": "routine", "id": "r", "run": "run-s1"}});
        hub.store.kv_set(&format!("{}b1", tasks::PREFIX), &json!([task]).to_string()).expect("saved");

        let mut first = routines::Streamed::default();
        first.account("Lanzo la generación en segundo plano y actualizo el estado.");
        super::super::account_streamed(&hub, &thread, &first);
        let mut second = routines::Streamed::default();
        second.account("Listo: informe generado.");
        super::super::account_streamed(&hub, &thread, &second);

        super::super::finished(&hub, &thread, super::super::Outcome::Done(Some("Listo: informe generado.".into())));

        let state: serde_json::Value =
            serde_json::from_str(&hub.store.kv_read("routines.v1").expect("read").expect("state")).expect("json");
        let saved = &state["runs"][0];
        assert_eq!(saved["status"], json!("succeeded"));
        assert_eq!(saved["result"], json!("Listo: informe generado."), "the run row keeps its output");
        assert_eq!(saved["streamed"]["segments"], json!(2), "both of the run's turns are accounted");
        assert_eq!(saved["streamed"]["chars"], json!(83));
        assert_eq!(saved["archivePending"], json!(true), "the archive waits for the scheduler's blocking worker");
        let dir = std::env::temp_dir().join(format!("codync-sources-archive-{}", uuid::Uuid::new_v4()));
        hub.routines.archive_results(&hub.store, &dir).await;
        let archived = dir.join("run-s1.md");
        assert_eq!(std::fs::read_to_string(&archived).expect("archived on disk"), "Listo: informe generado.");
        let state: serde_json::Value =
            serde_json::from_str(&hub.store.kv_read("routines.v1").expect("read").expect("state")).expect("json");
        assert_eq!(state["runs"][0]["archivePending"], json!(null), "cleared once archived");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_timed_out_box_run_keeps_what_its_cut_off_turn_streamed() {
        for late_first in [false, true] {
            let hub = crate::chat::calls::context::tests::hub();
            let bot = crate::chat::calls::context::tests::bot("b1", "Mika", "/tmp");
            hub.store.save_bot(&bot).expect("saved");
            let thread = BotConfig { id: "t1".into(), thread_of: Some("b1".into()), ..bot };
            hub.store.save_bot(&thread).expect("saved");
            let routine = json!({"id": "r", "botId": "b1", "name": "Check", "instruction": "x", "triggers": [],
                "enabled": true, "createdAt": 0, "updatedAt": 0, "nextRuns": [], "webhookKey": "k", "deleted": false});
            let run = json!({"id": "run-cut", "routineId": "r", "botId": "b1", "status": "running", "createdAt": 0,
                "startedAt": 1, "finishedAt": null, "detail": null, "event": null, "deliveryId": null, "boxed": true});
            hub.store.kv_set("routines.v1", &json!({"routines": [routine], "runs": [run]}).to_string()).expect("saved");
            hub.routines.restore(&hub.store).expect("restored");
            let task = json!({"id": "task-cut", "title": "Check", "brief": "x", "status": "working", "order": 1,
                "createdAt": 0, "startedAt": 1, "thread": "t1",
                "source": {"kind": "routine", "id": "r", "run": "run-cut"}});
            hub.store.kv_set(&format!("{}b1", tasks::PREFIX), &json!([task]).to_string()).expect("saved");

            let mut earlier = routines::Streamed::default();
            earlier.account("Primer tramo.");
            super::super::account_streamed(&hub, &thread, &earlier);

            // `watch` ends the task and reports it while the thread's turn is still open.
            let ended = tasks::change(&hub, "b1", |tasks| Ok(time_out(tasks, "task-cut", "t1")))
                .expect("box saved")
                .expect("the run times out");

            let mut cut_off = routines::Streamed::default();
            cut_off.account("Lanzo la generación y actualizo el estado.");
            if late_first {
                // The turn closes between `time_out` and `deliver`: `complete` merges rather than overwrites.
                super::super::account_streamed(&hub, &thread, &cut_off);
            }
            assert!(deliver(&hub, "b1", &ended));
            if !late_first {
                // The turn closes after `deliver`: `account_streamed` still reaches the finished run.
                super::super::account_streamed(&hub, &thread, &cut_off);
            }

            let saved = hub.routines.run("run-cut").expect("run row kept");
            assert!(saved.status == routines::Status::Failed, "late_first={late_first}");
            assert_eq!(saved.detail.as_deref(), Some(routines::TIMED_OUT));
            let streamed = saved.streamed.expect("the cut-off turn's fingerprint survives");
            assert_eq!(streamed.segments, 2, "late_first={late_first}");
            assert_eq!(streamed.chars, earlier.chars + cut_off.chars, "late_first={late_first}");
            assert_eq!(streamed.tail, cut_off.tail, "late_first={late_first}");
        }
    }
}
