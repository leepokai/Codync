//! The `chat` server's work tools, and what a thread itself may not call. What works on the event box keeps "task"
//! (`add_task`, `steer_task`, `work_status`, `recall_task`); what talks to a thread's session is named for the thread
//! (`tell_thread` here, with `reply` the bot's question, whose answer `reply.rs` brings back; `answer_thread` in
//! `ask_chat.rs`).

use super::steer::{self, Steer};
use super::tasks::{self, FolderKind, Shown, Status, Task};
use super::tell::{self, Ended, Passed, Told};
use super::thread;
use super::worktree::PlaceChoice;
use super::{MAX_BRIEF, MAX_TITLE, dispatch, recall, sources};
use crate::LockExt;
use crate::analytics::{self, Event};
use crate::hub::Hub;
use crate::mcp::ChatOf;
use crate::store::{BotConfig, now_ms};
use anyhow::{Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::Arc;

/// The tool that puts a task in the bot's box.
pub const ADD: &str = "add_task";

/// The bot's tool that passes words on to a thread.
pub const TELL: &str = "tell_thread";

/// The `chat` server's tools that are the box's and its threads'.
pub const TOOLS: [&str; 6] = [ADD, "steer_task", TELL, super::ask_chat::ANSWER, "work_status", "recall_task"];

/// A thread can't do what only makes sense from the chat. `what`: the tool, as the refusal names it.
fn refuse_in_thread(hub: &Hub, bot: &str, what: &str) -> Result<()> {
    if hub.store.bot(bot)?.is_some_and(|row| row.config.is_thread()) {
        let properties = json!({"tool": what});
        analytics::capture(hub, Event::ThreadToolRefused, properties.as_object().cloned().unwrap_or_default());
        bail!(
            "{what} isn't available in a thread: say in your report what you need, and you will handle it in the chat"
        );
    }
    Ok(())
}

/// The bot a call to the servers that are the bot's own (`routines`, `team`) acts as. A thread on a routine run or on
/// another bot's request is its bot there, as that turn was when it ran in the chat (a run saves its progress and
/// sets follow-ups; an asked bot runs its own routine); a thread on the bot's own work is refused.
pub fn acting_as(hub: &Hub, bot: &str, what: &str) -> Result<String> {
    let Some(cfg) = hub.store.bot(bot)?.map(|row| row.config).filter(BotConfig::is_thread) else {
        return Ok(bot.to_owned());
    };
    if sources::source_of(&hub.store, &cfg).own() {
        refuse_in_thread(hub, bot, what)?;
    }
    Ok(cfg.owner().to_owned())
}

/// The `chat` server's tools a thread neither lists (`mcp::chat_tools`) nor may call: `send_message` (its last message
/// is its report), `react` (it answers no chat message, but see [`thread_may`]), and what changes the bot, its skills
/// or its box. What asks the user or shares with them goes to the thread's actor, which posts it in the bot's chat.
fn chat_only(name: &str) -> bool {
    use crate::chat::{fallbacks, profile, reactions, skills};
    ["send_message", reactions::TOOL, skills::TOOL].contains(&name)
        || TOOLS.contains(&name)
        || profile::TOOLS.contains(&name)
        || fallbacks::TOOLS.contains(&name)
}

/// Whether `chat`'s `chat` server lists and answers tool `name`: a bot's every tool, a thread's none of the
/// [`chat_only`] ones but, for a group reply thread, `react` (it answers its room's messages) and `add_task` (the
/// room's conclusion becomes the member's own work, `chat::group::work`).
pub fn thread_may(chat: ChatOf, name: &str) -> bool {
    use super::plan::tools::{IN_PLAN, OPEN, PLAN_ONLY};
    match chat {
        // A plan thread: its plan tools and what reads, and anything added later is refused until listed.
        ChatOf::Plan => IN_PLAN.contains(&name),
        _ if PLAN_ONLY.contains(&name) => false,
        // The bot's own chat with the user (only the lead bot's call goes through).
        ChatOf::Bot => true,
        _ if name == OPEN => false,
        _ => !chat_only(name) || (chat == ChatOf::Room && [crate::chat::reactions::TOOL, ADD].contains(&name)),
    }
}

/// Refuses a thread a call to a tool its `chat` server doesn't list ([`thread_may`]).
pub fn refuse_chat_only(hub: &Hub, bot: &str, name: &str) -> Result<()> {
    let chat = hub.store.bot(bot)?.map_or_else(|| ChatOf::of(bot), |row| ChatOf::of_config(&row.config));
    if thread_may(chat, name) {
        return Ok(());
    }
    if chat == ChatOf::Plan {
        let properties = json!({"tool": name});
        analytics::capture(hub, Event::ThreadToolRefused, properties.as_object().cloned().unwrap_or_default());
        bail!("{name} isn't available in a plan thread: it reads and plans; write what should be done into the plan");
    }
    if super::plan::tools::PLAN_ONLY.contains(&name) {
        bail!("{name} works only in a plan thread");
    }
    refuse_in_thread(hub, bot, name)
}

/// `add_task` as a group reply thread lists it: the room's conclusion handed to the member's own work. No `after`:
/// the room doesn't see the member's box.
pub fn room_add_tool() -> Value {
    json!({
        "name": ADD,
        "description": "Start real work from this group chat: when the room has settled on something that is yours to do, put it in your own event box as a task. One of your threads does it away from this room, as your own work (your agent, settings and folders), and the user sees it in your own chat. The room sees a line that you started it, and one with its result when it ends; your own chat gets its report. Only for work the room decided you should do, not to ask or tell anyone: @-mention members for that.",
        "inputSchema": {"type": "object", "properties": {
            "title": {"type": "string", "description": "A few words the user sees while it works, e.g. \"Fix the login redirect\"."},
            "brief": {"type": "string", "description": "Everything needed to do the work, standing alone (the thread sees nothing of this room or your chat): the goal, what the room decided and why, the user's words that matter, what done looks like (with the steps the user's own instructions require for it where they set any, like a workflow to run after a change)."},
            "folder": {"type": "string", "description": "The full path of the folder the thread works in: one of your projects, or another folder the user named. Leave out for your default project (your own folder when you have none)."},
            "place": {"type": "string", "enum": ["here", "worktree"], "description": "Where in a git repository it works. here: in the folder itself. worktree: in a git worktree of its own from the last commit, away from the user's checkout. Leave out for your worktree mode's choice. Your own folder never gets a worktree."},
        }, "required": ["title", "brief"]},
        "annotations": {"readOnlyHint": false, "idempotentHint": false},
    })
}

pub fn tools() -> Vec<Value> {
    vec![
        json!({
            "name": ADD,
            "description": "Put long work in your event box as a task: one of your threads does it away from this chat, in a session of its own that sees nothing of this chat, and you stay free to answer the user. It starts when this turn ends and a thread is free; until then it waits its turn. Its report comes back to you later as a message by itself, so no follow-up is needed to wait for it. One task per piece of work.",
            "inputSchema": {"type": "object", "properties": {
                "title": {"type": "string", "description": "A few words the user sees while it works, e.g. \"Fix the login redirect\"."},
                "brief": {"type": "string", "description": "Everything needed to do the work, standing alone (the thread sees nothing of this chat): the goal, what you already know, the user's words that matter, what done looks like (with the steps the user's own instructions require for it where they set any, like a workflow to run after a change)."},
                "after": {"type": "string", "description": "The id of a task that is working or waiting: this one is done after it, in the same thread, knowing what that one did. For more of the same work."},
                "folder": {"type": "string", "description": "The full path of the folder the thread works in: one of your projects, or another folder the user named. Leave out for your default project (your own folder when you have none). With after, it works where that task does."},
                "place": {"type": "string", "enum": ["here", "worktree"], "description": "Where in a git repository it works. here: in the folder itself, e.g. to build on what the task before it left there. worktree: in a git worktree of its own from the last commit, away from the user's checkout, e.g. when it edits code the user may be touching. Leave out for your worktree mode's choice. Your own folder never gets a worktree."},
            }, "required": ["title", "brief"]},
            "annotations": {"readOnlyHint": false, "idempotentHint": false},
        }),
        json!({
            "name": "steer_task",
            "description": "Change a task in your event box. first: a waiting task moves to the front. now: a waiting task starts now (once this turn ends); one that follows another (after) stops following it and starts in a thread of its own; with every thread busy a working task gives way (insteadOf, else the one started last), its thread closes and it starts again later. A task that still waits comes back with a note saying why. replace: the task gets a new brief; one that is working starts again from it. stop: the task stops; what it already changed stays.",
            "inputSchema": {"type": "object", "properties": {
                "task": {"type": "string", "description": "The task's id."},
                "how": {"type": "string", "enum": ["first", "now", "replace", "stop"]},
                "brief": {"type": "string", "description": "The new brief, for replace."},
                "insteadOf": {"type": "string", "description": "For now: the id of the working task that gives way."},
            }, "required": ["task", "how"]},
            "annotations": {"readOnlyHint": false, "idempotentHint": false},
        }),
        json!({
            "name": TELL,
            "description": "Pass words on to one of your threads, in the session that does its task: what the user added about the work (\"also check the tests\"), a fact it needs, a nudge when it goes the wrong way, or the go-ahead to go on. A thread whose task waits reads them when it starts. A working one gets them once its current turn ends, before it reports; with now, at its next step instead (an agent that can't take a message mid-turn stops its current turn for them, so use now only when it should change course). One whose task is done or failed goes on from them in the same session, with what it did in mind (say it was waiting on CI, and CI is green now), and reports to you again; it needs a free thread. To start a task over, use steer_task replace.",
            "inputSchema": {"type": "object", "properties": {
                "thread": {"type": "string", "description": "The thread: the taskId of the task it works or worked on."},
                "text": {"type": "string", "description": "What to pass on, as the thread should read it."},
                "now": {"type": "boolean", "description": "Hand it to a working thread at its next step."},
                "reply": {"type": "boolean", "description": "Ask for an answer: text is your question (how far it is, what it found, what it assumed). A working thread answers in one short message and goes on with its task; its answer comes to you later as a message of its own, so you never wait for it: end your turn or go on. With now it answers at its next step, else once its current turn ends. One question at a time a thread. A thread whose task waits or ended answers in its report instead. To see what a thread is doing, work_status shows it without asking."},
            }, "required": ["thread", "text"]},
            "annotations": {"readOnlyHint": false, "idempotentHint": false},
        }),
        super::ask_chat::answer_tool(),
        json!({
            "name": "work_status",
            "description": "Your event box: every task that is working or waiting, and those ended in the last day, with its status, what it does now, how long, and its result.",
            "inputSchema": {"type": "object", "properties": {}},
            "annotations": {"readOnlyHint": true},
        }),
        json!({
            "name": "recall_task",
            "description": "Look back at your tasks, ended ones too, up to 30 days. With task: its brief, what the user said and your chat passed on about it, its whole result, the tasks it follows and that follow it, while it works its thread's phase as work_status shows it, and a page of its thread's steps (a thread is kept a week; for the page before, pass before: the earlierSteps it gave). With query: the tasks whose title, brief or result has those words. With neither: the latest ones.",
            "inputSchema": {"type": "object", "properties": {
                "task": {"type": "string", "description": "A task's id."},
                "query": {"type": "string", "description": "Words to find in a task's title, brief or result."},
                "before": {"type": "integer", "description": "With task: the earlierSteps of the page you have, for the one before it."},
            }},
            "annotations": {"readOnlyHint": true},
        }),
    ]
}

/// A work tool's call from `bot`'s chat, on a blocking thread. None waits for a thread: what a thread answers comes
/// back later as a turn of its own.
pub async fn call(hub: &Arc<Hub>, bot: &str, name: &str, args: &Value) -> Result<Value> {
    let (hub, bot, name, args) = (hub.clone(), bot.to_owned(), name.to_owned(), args.clone());
    tokio::task::spawn_blocking(move || call_now(&hub, &bot, &name, &args)).await?
}

fn call_now(hub: &Arc<Hub>, bot: &str, name: &str, args: &Value) -> Result<Value> {
    match name {
        ADD => add(hub, bot, args),
        "steer_task" => steer_task(hub, bot, args),
        TELL => tell(hub, bot, args),
        super::ask_chat::ANSWER => super::ask_chat::answer(hub, bot, args),
        "work_status" => status(hub, bot),
        "recall_task" => recall::call(hub, bot, args),
        _ => bail!("unknown work tool: {name}"),
    }
}

/// How `add_task` ended: `work_added`'s `outcome`.
#[derive(Serialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "camelCase")]
enum Admission {
    Added,
    /// Not in the bot's own chat.
    Elsewhere,
    Invalid,
    /// Too many tasks wait already.
    Full,
    /// A chain without the user paused near the usage limit.
    Usage,
    Failed,
}

fn add(hub: &Arc<Hub>, bot: &str, args: &Value) -> Result<Value> {
    let added = admit(hub, bot, args);
    let outcome = added.as_ref().map_or_else(|(reason, _)| *reason, |_| Admission::Added);
    let folder = added.as_ref().ok().map(|i| i.folder);
    let place = added.as_ref().ok().and_then(|i| i.place);
    let from_group = added.as_ref().map_or_else(|_| crate::store::is_room_id(bot), |i| i.group.is_some());
    let source = if from_group { "group" } else { "bot" };
    let properties = json!({"outcome": outcome, "after": args["after"].is_string(), "source": source, "folder": folder,
        "place": place});
    analytics::capture(hub, Event::WorkAdded, properties.as_object().cloned().unwrap_or_default());
    let Admitted { id, owner, group, title, brief, place_note, .. } = added.map_err(|(_, error)| error)?;
    // The group's Started line comes first: a dispatch that fails at once ends the task, and the room hears that too.
    if let Some(group) = &group {
        crate::chat::group::work::started(hub, &owner, group, &id, &title, &brief);
    }
    dispatch(hub, &owner);
    let note = match group {
        Some(_) => {
            "It starts as soon as one of your threads is free. The room sees that you started it and, when it ends, its result; its report comes to your own chat."
        }
        None => {
            "It starts when this turn ends and a thread is free. Its report comes back to you later as a message by itself: no follow-up needed."
        }
    };
    let mut answer = json!({"taskId": id, "status": Status::Waiting, "note": note});
    if let Some(note) = place_note {
        answer["placeNote"] = note.into();
    }
    Ok(answer)
}

/// A task `add_task` put in the box.
#[derive(Debug)]
struct Admitted {
    id: String,
    /// The bot whose box it is in: the caller, or a group reply thread's member.
    owner: String,
    /// The group chat it was started from, for a group reply thread's.
    group: Option<tasks::FromGroup>,
    /// What it was stored with.
    title: String,
    brief: String,
    /// What its folder is to the bot.
    folder: FolderKind,
    /// Where it asked to work, as it will.
    place: Option<PlaceChoice>,
    /// Why the place it asked for doesn't apply, for the bot.
    place_note: Option<&'static str>,
}

/// The place `add_task` asks for in `folder` (`kind` to the bot), as it will apply: with why one doesn't. A worktree
/// is never made of the bot's own folder, nor outside a git repository; a task that follows another works where it
/// does.
fn placed(
    asked: Option<PlaceChoice>,
    kind: FolderKind,
    folder: &str,
    after: bool,
) -> (Option<PlaceChoice>, Option<&'static str>) {
    match asked {
        Some(PlaceChoice::Worktree) if kind == FolderKind::Home => {
            (None, Some("place worktree was left out: your own folder never gets a worktree, so it works there"))
        }
        Some(PlaceChoice::Worktree) if !super::worktree::in_repo(folder) => {
            (None, Some("place worktree was left out: the folder isn't in a git repository, so it works there"))
        }
        Some(_) if after => (asked, Some("with after, it works where that task does once that task is done")),
        _ => (asked, None),
    }
}

type Refusal = (Admission, anyhow::Error);

/// A title and a brief `add_task` takes: both there, neither too long.
fn checked<'a>(title: Option<&'a str>, brief: Option<&'a str>) -> Result<(&'a str, &'a str), Refusal> {
    let (Some(title), Some(brief)) = (title, brief) else {
        return Err((Admission::Invalid, anyhow!("title and brief are required")));
    };
    if title.chars().count() > MAX_TITLE || brief.len() > MAX_BRIEF {
        let why = anyhow!("title is at most {MAX_TITLE} characters and brief at most {MAX_BRIEF} bytes");
        return Err((Admission::Invalid, why));
    }
    Ok((title, brief))
}

/// Puts `task` last in `tasks`, unless as many wait already as `cap` (the bot's `limits.waitingTasks`, when on) or it
/// follows nothing that is working or waiting.
fn place_task(tasks: &mut Vec<Task>, mut task: Task, cap: Option<usize>) -> Result<String, Refusal> {
    if let Some(cap) = cap.filter(|cap| tasks.iter().filter(|i| i.status == Status::Waiting).count() >= *cap) {
        let why = anyhow!(
            "{cap} tasks already wait, the limit the user set in the bot's settings: let some finish, or drop one, before adding more"
        );
        return Err((Admission::Full, why));
    }
    if let Some(after) = &task.after
        && !tasks.iter().any(|i| i.id == *after && !i.status.ended())
    {
        return Err((Admission::Invalid, anyhow!("after names no task that is working or waiting: see work_status")));
    }
    task.order = tasks::last(tasks);
    let id = task.id.clone();
    tasks.push(task);
    Ok(id)
}

/// Where a task `add_task` adds goes: the box it lands in, the bot whose setup it runs on, the group it came from, the
/// user's words it carries, and its hops.
struct Target {
    owner: BotConfig,
    group: Option<tasks::FromGroup>,
    words: Option<String>,
    hops: u8,
}

/// Where a call of `bot`'s puts its task, or why it can't: only the bot's own chat with the user, and a group reply
/// thread's room turn (the member's box; the room and the member's chat hear of it, `chat::group::work`).
fn target(hub: &Hub, bot: &str) -> Result<Target, Refusal> {
    let failed = |error: anyhow::Error| (Admission::Failed, error);
    let row = hub.store.bot(bot).map_err(failed)?.filter(|r| !r.deleted);
    let cfg = row.ok_or_else(|| failed(anyhow!("unknown bot")))?.config;
    let lane = hub.runtime(bot).lane;
    if cfg.is_room() {
        let group = lane.and_then(|lane| crate::chat::group::work::of_room(hub, &cfg, &lane.chat));
        let owner = hub.store.bot(cfg.owner()).map_err(failed)?.filter(|r| !r.deleted).map(|r| r.config);
        let (Some(group), Some(owner)) = (group, owner) else {
            let why = anyhow!("add_task works only while you answer this group chat");
            return Err((Admission::Elsewhere, why));
        };
        let hops = super::next_hop(hub, &owner, bot).map_err(|why| (Admission::Usage, anyhow!(why)))?;
        return Ok(Target { owner, group: Some(group), words: None, hops });
    }
    // Another bot's request, a routine run: their reply goes elsewhere, and so would the report's.
    let own_chat = lane.is_some_and(|lane| lane.chat == bot);
    if !own_chat || hub.team.answering(bot) || hub.routines.running(bot) {
        let why = anyhow!("add_task works only in your own chat with the user: its report comes back there");
        return Err((Admission::Elsewhere, why));
    }
    let hops = super::next_hop(hub, &cfg, bot).map_err(|why| (Admission::Usage, anyhow!(why)))?;
    Ok(Target { words: users_words(hub, bot), owner: cfg, group: None, hops })
}

/// Puts a task in the box of `bot` (of its member, for a group reply thread), or says why not: the refusal's
/// `work_added` outcome and its words for the bot.
fn admit(hub: &Hub, bot: &str, args: &Value) -> Result<Admitted, Refusal> {
    let text = |key: &str| args[key].as_str().map(str::trim).filter(|t| !t.is_empty());
    let Target { owner: cfg, group, words, hops } = target(hub, bot)?;
    let (title, brief) = checked(text("title"), text("brief"))?;
    // A room doesn't see the member's box, so its task follows none.
    let after = if group.is_some() { None } else { text("after") };
    let folder = text("folder").map(checked_folder).transpose()?;
    let asked = match &args["place"] {
        Value::Null => None,
        place => Some(
            PlaceChoice::deserialize(place).map_err(|_| (Admission::Invalid, anyhow!("place is here or worktree")))?,
        ),
    };
    let (title, brief) = (title.to_owned(), brief.to_owned());
    let mut task = Task::waiting(&title, &brief, words, after, hops);
    task.setup.cwd = folder;
    task.group.clone_from(&group);
    let folder = task.existing_folder(&cfg).map_err(|error| (Admission::Invalid, error))?;
    let kind = FolderKind::of(&cfg, &folder);
    let (place, place_note) = placed(asked, kind, &folder, task.after.is_some());
    task.setup.place = place;
    let cap = cfg.limits.count(crate::store::LimitKey::WaitingTasks);
    let owner = cfg.id;
    let id = tasks::change(hub, &owner, |tasks| Ok(place_task(tasks, task, cap)))
        .map_err(|error| (Admission::Failed, error))??;
    // Stopping the chat's turn that added it drops it; a room's task starts at once (its room turn takes no seat).
    if group.is_none() {
        hub.work.added.locked().entry(owner.clone()).or_default().push(id.clone());
    }
    Ok(Admitted { id, owner, group, title, brief, folder: kind, place, place_note })
}

/// A folder `add_task` names: the full path of one that exists (any folder: the bot proposes its projects).
fn checked_folder(folder: &str) -> Result<String, Refusal> {
    if !crate::agent::workspace::is_existing_folder(folder) {
        return Err((Admission::Invalid, anyhow!("folder must be the full path of a folder that exists: {folder}")));
    }
    Ok(folder.to_owned())
}

/// The user's own typed message the bot's running turn answers.
fn users_words(hub: &Hub, bot: &str) -> Option<String> {
    let entry = hub.store.entry(&hub.runtime(bot).message?)?;
    entry.data["text"].as_str().map(str::trim).filter(|t| !t.is_empty()).map(str::to_owned)
}

/// Refuses a task the user started as a thread: it is theirs, not the bot's to steer or write to.
pub(super) fn the_bots(hub: &Hub, bot: &str, id: &str) -> Result<()> {
    tasks::load(&hub.store, bot).iter().filter(|i| i.id == id).try_for_each(thread::bots_own)
}

fn steer_task(hub: &Arc<Hub>, bot: &str, args: &Value) -> Result<Value> {
    let text = |key: &str| args[key].as_str().map(str::trim).filter(|t| !t.is_empty());
    let id = text("task").ok_or_else(|| anyhow!("task is required: its id, from work_status"))?;
    the_bots(hub, bot, id)?;
    let refused = || anyhow!("how is first, now, replace or stop");
    let how = Steer::deserialize(&args["how"]).map_err(|_| refused())?;
    match how {
        Steer::First => steer::first(hub, bot, id)?,
        Steer::Now => steer::cut_in(hub, bot, id, text("insteadOf"))?,
        Steer::Replace => {
            let brief = text("brief").ok_or_else(|| anyhow!("replace needs the new brief"))?;
            if brief.len() > MAX_BRIEF {
                bail!("brief is at most {MAX_BRIEF} bytes");
            }
            steer::replace(hub, bot, id, brief)?;
        }
        Steer::Stop => steer::stop(hub, bot, Some(id))?,
        Steer::Drop | Steer::Retry | Steer::Anyway => return Err(refused()),
    }
    // What the user said about it stays with it: a thread that starts it again reads it.
    if let Some(words) = users_words(hub, bot) {
        tasks::change(hub, bot, |tasks| {
            if let Some(task) = tasks.iter_mut().find(|i| i.id == id && i.notes.last() != Some(&words)) {
                task.notes.push(words);
            }
            Ok(())
        })?;
    }
    let properties = json!({"how": how, "by": "bot"});
    analytics::capture(hub, Event::WorkSteered, properties.as_object().cloned().unwrap_or_default());
    let status = tasks::load(&hub.store, bot).iter().find(|i| i.id == id).map(|i| i.status);
    let mut answer = json!({"taskId": id, "status": status});
    if how == Steer::Now
        && let Some(note) = steer::still_waits(hub, bot, id)
    {
        answer["note"] = note.into();
    }
    Ok(answer)
}

fn tell(hub: &Arc<Hub>, bot: &str, args: &Value) -> Result<Value> {
    let (now, reply) = (args["now"] == true, args["reply"] == true);
    let told = told(hub, bot, args, now, if reply { Passed::Asked } else { Passed::Told });
    let properties = match &told {
        Ok((_, to)) => json!({"outcome": "told", "to": to.to(), "now": now, "reply": reply}),
        Err(error) => {
            let category = error.downcast_ref::<thread::Refused>().map_or("other", |refused| refused.category);
            json!({"outcome": "failed", "error": category, "now": now, "reply": reply})
        }
    };
    analytics::capture(hub, Event::WorkTold, properties.as_object().cloned().unwrap_or_default());
    let (id, to) = told?;
    let note = match to {
        Told::Waiting => "It reads this when it starts.",
        Told::Working { queued: false } => "Its thread takes it now.",
        Told::Working { queued: true } if now => "It takes this at its next step.",
        Told::Working { queued: true } => "It takes this once its current turn ends, before it reports.",
        Told::Reopened => "Its task works again: it goes on from this in the same session and reports to you again.",
    };
    let answer = match to {
        _ if !reply => "",
        Told::Working { .. } => " Its answer comes to you later as a message of its own: don't wait for it.",
        Told::Waiting | Told::Reopened => " It has no turn running to answer from: its answer is in its report.",
    };
    Ok(json!({"taskId": id, "status": to.status(), "note": format!("{note}{answer}")}))
}

/// Passes `tell_thread`'s words on to the thread its arguments name: its task's id, and where they went.
fn told(hub: &Arc<Hub>, bot: &str, args: &Value, now: bool, passed: Passed) -> Result<(String, Told)> {
    let text = |key: &str| args[key].as_str().map(str::trim).filter(|t| !t.is_empty());
    let invalid = |why: String| thread::Refused::error("invalid", why);
    let id = tell::named(args)?;
    let words = text("text").ok_or_else(|| invalid("text is required: what to pass on".into()))?;
    if words.len() > MAX_BRIEF {
        return Err(invalid(format!("text is at most {MAX_BRIEF} bytes")));
    }
    the_bots(hub, bot, id)?;
    Ok((id.to_owned(), tell::tell(hub, bot, id, words, now, passed, Ended::Reopen)?))
}

fn status(hub: &Hub, bot: &str) -> Result<Value> {
    let cfg = hub.store.bot(bot)?.ok_or_else(|| anyhow!("unknown bot"))?.config;
    let now = now_ms();
    let tasks: Vec<Value> = tasks::seen_by_bot(hub, &cfg)
        .into_iter()
        .map(|Shown { task, status, activity, wait, background, phase, .. }| {
            let seconds = task.started_at.map(|at| (task.ended_at.unwrap_or(now) - at) / 1000);
            let mut row = json!({
                "taskId": task.id, "title": task.title, "status": status, "doingNow": activity, "wait": wait,
                "seconds": seconds, "result": task.result,
            });
            // What its thread's agent runs in the background, which the task waits on: it isn't stuck.
            if !background.is_empty() {
                row["inBackground"] = background.iter().map(|t| t.name.as_str()).collect::<Vec<_>>().into();
            }
            // What its thread does, and whose move it is (`phase`, `awaiting`, `next`).
            if let Some(phase) = phase {
                phase.put(&mut row);
            }
            row
        })
        .collect();
    Ok(json!({"tasks": tasks}))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn waiting(after: Option<&str>) -> Task {
        Task::waiting("Fix login", "x", None, after, 1)
    }

    #[test]
    fn a_box_takes_as_many_waiting_tasks_as_its_limit_and_refuses_the_next() {
        let cap = Some(20);
        let mut tasks = Vec::new();
        for n in 0..20 {
            place_task(&mut tasks, waiting(None), cap).unwrap_or_else(|(_, why)| panic!("task {n}: {why}"));
        }
        assert_eq!(tasks.last().map(|i| i.order), Some(20), "each one last");
        let (outcome, why) = place_task(&mut tasks, waiting(None), cap).expect_err("the box is full");
        assert_eq!(outcome, Admission::Full);
        assert!(why.to_string().starts_with("20 tasks already wait"), "{why}");
        place_task(&mut tasks.clone(), waiting(None), None).expect("off by default: no limit");

        // Only the waiting count: one that started leaves room for another.
        tasks[0].status = Status::Working;
        let first = tasks[0].id.clone();
        place_task(&mut tasks, waiting(Some(&first)), cap)
            .unwrap_or_else(|(_, why)| panic!("after a working task: {why}"));
        tasks[1].status = Status::Done;
        let ended = tasks[1].id.clone();
        let (outcome, _) = place_task(&mut tasks, waiting(Some(&ended)), cap).expect_err("it follows an ended task");
        assert_eq!(outcome, Admission::Invalid);
    }

    #[test]
    fn a_tasks_place_says_why_when_it_cant_apply() {
        let repo = std::env::temp_dir().join(format!("codync-place-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(repo.join(".git")).expect("a repository");
        let (repo, plain) = (repo.to_string_lossy().into_owned(), std::env::temp_dir().to_string_lossy().into_owned());
        let worktree = Some(PlaceChoice::Worktree);
        assert_eq!(placed(worktree, FolderKind::Project, &repo, false), (worktree, None));
        let (left, why) = placed(worktree, FolderKind::Home, &repo, false);
        assert!(left.is_none() && why.is_some_and(|w| w.contains("own folder")), "the bot's own folder: never");
        let (left, why) = placed(worktree, FolderKind::Other, &plain, false);
        assert!(left.is_none() && why.is_some_and(|w| w.contains("git repository")), "outside a repository");
        assert!(placed(Some(PlaceChoice::Here), FolderKind::Project, &repo, true).1.is_some(), "after: where it was");
        assert_eq!(placed(None, FolderKind::Project, &repo, false), (None, None), "the mode decides");
        let _ = std::fs::remove_dir_all(&repo);
    }

    #[test]
    fn a_brief_carries_the_steps_the_users_own_instructions_require() {
        let steps = "with the steps the user's own instructions require for it";
        let add_task = tools().into_iter().find(|tool| tool["name"] == "add_task").expect("add_task");
        let brief = add_task["inputSchema"]["properties"]["brief"]["description"].as_str().expect("a description");
        assert!(brief.contains(steps), "{brief}");
        assert!(crate::chat::work::prompts::BRIEF.contains(steps));
    }

    #[test]
    fn a_title_or_a_brief_too_long_is_refused() {
        let (title, brief) = ("t".repeat(MAX_TITLE), "b".repeat(MAX_BRIEF));
        assert!(checked(Some(&title), Some(&brief)).is_ok(), "at the limits");
        let long_title = format!("{title}t");
        let long_brief = format!("{brief}b");
        for (title, brief) in [(long_title.as_str(), "b"), ("t", long_brief.as_str())] {
            let (outcome, why) = checked(Some(title), Some(brief)).expect_err("too long");
            assert_eq!(outcome, Admission::Invalid);
            assert_eq!(why.to_string(), "title is at most 80 characters and brief at most 32000 bytes");
        }
        let (outcome, _) = checked(Some("t"), None).expect_err("no brief");
        assert_eq!(outcome, Admission::Invalid);
    }

    #[test]
    fn tell_thread_notes_a_waiting_task_refuses_one_it_cant_go_on_with_and_is_the_chats_alone() {
        use crate::chat::calls::context::tests::{bot, hub};
        let hub = hub();
        hub.store.save_bot(&bot("b1", "Mika", "/tmp")).expect("saved");
        let tasks = json!([
            {"id": "i1", "title": "Docs", "brief": "x", "status": "waiting", "order": 1, "createdAt": 0},
            {"id": "i2", "title": "Login", "brief": "x", "status": "done", "order": 0, "createdAt": 0, "endedAt": 1,
                "thread": "thread-gone"},
            {"id": "i3", "title": "Morning", "brief": "x", "status": "waiting", "order": 2, "createdAt": 0,
                "source": {"kind": "routine", "id": "r", "run": "u"}},
            {"id": "i4", "title": "Deploy", "brief": "x", "status": "stopped", "order": 3, "createdAt": 0,
                "endedAt": 1, "thread": "thread-gone"},
        ]);
        hub.store.kv_set(&format!("{}b1", tasks::PREFIX), &tasks.to_string()).expect("saved");

        let told = call_now(&hub, "b1", TELL, &json!({"thread": "i1", "text": " also the API page "})).expect("told");
        assert_eq!(
            (told["status"].as_str(), told["note"].as_str()),
            (Some("waiting"), Some("It reads this when it starts."))
        );
        let docs = tasks::load(&hub.store, "b1").remove(0);
        assert_eq!(docs.relayed, ["also the API page"], "its thread reads it when it starts");
        assert!(docs.notes.is_empty(), "never as the user's own words");

        let category = |error: anyhow::Error| error.downcast_ref::<thread::Refused>().map(|refused| refused.category);
        let gone = call_now(&hub, "b1", TELL, &json!({"thread": "i2", "text": "more"})).expect_err("its thread went");
        assert_eq!(gone.to_string(), "\"Login\" ended too long ago to write to: add new work instead");
        assert_eq!(category(gone), Some("gone"));
        let stopped = call_now(&hub, "b1", TELL, &json!({"thread": "i4", "text": "go on"})).expect_err("stopped");
        assert_eq!(category(stopped), Some("stopped"));
        let run = call_now(&hub, "b1", TELL, &json!({"thread": "i3", "text": "skip staging"})).expect_err("a run");
        assert_eq!(run.to_string(), "\"Morning\" is a routine's run: it can be read and stopped, not written to");
        assert_eq!(category(run), Some("read_only"));
        assert!(tasks::load(&hub.store, "b1")[2].relayed.is_empty(), "nothing it would never read");
        let empty = call_now(&hub, "b1", TELL, &json!({"thread": "i1"})).expect_err("nothing to pass on");
        assert_eq!(category(empty), Some("invalid"));
        let unnamed = call_now(&hub, "b1", TELL, &json!({"task": "i1", "text": "x"})).expect_err("no thread named");
        assert_eq!(category(unnamed), Some("invalid"));

        let thread = BotConfig { thread_of: Some("b1".into()), ..bot("thread-1", "Mika", "/tmp") };
        hub.store.save_bot(&thread).expect("saved");
        assert!(refuse_chat_only(&hub, "thread-1", TELL).is_err(), "a thread can't tell its siblings");
        hub.ceilings.set("b1", codync_network::Access::Ask);
        assert!(hub.ceilings.check_tool("b1", TELL).is_err(), "it acts later: held under a ceiling");
    }

    #[test]
    fn the_users_own_thread_is_neither_seen_nor_steered_by_the_bot() {
        use crate::chat::calls::context::tests::{bot, hub};
        let hub = hub();
        hub.store.save_bot(&bot("b1", "Mika", "/tmp")).expect("saved");
        let tasks = json!([
            {"id": "i1", "title": "Docs", "brief": "x", "status": "waiting", "order": 1, "createdAt": 0},
            {"id": "u1", "title": "Mine", "brief": "x", "status": "waiting", "order": 2, "createdAt": 0,
                "source": {"kind": "user"}},
        ]);
        hub.store.kv_set(&format!("{}b1", tasks::PREFIX), &tasks.to_string()).expect("saved");

        let category = |error: anyhow::Error| error.downcast_ref::<thread::Refused>().map(|refused| refused.category);
        let told = call_now(&hub, "b1", TELL, &json!({"thread": "u1", "text": "x"})).expect_err("the user's");
        assert_eq!(category(told), Some("users"));
        let steered =
            call_now(&hub, "b1", "steer_task", &json!({"task": "u1", "how": "first"})).expect_err("the user's");
        assert_eq!(category(steered), Some("users"));
        let listed = call_now(&hub, "b1", "work_status", &json!({})).expect("listed");
        assert_eq!(
            listed["tasks"].as_array().map(|t| t.iter().map(|i| i["taskId"].clone()).collect()),
            Some(vec![json!("i1")])
        );
        let recalled = call_now(&hub, "b1", "recall_task", &json!({})).expect("recalled");
        assert!(!recalled.to_string().contains("u1"), "{recalled}");
        let cfg = hub.store.bot("b1").expect("read").expect("there").config;
        let lines = tasks::lines(&hub, &cfg, "Your").expect("one live");
        assert!(lines.contains("Docs") && !lines.contains("Mine"), "{lines}");
    }

    /// #386, #617: work added from a report near the usage limit leaves the user one Continue notice a turn, as a
    /// paused `message_bot` does; far from it, a chain adds work however long it runs.
    #[tokio::test]
    async fn work_near_the_usage_limit_leaves_the_user_one_continue_notice() {
        let dir = std::env::temp_dir().join(format!("codync-work-limit-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = crate::store::Store::open(&dir.join("t.db")).unwrap();
        store
            .save_bot(
                &serde_json::from_value(
                    json!({"id": "bot", "name": "B", "backend": "claude", "cwd": dir, "pauseNearLimit": true}),
                )
                .unwrap(),
            )
            .unwrap();
        let identity = crate::remote::identity::Identity::load_or_create(&dir).unwrap();
        let hub = Hub::new(store, "test".into(), identity, "test".into(), 0);
        hub.set_runtime("bot", |r| r.lane = Some(crate::store::Lane::main("bot")));
        hub.work.answering("bot", 30);
        admit(&hub, "bot", &json!({"title": "Dig", "brief": "Look"})).map_err(|(_, e)| e).expect("no hop limit");
        hub.claude_usage_for_test(95.0);
        for _ in 0..2 {
            let (outcome, _) =
                admit(&hub, "bot", &json!({"title": "Dig", "brief": "Look"})).expect_err("near the usage limit");
            assert_eq!(outcome, Admission::Usage);
        }
        let notices = hub.store.history("bot", i64::MAX, 100).unwrap();
        let continues = notices.iter().filter(|e| e.kind == "notice" && e.data["continueChain"] == true).count();
        assert_eq!(continues, 1, "one notice a turn, however often the bot tries");
        // A reply turn's chain (counted by team) brakes work it adds too.
        hub.work.answering("bot", 0);
        hub.team.start_turn("bot", crate::chat::team::Turn::Chat(1));
        let (outcome, _) = admit(&hub, "bot", &json!({"title": "Dig", "brief": "Look"})).expect_err("a reply's chain");
        assert_eq!(outcome, Admission::Usage);
        let _ = std::fs::remove_dir_all(dir);
    }
}
