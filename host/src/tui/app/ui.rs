//! The screen's state: panes, overlays and their forms, and where clicks land.

use crate::analytics::reported::{LevelPick, Unfolded};
use crate::store::LimitKey;
use ratatui::layout::Rect;
use std::collections::BTreeMap;
use std::time::Instant;

use super::super::manage::{
    AgentSetup, AllWork, AnalyticsSheet, ComputerPage, CutIn, DetailsPage, DevServersSheet, Fields, Gear, KeyImport,
    Library, Market, MemorySheet, NetworkSheet, RoutineForm, Scroll, SkillSheet, ThreadSheet, WorkflowSheet,
};
use super::{Editor, KofiSheet, Mark, ProjectFilesSheet, WhatsNew};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Focus {
    Roster,
    Chat,
}

/// Width class, set by the last draw.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Width {
    /// < 80 columns: roster and chat are separate pages.
    Narrow,
    /// 80–99: compact roster.
    Mid,
    /// ≥ 100.
    Wide,
}

pub const FILTERS: [(&str, Option<Mark>); 5] = [
    ("All", None),
    ("Needs you", Some(Mark::Need)),
    ("Working", Some(Mark::Work)),
    ("Unread", Some(Mark::Unread)),
    ("Error", Some(Mark::Error)),
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    NewBot,
    NewGroup,
    Market,
    Memory,
    Details,
    Library,
    NewSession,
    RefreshAgents,
    Pair,
    Network,
    Usage,
    CheckUpdate,
    Analytics,
    AboutAnalytics,
    AutoOrder,
    /// "Resend when the limit resets" (`setAutoResend`).
    AutoResend,
    /// "Delete old threads" set to these days (0: keep forever).
    ThreadKeep(u32),
    /// "Notifications" set to this level on this terminal.
    NotifyLevel(LevelPick),
    ComputerName,
    ResetCredentials,
    Language,
    ThinkingDetails,
    RoutineRuns,
    Keys,
    McpAccess,
    Appearance(super::super::appearance::Appearance),
}

pub const ACTIONS: [(&str, &str, Action); 34] = [
    ("New bot…", "n", Action::NewBot),
    ("New group chat…", "m", Action::NewGroup),
    ("Marketplace: agents, connectors, skills…", "A", Action::Market),
    ("Memory of this bot…", "M", Action::Memory),
    ("Details of this bot…", "R", Action::Details),
    ("Library of this bot…", "L", Action::Library),
    ("New session for this bot…", "", Action::NewSession),
    ("Refresh agents", "", Action::RefreshAgents),
    ("Move active bots to the top", "", Action::AutoOrder),
    ("Resend when the limit resets", "", Action::AutoResend),
    // Each choice its own row, as the apps' menus offer them: nothing changes on the way to another. `palette_label`
    // adds the choice.
    ("Delete old threads", "", Action::ThreadKeep(0)),
    ("Delete old threads", "", Action::ThreadKeep(7)),
    ("Delete old threads", "", Action::ThreadKeep(30)),
    ("Delete old threads", "", Action::ThreadKeep(90)),
    ("Notifications", "", Action::NotifyLevel(LevelPick::Off)),
    ("Notifications", "", Action::NotifyLevel(LevelPick::All)),
    ("Notifications", "", Action::NotifyLevel(LevelPick::Important)),
    ("Notifications", "", Action::NotifyLevel(LevelPick::Needed)),
    ("Computer name", "", Action::ComputerName),
    ("Pair phone…", "P", Action::Pair),
    ("Network: your other computers…", "N", Action::Network),
    ("MCP access: apps that drive this computer…", "", Action::McpAccess),
    ("Usage", "U", Action::Usage),
    ("Check for updates", "", Action::CheckUpdate),
    ("Share usage analytics", "", Action::Analytics),
    ("About usage analytics", "", Action::AboutAnalytics),
    ("Reset saved credentials…", "", Action::ResetCredentials),
    ("Appearance", "", Action::Appearance(super::super::appearance::Appearance::System)),
    ("Appearance", "", Action::Appearance(super::super::appearance::Appearance::Light)),
    ("Appearance", "", Action::Appearance(super::super::appearance::Appearance::Dark)),
    ("App language…", "", Action::Language),
    ("Show thinking details", "", Action::ThinkingDetails),
    ("Show routine runs", "", Action::RoutineRuns),
    ("Keys", "?", Action::Keys),
];

pub enum GotoItem {
    Bot(String),
    Action(Action),
    /// Shows a hidden bot in the roster again.
    Unhide(String),
}

pub struct Goto {
    pub query: Editor,
    pub filter: usize,
    pub cursor: usize,
}

/// Which memory a both-memories confirmation turns on.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BothOn {
    /// The harness's own, beside Codync's.
    Harness,
    /// Codync's, back on beside the harness's own.
    Codync,
}

impl BothOn {
    /// The `updateBot` field it sets.
    pub fn key(self) -> &'static str {
        match self {
            Self::Harness => "harnessMemory",
            Self::Codync => "codyncMemory",
        }
    }
}

pub enum ConfirmAct {
    Delete(String),
    NewSession(String),
    /// Turns on one of a bot's two memories beside the other: asked first, as it leaves both on.
    KeepBothMemories {
        bot: String,
        turn_on: BothOn,
    },
    /// Deletes a memory note, over the content with hash `base`.
    DeleteMemoryFile {
        bot: String,
        shared: bool,
        file: String,
        base: Option<String>,
    },
    DeleteRoutine(String, String),
    /// What this bot keeps in its browser.
    StopBrowser(serde_json::Value),
    DeleteBrowserData(String),
    RotateRoutineKey(String, String),
    RemoveConnector(String),
    RemoveSkill(String),
    /// Asks again before deleting every credential saved on this computer: it's dangerous and final.
    ResetCredentials,
    /// Deletes them (`resetCredentials`).
    DeleteCredentials,
    /// Stops one task of a bot's box.
    StopWork {
        bot: String,
        task: String,
    },
    /// Asks another computer for more for a cloud computer's bot (`setBotComputer`'s body).
    CloudAccess(serde_json::Value),
    /// Runs the threads outside apps start on the bot without a sandbox.
    AppsBare(String),
    DeleteWorkflow(String),
    RejectWorkflowStep(String),
    /// Takes `bot`'s chat back to the user's message `entry` (`rewind`).
    Rewind {
        bot: String,
        entry: String,
    },
}

pub struct Confirm {
    pub title: String,
    pub detail: String,
    pub note: String,
    pub button: &'static str,
    pub act: ConfirmAct,
    /// How far down what it says shows, in a window too short for all of it.
    pub scroll: Scroll,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum NewBotField {
    Name,
    Color,
    Shape,
}

/// A new bot: a name (optional: the host names it after its first conversations) and its looks.
/// Everything else takes the defaults and is changed afterwards in Settings.
pub struct NewBot {
    pub name: Editor,
    pub color: usize,
    pub shape: usize,
    pub field: NewBotField,
    pub error: Option<String>,
    pub saving: bool,
}

#[derive(Clone)]
pub struct Dir {
    pub name: String,
    pub path: String,
    pub git: bool,
}

#[derive(PartialEq, Eq)]
pub enum FolderMode {
    Recent,
    Browse,
    Path,
}

pub struct FolderPicker {
    pub request_id: String,
    pub mode: FolderMode,
    pub recent: Vec<Dir>,
    pub remembers: bool,
    pub busy: bool,
    pub path: String,
    pub parent: Option<String>,
    pub dirs: Vec<Dir>,
    pub query: Editor,
    pub cursor: usize,
    pub error: Option<String>,
}

pub use crate::store::{AVATAR_COLORS as COLORS, AVATAR_SHAPES as SHAPES};

/// What each of `COLORS` is called, the other apps' phrases.
pub const COLOR_NAMES: [&str; COLORS.len()] =
    ["Black", "Brown", "Red", "Orange", "Yellow", "Green", "Cyan", "Blue", "Violet", "Magenta", "Gray"];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Field {
    Name,
    Instructions,
    Agent,
    /// Which of the agent's logins the bot runs on; only for an agent that can have login profiles.
    LoginProfile,
    Model,
    ModelOptions,
    /// Fast mode, the chat's or with Thread settings on the threads'.
    Fast(Scope),
    Fallbacks,
    SelfFallbacks,
    /// Thread settings: the bot's threads run on an agent of their own; only on a host that has it.
    ThreadSettings,
    /// With Thread settings on, the agent its threads run on.
    ThreadAgent,
    /// With Thread settings on, the threads' fallbacks.
    ThreadFallbacks,
    /// The folders its threads work in, the first its default; only on a host with projects (`hello.projects`).
    Projects,
    /// Whether the chat uses its default project's agent config, and how each file reaches it; only for a bot whose
    /// `projectSettings` isn't null. Answers at once (`setProjectSettings`), not on save.
    ProjectSettings,
    /// The picked git project's shared folders; only on a host that fills worktrees (`hello.worktreeFill`).
    SharedFolders,
    /// When a thread gets a worktree; only on a host with projects, for a bot with a project in a git repository.
    WorktreeMode,
    /// Its project folder or its own (an older host); on a host with projects, its home, read only.
    Folder,
    /// What holds the bot (`sandbox`); this and the two after it change at once (`setBotSandbox`), not on save.
    Sandbox,
    /// The folders it may change, while Codync's sandbox holds it.
    SandboxFolders,
    /// Where it may connect to, while Codync's sandbox holds it; the domains it may reach and this computer's ports,
    /// where that is limited.
    SandboxNetwork,
    SandboxDomains,
    SandboxPorts,
    /// Threads outside apps start on it stay isolated.
    AppThreads,
    /// The most threads it runs at once; only on a host that sends `maxThreads`.
    MaxThreads,
    /// A worktree per thread; only for a bot in a git repository, on a host that sends `threadWorktrees`.
    ThreadWorktrees,
    /// Usage limits: one thread at a time near the usage limit, and from what percent; only on a host that sends
    /// `slowNearLimit`.
    SlowNearLimit,
    /// Usage limits: bot-to-bot work pauses near the usage limit, and from what percent; only on a host that sends
    /// `pauseNearLimit`.
    PauseNearLimit,
    /// One of the bot's limits (`limits`), on or off and its number; only on a host that sends it.
    Limit(LimitKey),
    /// Allow the agent's own session messaging (`agentMessaging`), last in the Limits; only for an agent that has one
    /// Codync can close (the host sends `null` otherwise).
    AgentMessaging,
    /// The agent's mode, which alone says how the bot (or with Thread settings its threads) is approved; in the
    /// agent's section, after Fast mode.
    Permissions(Scope),
    /// When Codync summarizes the chat's (or with Thread settings the threads') conversation.
    Compaction(Scope),
    /// Compact while idle (`idleCompaction`), after the chat's Summarize; only where Codync summarizes its chats.
    IdleCompaction,
    /// How long the chat is idle first (`idleCompactionAfter`) and from what size on (`idleCompactionSize`), after
    /// Compact while idle, while it is on; only on a host that has them.
    Idle(super::IdlePart),
    /// Keep the cache warm (`cacheWarming`), after Compact while idle; only for an agent that sends keep-warm pings.
    CacheWarming,
    Notify,
    NotifyLevel,
    Computer,
    Browser,
    Team,
    Network,
    Assistants,
    Color,
    Shape,
    HarnessMcp,
    Connectors,
    Skills,
}

/// Whose settings a field edits: the chat's, or with Thread settings on its threads' (`threadMode`, `threadFastMode`,
/// `threadCompaction`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Scope {
    Chat,
    Threads,
}

pub const FIELDS: [Field; 59] = [
    Field::Name,
    Field::Instructions,
    Field::Agent,
    Field::LoginProfile,
    Field::Model,
    Field::ModelOptions,
    Field::Fast(Scope::Chat),
    // Between Fast mode and Permissions, as in the middle of the apps' model panel footer: Claude Code and Codex
    // compact there too.
    Field::Compaction(Scope::Chat),
    Field::IdleCompaction,
    Field::Idle(super::IdlePart::Time),
    Field::Idle(super::IdlePart::Size),
    Field::CacheWarming,
    Field::Permissions(Scope::Chat),
    Field::Fallbacks,
    Field::SelfFallbacks,
    Field::ThreadSettings,
    Field::ThreadAgent,
    // The threads' own, in the chat's order.
    Field::Fast(Scope::Threads),
    Field::Compaction(Scope::Threads),
    Field::Permissions(Scope::Threads),
    Field::ThreadFallbacks,
    Field::Projects,
    Field::ProjectSettings,
    Field::SharedFolders,
    Field::WorktreeMode,
    Field::Folder,
    Field::ThreadWorktrees,
    Field::Sandbox,
    Field::SandboxFolders,
    Field::SandboxNetwork,
    Field::SandboxDomains,
    Field::SandboxPorts,
    Field::AppThreads,
    // Limits: the bot's brakes, together (docs/features/usage-limits.md#usage-brakes): near the usage limit, then on
    // work without the user. A group's are in its own form.
    Field::MaxThreads,
    Field::SlowNearLimit,
    Field::PauseNearLimit,
    Field::Limit(LimitKey::BackgroundNearLimit),
    Field::Limit(LimitKey::WaitingRequests),
    Field::Limit(LimitKey::WaitingTasks),
    Field::Limit(LimitKey::ConversationRounds),
    Field::Limit(LimitKey::FollowUpChain),
    Field::Limit(LimitKey::WaitingFollowUps),
    Field::Limit(LimitKey::RoutineQueue),
    Field::Limit(LimitKey::CreatedBots),
    Field::Limit(LimitKey::CreatedRoutines),
    Field::Limit(LimitKey::WatchdogWakes),
    Field::AgentMessaging,
    Field::Notify,
    Field::NotifyLevel,
    Field::Computer,
    Field::Browser,
    Field::Team,
    Field::Network,
    Field::Assistants,
    Field::Color,
    Field::Shape,
    Field::HarnessMcp,
    Field::Connectors,
    Field::Skills,
];

pub struct Toggle {
    pub id: String,
    pub name: String,
    pub on: bool,
}

/// How a conversation runs on its agent, the chat's or the threads': what Fast mode, Summarize and Permissions edit.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Runs {
    /// Permissions: the agent's mode (`codync_agent::modes`).
    pub mode: Option<String>,
    pub fast: bool,
    /// `None`: Codync doesn't summarize this agent's chats.
    pub compaction: Option<codync_mem::compaction::Threshold>,
    /// The digits of a size being typed, in thousands of tokens.
    pub compaction_typed: String,
}

pub struct Form {
    pub bot_id: String,
    pub name: Editor,
    pub instructions: Editor,
    pub backend: String,
    /// The login profile it runs on; `None`: the computer's own sign-in.
    pub login_profile: Option<String>,
    pub model: Editor,
    /// Model settings (effort, fast…) and the model they were picked for.
    pub model_options: (String, BTreeMap<String, String>),
    /// The chat's Fast mode, Permissions and Summarize.
    pub chat: Runs,
    /// Agents that carry on, in order, when the bot's own can't answer.
    pub fallbacks: Vec<crate::store::Fallback>,
    pub self_fallbacks: bool,
    /// The host has Thread settings.
    pub has_thread_settings: bool,
    /// With Thread settings on, the agent the threads run on; `None`: off.
    pub thread_agent: Option<crate::store::Fallback>,
    pub thread_fallbacks: Vec<crate::store::Fallback>,
    /// The host has Thread settings' Fast mode, Permissions and Summarize (`hello.threadOptions`).
    pub has_thread_options: bool,
    /// With Thread settings on, the threads' Fast mode, Permissions and Summarize.
    pub threads: Runs,
    pub cwd: String,
    /// The most threads it runs at once; `None`: the host has no event box.
    pub max_threads: Option<super::Threads>,
    /// A worktree per thread; `None`: the host has no worktrees, or the bot's folder is in no git repository, or the
    /// host has projects (`worktree_mode` then).
    pub thread_worktrees: Option<bool>,
    /// One thread at a time near the agent's usage limit; `None`: the host doesn't have the setting.
    pub slow_near_limit: Option<super::Brake>,
    /// Bot-to-bot work pauses near the usage limit; `None`: the host doesn't have the setting.
    pub pause_near_limit: Option<super::Brake>,
    /// `agentMessaging`; `None` where the bot has no such switch.
    pub agent_messaging: Option<bool>,
    pub harness_mcp: Option<bool>,
    /// Its limits, those the host has.
    pub limits: BTreeMap<LimitKey, crate::store::Limit>,
    /// Its projects, the first its default; `None`: the host has no projects.
    pub projects: Option<Vec<String>>,
    pub worktree_mode: crate::store::WorktreeMode,
    /// Per git project, the folders linked into its new worktrees; `None`: the host doesn't fill worktrees.
    pub shared_folders: Option<BTreeMap<String, Vec<String>>>,
    /// The project picked on the Projects field, whose shared folders the next field edits.
    pub project: usize,
    /// A shared folder's name being typed.
    pub shared_name: Editor,
    /// A domain or a port being typed on the sandbox fields.
    pub sandbox_item: Editor,
    pub notify: bool,
    pub notification_level: Option<crate::store::NotificationLevel>,
    pub computer: bool,
    pub browser: bool,
    /// `None`: the host has no Manage the team.
    pub manage_team: Option<bool>,
    /// `None`: the host has no per-bot network switches.
    pub offered_to_network: Option<bool>,
    pub reachable_by_assistants: Option<bool>,
    /// `None` until the agent has told its window.
    pub compaction_sizes: Option<codync_mem::compaction::Sizes>,
    /// Where the agent compacts on its own by the user's settings, shown beside Auto.
    pub agent_compact_size: Option<u64>,
    /// Compact while idle; `None` where Codync doesn't summarize the bot's chats.
    pub idle_compaction: Option<super::AgentSwitch>,
    /// What it runs: the agent's own compact command, or `None` for a new session with a summary.
    pub idle_compaction_via: Option<String>,
    /// Its time and size; `None` for a host without them.
    pub idle_choices: Option<super::IdleChoices>,
    /// Keep the cache warm; `None` for an agent without keep-warm pings.
    pub cache_warming: Option<super::AgentSwitch>,
    pub color: usize,
    pub shape: usize,
    pub connectors: Vec<Toggle>,
    pub skills: Vec<Toggle>,
    pub field: usize,
    /// Cursor inside the connector / skill toggles, the model options or the fallbacks.
    pub sub: usize,
    pub error: Option<String>,
    pub saving: bool,
    /// The settings as opened, to tell edits apart.
    pub opened: serde_json::Value,
}

impl Form {
    pub fn current(&self) -> Field {
        FIELDS[self.field]
    }

    /// The settings picked for the model now in the field; another model has none yet.
    pub fn model_options(&self) -> Option<&BTreeMap<String, String>> {
        (self.model_options.0 == self.model.text.trim()).then_some(&self.model_options.1)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum GroupField {
    Name,
    About,
    /// One of the group's limits (`groupRounds`, `groupReplies`); an edited group's, on a host that has it.
    Limit(LimitKey),
    Bots,
}

/// A group's limits, in the order its form shows them.
pub const GROUP_LIMITS: [LimitKey; 2] = [LimitKey::GroupRounds, LimitKey::GroupReplies];

impl GroupForm {
    /// Its fields in order: a new group has no About (it is written afterwards, in the editor) and no limits.
    pub fn fields(&self) -> Vec<GroupField> {
        let about = self.group_id.is_some();
        let limits = GROUP_LIMITS.into_iter().filter(|k| self.limits.contains_key(k)).map(GroupField::Limit);
        [GroupField::Name]
            .into_iter()
            .chain(about.then_some(GroupField::About))
            .chain(limits)
            .chain([GroupField::Bots])
            .collect()
    }

    /// The field `d` (±1) from the current one, wrapping.
    pub(super) fn step(&self, d: isize) -> GroupField {
        let fields = self.fields();
        let i = fields.iter().position(|f| *f == self.field).unwrap_or(0);
        fields[super::cycle(i, d, fields.len())]
    }
}

/// Create a group chat, or rename one and change who's in it.
pub struct GroupForm {
    /// The group being edited; `None` creates one.
    pub group_id: Option<String>,
    pub name: Editor,
    /// What the group is for; sent as `description`, shown to its members. Edited only:
    /// a new group starts without one.
    pub about: Editor,
    /// Picked bot ids, in the order they were picked.
    pub members: Vec<String>,
    /// Its limits, those the host has; none for a new group.
    pub limits: BTreeMap<LimitKey, crate::store::Limit>,
    pub field: GroupField,
    pub cursor: usize,
    pub error: Option<String>,
    pub saving: bool,
}

/// The pair-a-phone sheet's code: on its way, shown (its pairing link, and the short code to type when the
/// Codync cloud holds one), or why none came.
pub enum PairCode {
    /// Opened for a phone asking: only the question shows, and no code is issued, which would wake the relay.
    QuestionOnly,
    Loading,
    Ready {
        url: String,
        short_code: Option<String>,
    },
    Failed(String),
}

/// The keys: what is typed narrows them, the arrows scroll.
#[derive(Default)]
pub struct HelpSheet {
    pub filter: Editor,
    pub scroll: Scroll,
}

pub enum Overlay {
    Goto(Goto),
    Help(HelpSheet),
    LeadAgent(Scroll),
    Confirm(Confirm),
    NewBot(NewBot),
    Folder(FolderPicker),
    Form(Box<Form>),
    /// The files of a bot's Project agent settings, over its form.
    ProjectFiles(ProjectFilesSheet),
    Group(GroupForm),
    /// How far its list is scrolled.
    Usage(Scroll),
    /// Which agents' limits show: the row under the cursor, and whether a move is on its way to the host (the next waits
    /// for its answer).
    UsageChooser {
        row: usize,
        moving: bool,
    },
    Pair(PairCode),
    Memory(MemorySheet),
    /// The transcript of the thread working a task, read-only.
    Thread(ThreadSheet),
    /// A plan thread's plan, over its thread.
    Plan(super::super::manage::PlanSheet),
    /// What a task was given, over its thread or the page its row is on.
    TaskWords(super::super::manage::TaskWordsSheet),
    /// Which working task gives way to the one that cuts in.
    CutIn(CutIn),
    /// Every bot's work on one page.
    AllWork(AllWork),
    /// A bot's dev servers.
    DevServers(DevServersSheet),
    Details(DetailsPage),
    Routine(Box<RoutineForm>),
    /// A bot's Computer page.
    Computer(Box<ComputerPage>),
    Library(Library),
    Gear(Gear),
    Market(Box<Market>),
    Agent(AgentSetup),
    Fields(Box<Fields>),
    /// The login shell's variables an API key login profile can import, over its key form.
    KeyImport(KeyImport),
    Skill(SkillSheet),
    /// An installed connector's page, over the Marketplace sheet.
    Connector(super::super::manage::ConnectorPage),
    Analytics(AnalyticsSheet),
    Network(Box<NetworkSheet>),
    Mcp(Box<super::super::manage::McpSheet>),
    WhatsNew(WhatsNew),
    Browsers {
        row: usize,
        details: Option<(String, serde_json::Value)>,
    },
    Workflows(Box<WorkflowSheet>),
    Kofi(KofiSheet),
}

pub struct Toast {
    pub text: String,
    pub need: bool,
    pub until: Instant,
}

#[derive(Clone)]
pub enum Click {
    LeadAgent,
    Bot(String),
    Option {
        entry: String,
        option: String,
    },
    Filter(usize),
    Composer,
    /// The working line: unfolds or folds the turn's steps.
    Steps,
    /// A conversation's capsule, by its entry.
    Capsule(String),
    /// The line of answered requests that starts with this one.
    Requests(String),
    /// A line that stands for `count` rows it opens in place, by what `App::opened` has it under.
    Fold {
        id: String,
        what: Unfolded,
        count: usize,
    },
    /// The thread whose question the chat's row tells of, by its bot and its task's id.
    ThreadAsk {
        bot: String,
        task: String,
    },
    /// The port in the chat's header: opens the bot's dev servers.
    DevServers,
    /// A section's label (its name): folds or unfolds it, like `z`.
    Section(String),
    /// The Hidden section's label: folds or unfolds it.
    Hidden,
}

#[derive(Default)]
pub struct Hits {
    pub roster: Rect,
    pub chat: Rect,
    pub clicks: Vec<(Rect, Click)>,
}
