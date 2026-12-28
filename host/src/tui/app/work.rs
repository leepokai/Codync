//! A bot's event box as the host sends it (`docs/features/work.md`): its tasks, how they fall into the
//! Details page's sections, and the lines that say what they do.

use serde::Deserialize;
use serde_json::Value;

use super::super::l10n::{fill, tr};
use super::model::{Entry, Kind};
pub use crate::chat::work::Origin;
pub use crate::chat::work::Status as WorkStatus;
use crate::chat::work::Wait;
use crate::chat::work::pull::Pull;
use crate::hub::Dot;

pub use crate::store::MAX_THREADS;

/// An open plan's row line between its turns (a catalog phrase).
pub const PLAN_OPEN_LINE: &str = "Planning";

/// The status in a word (a catalog phrase).
pub fn word(status: WorkStatus) -> &'static str {
    match status {
        WorkStatus::Waiting => "Waiting",
        WorkStatus::Working => "Working",
        WorkStatus::NeedsYou => "Needs you",
        WorkStatus::Done => "Done",
        WorkStatus::Failed => "Failed",
        WorkStatus::Stopped => "Stopped",
    }
}

/// Where a task came from when the bot didn't add it itself.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Source {
    /// A run of one of the bot's routines.
    Routine,
    /// Another bot asked for it, on a host before 2.63.0 (a later one makes no task of a request).
    Request,
}

/// How a thread is approved (its row's `permissions`): the mode it works in on the agent and login it runs on (its
/// bot's, or that agent's stand-in for it; none: the agent's default), its Fast mode and summarize setting, and whether
/// it keeps any of them of its own rather than its bot's threads'.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Permissions {
    pub mode: Option<String>,
    /// Its running turn works in `mode` while another one, picked since, waits for the next.
    pub waits: Option<super::permissions::ModeWaits>,
    pub own: bool,
    pub fast: bool,
    /// `None`: a host before it, or none to show.
    pub compaction: Option<codync_mem::compaction::Threshold>,
    pub agent: String,
    pub login_profile: Option<String>,
}

impl Permissions {
    /// The mode picked for it: the one that waits, else the one it works in.
    pub fn picked(&self) -> Option<&str> {
        self.waits.as_ref().map_or(self.mode.as_deref(), |waits| waits.next.as_deref())
    }

    /// From a work row `v`; none from a host before them.
    fn parse(v: &Value) -> Option<Self> {
        let p = v["permissions"].as_object()?;
        let text = |v: &Value| v.as_str().filter(|s| !s.is_empty()).map(str::to_owned);
        Some(Self {
            mode: p.get("mode").and_then(text),
            waits: p.get("waits").and_then(super::permissions::ModeWaits::parse),
            own: p.get("own").is_some_and(|own| own == true),
            fast: v["fastMode"] == true,
            compaction: serde_json::from_value(v["compaction"].clone()).ok().flatten(),
            agent: text(&v["runsOn"]).unwrap_or_default(),
            login_profile: text(&v["loginProfile"]),
        })
    }
}

/// One piece of work in a bot's box (`bot.work`).
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct WorkTask {
    pub id: String,
    pub title: String,
    pub status: WorkStatus,
    /// What its thread is doing now; empty until it says.
    pub activity: String,
    /// The thread that has or had it: whose transcript its row opens.
    pub thread: Option<String>,
    /// Why it waits; none on a task that doesn't, or for a reason this terminal doesn't know.
    pub wait: Option<Wait>,
    /// The agent whose usage limit it waits on (`wait.agent`), from a host that names it.
    pub wait_agent: Option<String>,
    /// It gave way to another task once, and starts again from its brief.
    pub cut_in: bool,
    /// How often something was said about it since it was handed out.
    pub later: usize,
    pub started_at: Option<i64>,
    /// Since when it does what `activity` says; none while nothing of it runs, and from an older host.
    pub active_since: Option<i64>,
    pub ended_at: Option<i64>,
    /// What its thread reported, or why it failed.
    pub result: String,
    /// None for one the bot added, or from a source this terminal doesn't know.
    pub source: Option<Source>,
    /// The branch of the git worktree its thread works in, while there is one.
    pub branch: Option<String>,
    /// Where its thread works; none before a thread took it, and from a host that doesn't say.
    pub folder: Option<Folder>,
    /// The user may write to its thread: the bot's own work, whose thread is still there.
    pub talk: bool,
    /// Its thread takes files too; a host from before them doesn't say, and the terminal types a dropped path there.
    pub talk_files: bool,
    /// It takes one of the bot's seats, as the host says (a thread the user started takes none); none from an
    /// older host, where every live task takes one ([`Self::takes_seat`]).
    pub seat: Option<bool>,
    /// The outside app that started it over MCP, by the name the user gave it.
    pub started_by: Option<String>,
    /// The name of the group chat its bot started it from (`add_task` there).
    pub from_group: Option<(String, String)>,
    /// What its thread's agent runs in the background, as the capsule says it, and since when the first piece runs.
    pub background: Option<(String, i64)>,
    /// The pull request its thread is tied to, as its host last looked it up; none from an older host, and for one
    /// this terminal can't read (a state it doesn't know, a link that isn't https).
    pub pr: Option<Pull>,
    /// How full its thread's conversation is, as its agent last said: the tokens in its context and its window; none
    /// until it says (and for an agent that never does), and from an older host.
    pub context: Option<(u64, u64)>,
    /// How much of its plan the account its thread runs on has used, in the window its header shows (`work[].plan`);
    /// none without a reading of that plan, and from an older host.
    pub plan: Option<crate::usage::Ring>,
    /// Its dot, for a thread the user started (`work[].dot`); none for one a bot started, or from an older host.
    pub dot: Option<Dot>,
    /// Who started it (`origin`): only a thread the user started is seen or unseen.
    pub origin: Origin,
    /// Its thread runs on an agent, login or model the user picked for it (`pinned`): `F` follows the bot again.
    pub pinned: bool,
    /// How its thread is approved, shown in its page's header; none from an older host.
    pub permissions: Option<Permissions>,
    /// The fallback step its thread runs on now; none on its own.
    pub fallback: Option<ThreadFallback>,
    /// What its thread does between turns, as its host's `phase` says (a phrase to look up); none during a turn (its
    /// activity says more), for a phase this terminal doesn't know, and from an older host.
    pub phase: Option<&'static str>,
    /// Work, or a plan thread (`kind`), which only reads and keeps a plan.
    pub kind: TaskKind,
    /// A plan's latest saved plan (`planDoc`); none before the first save.
    pub plan_doc: Option<PlanDoc>,
    /// A plan's working threads, started from it (`started`), oldest first.
    pub started: Vec<String>,
    /// The plan a working thread was started from (`fromPlan`).
    pub from_plan: Option<FromPlan>,
    /// The OS sandbox holds a plan's agent, its host's word (`hold: "sandbox"`). A host before 2.64.0 also held plans
    /// without it, or named no hold: nothing is said of a sandbox then.
    pub sandboxed: bool,
    /// A plan's start card waits for the user (`startCard`).
    pub start_card: bool,
    /// A plan whose turn ended with no work started from it yet: still open, never done (`planOpen`).
    pub plan_open: bool,
    /// The card in its bot's chat it waits on, as its host says (`card`).
    pub card: Option<TaskCard>,
}

/// A card a task waits on, and what it asks: one of an agent to sign in to, an approval's tool sentence (translated
/// here) or the card's own words.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
pub struct TaskCard {
    pub id: String,
    pub agent: Option<String>,
    pub tool: Option<String>,
    pub title: Option<String>,
}

/// What a task is (`work[].kind`): work, or a plan thread. An older host, or a row without `kind`, is work.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TaskKind {
    #[default]
    Work,
    Plan,
}

/// A plan's latest saved version (`work[].planDoc`).
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanDoc {
    pub version: i64,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub saved_at: i64,
}

/// The plan a working thread was started from (`work[].fromPlan`): the plan's task and the version it works from.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
pub struct FromPlan {
    pub task: String,
    pub version: i64,
}

/// What keeps a plan thread's agent read only, as the apps explain its read-only line (a catalog phrase), where the OS
/// sandbox does (`WorkTask::sandboxed`).
pub const PLAN_HOLD: &str = "The OS sandbox keeps it from changing your files, and the agent works in its usual mode.";

/// The words for a working thread's `phase` (and whom it waits on, `awaiting`), as every client says them.
fn phase_words(phase: &Value, awaiting: &Value) -> Option<&'static str> {
    match (phase.as_str()?, awaiting.as_str()) {
        ("background", _) => Some("In the background"),
        ("awaiting", Some("user")) => Some("Needs you"),
        ("awaiting", Some("chat")) => Some("Waiting for the chat's answer"),
        ("awaiting", Some("thread")) => Some("Waiting for another thread"),
        ("awaiting", Some("bot")) => Some("Waiting for another bot"),
        ("awaiting", Some("resend")) => Some("Waiting to resend"),
        ("settling", _) => Some("Writing its report"),
        _ => None,
    }
}

/// A thread on a fallback step (`work[].fallback`): the login it runs on, and the one it fell back from (its head).
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ThreadFallback {
    pub agent: String,
    pub login_profile: Option<String>,
    pub head_agent: String,
    pub head_login_profile: Option<String>,
    /// The step's model and the head's: what tells two steps on one login apart.
    pub model: Option<String>,
    pub head_model: Option<String>,
    /// How long the head rests, and why; none once it doesn't.
    pub head_rest: Option<(i64, crate::agent::fallback::Reason)>,
    /// The head rests no more: the thread's next message goes back to it.
    pub head_back: bool,
}

impl ThreadFallback {
    fn parse(v: &Value) -> Option<Self> {
        let login = |v: &Value| v["loginProfile"].as_str().map(str::to_owned);
        let rest = &v["headRest"];
        Some(Self {
            agent: v["agent"].as_str()?.to_owned(),
            login_profile: login(v),
            head_agent: v["head"]["agent"].as_str()?.to_owned(),
            head_login_profile: login(&v["head"]),
            model: v["model"].as_str().map(str::to_owned),
            head_model: v["head"]["model"].as_str().map(str::to_owned),
            head_rest: rest["until"].as_i64().zip(crate::agent::fallback::Reason::deserialize(&rest["reason"]).ok()),
            head_back: v["headBack"] == true,
        })
    }
}

/// A task's folder on another computer (`remote`), when it names one.
fn remote_folder(v: &Value) -> Option<Folder> {
    let remote = crate::remote_work::folder::RemoteFolder::deserialize(v).ok()?;
    (!remote.computer.is_empty() && !remote.path.is_empty()).then(|| Folder::Remote(remote.named()))
}

/// A task's `background`, as its capsule says it: what the one piece does, or the names of several; none while nothing
/// runs there. Work its agent gives no name has the host's words for one.
fn background(v: &Value) -> Option<(String, i64)> {
    let tasks: Vec<&Value> = v.as_array()?.iter().filter(|t| t["id"].is_string()).collect();
    let first = tasks.first()?;
    let words = |key: &str, t: &Value| t[key].as_str().filter(|w| !w.is_empty()).map(str::to_owned);
    let name = |t: &Value| words("name", t).map(|name| tr(&name).into_owned());
    let text = if let [one] = tasks.as_slice() {
        [name(one), words("activity", one)].into_iter().flatten().collect::<Vec<_>>().join(" · ")
    } else {
        tasks.iter().filter_map(|t| name(t)).collect::<Vec<_>>().join(", ")
    };
    Some((text, first["startedAt"].as_i64().unwrap_or_default()))
}

/// Where a task's thread works.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Folder {
    /// The folder Codync made for a thread without a bot (`ownFolder`): shown as "Own folder", not its id.
    Own,
    Path(String),
    /// A folder on another computer (the task's `remote`), as everything names it: `vps:/srv/app`.
    Remote(String),
}

impl WorkTask {
    /// A task with an id and a status this terminal knows; any other is left out.
    pub(in crate::tui) fn parse(v: &Value) -> Option<Self> {
        let text = |key: &str| v[key].as_str().unwrap_or_default().to_owned();
        Some(Self {
            id: v["id"].as_str()?.to_owned(),
            title: text("title"),
            status: WorkStatus::deserialize(&v["status"]).ok()?,
            activity: text("activity"),
            thread: v["thread"].as_str().map(str::to_owned),
            wait: Wait::deserialize(&v["wait"]).ok(),
            wait_agent: v["wait"]["agent"].as_str().filter(|a| !a.is_empty()).map(str::to_owned),
            cut_in: v["cutIn"] == true,
            later: v["later"].as_u64().and_then(|n| usize::try_from(n).ok()).unwrap_or_default(),
            started_at: v["startedAt"].as_i64(),
            active_since: v["activeSince"].as_i64(),
            ended_at: v["endedAt"].as_i64(),
            result: text("result"),
            source: match v["source"]["kind"].as_str() {
                Some("routine") => Some(Source::Routine),
                Some("request") => Some(Source::Request),
                _ => None,
            },
            branch: v["worktree"]["branch"].as_str().filter(|b| !b.is_empty()).map(str::to_owned),
            folder: remote_folder(&v["remote"]).or_else(|| {
                v["folder"]
                    .as_str()
                    .filter(|f| !f.is_empty())
                    .map(|f| if v["ownFolder"] == true { Folder::Own } else { Folder::Path(f.to_owned()) })
            }),
            talk: v["talk"] == true,
            talk_files: v["talkFiles"] == true,
            seat: v["seat"].as_bool(),
            started_by: v["startedBy"]["label"].as_str().filter(|l| !l.is_empty()).map(str::to_owned),
            from_group: v["group"]["name"]
                .as_str()
                .filter(|n| !n.is_empty())
                .map(|name| (v["group"]["id"].as_str().unwrap_or_default().to_owned(), name.to_owned())),
            background: background(&v["background"]),
            pr: Pull::deserialize(&v["pr"]).ok().filter(|pr| pr.url.starts_with("https://")),
            context: v["context"]["used"].as_u64().zip(v["context"]["size"].as_u64().filter(|&size| size > 0)),
            plan: serde_json::from_value(v["plan"].clone()).ok(),
            dot: serde_json::from_value(v["dot"].clone()).ok().flatten(),
            // An older host doesn't say, which reads as the bot.
            origin: serde_json::from_value(v["origin"].clone()).unwrap_or(Origin::Bot),
            pinned: v["pinned"] == true,
            permissions: Permissions::parse(v),
            fallback: ThreadFallback::parse(&v["fallback"]),
            phase: phase_words(&v["phase"], &v["awaiting"]),
            kind: TaskKind::deserialize(&v["kind"]).unwrap_or_default(),
            plan_doc: PlanDoc::deserialize(&v["planDoc"]).ok(),
            started: v["started"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|id| id.as_str().map(str::to_owned))
                .collect(),
            from_plan: FromPlan::deserialize(&v["fromPlan"]).ok(),
            sandboxed: v["hold"] == "sandbox",
            start_card: v["startCard"] == true,
            plan_open: v["planOpen"] == true,
            card: TaskCard::deserialize(&v["card"]).ok(),
        })
    }

    /// A plan thread: it reads and plans, and is listed under Plans.
    pub fn is_plan(&self) -> bool {
        self.kind == TaskKind::Plan
    }

    /// The share of its thread's context window in use, 0 to 100, when its agent says.
    pub fn context_percent(&self) -> Option<u64> {
        self.context.map(|(used, size)| crate::chat::work::context_use::percent(used, size))
    }

    /// When it goes out again by itself, while it waits for a usage limit to reset (`wait.kind` `limitReset`).
    pub fn limit_reset(&self) -> Option<i64> {
        match self.wait {
            Some(Wait::LimitReset { at }) => Some(at),
            _ => None,
        }
    }

    /// It takes one of the bot's seats (`maxThreads`): the host's word, else a live task.
    pub fn takes_seat(&self) -> bool {
        self.seat.unwrap_or_else(|| self.status.live())
    }

    /// A bot's `work`; a host from before the box sends none, and the feature doesn't show.
    pub(in crate::tui) fn list(v: &Value) -> Vec<Self> {
        v.as_array().into_iter().flatten().filter_map(Self::parse).collect()
    }

    /// Why a waiting task waits.
    fn wait_text(&self) -> String {
        if self.cut_in {
            return tr("Was cut in on; starts again").into_owned();
        }
        match self.wait {
            Some(Wait::LimitReset { at }) => {
                fill(&tr("Waiting: resends at {time}"), &[("time", &crate::tui::view::when_future(at))])
            }
            Some(Wait::Next) => tr("Next up").into_owned(),
            Some(Wait::Behind { ahead }) => fill(&tr("{count} ahead"), &[("count", &ahead.to_string())]),
            Some(Wait::After) => tr("Follows what it works on").into_owned(),
            Some(Wait::Usage) => match &self.wait_agent {
                Some(agent) => fill(&tr("Waiting: {agent} usage near limit"), &[("agent", agent)]),
                None => tr("Waiting: usage near limit").into_owned(),
            },
            None => tr("Waiting").into_owned(),
        }
    }

    /// What its row says after the title: why it waits, what its thread does, or how it ended (a failed or stopped one
    /// says why).
    pub fn line(&self) -> String {
        match self.status {
            // Its thread may hold it while the limit resets.
            status if self.limit_reset().is_some() && !status.ended() => self.wait_text(),
            WorkStatus::Waiting => self.wait_text(),
            WorkStatus::Working => match self.phase {
                Some(words) => tr(words).into_owned(),
                None if !self.activity.is_empty() => tr(&self.activity).into_owned(),
                None => tr(word(WorkStatus::Working)).into_owned(),
            },
            WorkStatus::Failed | WorkStatus::Stopped if !self.result.is_empty() => tr(&self.result).into_owned(),
            WorkStatus::Done if self.plan_open => tr(PLAN_OPEN_LINE).into_owned(),
            status => tr(word(status)).into_owned(),
        }
    }

    /// It waits because its bot's agent is near its usage limit.
    pub fn near_limit(&self) -> bool {
        self.status == WorkStatus::Waiting && self.wait == Some(Wait::Usage)
    }

    /// Still in the box's hands: a thread has it, or it waits for one.
    pub fn open(&self) -> bool {
        self.status.live() || self.status == WorkStatus::Waiting
    }

    /// Try again is offered on a task that failed or was stopped, unless another bot asked for it: that bot has
    /// its answer already. A routine's task runs the routine again.
    pub fn can_retry(&self) -> bool {
        matches!(self.status, WorkStatus::Failed | WorkStatus::Stopped) && self.source != Some(Source::Request)
    }

    /// The user may rename it (`renameWork`): any thread but another bot's request, whose owner named it. A routine's
    /// run only where the host's routine runs take messages (`hello.routineRunsTalk`): an older host refuses to rename
    /// one.
    pub fn can_rename(&self, routine_runs_talk: bool) -> bool {
        match self.source {
            Some(Source::Routine) => routine_runs_talk,
            Some(Source::Request) => false,
            None => true,
        }
    }

    /// A thread has it and it may give way to a task that cuts in: only work the bot added that holds a seat. A
    /// routine's run or another bot's request is stopped, never set aside, and a thread the user started holds no
    /// seat (`seat` false), so it never gives way.
    pub fn gives_way(&self) -> bool {
        self.takes_seat() && self.source.is_none()
    }
}

/// A bot's `maxThreads`: at most 1 to `hello.maxThreadsLimit` (6 before it) threads at once, or no ceiling (`null` on
/// the wire, `hello.unlimitedThreads`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Threads {
    AtMost(u8),
    Unlimited,
}

impl Threads {
    /// A bot's `maxThreads` field (`None` when it has none), held to 1 to 99; none from a host before the box.
    pub(in crate::tui) fn parse(v: Option<&Value>) -> Option<Self> {
        match v? {
            Value::Null => Some(Self::Unlimited),
            v => v
                .as_u64()
                .map(|n| Self::AtMost(u8::try_from(n.clamp(1, u64::from(MAX_THREADS))).unwrap_or(MAX_THREADS))),
        }
    }

    /// The other choice of the settings' pair: Unlimited, or a number (3 to begin with).
    pub fn toggled(self) -> Self {
        match self {
            Self::AtMost(_) => Self::Unlimited,
            Self::Unlimited => Self::AtMost(3),
        }
    }

    /// A digit typed after the number (`None` is Backspace), up to `top`: past it the digit starts again; never 0.
    pub fn typed(self, digit: Option<u8>, top: u8) -> Self {
        let Self::AtMost(n) = self else { return self };
        let next = match digit {
            Some(d) if u16::from(n) * 10 + u16::from(d) <= u16::from(top) => n * 10 + d,
            Some(d) => d,
            None => n / 10,
        };
        Self::AtMost(next.clamp(1, top))
    }

    /// As the host reads it: Unlimited is null.
    pub fn to_wire(self) -> Value {
        match self {
            Self::AtMost(n) => n.into(),
            Self::Unlimited => Value::Null,
        }
    }
}

/// What a host that sends no `maxThreads` counts as (it had 3 before the setting).
const FROM_OLD_HOST: u8 = 3;

/// How many threads a bot with this `maxThreads` may run at once; `None` with no ceiling.
pub fn threads_at_once(max_threads: Option<Threads>) -> Option<usize> {
    match max_threads.unwrap_or(Threads::AtMost(FROM_OLD_HOST)) {
        Threads::AtMost(n) => Some(usize::from(n)),
        Threads::Unlimited => None,
    }
}

fn count(work: &[WorkTask], status: WorkStatus) -> usize {
    work.iter().filter(|i| i.status == status).count()
}

/// `2 working · 3 waiting`, a part left out at none; empty with neither.
pub fn counts(work: &[WorkTask]) -> String {
    let part = |phrase: &str, status| {
        let n = count(work, status);
        (n > 0).then(|| fill(&tr(phrase), &[("count", &n.to_string())]))
    };
    let parts = [part("{count} working", WorkStatus::Working), part("{count} waiting", WorkStatus::Waiting)];
    parts.into_iter().flatten().collect::<Vec<_>>().join(" · ")
}

/// Every thread is busy, so the task first in line can only start now if a thread gives way, and one may. Not one
/// that follows unfinished work or waits for usage: a freed thread wouldn't start it.
pub fn can_cut_in(work: &[WorkTask], max_threads: Option<Threads>) -> bool {
    let first = work.iter().find(|i| i.status == WorkStatus::Waiting);
    first.is_some_and(|first| !matches!(first.wait, Some(Wait::After | Wait::Usage | Wait::LimitReset { .. })))
        && work.iter().any(WorkTask::gives_way)
        && threads_at_once(max_threads).is_some_and(|most| work.iter().filter(|i| i.takes_seat()).count() >= most)
}

/// A bot's group chat at work (`bot.groupChats`): it answers in `group`, outside the bot's box and seats.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupChat {
    pub group: String,
    /// Working, or waiting on the user (a card in its group).
    pub status: WorkStatus,
    #[serde(default)]
    pub activity: String,
    #[serde(default)]
    pub started_at: Option<i64>,
}

impl GroupChat {
    /// A bot's `groupChats`; none from a host before them.
    pub fn list(v: &Value) -> Vec<Self> {
        Vec::deserialize(v).unwrap_or_default()
    }

    /// Its line beside its group: it needs the user, else what it does.
    pub fn line(&self) -> String {
        match (self.status, self.activity.as_str()) {
            (WorkStatus::NeedsYou, _) => tr("Needs you").into_owned(),
            (_, "") => tr("Replying in the group").into_owned(),
            (_, activity) => tr(activity).into_owned(),
        }
    }
}

/// What a bot's Details page lists of its work: its box, its ceiling and its group chats at work.
#[derive(Clone, Copy, Default)]
pub struct BotWork<'a> {
    pub work: &'a [WorkTask],
    /// The most threads it runs at once; `None` from a host before the box.
    pub max_threads: Option<Threads>,
    pub group_chats: &'a [GroupChat],
}

impl<'a> BotWork<'a> {
    /// `bot`'s; nothing for a bot this terminal doesn't have.
    pub fn of(bot: Option<&'a super::Bot>) -> Self {
        bot.map_or_else(Self::default, |b| Self {
            work: &b.work,
            max_threads: b.max_threads,
            group_chats: &b.group_chats,
        })
    }
}

/// The Details page's sections of tasks, each in the order its rows show.
pub struct Sections<'a> {
    /// The threads that run now in the bot's seats: tasks that need the user, then the working ones.
    pub threads: Vec<&'a WorkTask>,
    /// The threads that run now outside its seats (`seat: false`: one the user or an outside app started), in the
    /// same order: listed in Threads after the seated ones, each marked outside the limit.
    pub outside: Vec<&'a WorkTask>,
    /// What waits for a thread, in the order it will be taken.
    pub waiting: Vec<&'a WorkTask>,
    /// Tasks that ended in the last day, newest first.
    pub recent: Vec<&'a WorkTask>,
}

impl<'a> Sections<'a> {
    pub fn of(work: &'a [WorkTask]) -> Self {
        let of = |status| work.iter().filter(move |i| i.status == status);
        let (threads, mut outside): (Vec<_>, Vec<_>) =
            of(WorkStatus::NeedsYou).chain(of(WorkStatus::Working)).partition(|i| i.takes_seat());
        // Open plans after them: a plan not started yet stays in Threads, never in Recent.
        outside.extend(work.iter().filter(|i| i.plan_open));
        Self {
            threads,
            outside,
            waiting: of(WorkStatus::Waiting).collect(),
            recent: work.iter().filter(|i| i.status.ended() && !i.plan_open).collect(),
        }
    }
}

/// A bot's live and waiting tasks in one line: what the line over the composer says after `Work`.
#[derive(PartialEq, Eq, Debug)]
pub struct Background {
    pub what: String,
    /// Since when the one working task does `what` (not the task's whole time); none while nothing of it runs, and
    /// when the line counts tasks.
    pub since: Option<i64>,
    pub needs_you: bool,
    /// The one task a thread has, which `X` stops; none with no such task or several.
    pub stops: Option<String>,
}

impl Background {
    /// None while nothing is live or waiting.
    pub fn of(work: &[WorkTask]) -> Option<Self> {
        let live: Vec<&WorkTask> = work.iter().filter(|i| i.status.live()).collect();
        let waiting = count(work, WorkStatus::Waiting);
        if live.is_empty() && waiting == 0 {
            return None;
        }
        let only = if let [only] = live[..] { Some(only) } else { None };
        let stops = only.map(|i| i.id.clone());
        let needs_you = live.iter().any(|i| i.status == WorkStatus::NeedsYou);
        Some(match only {
            _ if needs_you => {
                let parts = [tr("Needs you").into_owned(), counts(work)];
                let what = parts.into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" · ");
                Self { what, since: None, needs_you, stops }
            }
            Some(one) if waiting == 0 => {
                let said = one.phase.or_else(|| Some(one.activity.as_str()).filter(|a| !a.is_empty()));
                let what = said.map_or_else(|| one.title.clone(), |said| tr(said).into_owned());
                Self { what, since: one.active_since, needs_you, stops }
            }
            _ => Self { what: counts(work), since: None, needs_you, stops },
        })
    }
}

/// The choice card a thread waits on: its task's card (`card`) among what it put in its bot's chat (`shared`), else the
/// latest of its own transcript's (`own`, a plan thread's), while it is pending; a card taken back or answered is none
/// (the desktop's `waitingCard`). The agent goes on after `request_decision`, so its page draws it last.
pub fn waiting_card<'a>(own: &[&'a Entry], shared: &[&'a Entry], card: Option<&str>) -> Option<&'a Entry> {
    let waits = |e: &&Entry| e.kind == Kind::Decision && e.pending() && e.data["removed"] != true;
    card.and_then(|id| shared.iter().copied().find(|e| e.id == id && waits(e)))
        .or_else(|| own.iter().copied().rfind(waits))
}

/// Whether the chat entry `e`, which a thread put in its bot's chat, is one its thread's page shows (`App::shared`): a
/// card, answered or not, its agent's sign-in card, a file, a voice note, an artifact.
pub fn is_shared(e: &Entry) -> bool {
    e.data["connectionRequest"]["kind"] == "agent"
        || match e.kind {
            Kind::Permission | Kind::Decision => true,
            Kind::Agent => {
                e.data["artifact"]["title"].is_string()
                    || e.data["voiceNote"] == true
                    || e.data["files"].as_array().is_some_and(|f| f.iter().any(|f| f["name"].is_string()))
            }
            _ => false,
        }
}

#[cfg(test)]
mod tests {
    use super::Threads::AtMost;
    use super::*;
    use serde_json::json;

    /// A task `id` in `status`, titled `Fix login`.
    fn task(id: &str, status: &str) -> Value {
        json!({"id": id, "title": "Fix login", "status": status, "thread": format!("thread-{id}"), "wait": null})
    }

    fn work(statuses: &[&str]) -> Vec<WorkTask> {
        let tasks = statuses.iter().enumerate().map(|(i, status)| task(&i.to_string(), status)).collect();
        WorkTask::list(&Value::Array(tasks))
    }

    #[test]
    fn work_and_max_threads_parse_and_an_unknown_status_is_left_out() {
        assert!(WorkTask::list(&Value::Null).is_empty(), "a host from before the box");
        let listed = WorkTask::list(&json!([
            {"title": "no id", "status": "working"},
            {"id": "later", "title": "A status of a newer host", "status": "paused"},
            {"id": "a", "title": "Fix login", "status": "needsYou", "activity": "Editing", "thread": "thread-1",
                "wait": null, "cutIn": false, "createdAt": 1, "startedAt": 5, "endedAt": null, "result": ""},
            {"id": "b", "status": "waiting", "thread": null, "wait": {"kind": "behind", "ahead": 2}, "cutIn": true},
            {"id": "c", "status": "failed", "thread": "thread-2", "startedAt": 5, "endedAt": 9, "result": "it could not start"},
        ]));
        assert_eq!(listed.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(), ["a", "b", "c"]);
        let [a, b, c] = &listed[..] else { panic!("three tasks") };
        assert_eq!(
            (a.status, a.thread.as_deref(), a.wait, a.started_at),
            (WorkStatus::NeedsYou, Some("thread-1"), None, Some(5))
        );
        assert_eq!(
            (b.status, b.thread.as_deref(), b.wait, b.cut_in),
            (WorkStatus::Waiting, None, Some(Wait::Behind { ahead: 2 }), true)
        );
        assert_eq!((c.status, c.ended_at, c.result.as_str()), (WorkStatus::Failed, Some(9), "it could not start"));
        assert!(a.status.live() && !b.status.live() && c.status.ended());

        let parse = |v: Value| Threads::parse(Some(&v));
        assert_eq!(Threads::parse(None), None, "a host from before the box");
        assert_eq!(parse(Value::Null), Some(Threads::Unlimited), "no ceiling");
        assert_eq!(
            (parse(json!(2)), parse(json!(0)), parse(json!(200))),
            (Some(AtMost(2)), Some(AtMost(1)), Some(AtMost(99)))
        );
        assert_eq!(parse(json!("many")), None);
        assert_eq!(
            (threads_at_once(None), threads_at_once(Some(AtMost(1))), threads_at_once(Some(Threads::Unlimited))),
            (Some(3), Some(1), None),
            "no maxThreads from the host counts 3"
        );
        let three = work(&["working", "needsYou", "working", "waiting"]);
        assert!(
            can_cut_in(&three, None)
                && !can_cut_in(&three, Some(AtMost(4)))
                && can_cut_in(&three[1..], Some(AtMost(2)))
        );
        assert!(!can_cut_in(&three[..3], None), "nothing waits");
        assert!(!can_cut_in(&three, Some(Threads::Unlimited)), "no ceiling: never full");
        assert_eq!(
            (
                Threads::Unlimited.toggled(),
                AtMost(6).toggled(),
                AtMost(5).typed(Some(2), 99),
                AtMost(5).typed(None, 99)
            ),
            (AtMost(3), Threads::Unlimited, AtMost(52), AtMost(1))
        );
        assert_eq!((Threads::Unlimited.to_wire(), AtMost(4).to_wire()), (Value::Null, json!(4)));
    }

    #[test]
    fn a_working_thread_says_what_it_does_between_turns_as_its_host_decides() {
        let line = |phase: Value, awaiting: Value| {
            let mut v = json!({"id": "i", "status": "working", "activity": "Reading files"});
            v["phase"] = phase;
            v["awaiting"] = awaiting;
            WorkTask::parse(&v).expect("a task").line()
        };
        assert_eq!(line(json!("background"), Value::Null), "In the background");
        assert_eq!(line(json!("awaiting"), json!("chat")), "Waiting for the chat's answer");
        assert_eq!(line(json!("awaiting"), json!("resend")), "Waiting to resend");
        assert_eq!(line(json!("settling"), Value::Null), "Writing its report");
        assert_eq!(line(json!("turn"), Value::Null), "Reading files", "a turn's activity says more");
        assert_eq!(line(json!("future"), Value::Null), "Reading files", "one this terminal doesn't know");
    }

    #[test]
    fn a_task_waiting_for_a_limit_says_when_it_resends_and_a_pinned_one_on_a_fallback_parses() {
        let at = crate::store::now_ms() + 3_600_000;
        let waits = |status: &str| {
            let mut v = task("a", status);
            v["wait"] = json!({"kind": "limitReset", "at": at});
            WorkTask::parse(&v).expect("a task")
        };
        let when = crate::tui::view::when_future(at);
        assert_eq!(waits("waiting").line(), format!("Waiting: resends at {when}"));
        assert_eq!(waits("working").line(), format!("Waiting: resends at {when}"), "its thread holds it meanwhile");
        assert_ne!(waits("stopped").line(), waits("waiting").line(), "an ended task says how it ended");
        let mut boxed = work(&["working", "working", "working"]);
        boxed.push(waits("waiting"));
        assert!(!can_cut_in(&boxed, None), "a freed thread wouldn't start it before the reset");

        let mut v = task("p", "working");
        v["pinned"] = true.into();
        v["fallback"] = json!({"step": 1, "agent": "codex", "loginProfile": null, "model": null,
            "head": {"agent": "claude", "loginProfile": "a1"}, "headRest": {"until": at, "reason": "usageLimit"},
            "headBack": false});
        let pinned = WorkTask::parse(&v).expect("a task");
        assert!(pinned.pinned);
        assert_eq!(
            pinned.fallback,
            Some(ThreadFallback {
                agent: "codex".into(),
                login_profile: None,
                head_agent: "claude".into(),
                head_login_profile: Some("a1".into()),
                model: None,
                head_model: None,
                head_rest: Some((at, crate::agent::fallback::Reason::UsageLimit)),
                head_back: false,
            })
        );
        let own = WorkTask::parse(&task("o", "working")).expect("a task");
        assert!(!own.pinned && own.fallback.is_none() && own.limit_reset().is_none());
    }

    #[test]
    fn a_source_and_a_worktree_parse_and_set_what_a_task_may_do() {
        let with = |status: &str, more: Value| {
            let mut v = task("a", status);
            v.as_object_mut().expect("an object").extend(more.as_object().cloned().unwrap_or_default());
            WorkTask::parse(&v).expect("a task")
        };
        let source = |source: Value| with("working", json!({"source": source})).source;
        assert_eq!(source(json!({"kind": "routine", "id": "r1"})), Some(Source::Routine));
        assert_eq!(source(json!({"kind": "request", "id": "mika"})), Some(Source::Request));
        assert_eq!(
            (source(Value::Null), source(json!({"kind": "webhook"}))),
            (None, None),
            "absent or unknown: the bot's own"
        );
        let folder = |more: Value| with("working", more).folder;
        assert_eq!(
            folder(json!({"folder": "/home/me/bot", "remote": {"computer": "vps", "path": "/srv/app"}})),
            Some(Folder::Remote("vps:/srv/app".into())),
            "a thread working on another computer names it there"
        );
        let made = json!({"computer": "vps", "path": "/srv/app", "worktree": true,
            "made": {"path": "/srv/app-wt", "cwd": "/srv/app-wt/web", "branch": "codync/x"}});
        assert_eq!(folder(json!({"remote": made})), Some(Folder::Remote("vps:/srv/app-wt/web".into())));
        assert_eq!(folder(json!({"folder": "/p/app"})), Some(Folder::Path("/p/app".into())));
        let branch = |worktree: Value| with("working", json!({"worktree": worktree})).branch;
        assert_eq!(branch(json!({"branch": "codync/fix-login", "path": "/w"})).as_deref(), Some("codync/fix-login"));
        assert_eq!(branch(Value::Null), None);

        let routine = json!({"source": {"kind": "routine", "id": "r1"}});
        let request = json!({"source": {"kind": "request", "id": "mika"}});
        let retries = |status: &str, more: &Value| with(status, more.clone()).can_retry();
        assert!(retries("failed", &Value::Null) && retries("stopped", &routine), "a routine's task runs it again");
        assert!(!retries("failed", &request), "the asking bot has its answer");
        assert!(!retries("done", &Value::Null) && !retries("working", &Value::Null));
        let gives = |status: &str, more: &Value| with(status, more.clone()).gives_way();
        assert!(gives("working", &Value::Null) && gives("needsYou", &Value::Null));
        assert!(!gives("working", &routine) && !gives("working", &request) && !gives("waiting", &Value::Null));

        // Cutting in needs every thread busy, a task that gives way, and a first in line a freed thread would start.
        let boxed = |tasks: Vec<Value>| WorkTask::list(&Value::Array(tasks));
        let own = || task("w", "working");
        let run = || {
            let mut v = task("r", "working");
            v["source"] = json!({"kind": "routine", "id": "r1"});
            v
        };
        let waits = |kind: &str| {
            let mut v = task("q", "waiting");
            v["wait"] = json!({"kind": kind});
            v
        };
        assert!(can_cut_in(&boxed(vec![own(), waits("next")]), Some(AtMost(1))));
        assert!(!can_cut_in(&boxed(vec![run(), waits("next")]), Some(AtMost(1))), "a routine's run never gives way");
        assert!(can_cut_in(&boxed(vec![run(), own(), waits("next")]), Some(AtMost(2))));
        assert!(!can_cut_in(&boxed(vec![own(), waits("after")]), Some(AtMost(1))), "it follows unfinished work");
        assert!(!can_cut_in(&boxed(vec![own(), waits("usage")]), Some(AtMost(1))), "it waits for usage");
        assert!(!can_cut_in(&boxed(vec![own(), waits("next")]), Some(AtMost(2))), "a thread is free");
        assert!(boxed(vec![waits("next")])[0].open() && !with("done", Value::Null).open());
    }

    #[test]
    fn a_waiting_task_says_why_it_waits() {
        let waits = |wait: Value, cut_in: bool| {
            let mut v = task("a", "waiting");
            v["wait"] = wait;
            v["cutIn"] = cut_in.into();
            WorkTask::parse(&v).expect("a task").line()
        };
        assert_eq!(waits(json!({"kind": "next"}), false), "Next up");
        assert_eq!(waits(json!({"kind": "behind", "ahead": 3}), false), "3 ahead");
        assert_eq!(waits(json!({"kind": "after"}), false), "Follows what it works on");
        assert_eq!(waits(json!({"kind": "usage"}), false), "Waiting: usage near limit");
        let named = json!({"kind": "usage", "agent": "Claude Code"});
        assert_eq!(waits(named, false), "Waiting: Claude Code usage near limit");
        assert_eq!(waits(Value::Null, false), "Waiting", "no reason");
        assert_eq!(waits(json!({"kind": "tomorrow"}), false), "Waiting", "a reason of a newer host");
        assert_eq!(waits(json!({"kind": "next"}), true), "Was cut in on; starts again");

        let ended = |status: &str, result: &str| {
            let mut v = task("a", status);
            v["result"] = result.into();
            WorkTask::parse(&v).expect("a task").line()
        };
        assert_eq!(ended("failed", "it could not start"), "it could not start");
        assert_eq!((ended("stopped", ""), ended("done", "All fixed.")), ("Stopped".to_owned(), "Done".to_owned()));
    }

    #[test]
    fn the_line_says_what_the_capsule_says() {
        let line = |statuses: &[&str]| Background::of(&work(statuses)).map(|b| (b.what, b.needs_you));
        assert_eq!(Background::of(&[]), None);
        assert_eq!(line(&["done", "failed", "stopped"]), None, "nothing live or waiting");
        assert_eq!(line(&["working"]), Some(("Fix login".into(), false)), "one working, no step yet: its title");
        assert_eq!(line(&["working", "working"]), Some(("2 working".into(), false)));
        assert_eq!(line(&["working", "waiting"]), Some(("1 working · 1 waiting".into(), false)));
        assert_eq!(
            line(&["working", "working", "waiting", "waiting", "waiting", "done"]),
            Some(("2 working · 3 waiting".into(), false))
        );
        assert_eq!(line(&["waiting", "waiting"]), Some(("2 waiting".into(), false)), "all of them wait");
        assert_eq!(line(&["needsYou"]), Some(("Needs you".into(), true)));
        assert_eq!(line(&["working", "needsYou"]), Some(("Needs you · 1 working".into(), true)));
        assert_eq!(line(&["waiting", "needsYou"]), Some(("Needs you · 1 waiting".into(), true)));
        assert_eq!(
            line(&["working", "needsYou", "waiting", "working"]),
            Some(("Needs you · 2 working · 1 waiting".into(), true))
        );

        let mut one = task("a", "working");
        one["activity"] = "Reading files".into();
        one["startedAt"] = 5.into();
        let quiet = Background::of(&WorkTask::list(&json!([one]))).expect("one working task");
        assert_eq!(quiet.since, None, "nothing of it runs: no time, never the task's whole time");
        one["activeSince"] = 8.into();
        let alone = Background::of(&WorkTask::list(&json!([one, task("old", "done")]))).expect("one working task");
        assert_eq!((alone.what.as_str(), alone.since, alone.stops.as_deref()), ("Reading files", Some(8), Some("a")));
        let stops = |statuses: &[&str]| Background::of(&work(statuses)).and_then(|b| b.stops);
        assert_eq!(stops(&["waiting", "needsYou"]).as_deref(), Some("1"), "the one task a thread has");
        assert_eq!((stops(&["working", "working"]), stops(&["waiting"])), (None, None), "several, or none");
        assert_eq!(Background::of(&work(&["working", "waiting"])).and_then(|b| b.since), None, "counted: no time");
    }

    #[test]
    fn the_thread_shows_its_cards_sign_in_files_voice_notes_and_artifacts() {
        let shared = |kind: &str, data: Value| {
            let e = Entry::parse(&json!({"id": "c", "botId": "b", "seq": 1, "kind": kind, "turn": 1, "data": data}));
            is_shared(&e.expect("an entry").1)
        };
        assert!(shared("permission", json!({"status": "answered", "title": "npm test"})), "answered or not");
        assert!(shared("notice", json!({"decision": true, "status": "expired", "question": "Squash?"})));
        let sign_in = |kind: &str| {
            let request = json!({"kind": kind, "status": "pending", "title": "Kimi Code"});
            shared("notice", json!({"text": "Needs you to sign in.", "connectionRequest": request}))
        };
        assert!(sign_in("agent"));
        assert!(!sign_in("oauth"), "a connector's card is not a thread's");
        let file = json!({"id": "f", "name": "log.txt", "size": 3});
        assert!(shared("agent", json!({"final": true, "files": [file]})));
        assert!(shared("agent", json!({"final": true, "voiceNote": true, "text": "Hi"})));
        assert!(shared("agent", json!({"final": true, "artifact": {"id": "a", "title": "Plan"}})));
        assert!(!shared("agent", json!({"text": "Just words", "final": true})));
        assert!(!shared("notice", json!({"text": "A notice"})));
    }

    #[test]
    fn the_sections_put_what_needs_you_first_and_keep_the_hosts_order() {
        let listed = work(&["working", "needsYou", "waiting", "done", "waiting", "stopped"]);
        let sections = Sections::of(&listed);
        let ids = |tasks: &[&WorkTask]| tasks.iter().map(|i| i.id.clone()).collect::<Vec<_>>().join(" ");
        assert_eq!(
            (ids(&sections.threads), ids(&sections.waiting), ids(&sections.recent)),
            ("1 0".into(), "2 4".into(), "3 5".into())
        );
    }
}
