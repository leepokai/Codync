//! A bot as the host sends it (`Bot::parse`), and the models its agent offers.

use crate::hub::Dot;
use crate::store::{Badge, Limit, LimitKey, Scale};
use serde::Deserialize;
use serde_json::Value;
use std::borrow::Cow;
use std::collections::BTreeMap;

use crate::agent::bot::CommandSource;
use crate::agent::fallback::Reason;

use super::super::l10n::{fill, tr};
use super::model::{Mark, Status};
use super::parties::{Answering, Party};
use super::project_settings::ProjectSettings;
use super::sandbox::BotSandbox;
use super::tilde;
use super::work::{self, WorkTask};

/// The harness's own memory as the bot's Memory screen shows it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum OwnMemory {
    /// Codync can turn it off: kept on, or off.
    Switch(bool),
    /// One memory for all the harness's sessions that Codync can't turn off (`own_memory::shared`).
    Shared,
}

/// One of the agent's own `/` commands, as the bot lists it (`agentCommands`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentCommand {
    pub name: String,
    /// What it says it does, else what it takes after its name.
    pub about: String,
    /// One of the agent's skills the host hands over by file: it counts later in a message too.
    pub skill: bool,
    pub source: CommandSource,
}

#[derive(Clone, Debug)]
pub struct Bot {
    pub id: String,
    pub name: String,
    pub description: String,
    pub color: String,
    pub shape: String,
    pub backend: String,
    /// The login profile it runs on; none for the computer's own sign-in.
    pub login_profile: Option<String>,
    pub cwd: String,
    pub managed_workspace: bool,
    pub running_mode: Option<String>,
    /// The running turn works in `running_mode` while the picked `mode` waits for the next one.
    pub mode_waits: Option<super::permissions::ModeWaits>,
    /// The agent mode it works in, which alone says how it is approved (`codync_agent::modes`); none for the
    /// agent's default.
    pub mode: Option<String>,
    pub model: Option<String>,
    /// The model's own settings (effort, fast…): option id → value.
    pub model_options: BTreeMap<String, String>,
    pub fast_mode: bool,
    /// What the agent says about Fast mode: `unknown`, `offered`, `unsupported` or `refused`.
    pub fast_support: String,
    /// Why the agent refused it.
    pub fast_issue: Option<String>,
    /// Why side questions don't run for it on this computer (`sideUnavailable`): `/side`'s row says so.
    pub side_unavailable: Option<String>,
    pub pinned: bool,
    /// The computer's lead bot (`chat::lead`), placed like any bot; `*` makes another bot the lead.
    pub lead: bool,
    /// Where the user dragged it (see `App::roster`).
    pub position: i64,
    pub hidden: bool,
    /// The computer's box of threads without a bot (`plain`): always hidden, never listed.
    pub plain: bool,
    /// Its roster section; `None` for none (the host trims and checks the name).
    pub section: Option<String>,
    pub notify: bool,
    /// Its own notification level; `None`: each device's.
    pub notification_level: Option<crate::store::NotificationLevel>,
    pub computer: bool,
    /// It has a browser of its own.
    pub browser: bool,
    /// It creates bots and changes any bot's setup (`chat::manage`); `None` from a host without it.
    pub manage_team: Option<bool>,
    /// `None`: the host has no per-bot network switches.
    pub offered_to_network: Option<bool>,
    pub reachable_by_assistants: Option<bool>,
    /// The bot that created this one; `None` when the user did.
    pub created_by: Option<String>,
    pub created_at: i64,
    /// The harness's own memory beside Codync's; `None` where the screen says nothing about it.
    pub harness_memory: Option<OwnMemory>,
    /// Codync's own memory, which the user may turn off beside the harness's.
    pub codync_memory: bool,
    /// Memory keeps what the user says about themselves, not only the work.
    pub remember_person: bool,
    /// What the bot keeps about the user, as its switch and its memories make it (`chat::memory::person`).
    pub remembering_person: bool,
    /// Dreaming's own agent (`None`: the bot's), its model rule and models per agent, quiet minutes and messages a
    /// run (`None`: the host's defaults).
    pub dream_agent: Option<crate::store::Fallback>,
    pub dream_model_rule: crate::store::DreamModelRule,
    pub dream_models: BTreeMap<String, String>,
    pub dream_idle_minutes: Option<u64>,
    pub dream_batch: Option<u64>,
    /// When Codync summarizes its chat; `None` where it doesn't.
    pub compaction: Option<codync_mem::compaction::Threshold>,
    /// The sizes it may take; `None` until the agent has told its window.
    pub compaction_sizes: Option<codync_mem::compaction::Sizes>,
    /// Where the agent compacts on its own by the user's settings, shown beside Auto.
    pub agent_compact_size: Option<u64>,
    /// Compact while idle (`idleCompaction`); `None` where Codync doesn't summarize its chats.
    pub idle_compaction: Option<AgentSwitch>,
    /// What Compact while idle runs (`idleCompactionVia`): the agent's own compact command, or `None` where it has none
    /// and Codync starts a new session with a summary.
    pub idle_compaction_via: Option<String>,
    /// Compact while idle's time and size, with what the host says of them; `None` from a host without them, or where
    /// the bot has no such switch.
    pub idle_choices: Option<super::IdleChoices>,
    /// Keep the cache warm (`cacheWarming`): the agent's own keep-warm pings; `None` for an agent that sends none.
    pub cache_warming: Option<AgentSwitch>,
    /// Agents that carry on, in order, when its own can't answer (`agent::fallback`).
    pub fallbacks: Vec<crate::store::Fallback>,
    /// The bot may set its own fallbacks.
    pub self_fallbacks: bool,
    /// Thread settings: the agent its threads run on; `None`: off.
    pub thread_agent: Option<crate::store::Fallback>,
    /// The threads' fallbacks; `None`: the host has no Thread settings.
    pub thread_fallbacks: Option<Vec<crate::store::Fallback>>,
    /// With Thread settings on, the threads' mode, Fast mode and compaction; `None`: the chat's (Fast mode: on the chat's
    /// agent only).
    pub thread_mode: Option<String>,
    pub thread_fast_mode: Option<bool>,
    pub thread_compaction: Option<codync_mem::compaction::Threshold>,
    /// The fallback agent it's on now; `None` on its own.
    pub agent_step: Option<String>,
    /// The login profile of that agent the step runs on; `None`: its default one.
    pub step_login_profile: Option<String>,
    /// Which step of its chain that is (1: its first fallback): what tells two steps on one login apart.
    pub step: Option<usize>,
    /// The model that step runs.
    pub step_model: Option<String>,
    /// How its own agent rests while it is on that step: its login, or its own model on it (`agentStep.headRest`).
    pub head_rest: Option<(i64, Reason)>,
    /// On a fallback, its own login rests no more: the next message goes back to it (`agentStep.headBack`).
    pub head_back: bool,
    /// Agents of its chain resting now.
    pub resting: Vec<Rest>,
    /// What it keeps running.
    pub dev_servers: Vec<super::super::manage::DevServer>,
    pub connectors: Vec<String>,
    pub skills: Vec<String>,
    /// The `/` commands of the agent it runs on now.
    pub agent_commands: Vec<AgentCommand>,
    pub status: Status,
    pub activity: String,
    pub started_at: Option<i64>,
    pub unread: i64,
    /// How many of `unread` are cards waiting on the user.
    pub waiting: i64,
    /// The one mark its row shows: amber while a card waits, else white while something is unread.
    pub dot: Option<Dot>,
    pub last_message: String,
    /// The user wrote it: it begins with "You: ".
    pub last_mine: bool,
    pub last_at: i64,
    /// A group chat: several bots and the user, no agent of its own.
    pub group: bool,
    /// The group is two bots' conversation: not listed, opened from the line in either one's chat.
    pub conversation: bool,
    /// A conversation's sides in order, each named as the others may see it (a title the host hides never shows).
    pub sides: Vec<Party>,
    /// Who has a turn in the group now, or is still to answer there.
    pub answering: Vec<Answering>,
    /// The bot of each of a conversation's sides that is a thread, which no list shows.
    pub threads: std::collections::HashMap<String, String>,
    /// The level a conversation's side session here runs at now (`allow`, `auto`, `ask`).
    pub level: Option<String>,
    /// A conversation's other side when it isn't a bot here: its id (its entries' author) and name.
    pub peer: Option<(String, String)>,
    pub members: Vec<String>,
    /// Its bots of other computers.
    pub remote_members: Vec<super::RemoteBot>,
    /// The computer that has this group, when it isn't this one.
    pub owned_by: Option<super::OwnedBy>,
    /// Where the running turn talks: a chat (`None` = its own).
    pub working_chat: Option<String>,
    /// Its event box: the working tasks, then the waiting in the order they will be taken, then those ended in the
    /// last day. Its own `status` stays the chat's.
    pub work: Vec<WorkTask>,
    /// The most threads it runs at once; `None` from a host before the box.
    pub max_threads: Option<work::Threads>,
    /// Its group chats at work, oldest first: threads outside its box and seats.
    pub group_chats: Vec<work::GroupChat>,
    /// How it stands outside its chat (`bot.outside.status`); `None` from a host before it.
    pub outside: Option<Status>,
    /// A thread that starts beside another in the same git repository gets a worktree of its own; `None` from a host
    /// before worktrees.
    pub thread_worktrees: Option<bool>,
    /// One thread at a time near its agent's usage limit (`slowNearLimit`); `None` from a host without the setting.
    pub slow_near_limit: Option<Brake>,
    /// Bot-to-bot work without the user pauses near the usage limit (`pauseNearLimit`); `None` from a host without it.
    pub pause_near_limit: Option<Brake>,
    /// The agent's own session messaging allowed (`agentMessaging`); `None` for an agent with none Codync can close.
    pub agent_messaging: Option<bool>,
    pub harness_mcp: Option<bool>,
    /// Its limits on runaway work (`limits`): those the host has (a group's too); empty from a host before them.
    pub limits: BTreeMap<LimitKey, Limit>,
    /// Its folder is in a git repository: where `thread_worktrees` matters.
    pub git_repo: bool,
    /// The host can run git; true from a host that doesn't say.
    pub git_installed: bool,
    /// The folders its threads work in, the first its default (`hello.projects`); `cwd` is then always its home.
    pub projects: Vec<String>,
    /// Which of `projects` is in a git repository, in the same order.
    pub project_git_repos: Vec<bool>,
    /// When a thread gets a worktree of its own; `None` from a host before projects.
    pub worktree_mode: Option<crate::store::WorktreeMode>,
    /// Per git project, the folders linked into each of its new worktrees (`hello.worktreeFill`).
    pub shared_folders: BTreeMap<String, Vec<String>>,
    /// How its default project's agent config reaches the chat; `None` without one (or from an older host).
    pub project_settings: Option<ProjectSettings>,
    /// What its Sandbox fields show; `None` for a group, and from an older host.
    pub sandbox: Option<BotSandbox>,
    /// Why its chat has no plan mode on this computer (`planUnavailable`); `None` where it has, and from an older host.
    pub plan_unavailable: Option<PlanUnavailable>,
}

/// Why a bot's chat has no plan mode here (`planUnavailable`): the OS sandbox can't hold its agent in its folder.
#[derive(Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct PlanUnavailable {
    /// Why, for analytics (`agent`, `computer`, `temp_folder`, `agent_folder`, `data_folder`); one this terminal doesn't know reads
    /// as `other`.
    pub reason: crate::analytics::reported::PlanReason,
    /// What the user reads, the host's words: "Plan mode isn't available here: …".
    pub text: String,
}

/// A login of a bot's chain (an agent on one of its login profiles, or none: its default one) that rests
/// (`agent::fallback::resting`) until `until` (epoch ms).
#[derive(Deserialize, Clone, Debug)]
pub struct Rest {
    pub agent: String,
    #[serde(default, rename = "loginProfile")]
    pub login_profile: Option<String>,
    pub until: i64,
    pub reason: Reason,
    /// The one model resting on that login (`rest::model_key`: "fable", "opus", else its id); none: the whole login rests.
    #[serde(default)]
    pub model: Option<String>,
}

/// A status as the wire names it; none for one this terminal doesn't know.
fn status(v: &Value) -> Option<Status> {
    match v.as_str()? {
        "idle" => Some(Status::Idle),
        "working" => Some(Status::Working),
        // `needsInput` and `error`: a host before 2.57.0.
        "needsYou" | "needsInput" => Some(Status::NeedsYou),
        "failed" | "error" => Some(Status::Failed),
        _ => None,
    }
}

fn strs(v: &Value) -> Vec<String> {
    v.as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect()
}

/// A model an agent offers (`agentModels`), with its own settings.
pub struct AgentModel {
    pub id: String,
    /// Empty for the agent's own default ([`Self::title`]).
    pub name: String,
    pub options: Vec<ModelOption>,
    pub options_error: Option<String>,
}

/// A model setting (effort, fast…) and its values as `(id, name)`.
pub struct ModelOption {
    pub id: String,
    pub name: String,
    pub values: Vec<(String, String)>,
    pub default: Option<String>,
    /// The effort (`kind: "reasoning"` or a conventional effort id): it always names a level, as on the phones and the
    /// desktop.
    pub reasoning: bool,
}

impl ModelOption {
    fn level(&self, id: Option<&str>) -> Option<usize> {
        id.and_then(|id| self.values.iter().position(|(v, _)| v == id))
    }

    /// The level the effort shows: the chosen one, else the agent's own, else the middle one.
    pub fn shown_level(&self, picked: Option<&str>) -> usize {
        self.level(picked)
            .or_else(|| self.level(self.default.as_deref()))
            .unwrap_or(self.values.len().saturating_sub(1) / 2)
    }

    /// What picking the listed level at `index` saves: no override on the agent's own level, else that level.
    pub fn selection(&self, index: usize) -> Option<&str> {
        (self.level(self.default.as_deref()) != Some(index)).then(|| self.values[index].0.as_str())
    }
}

impl AgentModel {
    /// What the model is called.
    pub fn title(&self) -> Cow<'_, str> {
        if self.name.is_empty() { tr("Default") } else { Cow::Borrowed(&self.name) }
    }

    pub fn parse(v: &Value) -> Option<Self> {
        let pair = |v: &Value| {
            let id = v["id"].as_str()?.to_owned();
            Some((v["name"].as_str().unwrap_or(&id).to_owned(), id))
        };
        let (name, id) = pair(v)?;
        let options = v["options"].as_array().into_iter().flatten().filter_map(|o| {
            let (name, id) = pair(o)?;
            let values = o["values"].as_array()?.iter().filter_map(|v| pair(v).map(|(n, i)| (i, n))).collect();
            let default = o["default"].as_str().map(str::to_owned);
            // As the phones' `isReasoning`: Cursor's effort options carry no `kind`, only a conventional id.
            let reasoning = o["kind"] == "reasoning"
                || ["effort", "reasoning_effort", "reasoning-effort", "thought_level"].contains(&id.as_str());
            Some(ModelOption { id, name, values, default, reasoning })
        });
        // An agent with several providers: the field shows one model at a time, so its name says whose it is.
        let group = &v["group"];
        let name = match (group["model"].as_str(), group["name"].as_str()) {
            (Some(model), Some(provider)) => format!("{model} · {provider}"),
            _ => name,
        };
        Some(Self {
            id,
            name,
            options: options.collect(),
            options_error: v["optionsError"].as_str().map(str::to_owned),
        })
    }
}

impl Bot {
    /// The bot of the side `id` of this conversation: itself, or a thread's.
    pub fn side_bot<'a>(&'a self, id: &'a str) -> &'a str {
        self.threads.get(id).map_or(id, String::as_str)
    }

    /// Whether the sides are of two bots, so a thread's title alone doesn't say whose it is. A group's members always are.
    pub fn two_bots(&self) -> bool {
        let first = self.members.first().map(|m| self.side_bot(m));
        !self.conversation || self.peer.is_some() || self.members.iter().any(|m| Some(self.side_bot(m)) != first)
    }

    /// An agent bot unless its agent said it has no Fast mode (an unknown one may: its first
    /// session settles it), or one that has it on (so it can be turned off).
    pub fn fast_shown(&self) -> bool {
        !self.group && (self.fast_mode || self.fast_support != "unsupported")
    }

    /// Why Fast mode isn't in effect, when the agent turned it off itself.
    pub fn fast_refusal(&self) -> Option<String> {
        (self.fast_mode && self.fast_support == "refused").then(|| {
            format!(
                "The agent turned it off: {}. Switch it off and on to try again.",
                self.fast_issue.as_deref().unwrap_or("not available")
            )
        })
    }

    /// Where it works: its default project, else (None) its own folder, else (an older host) its project folder.
    pub fn work_folder(&self) -> Option<&str> {
        match self.projects.first() {
            Some(project) => Some(project),
            None if self.managed_workspace => None,
            None => Some(&self.cwd),
        }
    }

    /// Where it works, as the header shows it.
    pub fn folder(&self, home: &str) -> String {
        self.work_folder().map_or_else(|| tr("Own folder").into_owned(), |folder| tilde(folder, home))
    }

    /// Whether `project` is one of its projects in a git repository.
    pub fn git_project(&self, project: &str) -> bool {
        self.projects.iter().zip(&self.project_git_repos).any(|(p, git)| *git && p == project)
    }

    pub(in crate::tui) fn parse(v: &Value) -> Option<Self> {
        let s = |k: &str| v[k].as_str().unwrap_or_default().to_owned();
        Some(Self {
            id: v["id"].as_str()?.to_owned(),
            name: s("name"),
            threads: v["conversation"]["threads"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|t| Some((t["id"].as_str()?.to_owned(), t["botId"].as_str()?.to_owned())))
                .collect(),
            sides: Party::all(&v["conversation"]["sides"]),
            answering: v["answering"].as_array().into_iter().flatten().filter_map(Answering::parse).collect(),
            description: s("description"),
            color: v["avatarColor"].as_str().unwrap_or("blue").to_owned(),
            shape: v["avatarShape"].as_str().unwrap_or("blob").to_owned(),
            backend: s("backend"),
            login_profile: v["loginProfile"].as_str().map(str::to_owned),
            cwd: s("cwd"),
            managed_workspace: v["managedWorkspace"] == true,
            running_mode: v["runningMode"].as_str().map(str::to_owned),
            mode_waits: super::permissions::ModeWaits::parse(&v["modeWaits"]),
            mode: v["mode"].as_str().map(str::to_owned),
            model: v["model"].as_str().filter(|m| !m.is_empty()).map(str::to_owned),
            model_options: v["modelOptions"]
                .as_object()
                .into_iter()
                .flatten()
                .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned())))
                .collect(),
            fast_mode: v["fastMode"].as_bool().unwrap_or(false),
            fast_support: v["fastModeSupport"].as_str().unwrap_or("unknown").to_owned(),
            fast_issue: v["fastModeIssue"].as_str().map(str::to_owned),
            side_unavailable: v["sideUnavailable"].as_str().map(str::to_owned),
            pinned: v["pinned"].as_bool().unwrap_or(false),
            lead: v["lead"] == true,
            position: v["position"].as_i64().unwrap_or(0),
            hidden: v["hidden"].as_bool().unwrap_or(false),
            plain: v["plain"] == true,
            section: v["section"].as_str().map(str::to_owned),
            notify: v["notify"].as_bool().unwrap_or(true),
            notification_level: serde_json::from_value(v["notificationLevel"].clone()).ok(),
            computer: v["computer"].as_bool().unwrap_or(false),
            browser: v["browser"].as_bool().unwrap_or(false),
            manage_team: v["manageTeam"].as_bool(),
            offered_to_network: v["offeredToNetwork"].as_bool(),
            reachable_by_assistants: v["reachableByAssistants"].as_bool(),
            created_by: v["createdBy"].as_str().map(str::to_owned),
            created_at: v["createdAt"].as_i64().unwrap_or(0),
            harness_memory: v["harnessMemory"]
                .as_bool()
                .map(OwnMemory::Switch)
                .or_else(|| (v["harnessMemoryShared"] == true).then_some(OwnMemory::Shared)),
            codync_memory: v["codyncMemory"].as_bool().unwrap_or(true),
            remember_person: v["rememberPerson"].as_bool().unwrap_or(true),
            remembering_person: v["rememberingPerson"].as_bool().or(v["rememberPerson"].as_bool()).unwrap_or(true),
            dream_agent: serde_json::from_value(v["dreamAgent"].clone()).ok().flatten(),
            dream_model_rule: serde_json::from_value(v["dreamModelRule"].clone()).unwrap_or_default(),
            dream_models: serde_json::from_value(v["dreamModels"].clone()).unwrap_or_default(),
            dream_idle_minutes: v["dreamIdleMinutes"].as_u64(),
            dream_batch: v["dreamBatch"].as_u64(),
            compaction: serde_json::from_value(v["compaction"].clone()).ok().flatten(),
            compaction_sizes: serde_json::from_value(v["compactionTokens"].clone()).ok().flatten(),
            agent_compact_size: v["agentCompactSize"].as_u64(),
            idle_compaction: AgentSwitch::parse(v, "idleCompaction"),
            idle_compaction_via: v["idleCompactionVia"].as_str().map(str::to_owned),
            idle_choices: super::IdleChoices::parse(v),
            cache_warming: AgentSwitch::parse(v, "cacheWarming"),
            fallbacks: serde_json::from_value(v["fallbacks"].clone()).unwrap_or_default(),
            self_fallbacks: v["selfFallbacks"].as_bool().unwrap_or(true),
            thread_agent: serde_json::from_value(v["threadAgent"].clone()).ok().flatten(),
            thread_fallbacks: serde_json::from_value(v["threadFallbacks"].clone()).ok(),
            thread_mode: v["threadMode"].as_str().map(str::to_owned),
            thread_fast_mode: v["threadFastMode"].as_bool(),
            thread_compaction: serde_json::from_value(v["threadCompaction"].clone()).ok().flatten(),
            agent_step: v["agentStep"]["agent"].as_str().map(str::to_owned),
            step_login_profile: v["agentStep"]["loginProfile"].as_str().map(str::to_owned),
            step: v["agentStep"]["step"].as_u64().and_then(|s| usize::try_from(s).ok()),
            step_model: v["agentStep"]["model"].as_str().map(str::to_owned),
            head_rest: {
                let rest = &v["agentStep"]["headRest"];
                rest["until"].as_i64().zip(Reason::deserialize(&rest["reason"]).ok())
            },
            head_back: v["agentStep"]["headBack"] == true,
            resting: serde_json::from_value(v["resting"].clone()).unwrap_or_default(),
            dev_servers: serde_json::from_value(v["devServers"].clone()).unwrap_or_default(),
            connectors: strs(&v["connectors"]),
            skills: strs(&v["skills"]),
            agent_commands: v["agentCommands"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|c| {
                    // What it says it does, else what it takes after its name, as the other apps show.
                    let about = c["description"].as_str().filter(|d| !d.is_empty()).or(c["hint"].as_str());
                    let skill = c["skill"].as_bool().unwrap_or(false);
                    // A host older than `source` sends none.
                    let fallback = if skill { CommandSource::Skill } else { CommandSource::Command };
                    Some(AgentCommand {
                        name: c["name"].as_str()?.to_owned(),
                        about: about.unwrap_or_default().to_owned(),
                        skill,
                        source: CommandSource::deserialize(&c["source"]).unwrap_or(fallback),
                    })
                })
                .collect(),
            status: status(&v["status"]).unwrap_or(Status::Idle),
            outside: status(&v["outside"]["status"]),
            activity: s("activity"),
            started_at: v["startedAt"].as_i64(),
            unread: v["unread"].as_i64().unwrap_or(0),
            waiting: v["waiting"].as_i64().unwrap_or(0),
            dot: chat_dot(v),
            last_message: s("lastMessage"),
            last_mine: v["lastMine"] == true,
            last_at: v["lastAt"].as_i64().unwrap_or(0),
            group: v["kind"] == "group",
            conversation: v["conversation"].is_object(),
            level: v["conversation"]["level"].as_str().map(str::to_owned),
            peer: v["conversation"]["peer"]["id"]
                .as_str()
                .zip(v["conversation"]["peer"]["name"].as_str())
                .map(|(id, name)| (id.to_owned(), name.to_owned())),
            members: strs(&v["members"]),
            remote_members: super::RemoteBot::all(&v["remoteMembers"]),
            owned_by: super::OwnedBy::parse(&v["ownedBy"]),
            working_chat: v["workingChat"].as_str().map(str::to_owned),
            work: WorkTask::list(&v["work"]),
            max_threads: work::Threads::parse(v.get("maxThreads")),
            group_chats: work::GroupChat::list(&v["groupChats"]),
            thread_worktrees: v["threadWorktrees"].as_bool(),
            slow_near_limit: Brake::parse(v, "slowNearLimit"),
            pause_near_limit: Brake::parse(v, "pauseNearLimit"),
            agent_messaging: v["agentMessaging"].as_bool(),
            harness_mcp: v["harnessMcp"].as_bool(),
            limits: parse_limits(&v["limits"]),
            git_repo: v["gitRepo"] == true,
            git_installed: v["gitInstalled"] != false,
            projects: strs(&v["projects"]),
            project_git_repos: v["projectGitRepos"].as_array().into_iter().flatten().map(|g| *g == true).collect(),
            worktree_mode: serde_json::from_value(v["worktreeMode"].clone()).ok(),
            shared_folders: serde_json::from_value(v["sharedFolders"].clone()).unwrap_or_default(),
            project_settings: ProjectSettings::parse(&v["projectSettings"]),
            sandbox: BotSandbox::parse(&v["sandbox"]),
            plan_unavailable: PlanUnavailable::deserialize(&v["planUnavailable"]).ok(),
        })
    }

    /// What Settings says under its folder; nothing from a host before worktrees, which doesn't tell.
    pub fn git_line(&self) -> Option<&'static str> {
        self.thread_worktrees?;
        Some(match (self.git_installed, self.git_repo) {
            (false, _) => "Git isn't installed on this computer",
            (true, true) => "Git repository",
            (true, false) => "Not a git repository",
        })
    }

    /// Its band in the roster: pinned bots, then the rest. Reordering stays inside a band.
    pub fn band(&self) -> u8 {
        u8::from(!self.pinned)
    }

    /// The rest of a step of its chain, agent `agent` on `login_profile` and `model`, while it lasts at `now` (the host's
    /// `step_rest`): the whole login's, else that model's there. Another model's leaves the step free.
    pub fn rests(&self, agent: &str, login_profile: Option<&str>, model: Option<&str>, now: i64) -> Option<&Rest> {
        let on_login = |r: &&Rest| r.agent == agent && r.login_profile.as_deref() == login_profile && r.until > now;
        let model = crate::agent::fallback::rest::model_key(agent, model);
        let mut rests = self.resting.iter().filter(on_login);
        rests.clone().find(|r| r.model.is_none()).or_else(|| rests.find(|r| r.model.as_ref() == Some(&model)))
    }

    /// It runs on a fallback step now (`agentStep`): `b` switches back to its own login.
    pub fn on_fallback(&self) -> bool {
        self.agent_step.is_some()
    }

    /// A turn is running: working, or waiting on the user.
    pub fn busy(&self) -> bool {
        matches!(self.status, Status::Working | Status::NeedsYou)
    }

    /// Whether the running turn talks in this chat.
    pub fn works_here(&self) -> bool {
        self.away().is_none()
    }

    /// The other chat (a group) the running turn talks in, if it isn't this bot's own.
    pub fn away(&self) -> Option<&str> {
        self.working_chat.as_deref().filter(|c| *c != self.id)
    }

    /// Its newest message as the roster shows it: the user's own says so in the terminal's language.
    pub fn last_line(&self) -> String {
        match self.last_message.strip_prefix("You: ").filter(|_| self.last_mine) {
            Some(text) => fill(&tr("You: {text}"), &[("text", text)]),
            None => self.last_message.clone(),
        }
    }

    /// What its chat shows: the chat's own status.
    pub fn mark(&self) -> Mark {
        self.mark_of(self.status)
    }

    /// What its row in the roster shows: how it stands outside its chat, where its box counts too (it works while
    /// a task works or waits, and needs you while one waits on a card). The chat's own on a host before `outside`.
    pub fn roster_mark(&self) -> Mark {
        self.mark_of(self.outside.unwrap_or(self.status))
    }

    /// The messages in the badge the user hasn't read: what `markRead` clears (waiting cards stay counted).
    pub fn unseen(&self) -> i64 {
        self.unread - self.waiting
    }

    fn mark_of(&self, status: Status) -> Mark {
        match status {
            Status::NeedsYou => Mark::Need,
            Status::Failed => Mark::Error,
            Status::Working => Mark::Work,
            Status::Idle if self.unread > 0 => Mark::Unread,
            Status::Idle => Mark::Idle,
        }
    }
}

/// A bot's `dot`; a host from before dots sends none, so it reads from the counts.
fn chat_dot(v: &Value) -> Option<Dot> {
    if v.get("dot").is_some() {
        return serde_json::from_value(v["dot"].clone()).ok().flatten();
    }
    let count = |key: &str| v[key].as_i64().unwrap_or(0);
    Dot::of_chat(Badge { unread: count("unread"), waiting: count("waiting") })
}

/// A usage brake of the bot's (Usage limits): on or off, and the usage percent it starts at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Brake {
    pub on: bool,
    /// `None` from a host before the brakes' percents (2.57.2 has only `slowNearLimit`).
    pub percent: Option<u8>,
}

impl Brake {
    /// `key` and `<key>Percent` of bot `v`; `None` from a host without the brake.
    fn parse(v: &Value, key: &str) -> Option<Self> {
        let on = v[key].as_bool()?;
        let percent = v[format!("{key}Percent")].as_u64().and_then(|p| u8::try_from(p).ok());
        Some(Self { on, percent })
    }

    /// One step ([`crate::store::BRAKE_STEP`]) up or down, within what the host takes.
    #[must_use]
    pub fn stepped(self, d: isize) -> Self {
        let (range, step) = (crate::store::BRAKE_PERCENTS, crate::store::BRAKE_STEP);
        let step = |p: u8| if d < 0 { p.saturating_sub(step) } else { p.saturating_add(step) };
        Self { percent: self.percent.map(|p| step(p).clamp(*range.start(), *range.end())), ..self }
    }
}

/// A per-bot switch the user's own agent settings may decide instead (`idleCompaction`, `cacheWarming`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AgentSwitch {
    /// The bot's own, which Space turns on or off.
    Bot(bool),
    /// Set in the user's agent settings, read only; `None` where they don't say.
    Agent(Option<bool>),
}

impl AgentSwitch {
    /// `key` and `<key>From` of bot `v`; `None` from a host or an agent without the switch.
    fn parse(v: &Value, key: &str) -> Option<Self> {
        let on = v[key].as_bool();
        if v[format!("{key}From")] == "agent" { Some(Self::Agent(on)) } else { on.map(Self::Bot) }
    }

    /// Whether it's on; `None` where the agent's settings don't say.
    #[must_use]
    pub fn on(self) -> Option<bool> {
        match self {
            Self::Bot(on) => Some(on),
            Self::Agent(on) => on,
        }
    }

    /// The bot's own value, the one a save sends; `None` for the agent's settings, which Codync doesn't change.
    #[must_use]
    pub fn own(self) -> Option<bool> {
        if let Self::Bot(on) = self { Some(on) } else { None }
    }

    /// Space on it: the bot's own turns over, the agent's settings stay.
    #[must_use]
    pub fn toggled(self) -> Self {
        if let Self::Bot(on) = self { Self::Bot(!on) } else { self }
    }
}

/// A bot's `limits`: each one the host sends that this TUI knows.
fn parse_limits(v: &Value) -> BTreeMap<LimitKey, Limit> {
    let known = |(key, limit): (&String, &Value)| {
        Some((LimitKey::from_wire(key)?, serde_json::from_value(limit.clone()).ok()?))
    };
    v.as_object().into_iter().flatten().filter_map(known).collect()
}

/// `limit` a step of `scale` up or down, within it.
#[must_use]
fn stepped(scale: Scale, limit: Limit, d: isize) -> Limit {
    let at = if d < 0 { limit.at.saturating_sub(scale.step) } else { limit.at.saturating_add(scale.step) };
    Limit { at: at.clamp(scale.min, scale.max), ..limit }
}

/// A key on a limit's row: `toggle` turns it on or off, otherwise `d` steps its number while it's on.
pub fn pressed(scale: Scale, limit: Limit, toggle: bool, d: isize) -> Limit {
    match (toggle, limit.on) {
        (true, _) => Limit { on: !limit.on, ..limit },
        (false, true) => stepped(scale, limit, d),
        (false, false) => limit,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_status_reads_in_todays_words_and_a_host_before_2_57_0s() {
        let read = |word: &str| status(&json!(word));
        assert_eq!([read("needsYou"), read("needsInput")], [Some(Status::NeedsYou); 2]);
        assert_eq!([read("failed"), read("error")], [Some(Status::Failed); 2]);
        assert_eq!([read("idle"), read("working"), read("napping")], [Some(Status::Idle), Some(Status::Working), None]);
    }

    #[test]
    fn the_roster_says_who_wrote_the_last_message_in_the_terminals_language() {
        crate::tui::l10n::set_language("zh-Hant");
        let line = |bot: Value| Bot::parse(&bot).unwrap().last_line();
        let mine = json!({"id": "b", "name": "Ada", "lastMessage": "You: Fix {text}", "lastMine": true});
        assert_eq!(line(mine), "你：Fix {text}");
        assert_eq!(line(json!({"id": "b", "name": "Ada", "lastMessage": "You: hi"})), "You: hi", "a bot's own words");
    }
}
