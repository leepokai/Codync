//! Row and wire types: bot configs, lanes, entries and their kinds.

use super::limits::Limits;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

/// How much a device, or a bot on every device, receives alerts for. Off isn't one: that device unregisters.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum NotificationLevel {
    All,
    /// What the user waits for and what needs them.
    Important,
    /// Only what needs the user (questions, approvals, sign-ins, failures).
    Needed,
}

/// Transcript entry kinds (the `kind` column / wire field).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntryKind {
    User,
    Agent,
    Thought,
    Tool,
    Plan,
    Permission,
    Notice,
}

impl EntryKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::User => "user",
            Self::Agent => "agent",
            Self::Thought => "thought",
            Self::Tool => "tool",
            Self::Plan => "plan",
            Self::Permission => "permission",
            Self::Notice => "notice",
        }
    }
}

/// A roster row is an agent bot or a group chat of bots (wire values `agent` / `group`).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum BotKind {
    #[default]
    Agent,
    /// Several bots and the user in one conversation; it has no agent of its own (see `group`).
    Group,
}

/// What makes a group the conversation of two bots (`chat::team::conversation`): one a `send_message` request opened.
/// It isn't listed with the bots; each side's chat links to it.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct Conversation {
    /// The other side when it isn't one of this computer's bots (a bot on another computer, a coding agent's session,
    /// the cloud assistant): the group's only member is then this computer's bot.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub peer: Option<Peer>,
    /// The task a bot handed its thread with `add_task`, which opened this conversation between them; later tasks of
    /// that thread are messages in it (docs/features/conversations.md#data-model).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
}

/// The computer that owns a group which bots of this one take part in: it has the transcript and says whose turn it is.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct GroupOwner {
    /// This computer's id for the network the two share.
    pub network: String,
    /// That computer's key, which its connection proves.
    pub key: String,
    /// What the network calls it.
    pub computer: String,
    /// The group's id there.
    pub group: String,
}

/// A bot of another of the user's computers in a group of this one (`chat::group::across::members`).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct RemoteMember {
    /// What it goes by in the group, also as its messages' `author`: its address when it was added (`reviewer@desk`).
    pub id: String,
    /// This computer's id for the network the two share.
    #[serde(default)]
    pub network: String,
    /// Its computer's key, which that one's connection proves.
    #[serde(default)]
    pub key: String,
    /// What the network calls that computer.
    #[serde(default)]
    pub computer: String,
    /// What its computer knows it by: its address name, then the id that one answered with.
    #[serde(default)]
    pub bot: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub about: String,
    #[serde(flatten, default)]
    pub face: Face,
    #[serde(default)]
    pub state: Invited,
}

/// How a bot of another computer is drawn: as it is there, or until that one said, as [`Face::of`] picks.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct Face {
    pub avatar_color: String,
    pub avatar_shape: String,
}

impl Face {
    /// One for whatever goes by `address`, always the same.
    pub fn of(address: &str) -> Self {
        let sum: usize = address.bytes().map(usize::from).sum();
        let (color, shape) = (AVATAR_COLORS[sum % AVATAR_COLORS.len()], AVATAR_SHAPES[sum % AVATAR_SHAPES.len()]);
        Self { avatar_color: color.to_owned(), avatar_shape: shape.to_owned() }
    }

    /// This one, where another computer sent one that can be drawn; else `other`.
    pub fn or(self, other: Self) -> Self {
        let known =
            AVATAR_COLORS.contains(&self.avatar_color.as_str()) && AVATAR_SHAPES.contains(&self.avatar_shape.as_str());
        if known { self } else { other }
    }
}

/// How far a [`RemoteMember`] is from taking part.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Invited {
    /// Its computer hasn't heard of it yet: it was away.
    #[default]
    Asking,
    /// The user has to allow it there.
    Pending,
    Allowed,
}

impl RemoteMember {
    /// It as a side of the group's rounds, which know a side by its bot's setup. It has no agent here.
    pub fn as_side(&self) -> BotConfig {
        let Face { avatar_color, avatar_shape } = &self.face;
        let side = serde_json::json!({"id": self.id, "name": self.name, "description": self.about,
            "avatarColor": avatar_color, "avatarShape": avatar_shape});
        serde_json::from_value(side).expect("a bot needs an id and a name")
    }

    /// The bot and where it is, as another side reads of it.
    // interface-text-ok: a name, which only an agent reads
    pub fn named(&self) -> String {
        format!("{} on {}", self.name, self.computer)
    }
}

/// An agent elsewhere, as a conversation names it: its entries' `author` is `id`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Peer {
    pub id: String,
    pub name: String,
    /// How this computer's access rules name it, read again at each turn of the bot's side session; none (a row an
    /// older host made, until its next request) reads as Ask.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rule: Option<PeerRule>,
}

/// Who a peer is to this computer's access rules.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum PeerRule {
    /// An agent on another computer of a network, and the cloud assistant's client when it wrote through it (empty
    /// from an older computer, which names none).
    #[serde(rename_all = "camelCase")]
    Computer {
        network: String,
        computer: String,
        agent: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cloud: Option<String>,
    },
    /// An outside app, a coding agent's session or a cloud assistant here, by its rows' `from` word
    /// (`access::Sender::word`).
    Sender { from: String },
}

/// A bot's answer about one project's agent config (`BotConfig::project_settings`).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ProjectChoice {
    /// The project it was asked about: an answer counts only while it is the default project.
    pub project: String,
    /// The chat uses the project's agent config.
    pub on: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct BotConfig {
    pub id: String,
    #[serde(default)]
    pub kind: BotKind,
    /// A group's bots, in the order they were added.
    #[serde(default)]
    pub members: Vec<String>,
    /// A group that is two bots' conversation; only the host makes one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conversation: Option<Conversation>,
    /// A group another of the user's computers owns, whose `members` are this one's bots in it
    /// (`chat::group::across`); only the host makes one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owned_by: Option<GroupOwner>,
    /// A group's bots of other computers of the user's, beside `members`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub remote_members: Vec<RemoteMember>,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default = "default_color")]
    pub avatar_color: String,
    /// Grok-Bot-style character shape: blob | pebble | squircle | tablet | wedge | hex | cloud | teardrop.
    #[serde(default = "default_shape")]
    pub avatar_shape: String,
    /// Empty for a group.
    #[serde(default)]
    pub backend: String,
    #[serde(default)]
    pub command: Option<String>,
    /// The login profile it runs on (`agent::login_profiles`). None: the default one, the login this computer
    /// already has.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub login_profile: Option<String>,
    /// The bot's own folder (`agent::workspace::path`), always; empty for a group. A thread's: the folder it works
    /// in (a project, a worktree of one, or its bot's own folder).
    #[serde(default)]
    pub cwd: String,
    /// The user's folders the bot sends work to (`hub::projects`): absolute paths, no two alike, the first its
    /// default. Never a thread's or a group's.
    #[serde(default)]
    pub projects: Vec<String>,
    /// The user's answer to using the default project's own agent config in the chat (`agent::project_settings`):
    /// for which project, and yes or no. Only the host and `setProjectSettings` change it, never `updateBot`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_settings: Option<ProjectChoice>,
    /// Per project (a path in `projects`): the ignored folders of its main checkout, relative to it, that each new
    /// worktree of it links to (`node_modules`), so a thread there doesn't fill them again (`chat::work::fill`).
    #[serde(default)]
    pub shared_folders: BTreeMap<String, Vec<String>>,
    /// The agent mode to work in, which alone says how the bot is approved (see `codync_agent::modes`): its own id,
    /// `auto` for its Auto mode under any id (an agent without one keeps its own), or on an agent that lists none
    /// `ask` or `approveAll`. None: the mode its sessions open in, the agent's default. Codync's own tools that act
    /// (a dev server, a team change) ask on a card unless it asks nothing (`Ceilings::approves_by_itself`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    /// The model's own settings (effort, fast…): ACP config option id → value.
    #[serde(default)]
    pub model_options: BTreeMap<String, String>,
    /// Ask the agent for its Fast mode (Claude Code, Codex): faster replies for more usage.
    #[serde(default)]
    pub fast_mode: bool,
    /// Agents that carry on, in order, when the bot's own can't answer (see `agent::fallback`).
    #[serde(default)]
    pub fallbacks: Vec<Fallback>,
    /// Thread settings: the agent the bot's threads run on when it isn't the chat's own (`agent::fallback::threads`);
    /// none: the chat's, with the chat's fallbacks.
    #[serde(default)]
    pub thread_agent: Option<Fallback>,
    /// With Thread settings on, the agents that carry on, in order, when the threads' own can't answer.
    #[serde(default)]
    pub thread_fallbacks: Vec<Fallback>,
    /// With Thread settings on, how the threads are approved (a mode id, as `mode`); none: as the chat is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread_mode: Option<String>,
    /// With Thread settings on, whether the threads ask for Fast mode; none: the chat's, on the chat's agent only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread_fast_mode: Option<bool>,
    /// With Thread settings on, when the threads' conversations are summarized; none: as the chat's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread_compaction: Option<codync_mem::compaction::Threshold>,
    /// The bot may set its own fallbacks (`chat` server's `set_fallbacks`). On unless the user turns it off.
    #[serde(default = "yes")]
    pub self_fallbacks: bool,
    #[serde(default)]
    pub pinned: bool,
    /// The computer's lead bot (see `chat::lead`): first in the roster. The host makes the first; the user may pick
    /// another (`setLead`), never a client's or a bot's `createBot` / `updateBot`.
    #[serde(default)]
    pub lead: bool,
    /// Place in the roster, lowest first (after the lead and pinned bots). All 0 until the user drags one:
    /// ties sort by recent activity (see `Hub::reorder_bots`).
    #[serde(default)]
    pub position: i64,
    #[serde(default)]
    pub hidden: bool,
    /// The computer's box for threads without a bot (`chat::work::plain`): they run an agent on its own, told
    /// nothing of Codync's (no instructions, memory, tools or connectors). Always hidden; apps that know it keep it
    /// out of every list of bots.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub plain: bool,
    /// The workflow a thread was started to build (`Setup::workflow`): its workflow tools read, save and run that
    /// one only, and the thread gets them even without a bot.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workflow: Option<String>,
    /// A plan thread (`chat::plan`): it reads and plans, never changes anything; copied from its task so every
    /// actor-side check (its `chat` tools, its mode, the OS sandbox) reads it here.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub plan: bool,
    /// What holds the bot's agent and outside apps' threads on it (`sandbox::setting`). Only the user's clients change
    /// it, with `setBotSandbox`; a thread runs under its bot's, not this copy.
    #[serde(
        default,
        deserialize_with = "crate::sandbox::saved",
        skip_serializing_if = "crate::sandbox::Sandbox::is_default"
    )]
    pub sandbox: crate::sandbox::Sandbox,
    /// The roster section it shows in; none when unset. Trimmed and checked (`hub::sections`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub section: Option<String>,
    #[serde(default)]
    pub notify: Option<bool>,
    /// This bot's level on every device that notifies; unset follows each device's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notification_level: Option<NotificationLevel>,
    /// Connector ids (MCP servers) handed to the agent; see `market`.
    #[serde(default)]
    pub connectors: Vec<String>,
    /// Skill ids the bot is told about; see `market`.
    #[serde(default)]
    pub skills: Vec<String>,
    /// The bot gets the built-in `computer` MCP server (see `screen`).
    #[serde(default)]
    pub computer: bool,
    /// The bot gets a browser of its own, the built-in `browser` MCP server (see `browser`).
    #[serde(default)]
    pub browser: bool,
    /// The bot gets the built-in `manage` MCP server: it creates bots and changes any bot's setup
    /// (see `chat::manage`). The user turns it on; the bots such a bot creates have it too.
    #[serde(default)]
    pub manage_team: bool,
    /// The agent's own messaging between separate sessions of this computer (Claude Code's `ListAgents` /
    /// `SendMessage` to other sessions), outside Codync's conversations: off unless the user turns it on, so bots and
    /// threads talk only through Codync ([bot collaboration](../../../docs/features/bot-collaboration.md#the-agents-own-session-messaging)).
    /// Only where the agent has such a channel Codync can close (`agent::session_messaging::switchable`); the box of threads
    /// without a bot keeps it, as the agent has it on its own.
    #[serde(default, deserialize_with = "null_as_false")]
    pub agent_messaging: bool,
    /// Keep MCP servers the agent loads itself. Off uses its per-launch switches where available.
    #[serde(default = "yes")]
    pub harness_mcp: bool,
    /// Other computers in the user's network list this bot and may message it (`network::publish`).
    #[serde(default = "yes")]
    pub offered_to_network: bool,
    /// The user's cloud assistant lists this bot and may message it (`chat::team::assistant`).
    #[serde(default = "yes")]
    pub reachable_by_assistants: bool,
    /// The bot that created this one with `create_bot`; none when the user did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_by: Option<String>,
    /// Uses the memory shared by all bots ("yours"). Unset: on (see `chat::memory::shared`); `false` only when the
    /// user turned it off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shared_memory: Option<bool>,
    /// Keeps the harness's own memory (Claude Code's auto memory…) on beside Codync's. Off unless the user turns it
    /// on, and only where Codync can turn it off (see `agent::own_memory::kept`). A client sending back the bot as
    /// it got it sends `null` where there is no switch.
    #[serde(default, deserialize_with = "null_as_false")]
    pub harness_memory: bool,
    /// Uses Codync's memory (`chat::memory`): its opening, tools, folders and dreaming. Off only beside the harness's
    /// own memory (`agent::own_memory::settle`), which then is the bot's only memory; its files stay.
    #[serde(default = "yes")]
    pub codync_memory: bool,
    /// Codync's memory keeps what the user says about themselves (who they are, their people, preferences), not only
    /// the work (`chat::memory::person`).
    #[serde(default = "yes")]
    pub remember_person: bool,
    /// The agent, login and model dreaming runs on first whatever the bot's agent is, the bot's own list behind it
    /// (`agent::fallback::jobs`); `None`: the bot's own agent and login, on the model `dream_model_rule` picks.
    #[serde(default)]
    pub dream_agent: Option<Fallback>,
    /// Which model of the bot's own agent dreaming runs on, when it follows the bot (`dream_agent` none).
    #[serde(default, deserialize_with = "or_default")]
    pub dream_model_rule: DreamModelRule,
    /// The model dreaming runs on for each agent (`codync_agent::backends::agent_id`) under
    /// [`DreamModelRule::PerAgent`]; an agent it doesn't name runs the cheapest. Kept under the other rules.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub dream_models: BTreeMap<String, String>,
    /// Minutes the bot stays quiet before dreaming reads its latest conversations (`chat::memory::dream`);
    /// `None`: the default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dream_idle_minutes: Option<u32>,
    /// The user's messages that start a dreaming run without waiting for quiet, and the most one run reads;
    /// `None`: the default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dream_batch: Option<u32>,
    /// When Codync summarizes the bot's chat ahead of time (see `agent::bot::compaction`); only for an agent it can
    /// ask to, and the apps show it only there. `null` and values from a newer app read as the default.
    #[serde(default)]
    pub compaction: codync_mem::compaction::Threshold,
    /// Codync compacts the bot's chat while it sits idle, before its prompt cache goes cold, when the context is large
    /// (`codync_mem::compaction::Idle`): the user's *Compact while idle*, on unless turned off, whatever the
    /// threshold above (Auto included). Only where the apps show `compaction`.
    #[serde(default = "yes")]
    pub idle_compaction: bool,
    /// How long the chat sits idle before that, in minutes, and from how much context on, in tokens, where the user
    /// chose them; `None`: what Codync recommends for its agent's cache (`agent::idle_compaction`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub idle_compaction_after: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub idle_compaction_size: Option<u64>,
    /// The agent's own keep-warm pings (`agent::warming`), off unless the user turns them on: only for agents that send
    /// them, and never over what the user set in the agent's own config.
    #[serde(default)]
    pub cache_warming: bool,
    /// Created without a name: the host names it from its first conversations (see `naming`)
    /// until the user renames it.
    #[serde(default)]
    pub auto_name: bool,
    /// Set on a thread bot: the bot whose work it does away from the chat (see `chat::work`). It has its own actor,
    /// agent process, session and transcript; clients never see it as a bot.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread_of: Option<String>,
    /// The most threads that work on the bot's box at once (see `chat::work`): 1 to [`MAX_THREADS`], or `None`
    /// (`null` on the wire and in the store) for no ceiling, which is also what a bot saved without the field gets.
    /// Apps from before `hello.unlimitedThreads` read `null` as a host without the setting: they hide it and never
    /// send it.
    #[serde(default)]
    pub max_threads: Option<u8>,
    /// When a thread of the bot's own work or the user's gets a git worktree of its own (see
    /// `chat::work::worktree`). Only matters where the thread's folder is in a repository.
    #[serde(default)]
    pub worktree_mode: WorktreeMode,
    /// Near its agent's usage limit the bot runs one thread at a time (`slowNearLimit`, see `chat::work::dispatch`):
    /// off unless the user turns it on; off, it runs up to `max_threads` near the limit too. One of the bot's usage
    /// brakes ([`BRAKE_PERCENTS`]).
    #[serde(default)]
    pub slow_near_limit: bool,
    /// The usage (percent of a plan window) past which [`Self::slow_near_limit`] slows the bot down.
    #[serde(default = "default_slow_percent")]
    pub slow_near_limit_percent: u8,
    /// Work bots hand each other without the user pauses for a Continue once an agent of the bot's is near its usage
    /// limit (`pauseNearLimit`, see `chat::team::limit`): off unless the user turns it on.
    #[serde(default)]
    pub pause_near_limit: bool,
    /// The usage (percent of a plan window) past which [`Self::pause_near_limit`] pauses.
    #[serde(default = "default_pause_percent")]
    pub pause_near_limit_percent: u8,
    /// The brakes on runaway work the user turned on (`limits`, see [`Limits`]): all off unless the user turns one on.
    #[serde(default)]
    pub limits: Limits,
    #[serde(default)]
    pub created_at: i64,
}

/// When a thread gets a git worktree (`worktreeMode`; older apps read and send `threadWorktrees`, a bool).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum WorktreeMode {
    /// Never: every thread works in its folder.
    Off,
    /// When another thread of the bot works in the same checkout.
    #[default]
    SideBySide,
    /// Every thread of the bot's own work or the user's, the first included.
    Always,
}

impl WorktreeMode {
    /// `threadWorktrees` on the wire: on unless off.
    pub fn as_bool(self) -> bool {
        self != Self::Off
    }

    /// The mode an older app means by `threadWorktrees` (`on`) over the saved `self`: on keeps Always, off is off.
    #[must_use]
    pub fn with_switch(self, on: bool) -> Self {
        match (on, self) {
            (false, _) => Self::Off,
            (true, Self::Off) => Self::SideBySide,
            (true, mode) => mode,
        }
    }
}

/// The most threads a bot may be set to run at once (`hello.maxThreadsLimit`); no ceiling is `None`, the default.
pub const MAX_THREADS: u8 = 99;

/// The usage percents a usage brake (`slowNearLimitPercent`, `pauseNearLimitPercent`) may be set to, in steps of
/// [`BRAKE_STEP`].
pub const BRAKE_PERCENTS: std::ops::RangeInclusive<u8> = 50..=95;
/// A usage brake's percent is a multiple of this: the apps step by it.
pub const BRAKE_STEP: u8 = 5;
/// Where Slow down near usage limit starts unless the user moved it.
pub const DEFAULT_SLOW_PERCENT: u8 = 75;
/// Where Pause bot-to-bot work near usage limit starts unless the user moved it: later than the slowing, since a
/// weekly window can sit past 75% for days.
pub const DEFAULT_PAUSE_PERCENT: u8 = 90;

fn default_slow_percent() -> u8 {
    DEFAULT_SLOW_PERCENT
}

fn default_pause_percent() -> u8 {
    DEFAULT_PAUSE_PERCENT
}

/// A thread bot's id starts with this; a bot's and a group's are plain UUIDs.
pub const THREAD_PREFIX: &str = "thread-";

/// A group chat's id starts with this: a bot's chat in one group (`chat::group::chats`).
pub const GROUP_CHAT_PREFIX: &str = "groupchat-";

/// A thread bot started before this release keeps the id it had: its transcript, session and cards are keyed by it.
const OLD_THREAD_PREFIX: &str = "task-";

/// SQL for "`column` is a thread bot's id", without parentheses of its own.
pub(super) fn thread_ids(column: &str) -> String {
    format!("{column} GLOB '{THREAD_PREFIX}*' OR {column} GLOB '{OLD_THREAD_PREFIX}*'")
}

/// SQL for "`column` is a side row's id" ([`is_side_id`]), for the queries that keep them and their transcripts apart.
pub(super) fn side_ids(column: &str) -> String {
    format!("({} OR {column} GLOB '{GROUP_CHAT_PREFIX}*')", thread_ids(column))
}

/// Whether `id` is a side row's: a row a bot runs beside its own chat (a task's thread, or its chat in a group), with
/// its own actor and transcript, which no client lists as a bot.
pub fn is_side_id(id: &str) -> bool {
    id.starts_with(THREAD_PREFIX) || id.starts_with(OLD_THREAD_PREFIX) || is_group_chat_id(id)
}

/// Whether `id` is a group chat's (`chat::group::chats`).
pub fn is_group_chat_id(id: &str) -> bool {
    id.starts_with(GROUP_CHAT_PREFIX)
}

/// The member a group chat's id names: the bot, or the thread, whose side of the group it is.
pub fn group_chat_member(id: &str) -> Option<&str> {
    id.strip_prefix(GROUP_CHAT_PREFIX)?.split_once('.').map(|(_, member)| member)
}

/// Whether `id` is a thread's side session in a conversation: a group chat whose member is a thread.
pub fn is_thread_side_id(id: &str) -> bool {
    group_chat_member(id).is_some_and(is_side_id)
}

impl BotConfig {
    pub fn is_group(&self) -> bool {
        self.kind == BotKind::Group
    }

    /// Whether it is a group with its transcript and its rounds on this computer ([`Self::owned_by`]).
    pub fn is_group_here(&self) -> bool {
        self.is_group() && self.owned_by.is_none()
    }

    /// The bot of another computer that takes part in this group as `id` ([`Self::others`]).
    pub fn remote(&self, id: &str) -> Option<&RemoteMember> {
        self.others().find(|member| member.id == id)
    }

    /// The bots of other computers that take part in this group: those their computers let in.
    pub fn others(&self) -> impl Iterator<Item = &RemoteMember> {
        self.remote_members.iter().filter(|member| member.state == Invited::Allowed)
    }

    /// Whoever takes part in this group or page: `members`, then the bots of other computers ([`Self::others`]).
    pub fn sides(&self) -> impl Iterator<Item = &String> {
        self.members.iter().chain(self.others().map(|member| &member.id))
    }

    /// *Compact while idle* as the user set it: on, after how many minutes and from how many tokens on.
    pub fn idle_choice(&self) -> (bool, Option<u32>, Option<u64>) {
        (self.idle_compaction, self.idle_compaction_after, self.idle_compaction_size)
    }

    /// A side row of a bot's (`thread_of` names the bot): a task's thread, or the bot's chat in a group.
    pub fn is_thread(&self) -> bool {
        self.thread_of.is_some()
    }

    /// The bot's chat in one group (`chat::group::chats`): another chat of the bot's, with its tools and rules, outside
    /// the box.
    pub fn is_group_chat(&self) -> bool {
        self.is_thread() && is_group_chat_id(&self.id)
    }

    /// A thread's side session in a conversation (`chat::group::chats`): a group chat whose member is a thread. Its
    /// `thread_of` is the bot, as for every side row; the thread it speaks for is in its id.
    pub fn is_thread_side(&self) -> bool {
        self.is_group_chat() && is_thread_side_id(&self.id)
    }

    /// The thread this row is, or speaks for as its side session; any other row's own id.
    pub fn thread_id(&self) -> &str {
        group_chat_member(&self.id).filter(|_| self.is_thread_side()).unwrap_or(&self.id)
    }

    /// A thread whose cards go to its bot's chat, where only a press answers them (a message in the thread answers them
    /// too): every thread but a plan thread, which is a conversation with the user of its own (its cards stay in it).
    pub fn cards_in_chat(&self) -> bool {
        self.is_thread() && !self.plan
    }

    /// A thread of the bot's box, on a task: a side row that isn't a group chat.
    pub fn in_box(&self) -> bool {
        self.is_thread() && !self.is_group_chat()
    }

    /// Which chat of its bot this is, for analytics: `group` (its chat in a group), `thread` or `chat` (its own).
    pub fn chat_kind(&self) -> &'static str {
        if self.is_group_chat() {
            "group"
        } else if self.in_box() {
            "thread"
        } else {
            "chat"
        }
    }

    /// The bot it is to the user: a thread's bot, else itself.
    pub fn owner(&self) -> &str {
        self.thread_of.as_deref().unwrap_or(&self.id)
    }

    /// This config under its owner's id: what memory and the instruction snapshot key on, so a thread reads and
    /// writes its bot's.
    #[must_use]
    pub fn as_owner(&self) -> Self {
        Self { id: self.owner().to_owned(), thread_of: None, ..self.clone() }
    }

    /// The steps the bot runs besides its own agent: its fallbacks, with Thread settings on its threads' agent and theirs,
    /// and dreaming's own agent.
    pub fn fallback_steps(&self) -> impl Iterator<Item = &Fallback> {
        self.fallbacks.iter().chain(&self.thread_agent).chain(&self.thread_fallbacks).chain(&self.dream_agent)
    }

    /// [`Self::fallback_steps`], to change.
    pub fn fallback_steps_mut(&mut self) -> impl Iterator<Item = &mut Fallback> {
        self.fallbacks
            .iter_mut()
            .chain(&mut self.thread_agent)
            .chain(&mut self.thread_fallbacks)
            .chain(&mut self.dream_agent)
    }
}

/// Which model of the bot's own agent dreaming runs on. `null` and values from a newer app read as the default.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum DreamModelRule {
    /// The bot's own model.
    Same,
    /// The agent's cheapest (`codync_agent::models_chain::cheapest_model`), else the bot's own.
    #[default]
    Cheapest,
    /// The one `dream_models` names for the agent, else the cheapest.
    PerAgent,
}

fn or_default<'de, D: serde::Deserializer<'de>, T: serde::de::DeserializeOwned + Default>(
    value: D,
) -> Result<T, D::Error> {
    Ok(serde_json::from_value(Value::deserialize(value)?).unwrap_or_default())
}

/// One step of a bot's fallback chain: another agent and the model to use on it.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Fallback {
    pub backend: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    /// The login profile this step runs on (`agent::login_profiles`). None: the default one. Always on the wire,
    /// `null` for none: an edit that leaves the key out keeps the saved one (`hub::patch`).
    #[serde(default)]
    pub login_profile: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub model_options: BTreeMap<String, String>,
}

fn yes() -> bool {
    true
}

fn null_as_false<'de, D: serde::Deserializer<'de>>(value: D) -> Result<bool, D::Error> {
    Ok(Option::<bool>::deserialize(value)?.unwrap_or(false))
}

/// The avatar colors and shapes every client offers.
pub const AVATAR_COLORS: [&str; 11] =
    ["black", "brown", "red", "orange", "yellow", "green", "cyan", "blue", "violet", "magenta", "gray"];
pub const AVATAR_SHAPES: [&str; 8] = ["blob", "pebble", "squircle", "tablet", "wedge", "hex", "cloud", "teardrop"];

fn default_color() -> String {
    "blue".into()
}
fn default_shape() -> String {
    "blob".into()
}

/// kv key for the agent session of one of a bot's workflow steps (`slot`: see `workflows::session_slot`).
pub fn run_session_key(bot_id: &str, slot: &str) -> String {
    format!("lane.session.{bot_id}@{bot_id}/{slot}")
}

/// Where entries go and a turn talks: a bot's own chat or a group's (`chat`, a bot id).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Lane {
    pub chat: String,
}

impl Lane {
    pub(crate) fn workflow_log(&self) -> bool {
        self.chat.starts_with("thread-workflow-log-")
    }

    /// A workflow keeps its messages separate. Actions still belong in the bot's chat.
    pub(crate) fn for_user(&self, bot: &str) -> Self {
        if self.workflow_log() { Self::main(bot) } else { self.clone() }
    }

    pub fn main(chat: &str) -> Self {
        Self { chat: chat.to_owned() }
    }
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub id: String,
    pub seq: i64,
    pub bot_id: String,
    pub rev: i64,
    pub kind: String,
    pub turn: i64,
    pub data: Value,
    pub created_at: i64,
    pub updated_at: i64,
}

impl Entry {
    /// A message the chat shows as one: the user's, or an agent's finished reply.
    pub fn is_message(&self) -> bool {
        self.kind == EntryKind::User.as_str() || (self.kind == EntryKind::Agent.as_str() && self.data["final"] == true)
    }
}

/// A message's text, or the names of its files when it has none.
pub fn message_text(data: &Value) -> String {
    match data["text"].as_str().unwrap_or_default() {
        "" => {
            let names: Vec<&str> =
                data["attachments"].as_array().into_iter().flatten().filter_map(|a| a["name"].as_str()).collect();
            names.join(", ")
        }
        text => text.to_owned(),
    }
}

pub struct LastMessage {
    pub text: String,
    pub at: i64,
    /// The bot that wrote it; `None` when the user did.
    pub author: Option<String>,
}

pub struct BotRow {
    pub config: BotConfig,
    pub rev: i64,
    pub deleted: bool,
    pub session_id: Option<String>,
    pub read_rev: i64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_thread_bot_is_known_by_its_id_new_or_from_before_this_release() {
        assert!(is_side_id("thread-1") && is_side_id("task-1") && is_side_id("groupchat-g.b") && !is_side_id("b1"));
        assert_eq!(side_ids("id"), "(id GLOB 'thread-*' OR id GLOB 'task-*' OR id GLOB 'groupchat-*')");
    }

    #[test]
    fn a_chat_kind_names_the_bots_own_chat_a_thread_or_a_group_chat() {
        let kind = |id: &str, thread_of: Option<&str>| {
            let cfg = serde_json::json!({"id": id, "name": "B", "backend": "claude", "threadOf": thread_of});
            serde_json::from_value::<BotConfig>(cfg).expect("a bot").chat_kind()
        };
        assert_eq!(kind("b", None), "chat");
        assert_eq!(kind("thread-1", Some("b")), "thread");
        assert_eq!(kind("groupchat-g.b", Some("b")), "group");
    }

    #[test]
    fn the_old_names_of_a_bots_thread_settings_are_no_longer_read() {
        // Stored bots were renamed once (`schema::migrate_9`); `updateBot` takes only the new names.
        let old = serde_json::json!({"id": "b", "name": "B", "backend": "claude", "taskOf": "b1",
            "maxAgents": 5, "taskWorktrees": false});
        let cfg: BotConfig = serde_json::from_value(old).expect("a bot");
        assert_eq!((cfg.thread_of, cfg.max_threads, cfg.worktree_mode), (None, None, WorktreeMode::SideBySide));
    }

    #[test]
    fn a_bot_without_a_ceiling_is_saved_as_null_and_one_without_the_field_runs_three() {
        let bot = |extra: Value| -> BotConfig {
            let mut v = serde_json::json!({"id": "b", "name": "B", "backend": "claude"});
            v.as_object_mut().expect("an object").extend(extra.as_object().expect("an object").clone());
            serde_json::from_value(v).expect("a bot")
        };
        assert_eq!(bot(serde_json::json!({})).max_threads, None, "left out: no ceiling");
        let unlimited = bot(serde_json::json!({"maxThreads": null}));
        assert_eq!(unlimited.max_threads, None);
        let saved = serde_json::to_value(&unlimited).expect("json");
        assert!(saved["maxThreads"].is_null() && saved.get("maxThreads").is_some(), "kept as null, never left out");
        assert_eq!(serde_json::from_value::<BotConfig>(saved).expect("a bot").max_threads, None, "round trip");
        assert_eq!(bot(serde_json::json!({"maxThreads": 5})).max_threads, Some(5));
    }
}
