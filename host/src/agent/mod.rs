//! Driving coding agents: harness discovery, the ACP registry, sign-in, setup
//! terminals and the per-bot actor that runs turns over ACP.

pub mod agents;
pub mod auth;
pub mod bot;
pub mod bypass_to_turbo;
pub mod elicitation;
pub mod fallback;
pub mod folder_trust;
pub mod gear;
pub mod idle_compaction;
pub mod login_profiles;
pub mod mcp_status;
pub mod new_bot;
pub mod own_memory;
pub mod own_servers;
pub mod project_settings;
pub mod server_notice;
pub mod session_messaging;
pub mod shim;
pub mod term;
pub mod versions;
pub mod warming;
pub mod workspace;

/// How the host names itself to an agent where the agent crate asks: renamed MCP servers (`codync-notion`), pi's
/// launcher and its notice.
pub const APP: &str = "codync";

/// Who the host is to Codex's own API (`codync_agent::codex_app`): the plan windows and where a bot's session is
/// listed.
pub const CODEX_CLIENT: codync_agent::codex_app::ClientInfo =
    codync_agent::codex_app::ClientInfo { name: "codync", title: "Codync", version: env!("CARGO_PKG_VERSION") };

/// Reads the login shell's PATH again and exports the search path agents start on (after an install, or a client's
/// `refreshBackends`), reporting a login shell it couldn't read.
pub async fn refresh_search_path(hub: &crate::hub::Hub) -> Result<(), tokio::task::JoinError> {
    let state = tokio::task::spawn_blocking(codync_agent::backends::hydrate_path).await?;
    crate::analytics::login_path_checked(hub, state, crate::analytics::PathStage::Refresh);
    Ok(())
}

/// Gives the agent runtime the host's data directory, binary and HTTP client: `main` at start, and tests, which
/// never run it.
pub fn init_runtime() {
    codync_agent::init(codync_agent::Setup {
        data_dir: crate::service::data_dir(),
        exe: crate::service::current_exe().ok(),
        http: crate::http,
    });
}
