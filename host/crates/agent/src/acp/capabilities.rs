//! What an agent said it can do when it started (its `initialize` answer), and which adapter it is where adapters
//! differ.

use crate::{backends::antigravity, native, project_config};
use serde_json::Value;
use std::path::Path;

/// An agent's capabilities, from its `initialize` answer.
// Each flag is one capability the agent advertised, independent of the others.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Capabilities {
    /// `session/load`: reopens a session it isn't holding, replaying its history first.
    pub load: bool,
    /// `session/resume`: reopens one without the replay.
    pub resume: bool,
    /// `session/close`: an idle session can be released while the agent keeps running.
    pub close: bool,
    /// ACP `systemPrompt`: instructions on `session/new` and `load` that the agent keeps at system level.
    pub system_prompt: bool,
    /// ACP `additionalDirectories`: folders outside `cwd` the agent may work in (see [`Self::takes_config_from`]).
    pub additional_directories: bool,
    /// `_session/steering` (not in ACP v1 yet, in Claude's, Codex's and omp's adapters' `_meta`): a message joins the
    /// running turn ([`Session::steer`](super::Session::steer)).
    pub steering: bool,
    /// `session/fork`: a new session that starts as a copy of another.
    pub fork: bool,
    /// `session/delete`: a session leaves the agent's saved history.
    pub delete: bool,
    /// It reports the work it runs in the background ([`background_tasks_meta`](super::claude::background_tasks_meta)).
    pub tasks: bool,
    pub adapter: Adapter,
    /// The agent's name and version (`agentInfo`).
    pub name: Option<String>,
    pub version: Option<String>,
}

impl Capabilities {
    pub fn from_initialize(init: &Value) -> Self {
        let caps = &init["agentCapabilities"];
        let session = |key: &str| caps["sessionCapabilities"][key].is_object();
        let info = |key: &str| init["agentInfo"][key].as_str().map(str::to_owned);
        Self {
            load: caps["loadSession"].as_bool().unwrap_or(false),
            resume: session("resume"),
            close: session("close"),
            system_prompt: session("systemPrompt"),
            additional_directories: session("additionalDirectories"),
            steering: init["_meta"]["steering"]["supported"] == true,
            fork: session("fork"),
            delete: session("delete"),
            tasks: super::claude::reports_tasks(init),
            adapter: Adapter::of(init),
            name: info("name"),
            version: info("version"),
        }
    }

    /// How a session it isn't holding opens again, when it can: `resume` first, as the client keeps its own
    /// transcript and drops the history `load` replays; `load` where it has no `resume`.
    pub fn reopen(&self) -> Option<Reopen> {
        if self.resume { Some(Reopen::Resume) } else { self.load.then_some(Reopen::Load) }
    }

    /// Whether the agent, given `folder` besides the one it starts in (`additionalDirectories`), takes the agent config
    /// there or above it in its repository (instructions, rules, skills) into the session. Blocking.
    pub fn takes_config_from(&self, folder: &Path) -> bool {
        match self.name.as_deref() {
            // Codync's own adapters give Claude Code the folder for its files alone (`native::claude::launch`), and
            // Codex none.
            Some(native::claude::agent::NAME | native::codex::agent::NAME) => false,
            Some(name) if antigravity::is_server(name) => project_config::reaches(folder, project_config::ANTIGRAVITY),
            // What another takes isn't known (another adapter of Claude Code's included), so any agent's config counts.
            _ => project_config::reaches(folder, &project_config::any_agents()),
        }
    }

    /// An OpenCode older than 2 retries a model call its provider refused forever (a used-up free quota, a bad key), so
    /// such a turn never ends (anomalyco/opencode#41848); 2.x returns the error at once.
    pub fn never_ends_refused_turns(&self) -> bool {
        self.is_opencode() && self.version.as_deref().is_some_and(outdated_opencode)
    }

    /// OpenCode 2.x drops the app's MCP servers from its sessions once it has been idle a while (#508).
    pub fn drops_servers(&self) -> bool {
        self.is_opencode() && !self.never_ends_refused_turns()
    }

    /// Kilo stops a turn cancelled before its first word, but may answer its prompt only a minute later
    /// ([`Acp::end_late_stop`](super::Acp::end_late_stop)).
    pub fn answers_early_stops_late(&self) -> bool {
        self.name.as_deref() == Some("Kilo")
    }

    /// Kilo and `DeepSeek` Harness go on towards a goal by themselves and never say that such a turn began or ended: only
    /// what they do in it shows.
    pub fn own_turns_untold(&self) -> bool {
        matches!(self.name.as_deref(), Some("Kilo" | "deepseek-harness-acp"))
    }

    /// `DeepSeek` Harness keeps a prompt that comes in a turn it began by itself for its next one, and sends each message
    /// whole, so one may go out at any time. Not known of another agent that has such turns.
    pub fn queues_prompts(&self) -> bool {
        self.name.as_deref() == Some("deepseek-harness-acp")
    }

    /// OpenCode ignores `session/cancel` outside a prompt. On `DeepSeek` Harness it can miss the gap between
    /// goal rounds. Close the session before reporting that the agent's own turn has stopped.
    pub fn stop_own_turn_by_closing(&self) -> bool {
        self.is_opencode() || self.name.as_deref() == Some("deepseek-harness-acp")
    }

    fn is_opencode(&self) -> bool {
        self.name.as_deref() == Some("OpenCode")
    }
}

/// Whether OpenCode `version` is before 2, which [never ends a refused turn](Capabilities::never_ends_refused_turns).
pub(crate) fn outdated_opencode(version: &str) -> bool {
    semver::Version::parse(version).is_ok_and(|v| v.major < 2)
}

/// Whether `method` opens a session.
pub fn opens_session(method: &str) -> bool {
    matches!(method, "session/new" | "session/fork")
        || [Reopen::Load, Reopen::Resume].iter().any(|r| r.method() == method)
}

/// How a session reopens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reopen {
    Load,
    Resume,
}

impl Reopen {
    /// Its request.
    pub fn method(self) -> &'static str {
        match self {
            Self::Load => "session/load",
            Self::Resume => "session/resume",
        }
    }
}

/// Which adapter answered `initialize`, where an app treats it apart from the others.
// Not `non_exhaustive`: `Other` stands for every adapter not named.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Adapter {
    /// Codync's Claude Code adapter ([`native::claude`](crate::native::claude)): takes `_meta.systemPrompt` and
    /// `_meta.claudeCode.options`, and `/compact <instructions>`.
    Claude,
    /// Codync's Codex adapter ([`native::codex`](crate::native::codex)): `/compact`, and what a summary keeps in
    /// `_meta` ([`summary::meta`](crate::native::codex::summary::meta)).
    Codex,
    #[default]
    Other,
}

impl Adapter {
    /// Whether a session reopened in a new process (`session/load`) sends the same prompt prefix, so its next turn
    /// reads the provider's cache while that is still warm. Claude: measured on Codync Dev's turns (2026-12-03), the
    /// first turn after a reopen 31–60 minutes into a one-hour cache wrote only its new message (0.8k–31k tokens
    /// against 256k–862k read, 12 of 12). Codex looked the same on a few small October sessions: not enough yet.
    pub fn resume_reads_cache(self) -> bool {
        matches!(self, Self::Claude)
    }

    /// Whether the agent loads MCP tools behind its tool search instead of sending each definition with every request,
    /// so a server added on a restart leaves the cached prefix as it was, and the agent tells the model of the new
    /// tools itself. Claude Code always does. Codex does where its model supports `tool_search`, which nothing Codync
    /// reads from it says yet, so it counts as loading them upfront.
    pub fn defers_mcp_tools(self) -> bool {
        matches!(self, Self::Claude)
    }

    fn of(init: &Value) -> Self {
        if init["agentCapabilities"]["_meta"]["claudeCode"].is_object() {
            Self::Claude
        } else if init["agentInfo"]["name"] == native::codex::agent::NAME {
            Self::Codex
        } else {
            Self::Other
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn opencode(version: &str) -> Capabilities {
        Capabilities::from_initialize(&json!({"agentInfo": {"name": "OpenCode", "version": version}}))
    }

    #[test]
    fn only_opencode_before_2_never_ends_a_refused_turn() {
        assert!(opencode("1.19.5").never_ends_refused_turns());
        assert!(!opencode("2.2.6").never_ends_refused_turns());
        assert!(!opencode("dev").never_ends_refused_turns());
        let kilo = Capabilities::from_initialize(&json!({"agentInfo": {"name": "Kilo", "version": "1.0.0"}}));
        assert!(!kilo.never_ends_refused_turns());
        assert!(kilo.answers_early_stops_late() && !opencode("2.2.6").answers_early_stops_late());
        assert!(!Capabilities::from_initialize(&json!({})).never_ends_refused_turns());
        assert!(opencode("2.2.6").drops_servers() && !opencode("1.19.5").drops_servers() && !kilo.drops_servers());
    }

    /// Codync's adapter gives Claude Code a folder for its files alone; Antigravity takes its own config from it, and
    /// an agent or adapter nothing is known of counts as taking any.
    #[test]
    fn only_some_agents_take_config_from_a_folder_they_are_given() {
        let folder = std::env::temp_dir().join(format!("codync-agent-given-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(folder.join(".claude/skills")).expect("Claude Code's skills");
        let named = |name: &str| {
            let meta = json!({"claudeCode": {}});
            Capabilities::from_initialize(&json!({"agentInfo": {"name": name}, "agentCapabilities": {"_meta": meta}}))
        };
        let claude = named(native::claude::agent::NAME);
        let antigravity = [named("Antigravity ACP Server"), named("antigravity-acp")];
        assert!(!claude.takes_config_from(&folder));
        assert!(named("@agentclientprotocol/claude-agent-acp").takes_config_from(&folder), "another of its adapters");
        assert!(antigravity.iter().all(|a| !a.takes_config_from(&folder)), "Claude Code's files aren't its own");
        std::fs::write(folder.join("AGENTS.md"), "x").expect("instructions");
        assert!(!claude.takes_config_from(&folder));
        assert!(antigravity.iter().all(|a| a.takes_config_from(&folder)));
        std::fs::remove_dir_all(folder).expect("cleanup");
    }

    #[test]
    fn a_session_reopens_by_resume_before_load() {
        let both = json!({"agentCapabilities": {"loadSession": true, "sessionCapabilities": {"resume": {}}}});
        assert_eq!(Capabilities::from_initialize(&both).reopen(), Some(Reopen::Resume), "resume first where both are");
        let resume = json!({"agentCapabilities": {"sessionCapabilities": {"resume": {}, "fork": {}}}});
        let caps = Capabilities::from_initialize(&resume);
        assert_eq!((caps.reopen(), caps.fork, caps.close), (Some(Reopen::Resume), true, false));
        assert_eq!(Capabilities::from_initialize(&json!({})).reopen(), None);
        let caps = |name: &str| {
            json!({"agentInfo": {"name": name},
            "agentCapabilities": {"loadSession": true, "sessionCapabilities": {"resume": {}}}})
        };
        assert_eq!(Capabilities::from_initialize(&caps("Antigravity ACP Server")).reopen(), Some(Reopen::Resume));
        assert_eq!(Capabilities::from_initialize(&caps("antigravity-acp")).reopen(), Some(Reopen::Resume));
        let load = json!({"agentCapabilities": {"loadSession": true}});
        assert_eq!(Capabilities::from_initialize(&load).reopen(), Some(Reopen::Load), "load where it has no resume");
    }

    #[test]
    fn the_adapter_is_told_from_its_answer() {
        let claude =
            json!({"agentCapabilities": {"_meta": {"claudeCode": {}}}, "_meta": {"steering": {"supported": true}}});
        let caps = Capabilities::from_initialize(&claude);
        assert_eq!((caps.adapter, caps.steering), (Adapter::Claude, true));
        let codex = json!({"agentInfo": {"name": "codync-codex"}});
        assert_eq!(Capabilities::from_initialize(&codex).adapter, Adapter::Codex);
        assert_eq!(Capabilities::from_initialize(&json!({})).adapter, Adapter::Other);
    }
}
