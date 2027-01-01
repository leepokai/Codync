//! The `chat` server's work tools, and what a thread itself may not call. What works on the event box keeps "task"
//! (`add_task`, `update_task`, `steer_task`, `work_status`, `recall_task`): one adds work, one says more about work that
//! exists, one says when it runs. Talking with a thread is `send_message`, which its fork answers.

use super::later::{self, By};
use super::steer::{self, Steer};
use super::tasks::{self, AskedFrom, FolderKind, Kind, Party, Shown, Status, Task, TaskChat};
use super::update::{self, Update};
use super::worktree::PlaceChoice;
use super::{MAX_BRIEF, MAX_TITLE, dispatch, recall, sources};
use super::{rename, thread};
use crate::LockExt;
use crate::analytics::{self, Event};
use crate::chat::group::chats;
use crate::chat::team::conversation;
use crate::hub::Hub;
use crate::mcp::ChatOf;
use crate::store::{BotConfig, now_ms};
use anyhow::{Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::Arc;

/// The tool that puts a task in the bot's box.
pub const ADD: &str = "add_task";

/// The bot's tool that gives a task new words.
pub const UPDATE: &str = "update_task";

/// The `chat` server's tools that are the box's and its threads'.
pub const TOOLS: [&str; 5] = [ADD, UPDATE, "steer_task", "work_status", "recall_task"];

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

/// The bot a call to the servers that are the bot's own (`routines`, `team`) acts as. The bot's chat in a group is
/// the bot there, as its own chat is. A thread on a routine run is its bot
/// there, as that turn was when it ran in the chat (a run saves its progress and sets follow-ups); any other thread is
/// for asking other bots alone (`asks`).
pub fn acting_as(hub: &Hub, bot: &str, what: &str) -> Result<String> {
    let Some(cfg) = hub.store.bot(bot)?.map(|row| row.config).filter(BotConfig::is_thread) else {
        return Ok(bot.to_owned());
    };
    if cfg.is_group_chat() {
        return Ok(cfg.owner().to_owned());
    }
    let team = TEAM.contains(&what) && super::asks::may_ask(&cfg);
    if !team && sources::source_of(&hub.store, &cfg).own() {
        refuse_in_thread(hub, bot, what)?;
    }
    Ok(cfg.owner().to_owned())
}

/// The tool that asks another bot.
pub const SEND: &str = "send_message";
/// What finds and asks other bots.
const TEAM: [&str; 2] = ["list_bots", SEND];

/// The bot whose box, profile and skills a `chat` server's call works on: the bot itself, or the bot whose group chat
/// calls.
pub fn chat_owner(hub: &Hub, bot: &str) -> String {
    if crate::store::is_group_chat_id(bot) { super::owner(&hub.store, bot) } else { bot.to_owned() }
}

/// The `chat` server's tools a thread neither lists (`mcp::chat_tools`) nor may call: `react` (it answers no chat message, but see [`thread_may`]), and what changes the bot, its skills
/// or its box. What asks the user or shares with them goes to the thread's actor, which posts it in the bot's chat.
fn chat_only(name: &str) -> bool {
    use crate::chat::{fallbacks, profile, reactions, skills};
    [reactions::TOOL, skills::TOOL].contains(&name)
        || TOOLS.contains(&name)
        || profile::TOOLS.contains(&name)
        || fallbacks::TOOLS.contains(&name)
}

/// Whether `chat`'s `chat` server answers tool `name` (every chat but a plan thread lists them all, `mcp::chat_tools`):
/// a bot's every tool, a thread's none of the [`chat_only`] ones.
pub fn thread_may(chat: ChatOf, name: &str) -> bool {
    use super::plan::tools::{IN_PLAN, IN_PLAN_SIDE, OPEN, PLAN_ONLY};
    match chat {
        // A plan thread: its plan tools and what reads, and anything added later is refused until listed.
        ChatOf::Plan => IN_PLAN.contains(&name),
        ChatOf::PlanSide => IN_PLAN_SIDE.contains(&name),
        _ if PLAN_ONLY.contains(&name) => false,
        // The bot's chat with the user (only the lead bot's call to open a plan goes through).
        ChatOf::Bot => true,
        _ if name == OPEN => false,
        // The bot's chat in a group: its own chat's tools, but for opening a plan.
        ChatOf::Group => true,
        // A thread names its own task.
        ChatOf::Thread => !chat_only(name) || name == "set_name",
        ChatOf::ThreadSide => !chat_only(name),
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
    // Every chat lists the same tools (`mcp::chat_tools`), so the call is where it hears what isn't its.
    if matches!(chat, ChatOf::Group | ChatOf::ThreadSide | ChatOf::PlanSide) {
        let properties = json!({"tool": name});
        analytics::capture(hub, Event::ThreadToolRefused, properties.as_object().cloned().unwrap_or_default());
        bail!("{name} isn't available in this conversation: answer here, and leave it to your own chat or thread");
    }
    refuse_in_thread(hub, bot, name)
}

pub fn tools() -> Vec<Value> {
    vec![
        json!({
            "name": ADD,
            "description": "Put long work in your event box as a task: one of your threads does it away from this chat, in a session of its own that begins as a copy of this chat (one that can't be a copy is told its latest messages instead), and you stay free to answer the user. It starts when this turn ends and a thread is free; until then it waits its turn. Its report comes back to you later as a message by itself, so no follow-up is needed to wait for it. One task per piece of work.",
            "inputSchema": {"type": "object", "properties": {
                "title": {"type": "string", "description": "A few words the user sees while it works, e.g. \"Fix the login redirect\"."},
                "brief": {"type": "string", "description": "Everything needed to do the work, standing alone (a thread on another agent sees nothing of this chat): the goal, what you already know, the user's words that matter, what done looks like (with the steps the user's own instructions require for it where they set any, like a workflow to run after a change)."},
                "after": {"type": "string", "description": "The id of a task that is working or waiting: this one is done after it, in the same thread, knowing what that one did. For more of the same work."},
                "folder": {"type": "string", "description": "The full path of the folder the thread works in: one of your projects, or another folder the user named. On another of the user's computers that lets you work there, write it computer:/path (vps:/srv/app): the thread works there with the remote tools. Leave out for your default project (your own folder when you have none). With after, it works where that task does."},
                "worktreeName": {"type":"string", "description":"Propose a short Git branch for project tasks before dispatch, following the project's AGENTS.md conventions. Use lowercase ASCII words with dashes and one slash, e.g. fix/login or feat/browser-manager, at most 64 characters. Never include secrets. Only used when creating a new worktree."},
                "place": {"type": "string", "enum": ["here", "worktree"], "description": "Where in a git repository it works. here: in the folder itself, e.g. to build on what the task before it left there. worktree: in a git worktree of its own from the last commit, away from the user's checkout, e.g. when it edits code the user may be touching. Leave out for your worktree mode's choice. Your own folder never gets a worktree."},
            }, "required": ["title", "brief"]},
            "annotations": {"readOnlyHint": false, "idempotentHint": false},
        }),
        json!({
            "name": UPDATE,
            "description": "Give a task in your event box new words: what changes, or what it should also know. One that waits has them as part of its brief. One that is working reads them at its next step and goes on in the same session. One that ended, or that you stopped, is taken up again by its thread once there is room, and reports to you again; one the user stopped, only they start again. The thread reads this in the middle of its work, so say all of it in one call, once you know how far it is: what changes, what stays as it was, and what to finish first. To ask a thread something, or to talk a change of more than a sentence through first, use send_message to thread:<taskId> instead: its copy answers while it works on.",
            "inputSchema": {"type": "object", "properties": {
                "task": {"type": "string", "description": "The task's id."},
                "text": {"type": "string", "description": "The new words, standing alone: the thread sees nothing said in this chat since it began."},
                "title": {"type": "string", "description": "A new title, only when the old one no longer fits the work. A name the user gave stays."},
            }, "required": ["task", "text"]},
            "annotations": {"readOnlyHint": false, "idempotentHint": false},
        }),
        json!({
            "name": "steer_task",
            "description": "Change when a task in your event box runs. first: a waiting task moves to the front. start: a waiting task starts now (once this turn ends); one that follows another (after) stops following it and starts in a thread of its own; with every thread busy a working task gives way (insteadOf, else the one started last), its thread closes and it starts again later. A task that still waits comes back with a note saying why. stop: the task stops; what it already changed stays. What a task is to do changes with update_task. A plan thread (kind plan in work_status) can only be stopped.",
            "inputSchema": {"type": "object", "properties": {
                "task": {"type": "string", "description": "The task's id."},
                "how": {"type": "string", "enum": ["first", "start", "stop"]},
                "insteadOf": {"type": "string", "description": "For start: the id of the working task that gives way."},
            }, "required": ["task", "how"]},
            "annotations": {"readOnlyHint": false, "idempotentHint": false},
        }),
        json!({
            "name": "work_status",
            "description": "From your chat: your event box, every task that is working or waiting, and those ended in the last day, with its status, what it does now, how long, and its result. Plan threads opened from this chat are listed too, with kind plan, the latest saved plan's planVersion and the tasks started from it (workStarted). From a thread: the other threads of your bot that are working now, one a line: id · title · branch. Send only to these with send_message to thread:<taskId>. talks lists your open talks with others: with whom, the topic, the state, and the where that search_history reads that conversation by.",
            "inputSchema": {"type": "object", "properties": {}},
            "annotations": {"readOnlyHint": true},
        }),
        json!({
            "name": "recall_task",
            "description": "Look back at your tasks, ended ones too, up to 30 days. With task: its brief, what was said about it since, by whom and when, its whole result, the tasks it follows and that follow it, while it works its thread's phase as work_status shows it, and a page of its thread's steps (a thread is kept a week; for the page before, pass before: the earlierSteps it gave). With query: the tasks whose title, brief or result has those words. With neither: the latest ones.",
            "inputSchema": {"type": "object", "properties": {
                "task": {"type": "string", "description": "A task's id."},
                "query": {"type": "string", "description": "Words to find in a task's title, brief or result."},
                "before": {"type": "integer", "description": "With task: the earlierSteps of the page you have, for the one before it."},
            }},
            "annotations": {"readOnlyHint": true},
        }),
    ]
}

/// A work tool's call from `chat` (a bot's own chat, or its chat in a group), on a blocking thread. None waits for a
/// thread: what a thread answers comes back later as a turn of its own. Both chats work on the bot's one box.
pub async fn call(hub: &Arc<Hub>, chat: &str, name: &str, args: &Value) -> Result<Value> {
    let (hub, chat, name, args) = (hub.clone(), chat.to_owned(), name.to_owned(), args.clone());
    tokio::task::spawn_blocking(move || call_now(&hub, &chat, &name, &args)).await?
}

fn call_now(hub: &Arc<Hub>, chat: &str, name: &str, args: &Value) -> Result<Value> {
    let bot = &chat_owner(hub, chat);
    match name {
        ADD => add(hub, chat, args),
        "steer_task" => {
            // A turn that winds down after a Stop changes no work any more (the others say so in their own count).
            crate::chat::rounds::check_open(hub, chat)?;
            let steered = steer_task(hub, bot, users_words(hub, chat), args)?;
            crate::chat::rounds::acted(hub, chat);
            Ok(steered)
        }
        UPDATE => update_task(hub, chat, args),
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
    /// The chain went as far as the bot's brake on rounds.
    Rounds,
    Failed,
}

fn add(hub: &Arc<Hub>, chat: &str, args: &Value) -> Result<Value> {
    let added = admit(hub, chat, args);
    let outcome = added.as_ref().map_or_else(|(reason, _)| *reason, |_| Admission::Added);
    let folder = added.as_ref().ok().map(|i| i.folder);
    let place = added.as_ref().ok().and_then(|i| i.place);
    let source = if crate::store::is_group_chat_id(chat) { "group" } else { "bot" };
    let naming = match args["worktreeName"].as_str().map(str::trim) {
        Some(name) if super::worktree::valid_name(name) => "proposed",
        Some(_) => "invalid",
        None => "automatic",
    };
    let properties = json!({"outcome": outcome, "after": args["after"].is_string(), "source": source, "folder": folder,
        "place": place, "worktreeNaming": naming});
    analytics::capture(hub, Event::WorkAdded, properties.as_object().cloned().unwrap_or_default());
    let Admitted { id, owner, group, title, place_note, .. } = added.map_err(|(_, error)| error)?;
    // The group's Started line comes first: a dispatch that fails at once ends the task, and the room hears that too.
    // A group's task starts at once: no turn of the bot's own chat ends to start it (`work::turn_over`).
    if let Some(group) = &group {
        crate::chat::group::work::started(hub, &owner, group, &id, &title);
        dispatch(hub, &owner);
    }
    let note = match group {
        Some(_) => {
            "It starts as soon as one of your threads is free. The room sees that you started it; its report comes back to you here, in this group chat, as a message by itself: no follow-up needed."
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
    /// The bot whose box it is in: the caller, or the bot whose group chat called.
    owner: String,
    /// The group chat it was started from.
    group: Option<tasks::FromGroup>,
    /// What it was stored with.
    title: String,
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
/// follows nothing that is working or waiting. A thread from outside takes no follow-up: whoever started it reads and
/// asks it after its end too, so it holds that one's work alone.
fn place_task(tasks: &mut Vec<Task>, mut task: Task, cap: Option<usize>) -> Result<String, Refusal> {
    if let Some(cap) = cap.filter(|cap| tasks.iter().filter(|i| i.status == Status::Waiting).count() >= *cap) {
        let why = anyhow!(
            "{cap} tasks already wait, the limit the user set in the bot's settings: let some finish, or drop one, before adding more"
        );
        return Err((Admission::Full, why));
    }
    if let Some(after) = &task.after
        && !tasks.iter().any(|i| i.id == *after && !i.status.ended() && i.started_by.is_none())
    {
        return Err((Admission::Invalid, anyhow!("after names no task that is working or waiting: see work_status")));
    }
    task.order = tasks::last(tasks);
    let id = task.id.clone();
    tasks.push(task);
    Ok(id)
}

/// Where a task `add_task` adds goes: the box it lands in, the bot whose setup it runs on, the chat it reports to, the
/// user's words it carries, and its hops.
struct Target {
    owner: BotConfig,
    chat: TaskChat,
    words: Option<String>,
    hops: u8,
}

/// Why a chain's next task can't be added.
fn brake(brake: super::Brake) -> (Admission, anyhow::Error) {
    match brake {
        super::Brake::Usage(why) => (Admission::Usage, anyhow!(why)),
        super::Brake::Rounds(why) => (Admission::Rounds, anyhow!(why)),
    }
}

/// Where a call of `chat`'s puts its task, or why it can't: only from a chat of the bot's with the user, its own or
/// one of its group chats while it answers there (the task reports back to that chat).
fn target(hub: &Hub, chat: &str) -> Result<Target, Refusal> {
    let failed = |error: anyhow::Error| (Admission::Failed, error);
    let row = hub.store.bot(chat).map_err(failed)?.filter(|r| !r.deleted);
    let cfg = row.ok_or_else(|| failed(anyhow!("unknown bot")))?.config;
    if cfg.is_group_chat() {
        let group = chats::answering(hub, chat);
        let owner = hub.store.bot(cfg.owner()).map_err(failed)?.filter(|r| !r.deleted).map(|r| r.config);
        let (Some(group), Some(owner)) = (group, owner) else {
            let why = anyhow!("add_task works only while you answer in this group chat");
            return Err((Admission::Elsewhere, why));
        };
        crate::chat::rounds::check_open(hub, chat).map_err(|stopped| (Admission::Elsewhere, stopped))?;
        // A pause near the usage limit tells the user in the group, where the chain runs.
        let hops = super::next_hop(hub, &owner, &group.id, chat).map_err(brake)?;
        let words = users_words(hub, chat);
        return Ok(Target { owner, chat: TaskChat::Group(group), words, hops });
    }
    // A routine run (a thread's): its reply goes elsewhere, and so would the report's.
    let own_chat = hub.runtime(chat).lane.is_some_and(|lane| lane.chat == chat);
    if !own_chat {
        let why = anyhow!("add_task works only in your own chat with the user: its report comes back there");
        return Err((Admission::Elsewhere, why));
    }
    let hops = super::next_hop(hub, &cfg, chat, chat).map_err(brake)?;
    Ok(Target { words: users_words(hub, chat), owner: cfg, chat: TaskChat::Own, hops })
}

/// Puts a task in the box of the bot `chat` is a chat of, or says why not: the refusal's `work_added` outcome and its
/// words for the bot.
fn admit(hub: &Hub, chat: &str, args: &Value) -> Result<Admitted, Refusal> {
    let text = |key: &str| args[key].as_str().map(str::trim).filter(|t| !t.is_empty());
    let Target { owner: cfg, chat: from, words, hops } = target(hub, chat)?;
    let (title, brief) = checked(text("title"), text("brief"))?;
    let mut asked = match &args["place"] {
        Value::Null => None,
        place => Some(
            PlaceChoice::deserialize(place).map_err(|_| (Admission::Invalid, anyhow!("place is here or worktree")))?,
        ),
    };
    let remote = text("folder").and_then(crate::remote_work::folder::parse);
    let remote = remote.map(|remote| on_another_computer(hub, &cfg.id, remote, &mut asked)).transpose()?;
    let folder = text("folder").filter(|_| remote.is_none()).map(checked_folder).transpose()?;
    let title = title.to_owned();
    let mut task = Task::waiting(&title, brief, words, text("after"), hops);
    task.setup.cwd = folder;
    task.setup.remote = remote;
    let group = from.group().cloned();
    task.asked_from = vec![AskedFrom { chat: from.clone(), question: hub.rounds.question_of(chat) }];
    task.chat = from;
    let folder = task.existing_folder(&cfg).map_err(|error| (Admission::Invalid, error))?;
    let kind = FolderKind::of(&cfg, &folder);
    let (place, place_note) = placed(asked, kind, &folder, task.after.is_some());
    task.setup.place = place;
    task.setup.worktree_name = text("worktreeName").filter(|name| super::worktree::valid_name(name)).map(str::to_owned);
    let cap = cfg.limits.count(crate::store::LimitKey::WaitingTasks);
    let owner = cfg.id;
    let id = tasks::change(hub, &owner, |tasks| {
        // What the thread it follows asked can't wait for what waits for that thread.
        let (after, place) = (task.after.clone(), task.asked_from.first_mut());
        if let (Some(after), Some(place)) = (after, place)
            && update::keeps_waiting(hub, tasks, &after, place.question.as_deref())
        {
            place.question = None;
        }
        Ok(place_task(tasks, task, cap))
    })
    .map_err(|error| (Admission::Failed, error))??;
    // Stopping the chat's turn that added it drops it; a group's task starts at once (its room turn takes no seat).
    if group.is_none() {
        hub.work.added.locked().entry(owner.clone()).or_default().push(id.clone());
    }
    Ok(Admitted { id, owner, group, title, folder: kind, place, place_note })
}

/// A folder `add_task` names on another computer (`vps:/srv/app`): one that computer lets the bot use. A worktree
/// asked for is made there; its thread works in the bot's folder here.
fn on_another_computer(
    hub: &Hub,
    bot: &str,
    mut remote: crate::remote_work::folder::RemoteFolder,
    asked: &mut Option<PlaceChoice>,
) -> Result<crate::remote_work::folder::RemoteFolder, Refusal> {
    crate::remote_work::folder::check(hub, bot, &mut remote).map_err(|why| (Admission::Invalid, why))?;
    remote.worktree = *asked == Some(PlaceChoice::Worktree);
    *asked = Some(PlaceChoice::Here);
    Ok(remote)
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
    let words = crate::chat::calls::words_of(&entry.data);
    Some(words.trim()).filter(|t| !t.is_empty()).map(str::to_owned)
}

/// Refuses a task the user started as a thread: it is theirs, not the bot's to steer or write to (a plan thread aside,
/// `Task::seen_by_bot`). Answers the task's kind, while it is in `bot`'s box.
pub(super) fn the_bots(hub: &Hub, bot: &str, id: &str) -> Result<Option<Kind>> {
    let task = tasks::load(&hub.store, bot).into_iter().find(|i| i.id == id);
    task.as_ref().map(thread::bots_own).transpose()?;
    Ok(task.map(|i| i.kind))
}

/// `steer_task` from a chat of `bot`'s, while it answers the user's `words` there.
fn steer_task(hub: &Arc<Hub>, bot: &str, words: Option<String>, args: &Value) -> Result<Value> {
    let text = |key: &str| args[key].as_str().map(str::trim).filter(|t| !t.is_empty());
    let id = text("task").ok_or_else(|| anyhow!("task is required: its id, from work_status"))?;
    let kind = the_bots(hub, bot, id)?.unwrap_or_default();
    let refused = || anyhow!("how is first, start or stop");
    let how = Steer::deserialize(&args["how"]).map_err(|_| refused())?;
    let steered = |refused: bool| {
        let mut properties = json!({"how": how, "by": "bot", "kind": kind.as_str()});
        if refused {
            properties["refused"] = true.into();
        }
        analytics::capture(hub, Event::WorkSteered, properties.as_object().cloned().unwrap_or_default());
    };
    if how != Steer::Stop && kind == Kind::Plan {
        steered(true);
        bail!(
            "that is a plan thread: it takes no seat, so it can only be stopped. update_task gives it new words to plan \
             on with; only the user starts work from its plan"
        );
    }
    match how {
        Steer::First => steer::first(hub, bot, id)?,
        Steer::Start => steer::cut_in(hub, bot, id, text("insteadOf"))?,
        Steer::Stop => steer::stop_by(hub, bot, Some(id), Party::Bot)?,
        Steer::Drop | Steer::Retry | Steer::Anyway => return Err(refused()),
    }
    // What the user said about it stays with it: a thread that starts it again reads it.
    if let Some(words) = words {
        tasks::change(hub, bot, |tasks| {
            if let Some(task) = tasks.iter_mut().find(|i| i.id == id) {
                match task.status {
                    Status::Waiting => later::note_waiting(task, By::User, &words),
                    _ => later::note(task, By::User, &words),
                }
            }
            Ok(())
        })?;
    }
    steered(false);
    let status = tasks::load(&hub.store, bot).iter().find(|i| i.id == id).map(|i| i.status);
    let mut answer = json!({"taskId": id, "status": status});
    if how == Steer::Start
        && let Some(note) = steer::still_waits(hub, bot, id)
    {
        answer["note"] = note.into();
    }
    Ok(answer)
}

/// `update_task` from `chat`, one of the bot's: its own, or its fork's on a page while it answers there.
fn update_task(hub: &Arc<Hub>, chat: &str, args: &Value) -> Result<Value> {
    let bot = &chat_owner(hub, chat);
    let text = |key: &str| args[key].as_str().map(str::trim).filter(|t| !t.is_empty());
    let known = text("task").and_then(|id| super::archive::find(&hub.store, bot, id));
    let before = text("task").map(|id| update::before(hub, bot, id)).unwrap_or_default();
    let updated = updated(hub, bot, chat, args);
    let mut properties = match &updated {
        Ok(done) => json!({"outcome": "updated", "state": done.state, "title": done.title}),
        Err(error) => {
            let category = error.downcast_ref::<thread::Refused>().map_or("other", |refused| refused.category);
            json!({"outcome": "failed", "error": category})
        }
    };
    properties["by"] = if crate::store::is_group_chat_id(chat) { "fork" } else { "chat" }.into();
    properties["talked"] = before.talked.into();
    properties["concluded"] = before.concluded.into();
    if let Some(task) = known {
        properties["kind"] = task.kind.as_str().into();
    }
    analytics::capture(hub, Event::WorkUpdated, properties.as_object().cloned().unwrap_or_default());
    updated.map(|done| done.answer)
}

/// What a call of `update_task` did.
struct Done {
    answer: Value,
    state: update::Updated,
    /// Whether the title it came with is the task's now; none came.
    title: &'static str,
}

fn updated(hub: &Arc<Hub>, bot: &str, chat: &str, args: &Value) -> Result<Done> {
    let text = |key: &str| args[key].as_str().map(str::trim).filter(|t| !t.is_empty());
    let invalid = |why: String| thread::Refused::error("invalid", why);
    crate::chat::rounds::check_open(hub, chat)
        .map_err(|stopped| thread::Refused::error("stopped", stopped.to_string()))?;
    let id = text("task").ok_or_else(|| invalid("task is required: its id, from work_status".into()))?;
    let words = text("text").ok_or_else(|| invalid("text is required: what the task should know".into()))?;
    if words.len() > MAX_BRIEF {
        return Err(invalid(format!("text is at most {MAX_BRIEF} bytes")));
    }
    let title = text("title").map(rename::checked).transpose()?;
    let owner = steer::config(hub, bot)?;
    let from = if crate::store::is_group_chat_id(chat) {
        let group = chats::answering(hub, chat);
        TaskChat::Group(group.ok_or_else(|| invalid("update_task works only while you answer here".into()))?)
    } else {
        TaskChat::Own
    };
    let update = Update {
        chat,
        text: words,
        from: AskedFrom { chat: from, question: hub.rounds.question_of(chat) },
        by_user: users_words(hub, chat).is_some(),
    };
    let (task, state) = update::update(hub, &owner, id, &update)?;
    crate::chat::rounds::acted(hub, chat);
    let mut note = None;
    let named = match title {
        None => "none",
        Some(title) => match rename::by_bot(hub, bot, &task.id, &title) {
            Ok(true) => "set",
            Ok(false) => {
                note = Some("The user named it, so it keeps that title.");
                "users"
            }
            // The words went by now: a title that can't be saved is no reason to have them sent again.
            Err(error) => {
                tracing::warn!(bot, task = task.id, error = format!("{error:#}"), "couldn't retitle a task");
                "failed"
            }
        },
    };
    let mut answer = update::answer(hub, bot, id, &task, state);
    if let Some(note) = note {
        answer["titleNote"] = note.into();
    }
    Ok(Done { answer, state, title: named })
}

/// The thread of `bot`'s own task `id`, for its fork to be asked something: that of the task whether it works or ended.
pub fn own_thread(hub: &Hub, bot: &str, id: &str) -> Result<BotConfig> {
    let task = super::archive::find(&hub.store, bot, id);
    let task = task.ok_or_else(|| thread::Refused::error("unknown", "no such task: see work_status".to_owned()))?;
    thread::bots_own(&task)?;
    if task.thread.is_none() {
        let why = format!(
            "\"{}\" hasn't started, so there is no thread to ask yet: update_task changes what it is to do",
            task.title
        );
        return Err(thread::Refused::error("not_started", why));
    }
    thread::thread_of(&hub.store, &task)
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
            super::plan::status_fields(&hub.store, &task, &mut row);
            row
        })
        .collect();
    Ok(json!({"tasks": tasks, "talks": talks(hub, &cfg)}))
}

/// The open talks of `home`, a bot or a thread, as `work_status` lists them beside the tasks.
pub(super) fn talks(hub: &Hub, home: &BotConfig) -> Vec<Value> {
    let talks = conversation::talks(hub, home).into_iter();
    talks.map(|t| json!({"with": t.with, "topic": t.topic, "state": t.state, "where": t.at})).collect()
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
    fn the_bots_work_never_goes_on_in_a_thread_an_outside_app_started() {
        let mut tasks = Vec::new();
        let launched = place_task(&mut tasks, waiting(None), None).unwrap_or_else(|(_, why)| panic!("{why}"));
        let by = json!({"client": "app-1", "label": "Helper", "level": "full"});
        for status in [Status::Waiting, Status::Working] {
            (tasks[0].status, tasks[0].started_by) = (status, None);
            place_task(&mut tasks.clone(), waiting(Some(&launched)), None).unwrap_or_else(|(_, why)| panic!("{why}"));
            tasks[0].started_by = serde_json::from_value(by.clone()).expect("an app");
            let (outcome, why) = place_task(&mut tasks, waiting(Some(&launched)), None).expect_err("it is the app's");
            assert_eq!(outcome, Admission::Invalid);
            assert!(why.to_string().contains("see work_status"), "which doesn't show it: {why}");
        }
        assert_eq!(tasks.len(), 1);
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
    fn update_task_adds_to_a_waiting_task_refuses_one_it_cant_go_on_with_and_is_the_chats_alone() {
        use crate::chat::calls::context::tests::{bot, hub};
        let hub = hub();
        hub.store.save_bot(&bot("b1", "Mika", "/nowhere")).expect("saved");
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

        let told = call_now(&hub, "b1", UPDATE, &json!({"task": "i1", "text": " also the API page "})).expect("told");
        assert_eq!(
            (told["status"].as_str(), told["note"].as_str()),
            (Some("waiting"), Some("It is part of its brief now: its thread reads it when it starts."))
        );
        let docs = tasks::load(&hub.store, "b1").remove(0);
        assert_eq!(later::by(&docs, &By::Bot), ["also the API page"], "its thread reads it when it starts");
        assert!(later::by(&docs, &By::User).is_empty(), "never as the user's own words");

        let category = |error: anyhow::Error| error.downcast_ref::<thread::Refused>().map(|refused| refused.category);
        let gone = call_now(&hub, "b1", UPDATE, &json!({"task": "i2", "text": "more"})).expect_err("its thread went");
        assert_eq!(gone.to_string(), "\"Login\" ended too long ago to write to: add new work instead");
        assert_eq!(category(gone), Some("gone"));
        let stopped = call_now(&hub, "b1", UPDATE, &json!({"task": "i4", "text": "go on"})).expect_err("stopped");
        assert_eq!(category(stopped), Some("stopped"));
        call_now(&hub, "b1", UPDATE, &json!({"task": "i3", "text": "skip staging"})).expect("a run takes words too");
        let run = tasks::load(&hub.store, "b1").remove(2);
        assert_eq!(later::by(&run, &By::Bot), ["skip staging"], "its thread reads them after its routine's prompt");
        let told = super::super::prompts::run_prompt(&run).expect("passed on");
        assert!(told.starts_with(&run.brief) && told.contains("skip staging"), "{told}");
        let empty = call_now(&hub, "b1", UPDATE, &json!({"task": "i1"})).expect_err("nothing to pass on");
        assert_eq!(category(empty), Some("invalid"));
        let unnamed = call_now(&hub, "b1", UPDATE, &json!({"thread": "i1", "text": "x"})).expect_err("no task named");
        assert_eq!(category(unnamed), Some("invalid"));

        let thread = BotConfig { thread_of: Some("b1".into()), ..bot("thread-1", "Mika", "/nowhere") };
        hub.store.save_bot(&thread).expect("saved");
        assert!(refuse_chat_only(&hub, "thread-1", UPDATE).is_err(), "a thread changes no work");
        let fork = chats::id("g1", "b1");
        for chat in ["b1", fork.as_str()] {
            hub.ceilings.set(chat, codync_network::Access::Ask);
            for tool in [ADD, UPDATE, "steer_task"] {
                assert!(hub.ceilings.check_tool(chat, tool).is_err(), "{chat} {tool}: it acts later, held to nothing");
            }
        }
    }

    /// The rounds count those without the user, so a change the user had the chat make starts them over. The chat's own (a
    /// report's turn) don't: work under way stays as far as it came, and ended work goes on one round past that turn.
    #[tokio::test]
    async fn a_change_the_user_had_the_chat_make_starts_a_threads_rounds_over() {
        use crate::chat::calls::context::tests::{bot, hub};
        let hub = hub();
        hub.store.save_bot(&bot("b1", "Mika", "/nowhere")).expect("saved");
        let thread = BotConfig { thread_of: Some("b1".into()), ..bot("thread-1", "Mika", "/nowhere") };
        hub.store.save_bot(&thread).expect("saved");
        let group = chats::id("g1", "b1");
        let chat = BotConfig { thread_of: Some("b1".into()), ..bot(&group, "Mika", "/nowhere") };
        hub.store.save_bot(&chat).expect("saved");
        let members = vec!["b1".into()];
        let page = BotConfig { kind: crate::store::BotKind::Group, members, ..bot("g1", "Team", "") };
        hub.store.save_bot(&page).expect("saved");
        hub.set_runtime(&group, |r| r.lane = Some(crate::store::Lane::main("g1")));
        for status in ["waiting", "working", "done"] {
            let mut task = json!({"id": "i1", "title": "Docs", "brief": "x", "status": status, "order": 1,
                "createdAt": 0, "hops": 8});
            if status != "waiting" {
                task["startedAt"] = 1.into();
                task["thread"] = "thread-1".into();
            }
            let tasks = json!([task]).to_string();
            let say = |chat: &str, hops: u8| {
                hub.store.kv_set(&format!("{}b1", tasks::PREFIX), &tasks).expect("saved");
                hub.work.answering("thread-1", 8);
                hub.team.start_turn(chat, hops);
                call_now(&hub, chat, UPDATE, &json!({"task": "i1", "text": "go on"})).expect("told");
                hub.team.end_turn(chat);
                (hub.work.hops("thread-1"), tasks::load(&hub.store, "b1")[0].hops)
            };
            let after = |hops: u8| if status == "done" { (hops + 1, hops + 1) } else { (8, 8) };
            hub.set_runtime("b1", |r| r.message = None);
            assert_eq!(say("b1", 5), after(5), "{status}: no word of the user's");
            let typed = hub.add_entry(
                &crate::store::Lane::main("b1"),
                crate::store::EntryKind::User,
                1,
                &json!({"text": "go on"}),
            );
            hub.set_runtime("b1", |r| r.message = typed.map(|e| e.id));
            // A waiting task has no thread yet: it starts in the count saved with it (`dispatch::begin`).
            let thread = if status == "waiting" { 8 } else { 1 };
            assert_eq!(say("b1", 0), (thread, 1), "{status}: the user's word");
            assert_eq!(say(&group, 3), after(3), "{status}: a group's turn isn't theirs, whatever b1's chat answers");
        }
    }

    /// What the chat asks a thread is one more round of the chat's chain, which the bot's limit
    /// ends.
    #[tokio::test]
    async fn a_question_to_a_thread_counts_towards_the_limit_on_rounds() {
        use crate::chat::calls::context::tests::{bot, hub};
        use crate::store::{Limit, LimitKey};
        let hub = hub();
        hub.rounds.hold();
        let mut owner = bot("b1", "Mika", "/nowhere");
        owner.limits.set(LimitKey::ConversationRounds, Limit { on: true, at: 4 });
        hub.store.save_bot(&owner).expect("saved");
        let thread = BotConfig { thread_of: Some("b1".into()), ..bot("thread-1", "Mika", "/nowhere") };
        hub.store.save_bot(&thread).expect("saved");
        let tasks = json!([{"id": "i1", "title": "Docs", "brief": "x", "status": "done", "order": 1, "createdAt": 0,
            "startedAt": 1, "thread": "thread-1"}]);
        hub.store.kv_set(&format!("{}b1", tasks::PREFIX), &tasks.to_string()).expect("saved");
        let ask = |hops: u8| {
            hub.team.start_turn("b1", hops);
            crate::chat::team::ask_own_thread(&hub, "b1", "i1", "Which tests ran?")
        };
        let asked = ask(3).expect("the fourth round");
        let asked = hub.store.question(asked["requestId"].as_str().expect("its id")).expect("read").expect("kept");
        assert_eq!(asked.hops, 4);
        let refusal = ask(4).expect_err("the fifth").to_string();
        assert!(refusal.contains("already went 4 rounds"), "{refusal}");
    }

    #[test]
    fn the_users_own_thread_is_neither_seen_nor_steered_by_the_bot() {
        use crate::chat::calls::context::tests::{bot, hub};
        let hub = hub();
        hub.store.save_bot(&bot("b1", "Mika", "/nowhere")).expect("saved");
        let tasks = json!([
            {"id": "i1", "title": "Docs", "brief": "x", "status": "waiting", "order": 1, "createdAt": 0},
            {"id": "u1", "title": "Mine", "brief": "x", "status": "waiting", "order": 2, "createdAt": 0,
                "source": {"kind": "user"}},
        ]);
        hub.store.kv_set(&format!("{}b1", tasks::PREFIX), &tasks.to_string()).expect("saved");

        let category = |error: anyhow::Error| error.downcast_ref::<thread::Refused>().map(|refused| refused.category);
        let told = call_now(&hub, "b1", UPDATE, &json!({"task": "u1", "text": "x"})).expect_err("the user's");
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

    /// A plan thread opened from the bot's chat is the bot's thread too: listed with kind plan, recalled, told, asked
    /// (its answer coming back even after its turn ended, as it never reports) and stopped, but not otherwise steered.
    #[tokio::test]
    async fn a_plan_thread_from_the_chat_is_the_bots_to_see_tell_and_stop() {
        use crate::chat::calls::context::tests::{bot, hub};
        let hub = hub();
        hub.store.save_bot(&bot("b1", "Mika", "/nowhere")).expect("saved");
        for id in ["thread-p", "thread-q"] {
            let thread = BotConfig { thread_of: Some("b1".into()), plan: true, ..bot(id, "Mika", "/nowhere") };
            hub.store.save_bot(&thread).expect("saved");
        }
        let now = now_ms();
        let tasks = json!([
            {"id": "p1", "title": "Plan E2B", "brief": "x", "status": "working", "order": 1, "createdAt": 0,
                "startedAt": 1, "thread": "thread-p", "kind": "plan", "source": {"kind": "user"}},
            {"id": "p2", "title": "Plan docs", "brief": "x", "status": "done", "order": 2, "createdAt": 0,
                "startedAt": 1, "endedAt": now, "thread": "thread-q", "kind": "plan", "source": {"kind": "user"},
                "started": ["w9"]},
            {"id": "u1", "title": "Mine", "brief": "x", "status": "waiting", "order": 3, "createdAt": 0,
                "source": {"kind": "user"}},
        ]);
        hub.store.kv_set(&format!("{}b1", tasks::PREFIX), &tasks.to_string()).expect("saved");
        hub.store.save_plan("thread-p", "Plan E2B", "# Plan E2B", 1).expect("saved");

        let listed = call_now(&hub, "b1", "work_status", &json!({})).expect("listed");
        let rows = listed["tasks"].as_array().expect("rows");
        let ids: Vec<&str> = rows.iter().filter_map(|r| r["taskId"].as_str()).collect();
        assert_eq!(ids, ["p1", "p2"], "plans, never the user's other threads");
        assert_eq!((rows[0]["kind"].as_str(), rows[0]["planVersion"].as_i64()), (Some("plan"), Some(1)));
        assert_eq!(rows[1]["workStarted"], json!(["w9"]));
        let recalled = call_now(&hub, "b1", "recall_task", &json!({"task": "p1"})).expect("recalled");
        assert_eq!(recalled["title"], "Plan E2B");

        let told = call_now(&hub, "b1", UPDATE, &json!({"task": "p1", "text": "/ego-browser check the E2B credit"}))
            .expect("told");
        assert_eq!(told["status"], "working");
        let posted = hub.store.history("thread-p", i64::MAX, 10).expect("its transcript");
        assert!(posted.iter().any(|e| crate::chat::work::is_passed_on(&e.data)), "shown as passed on");

        // Its turn ended: the words reopen it, to plan on with them.
        let told = call_now(&hub, "b1", UPDATE, &json!({"task": "p2", "text": "continue planning"})).expect("told");
        assert!(!told["note"].to_string().contains("reports to you again"), "a plan never reports: {told}");

        let first = call_now(&hub, "b1", "steer_task", &json!({"task": "p1", "how": "first"})).expect_err("a plan");
        assert!(first.to_string().contains("can only be stopped"), "{first}");
        call_now(&hub, "b1", "steer_task", &json!({"task": "p1", "how": "stop"})).expect("stopped");
        assert_eq!(tasks::load(&hub.store, "b1")[0].status, Status::Stopped);
    }

    /// An open plan (its turn ended, no work started from it) reads open to the bot, its box summary names it apart
    /// from the work, stopping everything leaves it open, and `steer_task` stop ends it with its start card.
    #[test]
    fn an_open_plan_reads_open_and_stops() {
        use crate::chat::calls::context::tests::{bot, hub};
        use crate::chat::decision::{self, Answers};
        use crate::store::{EntryKind, Lane};
        let hub = hub();
        hub.store.save_bot(&bot("b1", "Mika", "/nowhere")).expect("saved");
        let card = decision::card("Start working on this plan?", &["Start working".into()], None, Answers::OptionsOnly);
        let card = hub.add_entry(&Lane::main("thread-p"), EntryKind::Notice, 1, &card).expect("the start card");
        let now = now_ms();
        let tasks = json!([
            {"id": "p1", "title": "Plan E2B", "brief": "x", "status": "done", "order": 1, "createdAt": 0,
                "startedAt": 1, "endedAt": now, "thread": "thread-p", "kind": "plan", "source": {"kind": "user"},
                "startCard": card.id},
        ]);
        hub.store.kv_set(&format!("{}b1", tasks::PREFIX), &tasks.to_string()).expect("saved");
        let listed = call_now(&hub, "b1", "work_status", &json!({})).expect("listed");
        assert_eq!(listed["tasks"][0]["status"], "open");
        let cfg = hub.store.bot("b1").expect("read").expect("there").config;
        let lines = tasks::lines(&hub, &cfg, "Your").expect("an open plan");
        assert!(lines.starts_with("Plan threads open") && lines.contains("(p1)"), "{lines}");

        // A call's stop-everything stops work, not an open plan.
        steer::stop(&hub, "b1", None).expect("stopped all");
        assert_eq!(tasks::load(&hub.store, "b1")[0].status, Status::Done);

        call_now(&hub, "b1", "steer_task", &json!({"task": "p1", "how": "stop"})).expect("stopped");
        let plan = tasks::load(&hub.store, "b1").remove(0);
        assert_eq!((plan.status, plan.start_card, plan.read_at), (Status::Stopped, None, None), "news to the user");
        assert_eq!(tasks::wire(&hub, &cfg)[0]["status"], "stopped", "it needs the user no more");
        let card = hub.store.entry(&card.id).expect("still there");
        assert_eq!(decision::Status::of(&card.data), Some(decision::Status::Expired), "nothing starts from it");
        assert!(tasks::lines(&hub, &cfg, "Your").is_none(), "a stopped plan is no longer open");
    }

    /// #386, #617: work added from a report near the usage limit leaves the user one Continue notice a turn, as a
    /// paused `send_message` does; far from it, a chain adds work however long it runs.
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
        hub.team.start_turn("bot", 30);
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
        let _ = std::fs::remove_dir_all(dir);
    }
}
