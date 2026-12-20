//! How long an agent waits for a session's MCP servers before its first model request. One that starts without a
//! server still connecting leaves that server's tools out of the turn, and its tool list changes once they arrive.
//!
//! - oh-my-pi: `mcp.startupTimeoutMs` (default 250 ms, too short for several servers on a busy computer), or the
//!   `OMP_MCP_STARTUP_TIMEOUT_MS` variable above it. It goes on as soon as every server has connected or failed, so a
//!   longer limit only costs time while one is slow.
//!   <https://github.com/can1357/oh-my-pi/blob/main/docs/settings.md>

use crate::user_config::{omp_configs, set, var};
use std::path::Path;

const OMP_WINDOW: &str = "OMP_MCP_STARTUP_TIMEOUT_MS";
/// The longest an agent waits, in milliseconds.
const LONGEST_MS: &str = "10000";

/// Blocking: makes agent `id`, started with `env` in `cwd`, wait for its MCP servers where its own default is too
/// short for them. What the user set, in the variable or the agent's own config, stays.
pub fn wait(id: &str, env: &mut Vec<(String, String)>, cwd: &Path) {
    if id != "omp" || var(env, OMP_WINDOW).is_some() {
        return;
    }
    if omp_configs(env, cwd).any(|config| config["mcp"]["startupTimeoutMs"].is_number()) {
        return;
    }
    set(env, OMP_WINDOW, LONGEST_MS.into());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oh_my_pi_waits_for_its_servers_unless_the_user_set_how_long() {
        let dir = std::env::temp_dir().join(format!("codync-agent-mcp-startup-{}", uuid::Uuid::new_v4()));
        let (global, work) = (dir.join("agent"), dir.join("work"));
        std::fs::create_dir_all(&global).expect("dir");
        std::fs::create_dir_all(work.join(".omp")).expect("dir");
        let home = ("PI_CODING_AGENT_DIR".to_owned(), global.to_string_lossy().into_owned());
        let window = |id: &str, env: &[(String, String)]| {
            let mut env = env.to_vec();
            wait(id, &mut env, &work);
            env.into_iter().find(|(k, _)| k == OMP_WINDOW).map(|(_, v)| v)
        };
        let home = std::slice::from_ref(&home);
        assert_eq!(window("omp", home).as_deref(), Some(LONGEST_MS));
        assert_eq!(window("pi", home), None, "another agent");
        let theirs = [home[0].clone(), (OMP_WINDOW.to_owned(), "0".to_owned())];
        assert_eq!(window("omp", &theirs).as_deref(), Some("0"), "the user's variable");
        std::fs::write(global.join("config.yml"), "mcp:\n  renderMarkdownResults: false\n").expect("write");
        assert_eq!(window("omp", home).as_deref(), Some(LONGEST_MS), "another setting");
        std::fs::write(work.join(".omp/config.yml"), "mcp:\n  startupTimeoutMs: 500\n").expect("write");
        assert_eq!(window("omp", home), None, "the project's own setting");
        std::fs::remove_dir_all(dir).expect("cleanup");
    }
}
