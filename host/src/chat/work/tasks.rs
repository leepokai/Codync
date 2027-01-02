//! A bot's box: its tasks (kv `work.<bot>`, one JSON list), how they read on the wire and to the bot itself.

use super::dispatch::{self, Standing, Wait};
use super::later::Later;
use super::worktree::{Left, Place, PlaceChoice, Worktree};
use super::{Failure, Report, phase};
use crate::LockExt;
use crate::chat::rounds;
use crate::chat::team::conversation;
use crate::hub::{BotStatus, Hub};
use crate::store::rounds::records::Work;
use crate::store::{BotConfig, Store, now_ms};
use anyhow::{Result, anyhow, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::Write as _;

/// An ended task shows on the wire and in `work_status` this long.
const RECENT_MS: i64 = 24 * 60 * 60 * 1000;
/// Ended tasks the wire carries at most.
const RECENT_MOST: usize = 20;
/// How much of a task's result the wire carries.
const WIRE_RESULT: usize = 280;

/// Where a task is: the only words for work, on the wire, in every client and in the bot's tools.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "camelCase")]
pub enum Status {
    /// In the box; no thread works on it.
    Waiting,
    Working,
    /// Its thread waits on an approval. Never saved: a working task reads so while its thread's card is open.
    NeedsYou,
    Done,
    Failed,
    Stopped,
}

impl Status {
    /// A thread has it: working, or waiting on the user's approval.
    pub fn live(self) -> bool {
        matches!(self, Self::Working | Self::NeedsYou)
    }

    pub fn ended(self) -> bool {
        matches!(self, Self::Done | Self::Failed | Self::Stopped)
    }

    /// As its capsule says it: one set aside starts again.
    pub(super) const fn as_work(self) -> Work {
        match self {
            Self::Waiting | Self::Working | Self::NeedsYou => Work::Waiting,
            Self::Done => Work::Done,
            Self::Failed => Work::Failed,
            Self::Stopped => Work::Stopped,
        }
    }
}

/// Where a task came from (`work[].source`, absent for the bot's own).
#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug, Default)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Source {
    /// The bot added it (`add_task`).
    #[default]
    Bot,
    /// The user started it themselves, as a thread with the bot (`startThread`): what it comes to is read in that
    /// thread, and never becomes a turn in the chat.
    User,
    /// A run of one of the bot's routines: `id` is the routine.
    Routine { id: String, run: String },
}

/// What a task is (`work[].kind`, absent for work): work, as every task before plan threads, or a plan thread
/// (`chat::plan`), which reads and plans and never changes anything.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    #[default]
    Work,
    Plan,
}

impl Kind {
    #[expect(clippy::trivially_copy_pass_by_ref, reason = "serde's skip_serializing_if passes a reference")]
    pub fn is_work(&self) -> bool {
        *self == Self::Work
    }

    /// `work_added` and `work_finished`'s `kind`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Work => "work",
            Self::Plan => "plan",
        }
    }
}

/// The plan a working task was started from (`work[].fromPlan`): the plan task and the version its brief is.
#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug)]
pub struct FromPlan {
    pub task: String,
    pub version: i64,
}

/// A group chat a task was started from (`work[].group`): a member's `add_task` in its chat there.
#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug)]
pub struct FromGroup {
    pub id: String,
    pub name: String,
}

/// What a finished (`Status::Done`) task held before it was reopened: restored if the reopened round fails to start
/// (`work::end`), cleared as soon as the agent takes the prompt (`work::round_started`).
#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug)]
#[serde(rename_all = "camelCase")]
pub struct PriorDone {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_at: Option<i64>,
}

/// A reopened finished task couldn't start its new round, so it stayed done with its earlier result: transient, never
/// saved to the box, used to tell whoever sent the words and record `work_resume_failed`.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ResumeFailed {
    pub detail: String,
    pub reason: &'static str,
}

/// The chat of the bot's a task was started from: its report goes back there (`work::deliver`). Apart from
/// [`Source`], which says whose work it is (and so who may steer it): the bot's chats share one box.
#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub enum TaskChat {
    /// The bot's own chat with the user.
    #[default]
    Own,
    /// The bot's chat in a group (`chat::group::chats`): the group hears it start (`chat::group::work`) and the bot
    /// tells it how it went (`chat::rounds::report`).
    Group(FromGroup),
}

impl TaskChat {
    pub const fn group(&self) -> Option<&FromGroup> {
        match self {
            Self::Group(group) => Some(group),
            Self::Own => None,
        }
    }

    pub(super) fn is_own(&self) -> bool {
        *self == Self::Own
    }
}

/// Who started a task (`work[].origin`): only a thread the user started notifies.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "camelCase")]
pub enum Origin {
    User,
    Bot,
}

impl Source {
    pub fn is_bot(&self) -> bool {
        *self == Self::Bot
    }

    /// A thread the user started: theirs, so the bot doesn't see or steer it.
    pub fn is_user(&self) -> bool {
        *self == Self::User
    }

    /// It takes one of the bot's seats under `maxThreads` while it works: everything but a thread the user started.
    pub fn seated(&self) -> bool {
        !self.is_user()
    }

    /// The bot's own work, whoever added it (the bot, or the user as a thread): the user may steer it, try it again
    /// and write to it, where a routine's run or another bot's request has an owner elsewhere.
    pub fn own(&self) -> bool {
        matches!(self, Self::Bot | Self::User)
    }

    /// Who started it (`work[].origin`): the user, for a thread they started (with a bot or without), else the
    /// bot, for its own `add_task`, a routine's run and another bot's request. Only the user's notify.
    pub fn origin(&self) -> Origin {
        if self.is_user() { Origin::User } else { Origin::Bot }
    }

    pub fn is_routine(&self) -> bool {
        matches!(self, Self::Routine { .. })
    }

    /// `work_added` and `work_finished`'s `source`.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Bot => "bot",
            Self::User => "user",
            Self::Routine { .. } => "routine",
        }
    }

    /// `work[].source`: `{kind, id?}`; none for the bot's own (a thread the user started is one to every client), so a
    /// client that doesn't know sources shows the row.
    fn wire(&self) -> Option<Value> {
        match self {
            Self::Bot | Self::User => None,
            Self::Routine { id, .. } => Some(json!({"kind": self.kind(), "id": id})),
        }
    }
}

/// What a thread the user starts changes from its bot's setup, for its own task (`startThread`'s `setup`): the
/// agent (a thread without a bot names it) and its login, the folder it works in, its model and how it is approved.
/// What it leaves out is the bot's.
#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Setup {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub backend: Option<String>,
    /// The agent's login profile; `""` its default login. None: the bot's (another agent's default login).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub login_profile: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<Model>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub approval: Option<Approval>,
    /// Fast mode of its own, picked in its thread's model panel (`setThreadOptions`); none: its bot's threads'.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fast_mode: Option<bool>,
    /// When its thread's conversation is summarized, picked in its model panel; none: its bot's threads'.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub compaction: Option<codync_mem::compaction::Threshold>,
    /// A thread opened beside a workflow to build it by talking (`BotConfig::workflow`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub workflow: Option<String>,
    /// Where its thread works, its folder or a worktree, when the task names it (`add_task`'s and `startThread`'s
    /// `place`); none: the bot's worktree mode decides (`worktree::wanted`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub place: Option<PlaceChoice>,
    /// Optional project branch proposed by the dispatching agent. Checked by the creating host.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub worktree_name: Option<String>,
    /// A folder on another computer it works in with the remote tools (`crate::remote_work::folder`); its thread
    /// still runs here, in `cwd` or the bot's folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote: Option<crate::remote_work::folder::RemoteFolder>,
}

/// A model with its own settings (`BotConfig::model`, `model_options`): they go together, as in a bot's setup.
#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug)]
pub struct Model {
    /// None: the agent's default.
    pub id: Option<String>,
    #[serde(default)]
    pub options: BTreeMap<String, String>,
}

/// The longest model id or setting the host takes from a client.
pub(super) const MAX_MODEL_TEXT: usize = 200;

impl Model {
    /// Whether a client's model is one to take: its id and settings are short words.
    pub(super) fn check(&self) -> Result<()> {
        let long = |text: &str| text.len() > MAX_MODEL_TEXT;
        ensure!(
            !self.id.as_deref().is_some_and(long)
                && !self.options.iter().any(|(k, v)| k.is_empty() || long(k) || long(v)),
            "a model's id and settings are short words"
        );
        Ok(())
    }
}

/// How its requests are approved: the agent's mode (`BotConfig::mode`).
#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug)]
pub struct Approval {
    /// None: the agent's default mode.
    pub mode: Option<String>,
}

impl Setup {
    pub fn is_bots(&self) -> bool {
        *self == Self::default()
    }

    /// `cfg` with what this changes. An agent or login of its own heads the thread's chain, with `cfg`'s chain behind
    /// it (`fallback::chain`).
    pub fn over(&self, cfg: &BotConfig) -> BotConfig {
        let chain = cfg;
        let mut cfg = cfg.clone();
        // Another agent runs on its own login and model, without the bot's command or Fast mode.
        let other = self.backend.as_ref().filter(|b| **b != cfg.backend);
        if let Some(backend) = other {
            backend.clone_into(&mut cfg.backend);
            cfg.login_profile = None;
            cfg.fast_mode = false;
            cfg.model = None;
            cfg.model_options.clear();
        }
        if let Some(profile) = &self.login_profile {
            cfg.login_profile = Some(profile.clone()).filter(|p| !p.is_empty());
        }
        // Its command is the one its step on the chain runs, if any (a fallback on a command of the user's).
        if other.is_some() {
            cfg.command =
                crate::agent::fallback::chain::step_command(chain, &cfg.backend, cfg.login_profile.as_deref());
        }
        if self.pinned() {
            crate::agent::fallback::chain::follow(&mut cfg, chain);
        }
        if let Some(cwd) = &self.cwd {
            cfg.cwd.clone_from(cwd);
        }
        if let Some(model) = &self.model {
            cfg.model.clone_from(&model.id);
            cfg.model_options.clone_from(&model.options);
        }
        if let Some(approval) = &self.approval {
            cfg.mode.clone_from(&approval.mode);
        }
        if let Some(fast) = self.fast_mode {
            cfg.fast_mode = fast;
        }
        if let Some(compaction) = self.compaction {
            cfg.compaction = compaction;
        }
        if self.workflow.is_some() {
            cfg.workflow.clone_from(&self.workflow);
        }
        cfg
    }

    /// Whether its thread runs on an agent, login or model of its own (picked when it started, or in it since), which
    /// heads its chain rather than its bot's own: "Follow the bot" (`follow`) clears it.
    pub fn pinned(&self) -> bool {
        self.backend.is_some() || self.login_profile.is_some() || self.model.is_some()
    }

    /// The thread follows its bot again: its bot's agent, login and model head its chain.
    pub fn unpin(&mut self) {
        (self.backend, self.login_profile, self.model) = (None, None, None);
    }
}

/// What a thread keeps of its own rather than following its bot's threads: approvals, Fast mode and compaction, each
/// from the first of its tasks whose setup has it (the user started it with them, or picked them in its model panel
/// since, `setThreadOptions`, which gives them to every task of the thread).
#[derive(Default, Debug, PartialEq, Eq)]
pub(super) struct Own {
    pub approval: Option<Approval>,
    pub fast_mode: Option<bool>,
    pub compaction: Option<codync_mem::compaction::Threshold>,
}

impl Setup {
    /// Whether it keeps approvals, Fast mode or compaction of its own ([`Own`]).
    pub fn has_own(&self) -> bool {
        self.approval.is_some() || self.fast_mode.is_some() || self.compaction.is_some()
    }

    /// Keeps `own` as its own approvals, Fast mode and compaction, in place of what it kept.
    pub(super) fn keep_own(&mut self, own: Own) {
        (self.approval, self.fast_mode, self.compaction) = (own.approval, own.fast_mode, own.compaction);
    }
}

/// What thread `thread` keeps of its own ([`Own`]).
pub(super) fn own_of(tasks: &[Task], thread: &str) -> Own {
    let ours = || tasks.iter().filter(|t| t.thread.as_deref() == Some(thread));
    Own {
        approval: ours().find_map(|t| t.setup.approval.clone()),
        fast_mode: ours().find_map(|t| t.setup.fast_mode),
        compaction: ours().find_map(|t| t.setup.compaction),
    }
}

/// How `thread`, one of bot `cfg`'s, is approved now: as its own approvals say ([`own_of`]), else as its bot's threads
/// are (`fallback::threads`: Thread settings' mode, else the bot's, on the agent the thread runs on). Every thread
/// follows them, set before it started or since (`work::bot_changed`).
pub(super) fn approval_of(cfg: &BotConfig, tasks: &[Task], thread: &BotConfig) -> Approval {
    own_of(tasks, &thread.id).approval.unwrap_or_else(|| Approval { mode: crate::agent::fallback::threads(cfg).mode })
}

/// The threads of `tasks` that keep settings of their own ([`Own`]).
pub(super) fn own_approvals<'a>(tasks: impl IntoIterator<Item = &'a Task>) -> HashSet<String> {
    tasks.into_iter().filter(|t| t.setup.has_own()).filter_map(|t| t.thread.clone()).collect()
}

/// Whether `task`'s thread keeps settings of its own (`own`: [`own_approvals`]); a task waiting for its thread, its
/// own setup's.
pub(super) fn keeps_own(task: &Task, own: &HashSet<String>) -> bool {
    task.thread.as_ref().map_or(task.setup.has_own(), |thread| own.contains(thread))
}

/// Who expects this round's result. A direct follow-up changes neither the task's owner nor its seat.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) enum ReplyTo {
    #[default]
    Source,
    Thread,
}

/// One piece of work in a bot's box.
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub(super) struct Task {
    pub id: String,
    /// Work, or a plan thread.
    #[serde(default, skip_serializing_if = "Kind::is_work")]
    pub kind: Kind,
    pub title: String,
    /// Who named it: a name the user gave stays, whatever the bot or its thread call it (`rename`).
    #[serde(default, skip_serializing_if = "Party::is_bot")]
    pub title_by: Party,
    /// What its thread is told: the bot's brief, a routine run's prompt (written when it starts) or the request.
    pub brief: String,
    #[serde(default, skip_serializing_if = "Source::is_bot")]
    pub source: Source,
    /// What its task runs with in place of its bot's setup.
    #[serde(default, skip_serializing_if = "Setup::is_bots")]
    pub setup: Setup,
    /// The user's own words that led to it, word for word.
    #[serde(default)]
    pub words: Option<String>,
    /// What was said about it since, oldest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub later: Vec<Later>,
    pub status: Status,
    /// Its place among the waiting, lowest first.
    pub order: i64,
    /// A task it follows, in that task's session.
    #[serde(default)]
    pub after: Option<String>,
    /// The thread bot that has or had it.
    // `task`: reads a box stored before this release.
    #[serde(default, alias = "task")]
    pub thread: Option<String>,
    /// It gave way to another task once, and starts again in a new session.
    #[serde(default)]
    pub cut_in: bool,
    /// The user started it now (Start anyway): near the usage limit it doesn't wait for one thread at a time.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub past_limit: bool,
    /// It waited near the usage limit already (`usage_guard` `held` counts it once).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub usage_held: bool,
    /// It goes on after a break: a host restart sent it back to waiting once, or a message in its thread reopened it.
    /// The next restart fails it.
    #[serde(default)]
    pub restarted: bool,
    /// While it waits in its thread, and until that is given what it goes on with: it only waits for a place, which it
    /// gave up as it waited for an answer. It goes on where it was: nothing of it ended, so it isn't `restarted` ([`super::dispatch::back_in_line`]).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub paused: bool,
    /// The host asked its thread for its report and waits for it ([`phase::Phase::Settling`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settling: Option<phase::Settling>,
    /// What its thread said last in this round while work it left ran on (`Outcome::Waiting`): the
    /// report starts with it when the one that follows only points back to it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub progress: Option<String>,
    #[serde(default)]
    pub hops: u8,
    pub created_at: i64,
    #[serde(default)]
    pub started_at: Option<i64>,
    #[serde(default)]
    pub ended_at: Option<i64>,
    /// What its thread reported, or why it didn't finish.
    #[serde(default)]
    pub result: Option<String>,
    /// Its report, until it has reached where it goes (its bot's turn for it has ended; a routine's result is in
    /// the chat; the asking bot has its reply): a host restart before that sends it again.
    #[serde(default)]
    pub report: Option<Report>,
    /// Those from before it that haven't either, oldest first: its thread went on before its bot had read them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub earlier: Vec<Report>,
    #[serde(default)]
    pub reply_to: ReplyTo,
    /// What kept it from finishing, with its report.
    #[serde(default)]
    pub failure: Option<Failure>,
    /// The host couldn't give it to its thread: `work_finished` says `dispatch` where `failure` says `Start`. Only on
    /// the task as it ends, never saved.
    #[serde(skip)]
    pub undispatched: bool,
    /// When a `Status::Done` task is reopened, its prior result and end time until the new round's prompt starts
    /// (`work::round_started`): if the reopened round fails to start, the task stays done with these.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prior_done: Option<PriorDone>,
    /// Set only on the snapshot of a finished task whose reopened round failed to start and therefore stayed done.
    #[serde(skip)]
    pub resume_failed: Option<ResumeFailed>,
    /// Its thread's session began on it (or on the task it follows, in the same session).
    #[serde(default)]
    pub began: bool,
    /// Where its new thread works: in a git worktree of its own when another thread of the bot worked in the
    /// repository as it began, or when it has one from before.
    #[serde(default)]
    pub place: Place,
    /// The worktree its thread works or worked in (`worktree`).
    #[serde(default)]
    pub worktree: Option<Worktree>,
    /// What the user wrote to its thread since its last report, word for word (`thread`): its next report ends
    /// with it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub told: Vec<String>,
    /// What it reported before the user wrote to it again: a new session that picks the work up is told.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub said: Option<String>,
    /// The files the user started it with (`startThread`), as uploaded to its bot (`{id, name, size}`): its thread
    /// gets a copy of each as it starts.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<Value>,
    /// The outside app that started it over MCP (`external`), for a thread of the user's: its turns run at the level
    /// the app was given, and its words are the app's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_by: Option<super::external::StartedBy>,
    /// What that app sent into it since its last end, each answered with what it ends with ([`change`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub asked: Vec<super::external::Asked>,
    /// The pull request its thread is tied to, as last looked up (`pull`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pull: Option<super::pull::Pull>,
    /// When the user last looked at its thread (`markRead`), for a thread they started: how it ended is news only
    /// until then ([`super::seen`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub read_at: Option<i64>,
    /// The plan it was started from, for work a plan thread started (`chat::plan::start`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_plan: Option<FromPlan>,
    /// For a plan: the working tasks started from it, oldest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub started: Vec<String>,
    /// For a plan opened from the chat: the chat's last messages it opened with, which every new session of its
    /// thread is told again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<String>,
    /// For a plan thread on a throwaway copy (`plan::copy`, an agent nothing else holds read only): the user's folder
    /// it copies, which its rows show and its work starts in. Its own folder (`setup.cwd`) is the copy.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copy_of: Option<String>,
    /// For a plan: its open start card (`propose_start_work`), until it is answered or ends.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_card: Option<String>,
    /// The chat it was started from, where its report goes.
    #[serde(default, skip_serializing_if = "TaskChat::is_own")]
    pub chat: TaskChat,
    /// The places this round of it was asked for in, the one that began it first: each is brought its report
    /// (`work::deliver`), and a question among them waits for it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub asked_from: Vec<AskedFrom>,
    /// Who stopped it, while it is stopped: what the user stopped, only they start again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stopped_by: Option<Party>,
}

/// Where a round of work was asked for: the bot's chat its report goes back to, and the question (`store::rounds`) the
/// turn that asked was answering there.
#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct AskedFrom {
    #[serde(default, skip_serializing_if = "TaskChat::is_own")]
    pub chat: TaskChat,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub question: Option<String>,
}

/// Who did something to a task.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub enum Party {
    User,
    /// Its bot, or one of the bot's forks or threads.
    #[default]
    Bot,
    /// The outside app that started it.
    App,
}

impl Party {
    #[expect(clippy::trivially_copy_pass_by_ref, reason = "serde's skip_serializing_if passes a reference")]
    pub fn is_bot(&self) -> bool {
        *self == Self::Bot
    }
}

/// Where a task's thread works, as `work_added` says it (`folder`), never the path: the bot's own folder, one of
/// its projects, or another folder; for a thread without a bot, its own folder or another.
#[derive(Serialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "camelCase")]
pub(super) enum FolderKind {
    Home,
    Project,
    Own,
    Other,
}

impl FolderKind {
    /// What `folder` is to bot `cfg`.
    pub(super) fn of(cfg: &BotConfig, folder: &str) -> Self {
        if cfg.plain {
            return if super::plain::is_own_folder(folder) { Self::Own } else { Self::Other };
        }
        if cfg.projects.iter().any(|p| p == folder) {
            Self::Project
        } else if folder == cfg.cwd {
            Self::Home
        } else {
            Self::Other
        }
    }
}

impl Task {
    /// Whether the bot's chat sees and steers it (`work_status`, `recall_task`, `update_task`, `steer_task`): every
    /// task but a thread the user started, which is theirs. A plan thread is the user's too (`Source::User`: no seat,
    /// it notifies them), but it opens from the bot's chat (`/plan`, `open_plan`), so it is that chat's thread as well.
    pub(super) fn seen_by_bot(&self) -> bool {
        !self.source.is_user() || self.kind == Kind::Plan
    }

    /// The folder its new thread works in (`cfg`: its bot): the one it names, else for the bot's own work and the
    /// user's the bot's default project, else the bot's own folder (a routine's run and another bot's request work
    /// where the bot lives).
    pub(super) fn folder(&self, cfg: &BotConfig) -> String {
        let project = self.source.own().then(|| crate::agent::workspace::default_project(cfg)).flatten();
        self.setup.cwd.as_deref().or(project).unwrap_or(&cfg.cwd).to_owned()
    }

    /// [`Self::folder`], refused once it is gone (a project unmounted or renamed since it was added): its thread
    /// couldn't start there.
    pub(super) fn existing_folder(&self, cfg: &BotConfig) -> Result<String> {
        let folder = self.folder(cfg);
        ensure!(std::path::Path::new(&folder).is_dir(), "project folder does not exist: {folder}");
        Ok(folder)
    }

    /// Whether its thread works in a git worktree of its own (one to come, or one it has), not in its folder.
    pub(super) fn in_worktree(&self) -> bool {
        self.place == Place::Worktree || self.worktree.as_ref().is_some_and(|w| w.left == Left::InUse)
    }

    /// A new task, waiting; its place is its box's to give.
    pub(super) fn waiting(title: &str, brief: &str, words: Option<String>, after: Option<&str>, hops: u8) -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            kind: Kind::Work,
            title: title.to_owned(),
            title_by: Party::Bot,
            brief: brief.to_owned(),
            source: Source::Bot,
            setup: Setup::default(),
            words,
            later: Vec::new(),
            status: Status::Waiting,
            order: 0,
            after: after.map(str::to_owned),
            thread: None,
            cut_in: false,
            past_limit: false,
            usage_held: false,
            restarted: false,
            paused: false,
            settling: None,
            progress: None,
            hops,
            created_at: now_ms(),
            started_at: None,
            ended_at: None,
            result: None,
            report: None,
            earlier: Vec::new(),
            reply_to: ReplyTo::Source,
            failure: None,
            undispatched: false,
            prior_done: None,
            resume_failed: None,
            began: false,
            place: Place::Folder,
            worktree: None,
            told: Vec::new(),
            said: None,
            files: Vec::new(),
            started_by: None,
            pull: None,
            read_at: None,
            from_plan: None,
            started: Vec::new(),
            context: None,
            copy_of: None,
            start_card: None,
            chat: TaskChat::Own,
            asked_from: Vec::new(),
            stopped_by: None,
            asked: Vec::new(),
        }
    }

    /// The places this round of it was asked for in: at least the chat it was handed out in.
    pub(super) fn places(&self) -> Vec<AskedFrom> {
        if self.asked_from.is_empty() {
            return vec![AskedFrom { chat: self.chat.clone(), question: None }];
        }
        self.asked_from.clone()
    }

    /// It is asked for from `place` too, in the round that goes on. A chat is one place whatever it is called now, and is
    /// brought its report once for each question it is for, or once when it is for none.
    pub(super) fn asked_too(&mut self, place: AskedFrom) {
        let mut places = self.places();
        let there = |p: &AskedFrom| p.chat.group().map(|g| &g.id) == place.chat.group().map(|g| &g.id);
        let covered = places.iter().any(|p| there(p) && (place.question.is_none() || p.question == place.question));
        if !covered {
            match places.iter_mut().find(|p| there(p) && p.question.is_none()) {
                Some(open) => open.question = place.question,
                None => places.push(place),
            }
        }
        self.asked_from = places;
    }

    /// Whether this round of it is for question `id`.
    pub(super) fn is_for(&self, id: &str) -> bool {
        self.asked_from.iter().any(|place| place.question.as_deref() == Some(id))
    }

    /// A round of it ended with `report` (None: it was stopped), which goes to each of its [`Self::places`]. What it
    /// reported before that is still to be read stays beside it.
    pub(super) fn came_to(&mut self, report: Option<Report>) {
        self.earlier.extend(self.report.take());
        let Some(report) = report else { return };
        let mut reports = self.places().into_iter().map(|from| Report { from, ..report.clone() });
        self.report = reports.next();
        self.earlier.extend(reports);
    }

    /// The reports its last round ended with, one for each place that asked.
    pub(super) fn last_reports(&self) -> Vec<Report> {
        let Some(last) = &self.report else { return Vec::new() };
        std::iter::once(last).chain(self.earlier.iter().filter(|report| report.at == last.at)).cloned().collect()
    }

    /// Whether it waits to be taken up again in the thread that has it.
    pub(super) fn waits_in_thread(&self) -> bool {
        self.status == Status::Waiting && self.thread.is_some()
    }

    /// Whether it is on its thread's hands, at work or waiting for a place to go on in.
    pub(super) fn under_way(&self) -> bool {
        self.status == Status::Working || self.waits_in_thread() && self.paused
    }

    /// Its reports that haven't reached where they go yet, oldest first.
    pub(super) fn unread(&self) -> impl Iterator<Item = &Report> {
        self.earlier.iter().chain(&self.report)
    }

    /// Who stopped it, while it is stopped: the user, too, of one stopped before that was kept.
    pub(super) fn stopper(&self) -> Party {
        self.stopped_by.unwrap_or(Party::User)
    }

    /// A new round of its work begins (it waits again, or reopens): what the host asked of the last one and what that
    /// one said along the way are over.
    pub(super) fn new_round(&mut self) {
        self.settling = None;
        self.progress = None;
        self.paused = false;
    }

    /// One that ended waits again at `order`, to be done from the start in a new thread.
    pub(super) fn start_over(&mut self, order: i64) {
        self.set_aside(order);
        self.ended_at = None;
        self.result = None;
        self.came_to(None);
        self.earlier.retain(|report| report.outcome.is_ok());
        self.failure = None;
        self.cut_in = false;
        self.restarted = false;
    }

    /// Back to waiting at the front of `tasks`, to start again in a new thread. That one works for its source, whoever
    /// the last round in the old one answered.
    pub(super) fn set_aside(&mut self, front: i64) {
        self.status = Status::Waiting;
        self.order = front;
        self.thread = None;
        self.reply_to = ReplyTo::Source;
        self.stopped_by = None;
        super::later::start_again(self);
        self.started_at = None;
        self.began = false;
        self.new_round();
        self.past_limit = false;
        self.usage_held = false;
    }
}

pub(super) const PREFIX: &str = "work.";

pub(super) fn key(bot: &str) -> String {
    format!("{PREFIX}{bot}")
}

/// Every bot with a box.
pub(super) fn bots(store: &Store) -> Vec<String> {
    store.kv_prefix(PREFIX).iter().filter_map(|key| key.strip_prefix(PREFIX)).map(str::to_owned).collect()
}

/// The thread bot of `bot`'s task `task`, once it has one.
pub fn thread_of_task(store: &Store, bot: &str, task: &str) -> Option<String> {
    load(store, bot).into_iter().find(|t| t.id == task).and_then(|t| t.thread)
}

/// The title of `bot`'s task `task`, for a line that names it.
pub fn task_title(store: &Store, bot: &str, task: &str) -> Option<String> {
    load(store, bot).into_iter().find(|t| t.id == task).map(|t| t.title)
}

/// Rewrites the approvals `bot`'s threads were started with (`Setup::approval`): `rewrite` gets each task's thread as its
/// agent runs it and that approval's mode, and says whether it changed it. Whether any did; a box without one is left
/// unwritten.
pub fn rewrite_approvals(
    hub: &Hub,
    bot: &BotConfig,
    mut rewrite: impl FnMut(&BotConfig, &mut Option<String>) -> bool,
) -> Result<bool> {
    if load(&hub.store, &bot.id).iter().all(|task| task.setup.approval.is_none()) {
        return Ok(false);
    }
    let chain = crate::agent::fallback::threads(bot);
    change(hub, &bot.id, |tasks| {
        let mut changed = false;
        for task in tasks.iter_mut() {
            let on = task.setup.over(&chain);
            if let Some(approval) = task.setup.approval.as_mut() {
                changed |= rewrite(&on, &mut approval.mode);
            }
        }
        Ok(changed)
    })
}

pub(super) fn load(store: &Store, bot: &str) -> Vec<Task> {
    store.kv_get(&key(bot)).map(|json| decode(&json)).unwrap_or_default()
}

/// One task at a time: one this host can't read (a source it no longer has) goes, not the whole box with it.
fn decode(json: &str) -> Vec<Task> {
    let all: Vec<Value> = serde_json::from_str(json)
        .inspect_err(|error| tracing::warn!(error = format!("{error:#}"), "couldn't read a bot's box"))
        .unwrap_or_default();
    let mut unread = Vec::new();
    let tasks = all
        .into_iter()
        .filter_map(|task| serde_json::from_value(task).map_err(|error| unread.push(error)).ok())
        .collect();
    // One line for the box, whatever it holds: a line per task, on each read while the host starts, once filled the
    // log (#1117).
    if let Some(error) = unread.first() {
        tracing::warn!(count = unread.len(), error = format!("{error:#}"), "couldn't read some of a bot's tasks");
    }
    tasks
}

/// Changes `bot`'s box. One change at a time, so two can't write over each other.
// ponytail: one lock for every bot's box; a lock per bot if boxes ever change often enough to wait on each other.
pub(super) fn change<T>(hub: &Hub, bot: &str, change: impl FnOnce(&mut Vec<Task>) -> Result<T>) -> Result<T> {
    let (out, over) = {
        let _g = hub.work.boxes.locked();
        changed(hub, bot, change)?
    };
    // Off the box's lock: a full mailbox drops a letter for one of these, whose sender hears so and takes the lock.
    answer_apps(hub, &over);
    Ok(out)
}

/// [`change`] for a caller that holds the box's lock, and ends no thread an app started.
pub(super) fn change_held<T>(hub: &Hub, bot: &str, change: impl FnOnce(&mut Vec<Task>) -> Result<T>) -> Result<T> {
    let (out, over) = changed(hub, bot, change)?;
    answer_apps(hub, &over);
    Ok(out)
}

/// The threads an app started that a change ended, each with the messages the app still waited on.
type Over = Vec<(Task, Vec<super::external::Asked>)>;

fn answer_apps(hub: &Hub, over: &Over) {
    for (task, asked) in over {
        super::outcome::app_answered(hub, task, asked);
    }
}

/// [`change`] under the box's lock, which the caller holds: what it gives, and whom to answer once the lock is free.
fn changed<T>(hub: &Hub, bot: &str, change: impl FnOnce(&mut Vec<Task>) -> Result<T>) -> Result<(T, Over)> {
    let mut tasks = load(&hub.store, bot);
    let before: HashMap<String, Status> = tasks.iter().map(|t| (t.id.clone(), t.status)).collect();
    let out = change(&mut tasks)?;
    let (mut moved, mut over) = (Vec::new(), Over::new());
    for task in tasks.iter_mut().filter(|t| before.get(&t.id).is_some_and(|was| *was != t.status)) {
        if task.status.ended() && task.started_by.is_some() {
            let asked = std::mem::take(&mut task.asked);
            over.push((task.clone(), asked));
        }
        moved.push((task.id.clone(), task.title.clone(), task.status.as_work()));
    }
    let box_now = serde_json::to_string(&tasks)?;
    hub.change_rounds(|c| {
        c.keep(&[(key(bot), box_now)], &[], &[])?;
        for (task, title, work) in &moved {
            c.show_work(task, title, *work)?;
        }
        Ok(())
    })?;
    for (task, _) in &over {
        super::outcome::app_ended(hub, bot, task);
    }
    Ok((out, over))
}

/// A deleted bot's box goes with it. Answers its tasks as they were: taken under the box's lock, so what ends one now
/// and this never both tell of it.
pub(super) fn forget(hub: &Hub, bot: &str) -> Vec<Task> {
    let _g = hub.work.boxes.locked();
    let tasks = load(&hub.store, bot);
    if let Err(error) = hub.store.kv_delete(&key(bot)) {
        tracing::warn!(bot, error = format!("{error:#}"), "couldn't drop a bot's work");
    }
    tasks
}

/// How long an ended task can still be recalled.
pub(super) const PAST_MS: i64 = 30 * 24 * 60 * 60 * 1000;
/// Tasks out of the box (`archive`) `recall_task` reads at most, the newest.
pub(super) const PAST_MOST: usize = 200;

/// Whether a task that ended `at` can still be recalled `now`.
pub(super) fn within_past(at: i64, now: i64) -> bool {
    now - at <= PAST_MS
}

/// An order before every waiting task's.
pub(super) fn front(tasks: &[Task]) -> i64 {
    tasks.iter().filter(|i| i.status == Status::Waiting).map(|i| i.order).min().unwrap_or(0) - 1
}

/// An order after every task's.
pub(super) fn last(tasks: &[Task]) -> i64 {
    tasks.iter().map(|i| i.order).max().unwrap_or(0) + 1
}

/// Why more of a bot's work than its `maxThreads` takes seats (`work_over_ceiling`'s `cause`).
#[derive(Clone, Copy, Debug)]
pub(super) enum OverCeiling {
    /// The user wrote to a thread that had ended: it works again at once.
    Reopened,
    /// The dispatcher started work past the ceiling: a bug.
    Dispatch,
}

impl OverCeiling {
    fn as_str(self) -> &'static str {
        match self {
            Self::Reopened => "reopened",
            Self::Dispatch => "dispatch",
        }
    }
}

/// How many more than `most` work in `in_seats` seats, if more do (never with no ceiling).
pub(super) fn over_ceiling(in_seats: usize, most: Option<u8>) -> Option<usize> {
    in_seats.checked_sub(usize::from(most?)).filter(|over| *over > 0)
}

/// Counts `work_over_ceiling`: `over` more of a bot's work than its `maxThreads` takes seats, for `cause`.
pub(super) fn note_over_ceiling(hub: &Hub, over: usize, cause: OverCeiling) {
    let properties = json!({"cause": cause.as_str(), "over": over});
    crate::analytics::capture(
        hub,
        crate::analytics::Event::WorkOverCeiling,
        properties.as_object().cloned().unwrap_or_default(),
    );
}

/// The task `id`.
pub(super) fn find<'a>(tasks: &'a mut [Task], id: &str) -> Result<&'a mut Task> {
    tasks.iter_mut().find(|i| i.id == id).ok_or_else(|| anyhow!("no such task"))
}

/// The task `thread` works on.
pub(super) fn of_thread<'a>(tasks: &'a [Task], thread: &str) -> Option<&'a Task> {
    tasks.iter().find(|i| i.status == Status::Working && i.thread.as_deref() == Some(thread))
}

/// A conversation keeps its participants after work ends. Never use this for routing work.
pub(super) fn display_task<'a>(tasks: &'a [Task], thread: &str) -> Option<&'a Task> {
    of_thread(tasks, thread).or_else(|| {
        tasks.iter().filter(|t| t.thread.as_deref() == Some(thread)).max_by_key(|t| (t.ended_at, t.created_at))
    })
}

/// The task `thread` works on, to change.
pub(super) fn of_thread_mut<'a>(tasks: &'a mut [Task], thread: &str) -> Option<&'a mut Task> {
    tasks.iter_mut().find(|i| i.status == Status::Working && i.thread.as_deref() == Some(thread))
}

/// A task as its bot's clients and tools see it now: its status with its thread's card, and what its thread does.
pub(super) struct Shown {
    pub task: Task,
    pub status: Status,
    pub activity: String,
    /// Since when it does that: its turn's start, else when the background work `activity` names began.
    pub active_since: Option<i64>,
    pub wait: Option<Wait>,
    /// What its thread's agent runs in the background, which the task waits on.
    pub background: Vec<crate::hub::BackgroundTask>,
    /// Its notification dot, when the user started it ([`super::seen::dot`]).
    pub dot: Option<crate::hub::Dot>,
    /// What its thread does, and so whose move it is, while it works ([`phase::of`]).
    pub phase: Option<phase::Phase>,
}

/// `cfg`'s tasks worth showing: the working ones (oldest first), the waiting in dispatch order, then the ones ended
/// in the last day, newest first.
pub(super) fn shown(hub: &Hub, cfg: &BotConfig) -> Vec<Shown> {
    let tasks = load(&hub.store, &cfg.id);
    let mut waits: HashMap<String, Wait> = HashMap::new();
    if tasks.iter().any(|i| i.status == Status::Waiting) {
        waits.extend(dispatch::standings_now(hub, cfg, &tasks).into_iter().map(|(id, standing)| {
            let wait = match standing {
                Standing::Wait(wait) => wait,
                // About to start, or to be taken.
                Standing::Join(_) => Wait::After,
                Standing::Start | Standing::Again => Wait::Next,
            };
            (id, wait)
        }));
    }
    let now = now_ms();
    let (mut live, mut ended): (Vec<Task>, Vec<Task>) =
        tasks.into_iter().partition(|i| !i.status.ended() || super::plan::is_open(i));
    live.sort_by_key(|i| {
        (i.status == Status::Waiting, if i.status == Status::Waiting { i.order } else { 0 }, i.started_at)
    });
    ended.sort_by_key(|i| std::cmp::Reverse(i.ended_at));
    let since = super::seen::since(&hub.store);
    let mut recent = 0;
    // The recent ones, and past them a thread of the user's whose end they haven't seen, so its dot stays until they
    // look; once they have, for a day more, so every client gets the row without its dot before it moves to the older
    // threads (which keep a row as they last had it).
    ended.retain(|i| {
        let shown = recent < RECENT_MOST && i.ended_at.is_some_and(|at| now - at < RECENT_MS);
        recent += usize::from(shown);
        let just_seen = i.source.is_user() && i.read_at.is_some_and(|at| now - at < RECENT_MS);
        shown || just_seen || super::seen::dot(&hub.store, since, i, i.status).is_some()
    });
    let works = live.iter().any(|i| i.status == Status::Working);
    let waiting = if works { rounds::waiting(hub) } else { HashMap::new() };
    live.into_iter()
        .chain(ended)
        .map(|task| {
            let rt =
                task.thread.as_deref().filter(|_| task.status == Status::Working).map(|thread| hub.runtime(thread));
            let status = if asks_user(hub, &task) { Status::NeedsYou } else { task.status };
            // Every agent of its chain rests: it waits to go out again when the first recovers.
            let resend = task.thread.as_deref().filter(|_| !status.ended());
            let resend = resend.and_then(|t| crate::agent::fallback::resend::pending(&hub.store, t));
            let wait = resend.map(|at| Wait::LimitReset { at }).or_else(|| waits.remove(&task.id));
            // A thread that reads as needing the user when nothing of its waits on them any more (`thread_asks_user`)
            // doesn't show what it asked either.
            let stale = rt.as_ref().is_some_and(|rt| rt.status == BotStatus::NeedsYou) && status != Status::NeedsYou;
            let (activity, active_since, background) = rt.map(now_doing).unwrap_or_default();
            let activity = if stale { String::new() } else { activity };
            let dot = super::seen::dot(&hub.store, since, &task, status);
            let phase = phase::among(hub, &task, &waiting);
            Shown { task, status, activity, active_since, wait, background, dot, phase }
        })
        .collect()
}

/// What a working task's thread does (`rt`: its runtime): its turn's activity, else between turns what its agent runs
/// in the background, which then is the task's work; since when; and that work.
fn now_doing(rt: crate::hub::Runtime) -> (String, Option<i64>, Vec<crate::hub::BackgroundTask>) {
    let first = rt.background.first();
    let between = || first.map(|t| t.activity.clone().unwrap_or_else(|| t.name.clone()));
    let activity = Some(rt.activity.clone()).filter(|a| !a.is_empty()).or_else(between).unwrap_or_default();
    let since = rt.started_at.or_else(|| first.map(|t| t.started_at));
    (activity, since, rt.background)
}

/// What the bot sees of its box: [`shown`] without the threads the user started, which are theirs
/// ([`Task::seen_by_bot`]).
pub(super) fn seen_by_bot(hub: &Hub, cfg: &BotConfig) -> Vec<Shown> {
    shown(hub, cfg).into_iter().filter(|s| s.task.seen_by_bot()).collect()
}

/// Where `task`'s thread works, of its row's folder `cwd`: not a worktree that went (removed, or its folder gone).
fn folder_of<'a>(task: &Task, cwd: Option<&'a String>) -> Option<&'a String> {
    cwd.filter(|cwd| !task.worktree.as_ref().is_some_and(|w| w.leaves(cwd)))
}

/// The bot's `work` on the wire.
pub fn wire(hub: &Hub, cfg: &BotConfig) -> Value {
    let shown = shown(hub, cfg);
    // Each thread: where it works (a worktree's folder, or the bot's as it was when the thread began) and on what agent.
    let threads: HashMap<String, BotConfig> = if shown.is_empty() {
        HashMap::new()
    } else {
        super::of(&hub.store, &cfg.id).into_iter().map(|thread| (thread.id.clone(), thread)).collect()
    };
    // The agent whose limit tasks wait on, for "Waiting: Claude Code usage near limit".
    let guarded = shown.iter().any(|s| s.wait == Some(Wait::Usage)).then(|| guarded_name(hub, cfg));
    // As `approval_of` reads it: from the whole box, a thread's first task ended long ago included.
    let own = if shown.is_empty() { HashSet::new() } else { own_approvals(&load(&hub.store, &cfg.id)) };
    let waiting = if shown.is_empty() {
        Vec::new()
    } else {
        hub.store.waiting_cards(&cfg.id).unwrap_or_else(|error| {
            tracing::warn!(error = format!("{error:#}"), "couldn't read a bot's waiting cards");
            Vec::new()
        })
    };
    let mut keys = Vec::new();
    let mut rows: Vec<Value> = shown
        .into_iter()
        .map(|Shown { task, status, activity, active_since, wait, background, dot, phase }| {
            let task_id = task.id.clone();
            let own_approval = keeps_own(&task, &own);
            // It takes one of the bot's seats, waiting on the user too, but not while it only waits for an answer.
            let waits = |thread: &str| dispatch::only_waits(hub, thread, None);
            let seat = task.source.seated() && status.live() && !task.thread.as_deref().is_some_and(waits);
            let thread = task.thread.as_ref().and_then(|thread| threads.get(thread));
            let context = task.thread.as_deref().and_then(|thread| super::context_use::wire(&hub.store, thread));
            let planned;
            let on = if let Some(thread) = thread {
                runs(hub, thread)
            } else {
                // A task waiting for its thread already knows the agent and model that thread will start on.
                planned = task.setup.over(&crate::agent::fallback::threads(cfg));
                let plan = super::plan_ring::Key::of(&hub.store, &planned);
                let mode = crate::agent::bot::configured_mode(&hub.store, &planned);
                Runs {
                    agent: planned.backend.clone(),
                    on: Cow::Borrowed(&planned),
                    plan,
                    fallback: None,
                    mode,
                    mode_waits: Value::Null,
                }
            };
            keys.push((task_id.clone(), on.plan.clone()));
            let near_limit = wait == Some(Wait::Usage);
            let plan = super::plan::row_fields(&hub.store, &task, status);
            let card = (status == Status::NeedsYou)
                .then(|| super::task_card::of(&waiting, &task_id, task.thread.as_deref()))
                .flatten();
            let mut row = row(&task, status, &activity, wait, seat, thread.map(|t| &t.cwd), Some(on.agent.clone()));
            if let Some(fields) = row.as_object_mut() {
                fields.extend(plan);
            }
            // Its working line's clock: `startedAt` counts every turn of the task and the time between them (#1592).
            if let Some(since) = active_since {
                row["activeSince"] = since.into();
            }
            if let Some(agent) = guarded.as_ref().filter(|_| near_limit) {
                row["wait"]["agent"] = agent.as_str().into();
            }
            if let Some(dot) = dot {
                row["dot"] = json!(dot);
            }
            on.put(&mut row, own_approval);
            if let Some(card) = card {
                row["card"] = json!(card);
            }
            if let Some(phase) = phase {
                phase.put(&mut row);
            }
            if !background.is_empty() {
                row["background"] = json!(background);
            }
            // How full its conversation is, as its agent last said: none from an agent that doesn't.
            if let Some(context) = context {
                row["context"] = context;
            }
            row
        })
        .collect();
    // How much of its plan the account each runs on has used: its header's ring. Which plan each row reads is noted for
    // `plan_ring`; what went out is noted only when this `work` is broadcast (`Hub::emit_bot`).
    for (row, ring) in rows.iter_mut().zip(super::plan_ring::read(hub, &cfg.id, keys)) {
        if let Some(ring) = ring {
            row["plan"] = json!(ring);
        }
    }
    Value::Array(rows)
}

/// What a thread runs on, as its work row shows it.
pub(super) struct Runs<'a> {
    /// The agent it runs on now, else the one it ran on last (a backend id): the fallback it is on or ended on, else
    /// its own.
    pub agent: String,
    /// The thread as the agent it runs on runs it, whose model and login its row shows and `setThreadModel` switches:
    /// on a fallback, that step's (`fallback::effective`).
    pub on: Cow<'a, BotConfig>,
    /// The login and model whose plan its header ring reads ([`super::plan_ring`]).
    pub plan: super::plan_ring::Key,
    /// While it runs on a fallback step: that step and the head it fell back from (`fallback` on its row).
    pub fallback: Option<Value>,
    /// The permission mode it works in on the agent it runs on ([`crate::agent::bot::running_mode`]); none: that agent's default.
    pub mode: Option<String>,
    /// Another mode was picked since and waits for its next turn ([`crate::agent::bot::mode_waits`]), else null.
    pub mode_waits: Value,
}

impl Runs<'_> {
    /// Puts on a work `row` what its model panel shows and changes (`setThreadModel`): the model it runs with its
    /// settings and the login of its agent (left out for the default one), a fallback's while it is on one; and the mode
    /// it works in, shown read only (`own`: the approvals the user started it with, else its bot's, `approval_of`).
    pub fn put(&self, row: &mut Value, own: bool) {
        row["model"] = json!({"id": self.on.model, "options": self.on.model_options});
        // None: the agent's default.
        row["permissions"] = json!({"mode": self.mode});
        if own {
            row["permissions"]["own"] = true.into();
        }
        // The running turn works in `mode`; the one picked since waits for the next.
        if !self.mode_waits.is_null() {
            row["permissions"]["waits"] = self.mode_waits.clone();
        }
        // The rest of its model panel's footer, as it works now.
        row["fastMode"] = self.on.fast_mode.into();
        row["compaction"] = json!(self.on.compaction);
        if let Some(profile) = &self.on.login_profile {
            row["loginProfile"] = profile.clone().into();
        }
        if let Some(fallback) = &self.fallback {
            row["fallback"] = fallback.clone();
        }
    }
}

/// What `thread` runs on ([`Runs`]), from the fallback step it is on or ended on.
pub(super) fn runs<'a>(hub: &Hub, thread: &'a BotConfig) -> Runs<'a> {
    let store = &hub.store;
    let step = crate::agent::bot::kept_step(store, thread);
    let on =
        if step == 0 { Cow::Borrowed(thread) } else { Cow::Owned(crate::agent::fallback::effective(thread, step)) };
    let fallback = (step > 0).then(|| on_fallback(store, thread, &on, step));
    let mode = crate::agent::bot::running_mode(hub, &on);
    let mode_waits = crate::agent::bot::mode_waits(hub, &on);
    Runs { agent: on.backend.clone(), plan: super::plan_ring::Key::of(store, &on), on, fallback, mode, mode_waits }
}

/// Thread `thread` on fallback step `step` (`on`), as its row says it: the step, the head it fell back from, how long
/// that rests, and whether it is back (`headBack`: its next turn goes back to it).
fn on_fallback(store: &Store, thread: &BotConfig, on: &BotConfig, step: usize) -> Value {
    let head_rest = crate::agent::fallback::head_rest(store, thread, now_ms());
    json!({
        "step": step,
        "agent": on.backend,
        "loginProfile": on.login_profile,
        "model": on.model,
        "head": {"agent": thread.backend, "loginProfile": thread.login_profile, "model": thread.model},
        "headRest": head_rest.map(|r| json!({"until": r.until, "reason": r.reason})),
        "headBack": head_rest.is_none(),
    })
}

/// One of a bot's `work` rows: `task` as it reads now, `cwd` the folder of its thread bot and `runs_on` the agent
/// its thread runs on (or will), when known.
pub(super) fn row(
    task: &Task,
    status: Status,
    activity: &str,
    wait: Option<Wait>,
    seat: bool,
    cwd: Option<&String>,
    runs_on: Option<String>,
) -> Value {
    let folder = folder_of(task, cwd);
    let writable = cwd.is_some();
    let mut row = json!({
        "id": task.id, "title": task.title, "status": status, "activity": activity, "thread": task.thread,
        "wait": wait, "cutIn": task.cut_in, "createdAt": task.created_at, "startedAt": task.started_at,
        "endedAt": task.ended_at,
        "result": task.result.as_deref().map(|r| codync_agent::acp::truncate(r, WIRE_RESULT)),
        // The user may write to its thread, any task's (a routine's run too) whose thread is still there (parked too);
        // with files too, which a host from before them doesn't say.
        "talk": writable,
        "talkFiles": writable,
        "seat": seat,
        "origin": task.source.origin(),
    });
    // The user named it: nobody else's title takes that name's place.
    if task.title_by == Party::User {
        row["titleBy"] = json!(Party::User);
    }
    // A folder on another computer it works in with the remote tools (`remote_work::folder`).
    if let Some(remote) = &task.setup.remote {
        row["remote"] = json!(remote);
    }
    if let Some(folder) = folder {
        row["folder"] = folder.clone().into();
        // The folder Codync made for a thread without a bot: clients name it "Own folder" and list such threads together.
        if super::plain::is_own_folder(folder) {
            row["ownFolder"] = true.into();
        }
    }
    if let Some(runs_on) = runs_on {
        row["runsOn"] = runs_on.into();
    }
    if let Some(source) = task.source.wire() {
        row["source"] = source;
    }
    if let Some(worktree) = task.worktree.as_ref().and_then(Worktree::wire) {
        row["worktree"] = worktree;
    }
    // The outside app that started it (`external`): every client names it on the thread.
    if let Some(by) = &task.started_by {
        row["startedBy"] = json!(by);
    }
    // Who stopped it, which says who may start it again.
    if task.status == Status::Stopped {
        row["stoppedBy"] = json!(task.stopper());
    }
    // How often something was said about it since: its details (`taskWords`) are read again when that changes.
    let later = super::later::count(task);
    if later > 0 {
        row["later"] = later.into();
    }
    // The group chat it was started from: every client names it on the thread.
    if let Some(group) = task.chat.group() {
        row["group"] = json!(group);
    }
    if let Some(pull) = &task.pull {
        row["pr"] = json!(pull);
    }
    // It runs on an agent, login or model the user picked for it, which heads its chain: "Follow the bot" clears it.
    if task.setup.pinned() {
        row["pinned"] = true.into();
    }
    // The agent a thread the user started runs on, where it isn't its bot's (always without a bot).
    if let Some(agent) = &task.setup.backend {
        row["agent"] = agent.clone().into();
    }
    row
}

/// The box in a few lines: counts and the ceiling, then the live and waiting titles with their ids. None when
/// nothing is live or waiting. `whose`: `Your` for the bot's own turns, `Its` for who asks about the bot (a call).
pub fn lines(hub: &Hub, cfg: &BotConfig, whose: &str) -> Option<String> {
    let (plans, work): (Vec<Shown>, Vec<Shown>) =
        seen_by_bot(hub, cfg).into_iter().partition(|s| s.task.kind == Kind::Plan);
    let live: Vec<&Shown> = work.iter().filter(|s| !s.status.ended()).collect();
    let near_limit = live.iter().filter(|s| s.wait == Some(Wait::Usage)).count();
    let live: Vec<_> = live.iter().map(|s| (s.status, s.task.title.as_str(), s.task.id.as_str())).collect();
    let mut text = summary(&live, cfg.max_threads, cfg.slow_near_limit, whose);
    if near_limit > 0
        && let Some(text) = text.as_mut()
    {
        let _ = write!(text, "\n{}", near_limit_line(near_limit, &guarded_name(hub, cfg), cfg));
    }
    let plans = super::plan::summary_line(&plans);
    match (text, plans) {
        (Some(text), Some(plans)) => Some(format!("{text}\n{plans}")),
        (text, plans) => text.or(plans),
    }
}

/// What goes on for `cfg` (a bot, or a thread, which has no box) away from its own chat, in one list: its box
/// ([`lines`]) and its open talks, but for the one on page `here`. None when there is nothing.
pub fn going_on(hub: &Hub, cfg: &BotConfig, whose: &str, here: Option<&str>) -> Option<String> {
    let work = if cfg.is_thread() { None } else { lines(hub, cfg, whose) };
    let mut talks = conversation::talks(hub, cfg);
    talks.retain(|talk| here != Some(talk.page.as_str()));
    if talks.is_empty() {
        return work;
    }
    let mut text = work.map(|work| format!("{work}\n")).unwrap_or_default();
    let _ = write!(text, "{whose} open talks with others:");
    for talk in &talks {
        let topic = talk.topic.as_ref().map(|topic| format!(", \"{topic}\"")).unwrap_or_default();
        let at = talk.at.as_ref().map(|at| format!(" ({at})")).unwrap_or_default();
        let _ = write!(text, "\n- {}: {}{topic}{at}", talk.state, talk.with);
    }
    Some(text)
}

/// The name of the agent whose usage limit holds `cfg`'s work back.
fn guarded_name(hub: &Hub, cfg: &BotConfig) -> String {
    crate::agent::fallback::name(&dispatch::guarded_agent(hub, cfg))
}

/// Why `count` tasks wait near `agent`'s usage limit, for the bot to pass on: the user can't tell otherwise.
fn near_limit_line(count: usize, agent: &str, cfg: &BotConfig) -> String {
    format!("{count} of them wait because {agent} is near its usage limit: {}", dispatch::usage_guard_note(cfg))
}

/// The tasks still to come whose report comes to the bot's own chat (its `add_task`'s: not a routine's run, another
/// bot's request or a thread the user started), as `(id, title)`.
pub fn reporting(store: &Store, bot: &str) -> Vec<(String, String)> {
    let mine = load(store, bot).into_iter().filter(|t| t.source.is_bot() && !t.status.ended());
    mine.map(|t| (t.id, t.title)).collect()
}

/// What one of a bot's tasks does now, for who follows the bot from outside its chat (a call's voice).
pub struct Doing {
    pub task: String,
    pub title: String,
    /// Its thread's activity line; empty when it says none.
    pub activity: String,
}

/// What each of `cfg`'s tasks at work does now, oldest first. One that waits on the user isn't at work.
pub fn doing(hub: &Hub, cfg: &BotConfig) -> Vec<Doing> {
    let mut tasks = load(&hub.store, &cfg.id);
    tasks.sort_by_key(|i| i.started_at);
    let at_work = tasks.into_iter().filter(|i| i.status == Status::Working).filter_map(|task| {
        let rt = hub.runtime(task.thread.as_deref()?);
        (rt.status == BotStatus::Working).then_some(Doing { task: task.id, title: task.title, activity: rt.activity })
    });
    at_work.collect()
}

/// Whether `task` needs the user: it works and its thread waits on them (a card, a sign-in, a limit's reset), or it is
/// a plan whose start card waits, or one at rest whose question's card does. The card alone says so there: a plan's
/// actor stops with its turn (`dispatch`), and what its runtime said goes with it.
pub(super) fn asks_user(hub: &Hub, task: &Task) -> bool {
    super::plan::awaits_start(&hub.store, task)
        || task.thread.as_deref().is_some_and(|thread| match task.status {
            Status::Working => thread_asks_user(hub, thread),
            Status::Done => task.kind == Kind::Plan && thread_card_waits(hub, thread),
            _ => false,
        })
}

/// Whether thread `thread` waits on the user: its runtime says so while a card of its still waits
/// (`Store::thread_card_waits`), or a usage limit's reset holds it (which shows as needing the user too,
/// `phase::decide`). A card that went without its thread hearing (a rewind of its bot's chat took it) leaves no
/// Needs you behind (#847).
pub(super) fn thread_asks_user(hub: &Hub, thread: &str) -> bool {
    hub.runtime(thread).status == BotStatus::NeedsYou
        && (crate::agent::fallback::resend::waits(&hub.store, thread) || thread_card_waits(hub, thread))
}

/// Whether a card of thread `thread` waits on the user; one that can't be read counts as waiting.
fn thread_card_waits(hub: &Hub, thread: &str) -> bool {
    hub.store.thread_card_waits(thread).unwrap_or_else(|error| {
        tracing::warn!(thread, error = format!("{error:#}"), "couldn't read a thread's waiting cards");
        true
    })
}

/// How `cfg` stands to what shows it outside its chat (a Live Activity, an ongoing notification), given its
/// chat's own runtime: it needs the user while a card of its waits on them or one of its tasks does, and works while its box holds anything
/// that isn't over: a task working or waiting, or one whose report its chat hasn't taken yet. Otherwise the
/// chat's own status. With it, when that work began.
pub fn outside(hub: &Hub, cfg: &BotConfig, chat: &crate::hub::Runtime) -> (BotStatus, Option<i64>) {
    let tasks = load(&hub.store, &cfg.id);
    let open: Vec<&Task> =
        tasks.iter().filter(|i| !i.status.ended() || (i.source.is_bot() && i.unread().next().is_some())).collect();
    // No message counts as unread past every rev: only the cards that wait.
    let waits = hub.store.badge(&cfg.id, i64::MAX).waiting > 0;
    let status = if waits || chat.status == BotStatus::NeedsYou || tasks.iter().any(|i| asks_user(hub, i)) {
        BotStatus::NeedsYou
    } else if open.is_empty() {
        chat.status
    } else {
        BotStatus::Working
    };
    let began = open.iter().map(|i| i.started_at.unwrap_or(i.created_at)).min();
    (status, chat.started_at.or(began))
}

/// Whether thread `thread` (of bot `bot`) works on a task now.
pub fn thread_works(store: &Store, bot: &str, thread: &str) -> bool {
    of_thread(&load(store, bot), thread).is_some()
}

/// Whether any of bot `bot`'s threads works on a task now.
pub fn threads_working(store: &Store, bot: &str) -> bool {
    load(store, bot).iter().any(|task| task.status == Status::Working)
}

/// How the last task thread `thread` (of bot `bot`) worked on ended, for analytics: `done`, `stopped`, or `failed`
/// with what kept it from finishing (`failed_restart`). None while it still works on one, or never did.
pub fn thread_ended_by(store: &Store, bot: &str, thread: &str) -> Option<String> {
    let tasks = load(store, bot);
    let last = tasks.iter().filter(|t| t.thread.as_deref() == Some(thread)).max_by_key(|t| t.ended_at.unwrap_or(0))?;
    match (last.status, last.failure) {
        (Status::Done, _) => Some("done".into()),
        (Status::Stopped, _) => Some("stopped".into()),
        (Status::Failed, Some(failure)) => Some(format!("failed_{}", serde_json::to_value(failure).ok()?.as_str()?)),
        (Status::Failed, None) => Some("failed".into()),
        (Status::Waiting | Status::Working | Status::NeedsYou, _) => None,
    }
}

/// The thread bots that work on a task now, on the whole computer.
pub fn working_threads(store: &Store) -> Vec<BotConfig> {
    let threads = store.thread_bots().unwrap_or_default().into_iter().map(|row| row.config);
    threads
        .filter(|thread| thread.thread_of.as_deref().is_some_and(|bot| thread_works(store, bot, &thread.id)))
        .collect()
}

/// The setups the user's waiting threads will run with (`Setup::over` their bot's) where they name a login, each named
/// by its bot (a thread without one by its title): a login profile they run on must still be there when they start.
pub fn waiting_threads(store: &Store) -> Vec<BotConfig> {
    let bots = store.bots().unwrap_or_default().into_iter().filter(|row| !row.deleted);
    bots.flat_map(|row| {
        let cfg = row.config;
        let waiting = load(store, &cfg.id).into_iter();
        let named = waiting.filter(|t| t.status == Status::Waiting && t.setup.login_profile.is_some());
        let name = |t: &Task| if cfg.plain { t.title.clone() } else { cfg.name.clone() };
        named
            .map(|t| BotConfig { name: name(&t), ..t.setup.over(&crate::agent::fallback::threads(&cfg)) })
            .collect::<Vec<_>>()
    })
    .collect()
}

/// Puts a task that `thread` works on in `bot`'s box.
#[cfg(test)]
pub fn put_working_for_test(store: &Store, bot: &str, thread: &str) {
    let task = json!({"id": "i1", "title": "Work", "brief": "x", "status": "working", "order": 1, "createdAt": 0,
        "thread": thread});
    store.kv_set(&key(bot), &json!([task]).to_string()).expect("saved");
}

/// `slow`: the bot runs one thread at a time near the usage limit (its Slow down near usage limit switch).
fn summary(live: &[(Status, &str, &str)], most: Option<u8>, slow: bool, whose: &str) -> Option<String> {
    if live.is_empty() {
        return None;
    }
    let count = |wanted: fn(Status) -> bool| live.iter().filter(|(status, ..)| wanted(*status)).count();
    let working = count(|s| s != Status::Waiting);
    let ceiling = most.map_or_else(
        || {
            let near = if slow { " (one at a time near the usage limit)" } else { "" };
            format!("no limit on how many run at once{near}")
        },
        |most| format!("at most {most} run at once, the rest wait their turn"),
    );
    let mut text = format!(
        "{whose} work in the background: {working} working, {} waiting; {ceiling}.",
        count(|s| s == Status::Waiting)
    );
    // Nothing new starts past the ceiling, but the user may take up a thread that ended (with a message, or by completing
    // its card), or lower the ceiling.
    if let Some(most) = most
        && let Some(over) = over_ceiling(working, Some(most))
    {
        let _ = write!(
            text,
            " {over} more than that work now (the user wrote to a thread that had ended, completed a card there, or \
             lowered the ceiling); nothing new starts until fewer than {most} work."
        );
    }
    for (status, title, id) in live {
        let word = match status {
            Status::Waiting => "waiting",
            // An approval, a choice or a sign-in: its card in the chat says which.
            Status::NeedsYou => "needs the user (its card in the chat)",
            _ => "working",
        };
        let _ = write!(text, "\n- {word}: \"{title}\" ({id})");
    }
    Some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_task_that_starts_again_in_a_new_thread_reports_to_its_chat() {
        let mut task = Task::waiting("Docs", "x", None, None, 0);
        // The user wrote to its ended thread, and that round answered them there.
        (task.thread, task.reply_to) = (Some("thread-1".into()), ReplyTo::Thread);
        task.set_aside(0);
        assert_eq!((task.thread, task.reply_to), (None, ReplyTo::Source));
    }

    #[test]
    fn only_the_bots_own_tasks_still_to_come_report_to_its_chat() {
        let hub = crate::chat::calls::context::tests::hub();
        let tasks = json!([
            {"id": "a", "title": "Mine", "brief": "x", "status": "working", "order": 1, "createdAt": 1},
            {"id": "b", "title": "Reported", "brief": "x", "status": "done", "order": 2, "createdAt": 1},
            {"id": "c", "title": "Run", "brief": "x", "status": "waiting", "order": 3, "createdAt": 1,
                "source": {"kind": "routine", "id": "r", "run": "1"}},
        ]);
        hub.store.kv_set(&key("b1"), &tasks.to_string()).expect("saved");
        assert_eq!(reporting(&hub.store, "b1"), [("a".to_owned(), "Mine".to_owned())]);
    }

    #[test]
    fn a_task_works_in_its_folder_else_the_default_project_else_where_the_bot_lives() {
        let bot: BotConfig = serde_json::from_value(
            json!({"id": "b", "name": "B", "backend": "claude", "cwd": "/home", "projects": ["/p1", "/p2"]}),
        )
        .expect("a bot");
        let task = |source: Source, cwd: Option<&str>| Task {
            source,
            setup: Setup { cwd: cwd.map(str::to_owned), ..Setup::default() },
            ..Task::waiting("t", "b", None, None, 0)
        };
        assert_eq!(task(Source::Bot, None).folder(&bot), "/p1");
        assert_eq!(task(Source::User, None).folder(&bot), "/p1");
        assert_eq!(task(Source::Bot, Some("/p2")).folder(&bot), "/p2");
        let alone = BotConfig { projects: Vec::new(), ..bot.clone() };
        assert_eq!(task(Source::Bot, None).folder(&alone), "/home");

        let kind = |folder| FolderKind::of(&bot, folder);
        assert_eq!(
            (kind("/p2"), kind("/home"), kind("/nowhere")),
            (FolderKind::Project, FolderKind::Home, FolderKind::Other)
        );
    }

    #[test]
    fn a_row_says_when_its_thread_works_in_a_folder_codync_made_for_it() {
        let task = || Task::waiting("t", "b", None, None, 0);
        let own = super::super::plain::own_folder(&uuid::Uuid::new_v4().to_string()).expect("an own folder");
        let own = own.to_string_lossy().into_owned();
        let row = |cwd: &String| row(&task(), Status::Done, "", None, false, Some(cwd), None);
        assert_eq!((row(&own)["folder"].as_str(), row(&own)["ownFolder"].as_bool()), (Some(own.as_str()), Some(true)));
        assert!(row(&"/p/app".to_owned()).get("ownFolder").is_none(), "a folder the user picked is named as it is");
    }

    #[test]
    fn a_threads_setup_changes_only_what_it_names() {
        let bot: BotConfig = serde_json::from_value(json!({"id": "b", "name": "B", "backend": "claude", "cwd": "/bot",
            "model": "m1", "modelOptions": {"effort": "low"}, "mode": "bypassPermissions", "createdAt": 0}))
        .expect("a bot");
        let setup: Setup =
            serde_json::from_value(json!({"model": {"id": null}, "approval": {"mode": "plan"}})).expect("a setup");
        let run = setup.over(&bot);
        assert_eq!((run.cwd.as_str(), run.model, run.model_options.len()), ("/bot", None, 0));
        assert_eq!(run.mode.as_deref(), Some("plan"));
        assert!(Setup::default().is_bots() && !setup.is_bots());
        let on =
            |login: &str| Setup { login_profile: Some(login.to_owned()), ..Setup::default() }.over(&bot).login_profile;
        assert_eq!((on("work"), on("")), (Some("work".to_owned()), None), "a login profile, or the default login");
        // The login it picks heads the chain, the bot's own login behind it in that step's place; another agent leaves
        // the bot's Fast mode, model and command too, with the bot's whole chain behind it.
        let chained = BotConfig {
            fast_mode: true,
            fallbacks: vec![
                serde_json::from_value(json!({"backend": "claude", "loginProfile": "work"})).expect("a step"),
            ],
            ..bot.clone()
        };
        let work = Setup { login_profile: Some("work".into()), ..Setup::default() }.over(&chained);
        let behind = |cfg: &BotConfig| cfg.fallbacks.iter().map(crate::agent::fallback::step_login).collect::<Vec<_>>();
        assert!(work.fast_mode, "{work:?}");
        assert_eq!(behind(&work), ["claude"]);
        let codex = Setup { backend: Some("codex".into()), ..Setup::default() }.over(&chained);
        assert!(!codex.fast_mode && codex.model.is_none());
        assert_eq!(behind(&codex), ["claude", "claude#profile-work"]);
        assert_eq!(serde_json::to_value(Setup::default().over(&bot)).ok(), serde_json::to_value(&bot).ok());
    }

    #[test]
    fn a_thread_is_approved_as_its_bot_is_now_unless_the_user_gave_it_approvals_of_its_own() {
        let bot: BotConfig = serde_json::from_value(json!({"id": "b", "name": "B", "backend": "claude", "cwd": "/bot",
            "mode": "bypassPermissions", "createdAt": 0}))
        .expect("a bot");
        let thread = |id: &str, backend: &str| BotConfig { id: id.into(), backend: backend.into(), ..bot.clone() };
        let task = |id: &str, thread: &str, setup: Value| -> Task {
            serde_json::from_value(json!({"id": id, "title": "t", "brief": "x", "status": "working", "order": 0,
                "createdAt": id.len(), "thread": thread, "setup": setup}))
            .expect("a task")
        };
        let own = json!({"approval": {"mode": "plan"}});
        let tasks = [
            task("t1", "t1", json!({})),
            task("t2", "t2", own),
            // A task that went on in the user's thread (`after`) carries no setup of its own.
            task("t2-next", "t2", json!({})),
            task("t3", "t3", json!({"backend": "codex"})),
        ];
        let of = |id: &str, backend: &str| approval_of(&bot, &tasks, &thread(id, backend));
        let bypass = Approval { mode: Some("bypassPermissions".into()) };
        assert_eq!(of("t1", "claude"), bypass, "a thread of the bot's own work");
        assert_eq!(of("t2", "claude"), Approval { mode: Some("plan".into()) });
        // The mode carries as is: Codex runs Bypass Permissions as its stand-in, Full access.
        assert_eq!(of("t3", "codex").mode.as_deref(), Some("bypassPermissions"));
        assert_eq!(of("gone", "claude"), bypass, "a thread whose task left the box");
        let started = Setup { backend: Some("codex".into()), ..Setup::default() }.over(&bot);
        assert_eq!(started.mode.as_deref(), Some("bypassPermissions"), "it starts the way it goes on");
    }

    #[test]
    fn a_waiting_thread_on_a_login_is_named_with_it() {
        let hub = crate::chat::calls::context::tests::hub();
        let cfg = crate::chat::calls::context::tests::bot("b1", "Mika", "/nowhere");
        hub.store.save_bot(&cfg).expect("saved");
        let on = |login: Option<&str>, status| Task {
            setup: Setup { login_profile: login.map(str::to_owned), ..Setup::default() },
            status,
            ..Task::waiting("Fix it", "x", None, None, 0)
        };
        let tasks = [on(Some("work"), Status::Waiting), on(None, Status::Waiting), on(Some("old"), Status::Done)];
        hub.store.kv_set(&key("b1"), &serde_json::to_string(&tasks).expect("json")).expect("saved");
        let waiting: Vec<_> = waiting_threads(&hub.store).into_iter().map(|c| (c.name, c.login_profile)).collect();
        assert_eq!(waiting, [("Mika".to_owned(), Some("work".to_owned()))]);
    }

    #[test]
    fn the_bot_reads_its_box_in_a_few_lines() {
        assert_eq!(summary(&[], Some(3), false, "Your"), None, "an empty box says nothing");
        let live = [
            (Status::Working, "Fix login", "i1"),
            (Status::NeedsYou, "Run the suite", "i2"),
            (Status::Waiting, "Docs", "i3"),
        ];
        let text = summary(&live, Some(2), false, "Your");
        assert_eq!(
            text.as_deref(),
            Some(
                "Your work in the background: 2 working, 1 waiting; at most 2 run at once, the rest wait their \
                 turn.\n- working: \"Fix login\" (i1)\n\
                 - needs the user (its card in the chat): \"Run the suite\" (i2)\n- waiting: \"Docs\" (i3)"
            )
        );
        // Over the ceiling (a thread the user wrote to after it ended, or a lowered ceiling): the line says so.
        let over = summary(&live, Some(1), false, "Your").expect("lines");
        assert!(
            over.starts_with(
                "Your work in the background: 2 working, 1 waiting; at most 1 run at once, the rest wait their turn. 1 \
                 more than that work now (the user wrote to a thread that had ended, completed a card there, or \
                 lowered the ceiling)"
            ),
            "{over}"
        );
        let about = summary(&live[..1], Some(1), false, "Its").expect("lines");
        assert!(
            about.starts_with("Its work in the background: 1 working, 0 waiting; at most 1 run at once"),
            "{about}"
        );
        let unlimited = summary(&live[..1], None, false, "Its").expect("lines");
        assert!(unlimited.contains("; no limit on how many run at once.\n"), "{unlimited}");
        let slowed = summary(&live[..1], None, true, "Its").expect("lines");
        assert!(
            slowed.contains("; no limit on how many run at once (one at a time near the usage limit).\n"),
            "{slowed}"
        );
    }

    #[test]
    fn a_threads_pull_request_is_kept_with_its_task_and_shown_in_its_row() {
        let task: Task = serde_json::from_value(json!({
            "id": "i", "title": "t", "brief": "b", "status": "done", "order": 1, "createdAt": 0, "thread": "thread-1",
            "pull": {"number": 7, "url": "https://github.com/o/r/pull/7", "state": "merged", "checks": "failing"},
        }))
        .expect("a task");
        let saved = serde_json::to_value(&task).expect("saved");
        assert_eq!(saved["pull"]["state"], "merged", "it outlives the host");
        let shown = row(&task, Status::Done, "", None, false, None, None);
        assert_eq!(
            shown["pr"],
            json!({"number": 7, "url": "https://github.com/o/r/pull/7", "state": "merged", "checks": "failing"})
        );
        let none: Task = serde_json::from_value(json!({
            "id": "j", "title": "t", "brief": "b", "status": "done", "order": 1, "createdAt": 0,
        }))
        .expect("a task from before pull requests");
        assert!(row(&none, Status::Done, "", None, false, None, None).get("pr").is_none());
    }

    #[test]
    fn a_worktree_that_was_removed_is_no_folder_to_show() {
        let mut task: Task = serde_json::from_value(json!({
            "id": "i", "title": "t", "brief": "b", "status": "done", "order": 1, "createdAt": 0, "thread": "thread-1",
            "worktree": {"branch": "codync/t", "path": "/w", "cwd": "/w/app", "base": "abc", "left": "kept"},
        }))
        .expect("a task");
        let (worktree, workspace) = ("/w/app".to_owned(), "/repo/app".to_owned());
        assert_eq!(folder_of(&task, Some(&worktree)), Some(&worktree), "kept: it is there to go to");
        task.worktree.as_mut().expect("a worktree").left = Left::Removed;
        assert_eq!(folder_of(&task, Some(&worktree)), None, "it went with its branch");
        task.worktree.as_mut().expect("a worktree").left = Left::Gone;
        assert_eq!(folder_of(&task, Some(&worktree)), None, "its folder is gone");
        task.worktree.as_mut().expect("a worktree").left = Left::Removed;
        assert_eq!(folder_of(&task, Some(&workspace)), Some(&workspace), "reopened: its thread is in the bot's folder");
        assert_eq!(folder_of(&task, None), None);
    }

    /// A box an older host saved with another bot's request in it (a source this one no longer has) keeps its other
    /// tasks: read as a whole it would come out empty, and the next change would save it that way.
    #[test]
    fn a_task_this_host_cant_read_leaves_the_rest_of_the_box() {
        let task = |id: &str, source: Value| {
            json!({"id": id, "title": id, "brief": "b", "status": "waiting", "order": 1, "createdAt": 0,
                "source": source})
        };
        let saved = json!([
            task("a", json!({"kind": "bot"})),
            task("old", json!({"kind": "request", "id": "x"})),
            task("c", json!({"kind": "user"}))
        ]);
        let kept: Vec<String> = decode(&saved.to_string()).into_iter().map(|t| t.id).collect();
        assert_eq!(kept, ["a", "c"]);
    }

    /// Issue #1117: a box full of tasks from before an update logged a line for each, on every read.
    #[test]
    fn the_tasks_a_box_cant_read_take_one_log_line() {
        let log = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let file = log.clone();
        let logged = tracing_subscriber::fmt().with_ansi(false).with_writer(move || Lines(file.clone())).finish();
        let old = json!({"id": "old", "source": {"kind": "request"}});
        tracing::subscriber::with_default(logged, || {
            assert!(decode(&json!([old, old, old]).to_string()).is_empty());
            assert!(decode("[]").is_empty());
        });
        let lines = String::from_utf8(log.locked().clone()).unwrap();
        assert_eq!(lines.lines().count(), 1, "{lines}");
    }

    /// Where a test's log lines go.
    struct Lines(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);

    impl std::io::Write for Lines {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.locked().extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn a_task_says_where_it_came_from_unless_the_bot_added_it() {
        assert_eq!(Source::Bot.wire(), None, "absent: an older client shows the row as the bot's own");
        let routine = Source::Routine { id: "r1".into(), run: "run1".into() };
        assert_eq!(routine.wire(), Some(json!({"kind": "routine", "id": "r1"})));
        // A task saved before sources is the bot's own.
        let old: Task = serde_json::from_value(json!({
            "id": "i", "title": "t", "brief": "b", "status": "waiting", "order": 1, "createdAt": 0,
        }))
        .expect("a task");
        assert!(old.source.is_bot());
        assert!(json!(old).get("source").is_none());
    }

    #[test]
    fn a_box_stored_before_tasks_and_threads_were_renamed_reads_and_is_saved_under_the_new_names() {
        let hub = crate::chat::calls::context::tests::hub();
        // As the last release wrote it: the session under `task` (id `task-…`), a report's task under `item`.
        let old = json!([{
            "id": "i1", "title": "Fix login", "brief": "x", "status": "done", "order": 1, "createdAt": 0,
            "task": "task-9", "endedAt": 5,
            "report": {"item": "i1", "title": "Fix login", "outcome": {"Ok": "All green."}, "hops": 1},
        }]);
        hub.store.kv_set(&key("b1"), &old.to_string()).expect("saved");
        let tasks = load(&hub.store, "b1");
        assert_eq!(tasks[0].thread.as_deref(), Some("task-9"), "its thread keeps the id it had");
        assert_eq!(tasks[0].report.as_ref().map(|r| r.task.as_str()), Some("i1"));
        assert!(of_thread(&tasks, "task-9").is_none() && crate::store::is_side_id("task-9"));
        change(&hub, "b1", |_| Ok(())).expect("saved again");
        let saved: Value = serde_json::from_str(&hub.store.kv_get(&key("b1")).expect("a box")).expect("json");
        assert_eq!((&saved[0]["thread"], &saved[0]["report"]["task"]), (&json!("task-9"), &json!("i1")));
        assert!(saved[0].get("task").is_none() && saved[0]["report"].get("item").is_none(), "{saved}");
    }

    #[test]
    fn outside_its_chat_a_bot_works_while_its_box_does_and_needs_the_user_when_a_task_does() {
        let hub = crate::chat::calls::context::tests::hub();
        let cfg = crate::chat::calls::context::tests::bot("b-out", "Mika", "/nowhere");
        hub.store.save_bot(&cfg).expect("saved");
        let stands = || hub.outside_runtime(&cfg).status;
        assert_eq!(stands(), BotStatus::Idle);
        hub.set_runtime(&cfg.id, |r| r.status = BotStatus::Failed);
        assert_eq!(stands(), BotStatus::Failed, "the chat's own, with an empty box");

        let task = |status: &str, more: Value| {
            let mut task = json!({"id": "i1", "title": "Work", "brief": "x", "status": status, "order": 1,
                "createdAt": 5, "thread": "thread-out"});
            task.as_object_mut().expect("an object").extend(more.as_object().cloned().unwrap_or_default());
            hub.store.kv_set(&key(&cfg.id), &json!([task]).to_string()).expect("saved");
        };
        task("waiting", json!({}));
        assert_eq!(stands(), BotStatus::Working, "what waits will start");
        task("working", json!({"startedAt": 9}));
        let rt = hub.outside_runtime(&cfg);
        assert_eq!((rt.status, rt.started_at), (BotStatus::Working, Some(9)), "since its task began");
        let data = json!({"decision": true, "status": "pending", "question": "Ship?"});
        hub.add_entry(&crate::store::Lane::main("thread-out"), crate::store::EntryKind::Notice, 1, &data)
            .expect("a card");
        hub.set_runtime("thread-out", |r| r.status = BotStatus::NeedsYou);
        assert_eq!(stands(), BotStatus::NeedsYou, "its thread's card waits");
        // The same on the wire, beside the chat's own status.
        let row = hub.store.bot(&cfg.id).expect("read").expect("a bot");
        let wire = hub.bot_json(&row);
        assert_eq!(
            (&wire["status"], &wire["outside"]),
            (&json!("failed"), &json!({"status": "needsYou", "startedAt": 9}))
        );
        // Done, but the chat hasn't taken its report yet: the bot still has that to say.
        let report = json!({"task": "i1", "title": "Work", "outcome": {"Ok": "done"}, "hops": 0});
        task("done", json!({"endedAt": 10, "report": report}));
        assert_eq!(stands(), BotStatus::Working);
        task("done", json!({"endedAt": 10}));
        assert_eq!(stands(), BotStatus::Failed, "the box is empty: the chat's own again");
        task("stopped", json!({"endedAt": 10}));
        hub.set_runtime(&cfg.id, |r| r.status = BotStatus::Idle);
        assert_eq!(stands(), BotStatus::Idle);
    }

    #[test]
    fn a_row_names_the_agent_its_thread_runs_on() {
        let hub = crate::chat::calls::context::tests::hub();
        let mut cfg = crate::chat::calls::context::tests::bot("b-agent", "Mika", "/nowhere");
        let mut thread = crate::chat::calls::context::tests::bot("thread-a", "Mika", "/nowhere");
        thread.thread_of = Some(cfg.id.clone());
        thread.backend = "claude".into();
        thread.fallbacks = vec![crate::store::Fallback {
            backend: "codex".into(),
            login_profile: Some("codex-work".into()),
            model: Some("o4".into()),
            ..Default::default()
        }];
        hub.store.save_bot(&cfg).expect("saved");
        hub.store.save_bot(&thread).expect("saved");
        let tasks = json!([{"id": "a", "title": "a", "brief": "x", "status": "working", "order": 1, "createdAt": 1,
            "startedAt": 1, "thread": "thread-a"}]);
        hub.store.kv_set(&key(&cfg.id), &tasks.to_string()).expect("saved");
        let runs_on = || wire(&hub, &cfg)[0]["runsOn"].clone();
        assert_eq!(runs_on(), "claude", "its own agent");
        let row = wire(&hub, &cfg)[0].clone();
        assert_eq!(
            (row["model"]["id"].as_str(), row.get("loginProfile")),
            (Some("opus"), None),
            "on its default login"
        );
        thread.login_profile = Some("work".into());
        hub.store.save_bot(&thread).expect("saved");
        assert_eq!(wire(&hub, &cfg)[0]["loginProfile"], "work", "the login its model panel lists the models of");
        // On its fallback, as the actor keeps it: still so once the thread's actor and its runtime are gone.
        hub.store.kv_set("fallback.on.thread-a", &crate::agent::fallback::key(&thread, 1)).expect("saved");
        assert_eq!(runs_on(), "codex", "the fallback it switched to");
        let row = wire(&hub, &cfg)[0].clone();
        assert_eq!(
            (row["model"]["id"].as_str(), row["loginProfile"].as_str()),
            (Some("o4"), Some("codex-work")),
            "that step's model and login, which its model panel switches"
        );
        // Waiting for a seat, without a thread yet: the agent its thread will start on, with Thread settings on the threads'.
        cfg.thread_agent = Some(crate::store::Fallback { backend: "gemini".into(), ..Default::default() });
        let tasks = json!([{"id": "w", "title": "w", "brief": "x", "status": "waiting", "order": 1, "createdAt": 1}]);
        hub.store.kv_set(&key(&cfg.id), &tasks.to_string()).expect("saved");
        assert_eq!(wire(&hub, &cfg)[0]["runsOn"], "gemini");
    }

    #[test]
    fn a_row_says_the_mode_its_thread_works_in_on_the_agent_it_runs_on() {
        let hub = crate::chat::calls::context::tests::hub();
        let cfg = crate::chat::calls::context::tests::bot("b-mode", "Mika", "/nowhere");
        let mut thread = crate::chat::calls::context::tests::bot("thread-m", "Mika", "/nowhere");
        thread.thread_of = Some(cfg.id.clone());
        thread.backend = "claude".into();
        thread.mode = Some("bypassPermissions".into());
        thread.fallbacks = vec![crate::store::Fallback { backend: "codex".into(), ..Default::default() }];
        hub.store.save_bot(&cfg).expect("saved");
        hub.store.save_bot(&thread).expect("saved");
        let tasks = json!([{"id": "m", "title": "m", "brief": "x", "status": "working", "order": 1, "createdAt": 1,
            "startedAt": 1, "thread": "thread-m"}]);
        hub.store.kv_set(&key(&cfg.id), &tasks.to_string()).expect("saved");
        let mode = || wire(&hub, &cfg)[0]["permissions"]["mode"].clone();
        assert_eq!(mode(), "bypassPermissions", "its own agent works in it");
        // On Codex, which lacks it: the mode standing in for it there, as Codex's last read list names it.
        hub.store.kv_set("fallback.on.thread-m", &crate::agent::fallback::key(&thread, 1)).expect("saved");
        assert_eq!(mode(), "bypassPermissions", "no list read yet: the mode it asks for");
        let list = json!({"models": [], "modes": [{"id": "read-only", "name": "Read-only"},
            {"id": "auto", "name": "Auto review"}, {"id": "agent-full-access", "name": "Full access"}]});
        hub.store.kv_set("models.codex/", &json!({"at": 1, "list": list}).to_string()).expect("saved");
        assert_eq!(mode(), "bypassPermissions", "the cached catalog alone cannot confirm Full access");
        // A resumed session can disagree with a previously cached catalog.
        let on = crate::agent::fallback::effective(&thread, 1);
        let session = json!({"modes": {"currentModeId": "workspace", "availableModes": [
            {"id": "workspace", "name": "Default"}, {"id": "agent-full-access", "name": "Full access"}
        ]}});
        hub.ceilings.note_modes(&on, codync_agent::modes::Modes::from_session(&session, "codex"), true);
        assert_eq!(mode(), "workspace", "the session wins over a cached stand-in");
        assert_eq!(hub.store.bot(&thread.id).unwrap().unwrap().config.mode, thread.mode);
        let mut changed = on.clone();
        changed.login_profile = Some("another".into());
        assert_eq!(hub.ceilings.current_mode(&changed), None);
        changed = on.clone();
        changed.mode = Some("read-only".into());
        assert_eq!(hub.ceilings.current_mode(&changed), None);
        // A host override still answers requests even when the session has its own mode.
        changed.mode = Some(codync_agent::modes::APPROVE.into());
        hub.ceilings.note_modes(&changed, codync_agent::modes::Modes::from_session(&session, "codex"), true);
        assert_eq!(crate::agent::bot::running_mode(&hub, &changed), changed.mode);
        hub.ceilings.forget(&thread.id);
        thread.mode = None;
        hub.store.save_bot(&thread).expect("saved");
        assert_eq!(mode(), Value::Null, "the agent's default");
        assert!(wire(&hub, &cfg)[0]["permissions"].get("own").is_none(), "its bot's");
        let tasks = json!([{"id": "m", "title": "m", "brief": "x", "status": "working", "order": 1, "createdAt": 1,
            "startedAt": 1, "thread": "thread-m", "setup": {"approval": {"mode": "plan"}}}]);
        hub.store.kv_set(&key(&cfg.id), &tasks.to_string()).expect("saved");
        assert_eq!(wire(&hub, &cfg)[0]["permissions"]["own"], true, "the approvals the user started it with");
        // A task that went on there after it, with a model of its own, keeps the thread's approvals.
        let tasks = json!([{"id": "a", "title": "a", "brief": "x", "status": "done", "order": 1, "createdAt": 1,
            "startedAt": 1, "endedAt": 2, "thread": "thread-m", "setup": {"approval": {"mode": "plan"}}},
            {"id": "b", "title": "b", "brief": "x", "status": "working", "order": 2, "createdAt": 3, "startedAt": 3,
            "thread": "thread-m", "setup": {"model": {"id": "gpt-5", "options": {}}}}]);
        hub.store.kv_set(&key(&cfg.id), &tasks.to_string()).expect("saved");
        let rows = wire(&hub, &cfg);
        let b = rows.as_array().and_then(|rows| rows.iter().find(|r| r["id"] == "b")).expect("its row");
        assert_eq!(b["permissions"]["own"], true, "the thread's, not the task's own setup");
    }

    #[test]
    fn between_turns_a_task_shows_and_does_what_its_agent_runs_in_the_background() {
        let hub = crate::chat::calls::context::tests::hub();
        let cfg = crate::chat::calls::context::tests::bot("b-bg", "Mika", "/nowhere");
        hub.store.save_bot(&cfg).expect("saved");
        let tasks = json!([{"id": "a", "title": "a", "brief": "x", "status": "working", "order": 1, "createdAt": 1,
            "startedAt": 1, "thread": "thread-bg"}]);
        hub.store.kv_set(&key(&cfg.id), &tasks.to_string()).expect("saved");
        let workflow = crate::hub::BackgroundTask {
            id: "w1".into(),
            kind: crate::hub::BackgroundKind::Workflow,
            name: "code-change".into(),
            activity: None,
            started_at: 5,
        };
        hub.set_runtime("thread-bg", |r| r.background = vec![workflow.clone()]);
        let row = wire(&hub, &cfg)[0].clone();
        assert_eq!(row["background"], json!([{"id": "w1", "kind": "workflow", "name": "code-change", "startedAt": 5}]));
        assert_eq!(row["activity"], "code-change", "no turn runs: the workflow is what it does");
        hub.set_runtime("thread-bg", |r| r.background[0].activity = Some("Review: diff".into()));
        assert_eq!(wire(&hub, &cfg)[0]["activity"], "Review: diff");
        // A turn's own activity comes first.
        hub.set_runtime("thread-bg", |r| {
            r.status = BotStatus::Working;
            r.activity = "Thinking…".into();
        });
        assert_eq!(wire(&hub, &cfg)[0]["activity"], "Thinking…");
    }

    #[test]
    fn a_threads_working_clock_counts_what_runs_now_not_the_whole_task() {
        let hub = crate::chat::calls::context::tests::hub();
        let cfg = crate::chat::calls::context::tests::bot("b-since", "Mika", "/nowhere");
        hub.store.save_bot(&cfg).expect("saved");
        let tasks = json!([{"id": "a", "title": "a", "brief": "x", "status": "working", "order": 1, "createdAt": 1,
            "startedAt": 1, "thread": "thread-since"}]);
        hub.store.kv_set(&key(&cfg.id), &tasks.to_string()).expect("saved");
        let clocks = || {
            let row = wire(&hub, &cfg)[0].clone();
            (row["startedAt"].as_i64(), row["activeSince"].as_i64())
        };
        assert_eq!(clocks(), (Some(1), None), "nothing runs");
        let build = crate::hub::BackgroundTask {
            id: "b1".into(),
            kind: crate::hub::BackgroundKind::Shell,
            name: "npm test".into(),
            activity: None,
            started_at: 50,
        };
        hub.set_runtime("thread-since", |r| r.background = vec![build]);
        assert_eq!(clocks(), (Some(1), Some(50)), "between turns, the work it waits on");
        hub.set_runtime("thread-since", |r| {
            r.status = BotStatus::Working;
            r.started_at = Some(90);
        });
        assert_eq!(clocks(), (Some(1), Some(90)), "its latest turn");
    }

    #[test]
    fn a_thread_waiting_on_the_user_keeps_its_seat_on_the_wire() {
        let hub = crate::chat::calls::context::tests::hub();
        let cfg = crate::chat::calls::context::tests::bot("b-seat", "Mika", "/nowhere");
        hub.store.save_bot(&cfg).expect("saved");
        let task = |id: &str, at: i64| {
            json!({"id": id, "title": id, "brief": "x", "status": "working", "order": 1, "createdAt": at,
                "startedAt": at, "thread": format!("thread-{id}")})
        };
        let mut tasks = json!([task("a", 1), task("b", 2), task("c", 3)]);
        tasks[2]["source"] = json!({"kind": "user"});
        hub.store.kv_set(&key(&cfg.id), &tasks.to_string()).expect("saved");
        let seats =
            || -> Vec<Value> { wire(&hub, &cfg).as_array().expect("rows").iter().map(|r| r["seat"].clone()).collect() };
        hub.set_runtime("thread-a", |r| r.status = BotStatus::NeedsYou);
        hub.set_runtime("thread-b", |r| r.status = BotStatus::NeedsYou);
        hub.set_runtime("thread-c", |r| r.status = BotStatus::NeedsYou);
        assert_eq!(seats(), [true, true, false], "as the dispatcher counts them; the user's thread takes none");
    }

    #[test]
    fn a_thread_needs_the_user_only_while_one_of_its_cards_waits() {
        let hub = crate::chat::calls::context::tests::hub();
        let cfg = crate::chat::calls::context::tests::bot("b-847", "Mika", "/nowhere");
        hub.store.save_bot(&cfg).expect("saved");
        let task = json!({"id": "i1", "title": "Work", "brief": "x", "status": "working", "order": 1, "createdAt": 5,
            "startedAt": 9, "thread": "thread-847"});
        hub.store.kv_set(&key(&cfg.id), &json!([task]).to_string()).expect("saved");
        let stands = || (wire(&hub, &cfg)[0]["status"].clone(), hub.outside_runtime(&cfg).status);
        // Its question card, in its bot's chat, and the thread waiting on it between turns.
        let data = json!({"decision": true, "status": "pending", "question": "Ship?", "choices": ["Ship", "Wait"],
            "asker": "tool", "thread": {"id": "thread-847", "title": "Work"}, "task": "i1", "author": "b-847"});
        let card = hub
            .add_entry(&crate::store::Lane::main(&cfg.id), crate::store::EntryKind::Notice, 1, &data)
            .expect("the card");
        hub.set_runtime("thread-847", |r| r.status = BotStatus::NeedsYou);
        assert_eq!(stands(), (json!("needsYou"), BotStatus::NeedsYou), "its card waits");
        // A rewind of the bot's chat takes the card back; the thread's actor isn't told, so its status stays.
        hub.rewind_entries(&cfg.id, card.seq, card.turn).expect("rewound");
        assert_eq!(hub.runtime("thread-847").status, BotStatus::NeedsYou);
        assert_eq!(stands(), (json!("working"), BotStatus::Working), "no card waits on the user any more");
        hub.set_runtime("thread-847", |r| r.activity = "Asks: Ship?".into());
        assert_eq!(wire(&hub, &cfg)[0]["activity"], "", "nor does what it asked");
    }

    #[test]
    fn the_six_words_are_what_the_wire_says() {
        let words: Vec<Value> =
            [Status::Waiting, Status::Working, Status::NeedsYou, Status::Done, Status::Failed, Status::Stopped]
                .into_iter()
                .map(|s| json!(s))
                .collect();
        assert_eq!(words, ["waiting", "working", "needsYou", "done", "failed", "stopped"]);
    }
}
