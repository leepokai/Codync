//! What an agent can do about its context, derived conservatively from the adapter Codync runs, the backend it is
//! known to be, and the commands that agent actually advertised. Evidence is never widened by the command's name
//! alone: a `compact` command means host compaction only for a backend whose compact behavior Codync has verified.

use super::{Adapter, commands};
use crate::store::{BotConfig, Store};

/// How the host may pass preservation instructions to a compact command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompactInput {
    /// `/compact <keep-list>`: the command reads trailing instructions.
    KeepList,
    /// `/compact`: the command takes no input; the keep-list is already in the session's opening.
    None,
}

/// What Codync may do itself about this agent's context. Telemetry is separate: any agent's `usage_update` is
/// recorded, while backend-specific usage notifications are added only after being verified.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ContextCapabilities {
    /// A host-started compaction command, when verified.
    pub compact: Option<CompactInput>,
    /// The agent compacts its own context when it fills. Such an agent is observed, not rolled over merely because
    /// Codync cannot compact it.
    pub agent_managed: bool,
}

impl ContextCapabilities {
    /// A conversation with reliable usage needs host rollover because nothing else protects it.
    pub fn rollover_only(self) -> bool {
        self.compact.is_none() && !self.agent_managed
    }
}

/// The capabilities of the agent `cfg` runs on, as far as current evidence shows. `adapter` is the running adapter
/// when one is known, or the harness's own before it starts.
pub fn of(store: &Store, cfg: &BotConfig, adapter: Adapter) -> ContextCapabilities {
    let compact = match adapter {
        Adapter::Claude => Some(CompactInput::KeepList),
        Adapter::Codex => Some(CompactInput::None),
        Adapter::Other if cfg.backend == "grok" && advertises_compact(store, cfg) => Some(CompactInput::None),
        Adapter::Other => None,
    };
    let agent_managed = cfg.backend == "devin";
    ContextCapabilities { compact, agent_managed }
}

/// Grok's `compact` was seen in the commands this bot's agent advertised. Older Grok builds and sessions whose
/// commands have not arrived yet do not get host compaction.
fn advertises_compact(store: &Store, cfg: &BotConfig) -> bool {
    commands::listed(store, cfg, &cfg.backend).iter().any(|c| c.name == "compact")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn cfg(backend: &str) -> BotConfig {
        serde_json::from_value(json!({"id": "b", "name": "B", "backend": backend})).unwrap()
    }

    #[test]
    fn owned_adapters_keep_their_verified_compact_commands() {
        let dir = std::env::temp_dir().join(format!("codync-cap-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::open(&dir.join("t.db")).unwrap();
        assert_eq!(of(&store, &cfg("custom"), Adapter::Claude).compact, Some(CompactInput::KeepList));
        assert_eq!(of(&store, &cfg("custom"), Adapter::Codex).compact, Some(CompactInput::None));
        drop(store);
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn unknown_agents_are_rollover_only_once_they_report_usage() {
        let dir = std::env::temp_dir().join(format!("codync-cap-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::open(&dir.join("t.db")).unwrap();
        let caps = of(&store, &cfg("cursor"), Adapter::Other);
        assert_eq!(caps, ContextCapabilities::default());
        assert!(caps.rollover_only());
        assert!(of(&store, &cfg("grok"), Adapter::Other).compact.is_none(), "no command evidence yet");
        assert!(!of(&store, &cfg("grok"), Adapter::Other).agent_managed, "internal compaction is not verified");
        assert!(of(&store, &cfg("devin"), Adapter::Other).agent_managed);
        assert!(!of(&store, &cfg("devin"), Adapter::Other).rollover_only());
        drop(store);
        std::fs::remove_dir_all(dir).ok();
    }
}
