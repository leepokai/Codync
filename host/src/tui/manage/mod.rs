//! The settings the other apps keep next to the chat, as TUI sheets: a bot's memory and
//! routines, the marketplace (agents, connectors, skills), agent sign-in with its setup
//! terminal, and the pieces of a message you can act on (reactions, sent files).

mod agent;
mod all_work;
mod analytics;
mod computer;
mod connector;
mod dev_servers;
mod fields;
mod gear;
mod gear_mcp;
mod icons;
mod library;
mod login_keys;
mod market;
mod mcp_access;
mod memory;
mod memory_edit;
mod memory_import;
mod network;
mod network_assistants;
mod network_rules;
mod network_setup;
mod older;
mod other_computers;
mod pages;
mod plan;
mod replies;
mod routines;
mod scroll;
mod skill;
mod threads;
mod when;
mod work;
mod workflow_edit;
mod workflow_outline;
mod workflow_sync;
mod workflows;

pub use all_work::{AllWork, AllWorkRow};
pub use analytics::AnalyticsSheet;
pub use connector::{Connection, ConnectorPage};
pub(in crate::tui) use connector::{connection, last_error, reconnect, setup_rows, tools_title};
pub use dev_servers::{DevServer, DevServerSummary, DevServersSheet, LogsView, summary as dev_server_summary};
pub use fields::{handoff_fields, name_fields};
pub use gear::{Gear, GearRow};
pub use gear_mcp::{Mcp, McpState, ago};
pub use icons::icon_fields;
pub use library::{ArtifactTitles, LibraryItem};
pub use login_keys::KeyImport;
pub(in crate::tui) use market::{choice_label, missing_runtime};
pub use mcp_access::{
    DraftField as McpDraftField, GROUPS as MCP_GROUPS, McpReply, McpSheet, McpStep, RuleDraft,
    days_left as mcp_days_left,
};
pub use memory::{MemoryMode, MemorySheet, Section};
pub use memory_edit::MemoryEdit;
pub use memory_import::{IMPORT_TYPES, Import};
pub use network::{NetReply, NetworkSheet, Recovery, Step};
pub use network_rules::{RuleField, RuleForm, label, level_detail, level_name};
pub use network_setup::{CONNECTORS, Setup, SetupField};
pub use older::OlderThreads;
#[cfg(test)]
pub(in crate::tui) use other_computers::tests::row as computer_row;
pub use other_computers::{AddFolder, ComputerPage, Line as ComputerLine, Other, State as ComputerState};
pub use pages::Page;
pub use plan::{PlanFetched, PlanLink, PlanRead, PlanSheet};
pub use scroll::Scroll;
pub use skill::SkillSheet;
pub use threads::{Fetched, ThreadEntries, ThreadSheet};
pub use when::complete_zone;
pub use work::{CutIn, DetailRow, DetailSection, Offers, WorkAct, giving_way};
pub(in crate::tui) use workflow_edit::{Lane, step_rows};
pub(in crate::tui) use workflow_outline::{add_kinds, feeds, field_rows, kind_name};
pub use workflows::{WorkflowAdd, WorkflowDetail, WorkflowEdit, WorkflowPage, WorkflowRun, WorkflowSheet};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use serde_json::{Value, json};

use super::app::{After, App, Editor};

/// Quick reactions, as the other apps offer them.
pub const REACTIONS: [&str; 6] = ["👍", "❤️", "😂", "🎉", "👀", "✅"];

/// Replies to the sheets' commands.
#[derive(Clone)]
pub enum Reply {
    /// A dev server's log, by the server's id.
    DevServerLogs(String),
    Memory(String),
    MemorySaved(String),
    /// A layer's `MEMORY.md`, for the memory sheet to show.
    MemoryMain(String),
    /// A note the bot's memory sheet has open.
    MemoryFile(String),
    /// One of the user's own edits to that bot's memory (`saveMemoryFile`, `deleteMemoryFile`, …).
    MemoryEdited(String),
    /// A note fetched to open in its editor.
    MemoryNote(String),
    /// Claude Code's notes the bot could bring in (`memoryImportSources`).
    MemoryImportSources(String),
    /// `importMemory` for that bot.
    MemoryImported(String),
    Routines(String),
    /// A page of a bot's older threads (`olderThreads`), for that request (`older::ask`).
    OlderThreads(String, u64),
    /// A page of `bot`'s older threads looked through for the thread of `task`, opened from the chat (`open_plan_thread`);
    /// `asked`: from the row its question left there.
    FindThread {
        bot: String,
        task: String,
        asked: bool,
    },
    /// `cancelFollowUp` for that bot: its row leaves the list once the host has dropped it.
    FollowUpCancelled(String),
    RoutineSaved,
    /// A bot's Library (`library {botId}`).
    Library(String),
    /// `botComputers` or `setBotComputer` for that bot's Computer page: the list as it stands.
    BotComputers(String),
    /// `remoteBrowse` for Add folder on a computer of a bot's Computer page.
    RemoteBrowse {
        bot: String,
        computer: String,
    },
    /// `stopRemoteWork` for that bot: the list again once the job stopped.
    RemoteJobStopped(String),
    /// What an agent brings on its own (`agentGear`), for its sign-in sheet.
    Gear(String),
    /// What one login of an agent brings in MCP servers (`agentMcp`): the agent and the login asked for.
    Mcp(String, Option<String>, u64),
    /// A routine's webhook URL and key: copied as a ready-to-run curl.
    Webhook,
    /// A voice call's own messages, by call id.
    CallEntries(String),
    /// A thread's transcript (`threadEntries`), by thread id.
    ThreadEntries(String),
    /// `readPlan` for a plan thread's sheet, by the plan's task id.
    Plan(String),
    /// `send` to a task's thread (the task's id; its thread may change meanwhile): its draft leaves the composer once
    /// the host has the message.
    ThreadSent(String),
    /// A registry page: the search it lists and the cursor it was asked at (`None`: the first page).
    Registry {
        search: String,
        cursor: Option<String>,
    },
    Skills,
    /// A skill's instructions, for the details sheet with that id.
    SkillDetails(String),
    /// An installed connector's page (`connectorDetails`), by the connector's id and the page's check number.
    ConnectorDetails(String, u64),
    /// `credentialUpdateConnector` from a connector's key form (its id): saved like `FieldsSaved`, then its page checks again.
    ConnectorKeysSaved(String),
    Auth(String),
    /// A setup terminal opened: the login profile it signs in, or whether it installs (and runs on without the screen).
    Setup {
        login_profile: Option<String>,
        install: bool,
    },
    /// An agent's login profiles changed (`backends` comes with the answer), on its sheet.
    LoginProfiles(String),
    /// `addLoginProfile` for that agent: the new login profile signs in, or gets its keys, next.
    LoginProfileAdded(String),
    /// `setLoginProfileKeys` for a login profile of that agent: its key form closes and its sheet shows the answer.
    LoginKeys(String),
    /// Who still uses an agent (`agentUsage`), asked before turning it off: anyone, and its sheet asks first.
    AgentUsage(String),
    /// `setAgentEnabled` / `uninstallAgent` for that agent: its sheet shows the answer, with the new agent list.
    AgentManaged(String),
    /// `loginShellVariables`, for the import list of that login profile.
    ShellVariables(String),
    FieldsSaved,
    /// `installConnector` from a connector's form (its Connect): saved like `FieldsSaved`, and how it ended is reported.
    ConnectorInstalled,
    /// `renameWork` from a Fields sheet: saved like `FieldsSaved`, and an older thread's row takes the name.
    ThreadRenamed {
        bot: String,
        task: String,
        title: String,
    },
    /// `renameSection` from a Fields sheet: saved like `FieldsSaved`, and the fold follows the name.
    SectionRenamed {
        from: String,
        to: Option<String>,
    },
    SignIn,
    Models(super::app::ModelKey),
    ScopedModes(super::app::ScopedModeKey),
    Downloaded,
    /// Something changed: every open sheet loads again.
    Changed,
    /// A workflow sheet's command.
    Workflow(WorkflowReply),
}

/// Which workflow command the reply belongs to.
#[derive(Clone)]
pub enum WorkflowReply {
    List,
    /// `id` empty: the workflow just created.
    Open {
        id: String,
        edit: bool,
    },
    Refresh(String),
    Runs(String),
    Saved(String),
    Started,
    Run(String),
    Deleted,
    Versions(String),
}

/// A bot's Library tab: its artifacts and the files shared in its chat, newest first.
pub struct Library {
    pub bot: String,
    pub items: Option<Vec<LibraryItem>>,
    pub cursor: usize,
}

/// A bot's Details page: what it does. Its tasks come from the bot (`work.rs` lays out the rows); the routines and
/// follow-ups are loaded here.
#[derive(Default)]
pub struct DetailsPage {
    pub bot: String,
    pub routines: Option<Vec<Value>>,
    /// The bot's runs, newest first.
    pub runs: Vec<Value>,
    /// The follow-ups the bot set for itself that still wait.
    pub follow_ups: Vec<Value>,
    /// The bot's threads that ended before its `work` carries them, listed under Recent.
    pub older: Box<OlderThreads>,
    /// Over `rows`.
    pub cursor: usize,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RoutineField {
    Name,
    Instruction,
    Folder,
    When,
}

pub struct RoutineForm {
    pub bot: String,
    pub id: Option<String>,
    pub name: Editor,
    pub instruction: Editor,
    pub when: Editor,
    /// The full path its runs work in, empty for the bot's own folder; `None` on a host without `routineFolder`.
    pub folder: Option<Editor>,
    /// What an edited routine runs on; kept when `when` stays empty.
    pub original: Value,
    pub original_text: String,
    pub field: RoutineField,
    pub error: Option<String>,
    pub saving: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tab {
    Agents,
    Connectors,
    Skills,
}

pub const TABS: [(Tab, &str); 3] = [(Tab::Agents, "Agents"), (Tab::Connectors, "Connectors"), (Tab::Skills, "Skills")];

pub struct Market {
    pub tab: Tab,
    pub query: Editor,
    /// The registry search the connector list shows; `None` before the first page.
    pub searched: Option<String>,
    pub registry: Vec<Value>,
    pub next: Option<String>,
    pub skills: Option<Vec<Value>>,
    pub loading: bool,
    pub cursor: usize,
    pub error: Option<String>,
    /// Disabled agents show in the Agents list too (hidden by default, as in the pickers).
    pub show_disabled: bool,
}

pub enum Row<'a> {
    /// Some agents run on Node.js and the computer has none: adds Codync's copy.
    Node,
    Agent(&'a Value),
    Installed(&'a Value),
    Custom,
    Registry(&'a Value),
    OwnSkill(&'a Value),
    Skill(&'a Value),
}

pub struct AgentSetup {
    pub backend: String,
    pub auth: Option<Value>,
    /// A check or a browser sign-in is running.
    pub busy: bool,
    /// The login profile its agent signs in itself, in a browser on the computer, until the host answers.
    pub signing_in: Option<String>,
    pub cursor: usize,
    pub error: Option<String>,
}

pub enum SetupRow {
    Install,
    Node,
    Login,
    Method(Value),
    Check,
    /// Opens the read-only lists of what this agent already brings.
    Brings,
    /// The default login profile, the login the computer already has (the agent's `defaultLoginProfile`): ↵ checks
    /// it again, `r` names it.
    DefaultLoginProfile,
    /// One of the agent's other login profiles: ↵ signs an account in or edits an API key's keys, `r` names it, `x`
    /// removes it.
    LoginProfile(Value),
    /// Adds an account login profile; its sign-in follows. Only for an agent with a `loginProfileSignIn`.
    AddAccount,
    /// Adds an API key login profile; its key form follows.
    AddApiKey,
    /// Turns the agent on or off for new picks on this computer (`setAgentEnabled`); off asks who still uses it first.
    Enabled,
    /// Pins the agent on this terminal, or unpins it: pinned agents list first in Extensions.
    Pin,
    /// Uninstalls what Codync installed for the agent on this computer (`uninstallAgent`); only offered where the host
    /// says it installed some of it.
    Uninstall,
}

pub struct Input {
    pub name: String,
    pub label: String,
    pub secret: bool,
    pub required: bool,
    pub multiline: bool,
    pub placeholder: String,
    pub ed: Editor,
}

pub enum Submit {
    Icon(String),
    AgentEnv(String),
    Connection(Box<super::connections::Connection>),
    Connector(Value),
    /// New values for an installed connector's saved keys (its id), for Reconnect.
    ConnectorKeys(String),
    Import,
    /// A handoff card's text (the card's entry id).
    Handoff(String),
    /// A bot's section (its id): a name, or empty for none.
    Section(String),
    /// A section's new name (its current one), or empty to remove it.
    RenameSection(String),
    /// This computer's name, or empty for its hostname (`setComputerName`).
    ComputerName,
    RenameArtifact {
        bot: String,
        artifact: String,
    },
    /// A thread's new name (`renameWork`).
    RenameThread {
        bot: String,
        task: String,
    },
    /// A login profile's name, or empty for who it signs in; no `login_profile`: the agent's default one.
    RenameLoginProfile {
        backend: String,
        login_profile: Option<String>,
    },
    /// An API key login profile's variables; `saved`: the names it already has, which ^x removes.
    LoginProfileKeys {
        backend: String,
        login_profile: String,
        saved: Vec<String>,
    },
    /// A bot's memory: a fact's line or a note.
    Memory(MemoryEdit),
}

/// A few labeled text fields: an agent's keys, a connector's setup, a pasted MCP config.
pub struct Fields {
    pub title: String,
    pub note: String,
    /// A connector's ways to run (row 0 when there are several).
    pub choices: Vec<String>,
    pub choice: usize,
    pub inputs: Vec<Input>,
    pub cursor: usize,
    pub error: Option<String>,
    pub saving: bool,
    pub submit: Submit,
}

impl Fields {
    fn offset(&self) -> usize {
        usize::from(self.choices.len() > 1)
    }

    pub fn current(&mut self) -> Option<&mut Input> {
        let i = self.cursor.checked_sub(self.offset())?;
        self.inputs.get_mut(i)
    }

    /// What is typed, by input name: a secret as it is, other text trimmed. Empty inputs are left out.
    fn typed(&self) -> serde_json::Map<String, Value> {
        let typed = self.inputs.iter().filter(|i| !i.ed.text.trim().is_empty());
        typed.map(|i| (i.name.clone(), if i.secret { i.ed.text.as_str() } else { i.ed.text.trim() }.into())).collect()
    }
}

/// The running setup terminal, which takes over the whole screen.
pub struct Shell {
    pub id: String,
    /// Keys in the order typed (one sender, one request at a time).
    pub input: tokio::sync::mpsc::UnboundedSender<Vec<u8>>,
    pub backend: String,
    /// The login profile it signs in; `None`: the computer's own sign-in.
    pub login_profile: Option<String>,
    /// An install (or Codync's Node.js), which runs on when this app leaves it, instead of a sign-in.
    pub install: bool,
    pub exited: Option<i64>,
    /// Output not yet written to the screen.
    pub out: Vec<u8>,
}

fn s(v: &Value, k: &str) -> String {
    v[k].as_str().unwrap_or_default().to_owned()
}

fn ctrl(k: KeyEvent) -> bool {
    k.modifiers.contains(KeyModifiers::CONTROL)
}

fn newline(k: KeyEvent) -> bool {
    k.code == KeyCode::Enter && k.modifiers.intersects(KeyModifiers::SHIFT | KeyModifiers::ALT)
        || k.code == KeyCode::Char('j') && ctrl(k)
}

impl App {
    fn sheet(&self, method: &'static str, body: Value, r: Reply) {
        self.call(method, body, After::Sheet(r));
    }

    /// Loads what voice call `call` in `bot`'s chat carried, for its unfolded conversation.
    pub(in crate::tui) fn fetch_call(&self, bot: &str, call: &str) {
        self.sheet("callEntries", json!({"botId": bot, "callId": call}), Reply::CallEntries(call.to_owned()));
    }

    // ---------- a message's actions ----------

    pub(super) fn react(&mut self, entry: &str, i: usize) {
        if let Some(e) = REACTIONS.get(i) {
            self.call("react", json!({"entryId": entry, "emoji": e}), After::Nothing);
        }
    }

    /// `f` while a download runs: stops it.
    fn cancel_download(&mut self) -> bool {
        let running = self.download.take().is_some();
        if running {
            self.flash("Download cancelled · f retries");
        }
        running
    }

    /// Saves a message's files, or its artifact, to Downloads.
    pub(super) fn save_files(&mut self, bot: &str, entry: &str, data: &Value) {
        if self.cancel_download() {
            return;
        }
        if let Some(artifact) = data["artifact"]["id"].as_str() {
            self.fetch_artifact(bot, artifact, super::net::artifacts::ArtifactTo::Downloads);
            return;
        }
        if let Some(meta) = data["files"].as_array().and_then(|files| files.first()) {
            match serde_json::from_value(meta.clone()) {
                Ok(file) => self.download_shared(entry.to_owned(), file),
                Err(error) => self.flash(&format!("Invalid file: {error}")),
            }
            return;
        }
        let files: Vec<(String, String)> = data["attachments"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|a| Some((a["id"].as_str()?.to_owned(), a["name"].as_str()?.to_owned())))
            .collect();
        if files.is_empty() {
            self.flash("No files on that message");
            return;
        }
        self.save_uploads(bot, files);
    }

    /// Saves a file the bot shared (`readFile`), with progress; `f` again cancels.
    fn download_shared(&mut self, entry: String, file: crate::chat::files::SharedFile) {
        self.download = Some(self.client.download_file(entry, file, self.tx.clone()));
        self.flash("Downloading… · f cancels");
    }

    /// Saves files the user attached (`(upload id, name)`, `readUpload`).
    fn save_uploads(&mut self, bot: &str, files: Vec<(String, String)>) {
        self.flash("Saving…");
        self.client.spawn_download(bot.to_owned(), files, self.tx.clone());
    }

    // ---------- model picker ----------

    /// The key a model list is kept under; an empty login profile is the default login.
    pub(in crate::tui) fn model_key(backend: &str, login_profile: Option<&str>) -> super::app::ModelKey {
        (backend.to_owned(), login_profile.filter(|s| !s.is_empty()).map(str::to_owned))
    }

    /// The model list `backend` on `login_profile` offers: `Some(None)` while it loads.
    pub(in crate::tui) fn models_for(
        &self,
        backend: &str,
        login_profile: Option<&str>,
    ) -> Option<&Option<Vec<super::app::AgentModel>>> {
        self.models.get(&Self::model_key(backend, login_profile))
    }

    /// Whether that model list came with Fast mode.
    pub(in crate::tui) fn has_fast_mode(&self, backend: &str, login_profile: Option<&str>) -> bool {
        self.fast_mode.contains(&Self::model_key(backend, login_profile))
    }

    /// The key a bot- or thread-scoped permission list is kept under.
    pub(in crate::tui) fn scoped_mode_key(
        bot_id: &str,
        backend: &str,
        login_profile: Option<&str>,
    ) -> super::app::ScopedModeKey {
        (bot_id.to_owned(), backend.to_owned(), login_profile.filter(|s| !s.is_empty()).map(str::to_owned))
    }

    /// Loads `bot_id`'s permission modes for `backend` (on `login_profile`, if any), kept apart from shared lists.
    pub(in crate::tui) fn want_scoped_modes(&mut self, bot_id: &str, backend: &str, login_profile: Option<&str>) {
        let key = Self::scoped_mode_key(bot_id, backend, login_profile);
        if !bot_id.is_empty() && !backend.is_empty() && !self.scoped_modes.contains_key(&key) {
            self.scoped_modes.insert(key.clone(), None);
            self.sheet(
                "agentModels",
                json!({"backend": backend, "loginProfile": key.2, "botId": bot_id}),
                Reply::ScopedModes(key),
            );
        }
    }

    /// Re-fetches `bot_id`'s permission modes when opening its settings or thread sheet so eligibility is fresh.
    pub(in crate::tui) fn refresh_scoped_modes(&mut self, bot_id: &str, backend: &str, login_profile: Option<&str>) {
        let key = Self::scoped_mode_key(bot_id, backend, login_profile);
        self.scoped_modes.remove(&key);
        self.want_scoped_modes(bot_id, backend, login_profile);
    }

    /// Drops cached scoped permission modes for `bot_id` and its threads when its state or eligibility changes.
    pub(in crate::tui) fn invalidate_scoped_modes_for(&mut self, bot_id: &str) {
        let mut ids: Vec<String> = vec![bot_id.to_owned()];
        if let Some(bot) = self.bots.get(bot_id) {
            ids.extend(bot.work.iter().filter_map(|t| t.thread.clone()));
        }
        self.scoped_modes.retain(|(id, ..), _| !ids.iter().any(|target| target == id));
    }

    /// Re-requests scoped permission modes for any open bot settings form or thread sheet affected by an
    /// invalidation (`bot_id == None` refreshes all open forms/sheets, e.g., after a network or setup change).
    pub(in crate::tui) fn refresh_open_scoped_modes(&mut self, bot_id: Option<&str>) {
        let mut targets: Vec<(String, String, Option<String>)> = Vec::new();
        for overlay in &self.overlays {
            match overlay {
                super::app::Overlay::Form(f) if bot_id.is_none_or(|id| id == f.bot_id) => {
                    targets.push((f.bot_id.clone(), f.backend.clone(), f.login_profile.clone()));
                    if let Some(agent) = &f.thread_agent {
                        targets.push((f.bot_id.clone(), agent.backend.clone(), agent.login_profile.clone()));
                    }
                }
                super::app::Overlay::Thread(sheet) if bot_id.is_none_or(|id| id == sheet.bot) => {
                    if let Some(task) =
                        self.bots.get(&sheet.bot).and_then(|b| b.work.iter().find(|t| t.id == sheet.task))
                        && let Some(p) = self.thread_options_of(task)
                    {
                        let scope_id = task.thread.as_deref().unwrap_or(&sheet.bot).to_owned();
                        targets.push((scope_id, p.agent.clone(), p.login_profile.clone()));
                    }
                }
                _ => {}
            }
        }
        for (scope_id, backend, login_profile) in targets {
            self.want_scoped_modes(&scope_id, &backend, login_profile.as_deref());
        }
    }

    /// Loads the models `backend` (on `login_profile`, if any) offers, once per run.
    pub(super) fn want_models(&mut self, backend: &str, login_profile: Option<&str>) {
        let key = Self::model_key(backend, login_profile);
        if !backend.is_empty() && !self.models.contains_key(&key) {
            self.models.insert(key.clone(), None);
            self.sheet("agentModels", json!({"backend": backend, "loginProfile": key.1}), Reply::Models(key));
        }
    }

    /// ←→ on the model field: "default", then each advertised model.
    pub(super) fn cycle_model(
        &self,
        backend: &str,
        login_profile: Option<&str>,
        current: &str,
        d: isize,
    ) -> Option<String> {
        let list = self.models_for(backend, login_profile)?.as_ref()?;
        let mut ids = vec![String::new()];
        ids.extend(list.iter().filter(|m| !m.id.is_empty()).map(|m| m.id.clone()));
        let i = ids.iter().position(|x| x == current).unwrap_or(0);
        Some(ids[super::app::cycle(i, d, ids.len())].clone())
    }

    /// The settings (effort, fast…) `backend`'s `model` offers.
    pub(crate) fn model_settings(
        &self,
        backend: &str,
        login_profile: Option<&str>,
        model: &str,
    ) -> &[super::app::ModelOption] {
        let list = self.models_for(backend, login_profile).and_then(Option::as_ref);
        list.and_then(|l| l.iter().find(|m| m.id == model)).map_or(&[], |m| &m.options)
    }
}

/// Opens `url` in this computer's browser, when the host is this computer.
pub(super) fn open_browser(url: &str, host: &str) -> bool {
    let local = ["//127.0.0.1", "//localhost", "//[::1]"].iter().any(|h| host.contains(h));
    local && !url.is_empty() && crate::service::open(std::ffi::OsStr::new(url))
}
