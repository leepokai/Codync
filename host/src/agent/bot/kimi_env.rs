//! Kimi Code reloads its config and MCP servers from filesystem watchers (`KIMI_CODE_WATCH`,
//! on by default). Every bot on the machine shares `~/.kimi-code`, so any config change
//! re-registers tools inside running sessions and corrupts their registry: newly announced
//! tools answer "not found", tools that worked stop responding in the same session, and only
//! a process restart cleans the table ([upstream-agents/kimi.md](../../../../docs/upstream-agents/kimi.md)).
//! A bot's watchers stay off: tool changes reach it the host's way, at process start
//! (`restart_before_turn` in `session.rs`).

/// For the agent's process when the backend is Kimi Code.
pub const ENV: &[(&str, &str)] = &[("KIMI_CODE_WATCH", "off")];

/// Sets the watchers off for one launch of a Kimi Code bot; other backends ignore it.
pub fn apply(backend: &str, env: &mut Vec<(String, String)>) {
    if backend == "kimi" {
        env.extend(ENV.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kimi_launches_without_config_watchers() {
        let mut env = vec![("PATH".to_owned(), "/usr/bin".to_owned())];
        apply("kimi", &mut env);
        assert!(env.contains(&("KIMI_CODE_WATCH".to_owned(), "off".to_owned())));
    }

    #[test]
    fn other_backends_keep_their_environment() {
        let mut env = vec![("PATH".to_owned(), "/usr/bin".to_owned())];
        apply("claude", &mut env);
        assert_eq!(env.len(), 1);
    }
}
