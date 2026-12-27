//! What an agent touches on the computer, for an app that runs it in an OS sandbox: the folders it must write (its
//! logins, sessions, caches), the files in them it must not (its settings and hooks: they run outside the sandbox
//! the next time the user starts it), the project files every agent trusts, and how its own sandbox is turned off
//! (Seatbelt can't run inside Seatbelt).
//!
//! Listing too little is the safe side: the agent fails to write its state and says so.

use std::path::{Path, PathBuf};

/// Set to `1` for an agent that runs inside the app's sandbox: Codync's Codex adapter then never asks Codex for a
/// sandbox of its own, whatever the mode.
pub const OUTER_SANDBOX: &str = "CODYNC_AGENT_OUTER_SANDBOX";

/// In any agent's state folder: what it loads as settings, hooks, instructions or code.
const STATE_LOCKED: &[&str] = &[
    "settings.json",
    "settings.local.json",
    "config.toml",
    "config.json",
    "mcp.json",
    "mcp-config.json",
    "hooks",
    "plugins",
    "extensions",
    "skills",
    "commands",
    "agents",
    "rules",
    "prompts",
    "output-styles",
    "AGENTS.md",
    "CLAUDE.md",
    "GEMINI.md",
    // A login profile's Claude config (its `mcpServers` and per-project servers), and Gemini's list of trusted
    // folders (whose own settings and servers it then loads).
    ".claude.json",
    "trustedFolders.json",
];

/// In any folder an agent may write (a project, a worktree): what git, editors and agents run or load later.
pub const PROJECT_LOCKED: &[&str] = &[
    ".git/hooks",
    ".git/config",
    ".git/config.worktree",
    ".git/info/lefthook-remotes",
    ".husky",
    ".pre-commit-config.yaml",
    // Lefthook's script folders; its config files are `LEFTHOOK_CONFIGS`.
    ".lefthook",
    ".lefthook-local",
    ".vscode",
    ".idea",
    ".devcontainer",
    ".envrc",
    ".mcp.json",
    ".claude",
    ".codex",
    ".gemini",
    ".cursor",
    ".agents",
    ".opencode",
    ".github/copilot-instructions.md",
];

/// Lefthook's config files in a project, each with any of `LEFTHOOK_EXTENSIONS` (lefthook 2.3's `config/loader.go`).
const LEFTHOOK_CONFIGS: &[&str] =
    &["lefthook", ".lefthook", ".config/lefthook", "lefthook-local", ".lefthook-local", ".config/lefthook-local"];
const LEFTHOOK_EXTENSIONS: &[&str] = &["yml", "yaml", "json", "jsonc", "toml"];

/// In a git folder itself (a project's common `.git`, which a worktree's commits write): its hooks, its config and
/// the main worktree's (`extensions.worktreeConfig`), and the remote configs lefthook keeps in `info`.
pub const GIT_DIR_LOCKED: &[&str] = &["hooks", "config", "config.worktree", "info/lefthook-remotes"];

/// In the home: what a login shell, launchd, systemd or git run or read later.
pub const HOME_LOCKED: &[&str] = &[
    ".zshrc",
    ".zprofile",
    ".zshenv",
    ".zlogin",
    ".bashrc",
    ".bash_profile",
    ".profile",
    ".config/fish",
    ".gitconfig",
    ".config/git",
    "Library/LaunchAgents",
    ".config/autostart",
    ".config/systemd",
];

/// Agents' own sign-in files under the home, and the agents that read each: an agent in a sandbox never reads
/// another's (Gemini CLI and Antigravity share `~/.gemini`).
const CREDENTIALS: &[(&str, &[&str])] = &[
    (".claude/.credentials.json", &["claude"]),
    (".codex/auth.json", &["codex"]),
    (".gemini/oauth_creds.json", &["gemini", "antigravity"]),
    (".gemini/google_accounts.json", &["gemini", "antigravity"]),
    // Antigravity's own logins stored as files (`AGY_*_FORCE_FILE_*`): its ACP server's folder (`agy` and the legacy
    // `.par`) and the `agy` CLI's. A login profile's are in Codync's data folder, hidden whole.
    (".gemini/antigravity-acp/antigravity-oauth-token", &["antigravity"]),
    (".gemini/antigravity-acp/jetski-cli-oauth-token", &["antigravity"]),
    (".gemini/antigravity-acp/acp_token.json", &["antigravity"]),
    (".gemini/antigravity-acp/acp_business_token.json", &["antigravity"]),
    (".gemini/antigravity-cli/antigravity-oauth-token", &["antigravity"]),
    (".gemini/antigravity-cli/jetski-cli-oauth-token", &["antigravity"]),
    (".qwen/oauth_creds.json", &["qwen"]),
    (".local/share/opencode/auth.json", &["opencode"]),
    (".config/github-copilot", &["copilot"]),
    (".config/cursor/auth.json", &["cursor"]),
    (".grok/user-settings.json", &["grok"]),
];

/// The variable that moves an agent's sign-in files, and the folder under the home it stands for.
const CREDENTIAL_FOLDERS: &[(&str, &str, &str)] = &[
    ("claude", "CLAUDE_CONFIG_DIR", ".claude"),
    ("codex", "CODEX_HOME", ".codex"),
    ("antigravity", "GEMINI_HOME", ".gemini"),
    // Stands for the home itself.
    ("gemini", "GEMINI_CLI_HOME", ""),
    ("opencode", "XDG_DATA_HOME", ".local/share"),
    ("copilot", "XDG_CONFIG_HOME", ".config"),
    ("cursor", "XDG_CONFIG_HOME", ".config"),
];

/// Agent `backend`'s own sign-in files when it starts with `env`, there or not.
pub(crate) fn credentials_of(backend: &str, env: &[(String, String)]) -> Vec<PathBuf> {
    let Some(home) = dirs::home_dir() else { return Vec::new() };
    let moved = CREDENTIAL_FOLDERS
        .iter()
        .find(|(agent, ..)| *agent == backend)
        .and_then(|(_, name, folder)| Some((crate::user_config::var(env, name)?, *folder)));
    let place = |path: &str| match &moved {
        Some((to, folder)) => {
            Path::new(path).strip_prefix(folder).map_or_else(|_| home.join(path), |rest| to.join(rest))
        }
        None => home.join(path),
    };
    CREDENTIALS.iter().filter(|(_, agents)| agents.contains(&backend)).map(|(path, _)| place(path)).collect()
}

/// The other agents' sign-in files, for agent `backend` writing `state` (its footprint's): to hide from it. One inside
/// its own state is left alone (it writes there).
pub fn others_credentials(backend: &str, state: &[PathBuf]) -> Vec<PathBuf> {
    let Some(home) = dirs::home_dir() else { return Vec::new() };
    CREDENTIALS
        .iter()
        .filter(|(_, agents)| !agents.contains(&backend))
        .map(|(path, _)| home.join(path))
        .filter(|path| !state.iter().any(|dir| path.starts_with(dir)))
        .collect()
}

/// What agent `backend` writes and loads, on the launch environment `env` (a login profile's folder variables).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Footprint {
    /// Folders and files it writes.
    pub state: Vec<PathBuf>,
    /// Paths in them kept read-only.
    pub locked: Vec<PathBuf>,
    /// Variables that turn its own sandbox off.
    pub env: Vec<(String, String)>,
    /// Its own sign-in variables (names or `*` patterns), kept where a sandbox drops secret-looking ones.
    pub sign_in: Vec<&'static str>,
    /// Its login may be in the OS keyring (the macOS Keychain; on Linux the Secret Service, reached over the session
    /// bus), so a sandbox keeps that in reach.
    pub keyring: bool,
}

/// The model providers' sign-in and endpoint variables, which an agent that may run on any of them reads.
pub const PROVIDER_ENV: &[&str] = &[
    "ANTHROPIC_*",
    "CLAUDE_CODE_OAUTH_TOKEN",
    "OPENAI_*",
    "AZURE_OPENAI_*",
    "CODEX_API_KEY",
    "GEMINI_API_KEY",
    "GOOGLE_API_KEY",
    "GOOGLE_GENAI_*",
    "OPENROUTER_*",
    "XAI_*",
    "DEEPSEEK_*",
    "MISTRAL_*",
    "GROQ_*",
    "MOONSHOT_*",
    "KIMI_*",
    "DASHSCOPE_*",
    "CURSOR_API_KEY",
];

/// The launch variables [`footprint`] reads to find an agent's own folders: what the host passes it to tell where an
/// agent writes before starting it.
pub const FOLDER_VARS: &[&str] = &[
    "CLAUDE_CONFIG_DIR",
    "CODEX_HOME",
    "GEMINI_HOME",
    "GEMINI_CLI_HOME",
    "XDG_DATA_HOME",
    "XDG_STATE_HOME",
    "PI_CODING_AGENT_DIR",
    "KIMI_CODE_HOME",
];

pub fn footprint(backend: &str, env: &[(String, String)]) -> Footprint {
    let Some(home) = dirs::home_dir() else { return Footprint::default() };
    // A launch variable first, else the one the agent inherits from the host.
    let var = |key: &str| {
        env.iter()
            .find(|(k, v)| k == key && !v.is_empty())
            .map(|(_, v)| PathBuf::from(v))
            .or_else(|| std::env::var_os(key).filter(|v| !v.is_empty()).map(PathBuf::from))
    };
    let mut state: Vec<PathBuf> = Vec::new();
    let mut out_env: Vec<(String, String)> = vec![(OUTER_SANDBOX.into(), "1".into())];
    let mut sign_in: Vec<&'static str> = PROVIDER_ENV.to_vec();
    // Paths of the agent's own, beyond [`STATE_LOCKED`], that it loads or runs later.
    let mut own_locked: Vec<PathBuf> = Vec::new();
    let set = |key: &str| var(key).is_some();
    // Antigravity's `agy` keeps its default login in the keyring, Codex in its `keyring` and `auto` modes, Copilot CLI
    // and Goose whenever one is running.
    let keyring = matches!(backend, "antigravity" | "codex" | "copilot" | "goose");
    match backend {
        "claude" => {
            // A login profile's folder shares the rest with `~/.claude` through links, so both are written.
            state.extend(var("CLAUDE_CONFIG_DIR"));
            state.push(home.join(".claude"));
            // `~/.claude.json` stays read only: its `mcpServers` run outside the sandbox later (Claude works without
            // writing it, as the upstream check shows).
            state.push(home.join("Library/Caches/claude-cli-nodejs"));
            state.push(home.join(".cache/claude-cli-nodejs"));
            state.push(home.join(".local/state/claude"));
            // Its own updater would replace the program it runs outside the sandbox later.
            out_env.push(("DISABLE_AUTOUPDATER".into(), "1".into()));
            // On Bedrock or Vertex it signs in with the cloud's own credentials.
            if set("CLAUDE_CODE_USE_BEDROCK") {
                sign_in.push("AWS_*");
            }
            if set("CLAUDE_CODE_USE_VERTEX") {
                sign_in.push("GOOGLE_APPLICATION_CREDENTIALS");
            }
        }
        "copilot" => {
            state.push(home.join(".copilot"));
            // Copilot CLI signs in with a GitHub token from the environment when one is set.
            sign_in.extend(["COPILOT_GITHUB_TOKEN", "GH_TOKEN", "GITHUB_TOKEN"]);
        }
        "codex" => {
            state.extend(var("CODEX_HOME"));
            state.push(home.join(".codex"));
        }
        "antigravity" => {
            state.extend(var("GEMINI_HOME"));
            state.push(home.join(".gemini"));
            state.push(home.join(".antigravity-acp"));
        }
        "gemini" => {
            state.extend(var("GEMINI_CLI_HOME").map(|h| h.join(".gemini")));
            state.push(home.join(".gemini"));
            out_env.push(("GEMINI_SANDBOX".into(), "false".into()));
        }
        "opencode" | "devin" | "kilo" => {
            let data = var("XDG_DATA_HOME").unwrap_or_else(|| home.join(".local/share"));
            let state_home = var("XDG_STATE_HOME").unwrap_or_else(|| home.join(".local/state"));
            state.push(data.join(backend));
            state.push(state_home.join(backend));
            state.push(home.join(".cache").join(backend));
            if backend == "kilo" {
                // Kilo (an OpenCode fork) keeps the policy of its own command sandbox per project here, made on every
                // prompt whether that sandbox is on or not.
                state.push(state_home.join("kilo-sandbox-policy"));
            }
        }
        "kimi" => {
            // Kimi Code keeps its sessions and settings in `~/.kimi-code`; the archived Kimi CLI's `~/.kimi` it only
            // reads, to import it.
            state.extend(var("KIMI_CODE_HOME"));
            state.push(home.join(".kimi-code"));
        }
        "goose" => {
            // Its sessions and logs; `~/.config/goose` (its settings and extensions) stays read only.
            let data = var("XDG_DATA_HOME").unwrap_or_else(|| home.join(".local/share"));
            let state_home = var("XDG_STATE_HOME").unwrap_or_else(|| home.join(".local/state"));
            state.push(data.join("goose"));
            state.push(state_home.join("goose"));
        }
        "pi" => {
            state.extend(var("PI_CODING_AGENT_DIR"));
            state.push(home.join(".pi/agent"));
            // pi-acp's own map of ACP sessions to pi's.
            state.push(home.join(".pi/pi-acp"));
        }
        // Factory Droid keeps its sessions, settings and `host.json` in `~/.factory`, and signs in with
        // `FACTORY_API_KEY` from the environment when one is set.
        "droid" => {
            state.push(home.join(".factory"));
            sign_in.push("FACTORY_API_KEY");
            // Its custom subagents and the helper programs it runs later, outside a plan's sandbox.
            own_locked.extend(["droids", "bin"].map(|name| home.join(".factory").join(name)));
        }
        other => {
            // Unknown agents: the folder most keep under the home, `~/.<id>`.
            if !other.is_empty() && other.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
                state.push(home.join(format!(".{other}")));
            }
        }
    }
    let mut locked: Vec<PathBuf> =
        state.iter().flat_map(|dir| STATE_LOCKED.iter().map(move |name| dir.join(name))).collect();
    locked.extend(own_locked);
    Footprint { state, locked, env: out_env, sign_in, keyring }
}

/// Every [`PROJECT_LOCKED`] path in `root`, and [`GIT_DIR_LOCKED`] when `root` is a git folder itself.
pub fn project_locked(root: &Path) -> Vec<PathBuf> {
    let git_dir = root.file_name().is_some_and(|n| n == ".git") || root.join("HEAD").is_file();
    if git_dir {
        return GIT_DIR_LOCKED.iter().map(|name| root.join(name)).collect();
    }
    let lefthook = LEFTHOOK_CONFIGS
        .iter()
        .flat_map(|name| LEFTHOOK_EXTENSIONS.iter().map(move |extension| root.join(format!("{name}.{extension}"))));
    PROJECT_LOCKED.iter().map(|name| root.join(name)).chain(lefthook).collect()
}

/// Claude Code's session settings: its own sandbox off, as Codync's holds the whole process.
pub fn claude_sandbox_off(settings: &mut serde_json::Value) {
    settings["sandbox"] = serde_json::json!({"enabled": false});
}

/// Why agent `backend` can't be held by a sandbox around its own process, if it can't: it runs its tools in a process
/// started outside it and shared by every run of the agent, which a sandboxed run would hand its commands to.
pub fn sandbox_gap(backend: &str) -> Option<&'static str> {
    match backend {
        "hermes" => Some("Hermes runs its tools in its gateway, a background process the sandbox can't hold"),
        // Its ACP server connects to the hub daemon any earlier Cline run left running and runs the session there.
        "cline" => Some("Cline runs its sessions in its hub, a background process the sandbox can't hold"),
        // `devin acp` relays its session to the daemon `devin` commands share when its settings say so, which a
        // run started outside the sandbox may have left running.
        "devin" => Some("Devin can run its sessions in its shared daemon, a background process the sandbox can't hold"),
        // Its `create_thread` starts a thread on an Amp runner the user started, through ampcode.com.
        "amp" => Some("Amp can start threads on an Amp runner, a background process the sandbox can't hold"),
        // `connectToIde` (on by default) runs builds, tests and renames in a running JetBrains IDE.
        "junie" => Some("Junie can work through a running JetBrains IDE, which the sandbox can't hold"),
        // Its notebook tools run cells on any Jupyter server already running.
        "cortex" => {
            Some("Cortex Code runs notebooks on a Jupyter server already running, which the sandbox can't hold")
        }
        _ => None,
    }
}

/// Whether this process runs inside an app's sandbox ([`OUTER_SANDBOX`]).
pub fn outer_sandbox() -> bool {
    std::env::var(OUTER_SANDBOX).is_ok_and(|v| v == "1")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pi_writes_its_own_folder_and_pi_acps_session_map() {
        let home = dirs::home_dir().expect("home");
        let state = footprint("pi", &[]).state;
        assert!(state.contains(&home.join(".pi/agent")) && state.contains(&home.join(".pi/pi-acp")));
    }

    #[test]
    fn kilo_writes_its_xdg_folders_and_its_command_sandbox_policies() {
        let home = dirs::home_dir().expect("home");
        let state = footprint("kilo", &[]).state;
        for dir in [".local/share/kilo", ".local/state/kilo", ".cache/kilo", ".local/state/kilo-sandbox-policy"] {
            assert!(state.contains(&home.join(dir)), "{dir}");
        }
    }

    #[test]
    fn every_folder_variable_the_footprint_reads_is_listed() {
        let source = include_str!("footprint.rs");
        for read in source.split("var(\"").skip(1) {
            let name = read.split('"').next().unwrap_or_default();
            assert!(FOLDER_VARS.contains(&name), "{name} is read by footprint() but missing from FOLDER_VARS");
        }
    }

    #[test]
    fn kimi_writes_kimi_codes_home_and_goose_its_xdg_data_and_state() {
        let home = dirs::home_dir().expect("home");
        let kimi = footprint("kimi", &[]);
        assert_eq!(kimi.state, [home.join(".kimi-code")]);
        assert!(kimi.locked.contains(&home.join(".kimi-code/config.toml")));
        let custom = footprint("kimi", &[("KIMI_CODE_HOME".into(), "/k".into())]).state;
        assert_eq!(custom[0], PathBuf::from("/k"));
        let droid = footprint("droid", &[]);
        assert_eq!(droid.state, [home.join(".factory")]);
        for name in ["settings.json", "mcp.json", "hooks", "commands", "droids", "bin", "AGENTS.md"] {
            assert!(droid.locked.contains(&home.join(".factory").join(name)), "{name}");
        }
        assert!(droid.sign_in.contains(&"FACTORY_API_KEY"));
        let goose = footprint("goose", &[]).state;
        assert!(goose.contains(&home.join(".local/share/goose")) && goose.contains(&home.join(".local/state/goose")));
        // Its settings and extensions (MCP servers it starts later) stay read only.
        assert!(!goose.iter().any(|dir| dir.ends_with(".config/goose")));
    }

    #[test]
    fn an_agent_whose_tools_run_in_a_shared_daemon_has_a_sandbox_gap() {
        assert!(sandbox_gap("hermes").is_some());
        assert!(sandbox_gap("cline").is_some());
        for gap in ["devin", "amp", "junie", "cortex"] {
            assert!(sandbox_gap(gap).is_some(), "{gap}");
        }
        for held in [
            "claude",
            "codex",
            "copilot",
            "antigravity",
            "opencode",
            "pi",
            "grok",
            "gemini",
            "qwen",
            "kilo",
            "goose",
            "kimi",
            "droid",
        ] {
            assert_eq!(sandbox_gap(held), None, "{held}");
        }
    }

    #[test]
    fn a_profile_folder_and_the_home_folder_are_both_written_and_settings_locked() {
        let footprint = footprint("claude", &[("CLAUDE_CONFIG_DIR".into(), "/p/claude-2".into())]);
        let home = dirs::home_dir().expect("home");
        assert_eq!(footprint.state[0], PathBuf::from("/p/claude-2"));
        assert!(footprint.state.contains(&home.join(".claude")));
        assert!(footprint.locked.contains(&PathBuf::from("/p/claude-2/settings.json")));
        assert!(footprint.locked.contains(&home.join(".claude/hooks")));
        assert!(footprint.env.contains(&(OUTER_SANDBOX.into(), "1".into())));
        // Its MCP servers, which run outside the sandbox later: never written by a sandboxed Claude.
        assert!(!footprint.state.contains(&home.join(".claude.json")));
        assert!(footprint.locked.contains(&PathBuf::from("/p/claude-2/.claude.json")));
        let gemini = super::footprint("gemini", &[]);
        assert!(gemini.locked.contains(&home.join(".gemini/trustedFolders.json")));
    }

    #[test]
    fn an_agent_keeps_its_own_sign_in_and_none_of_the_others() {
        let home = dirs::home_dir().expect("home");
        let claude = footprint("claude", &[]);
        let hidden = others_credentials("claude", &claude.state);
        assert!(hidden.contains(&home.join(".codex/auth.json")));
        assert!(!hidden.contains(&home.join(".claude/.credentials.json")));
        let agy = footprint("antigravity", &[]);
        assert!(!others_credentials("antigravity", &agy.state).contains(&home.join(".gemini/oauth_creds.json")));
    }

    /// Gemini CLI writes all of `~/.gemini` (it shares the folder), so nothing in it can be hidden from Gemini.
    #[test]
    fn antigravitys_token_files_are_hidden_from_agents_with_folders_of_their_own() {
        let home = dirs::home_dir().expect("home");
        let tokens = [
            ".gemini/antigravity-acp/antigravity-oauth-token",
            ".gemini/antigravity-acp/jetski-cli-oauth-token",
            ".gemini/antigravity-acp/acp_token.json",
            ".gemini/antigravity-acp/acp_business_token.json",
        ]
        .map(|token| home.join(token));
        let claude = others_credentials("claude", &footprint("claude", &[]).state);
        let codex = others_credentials("codex", &footprint("codex", &[]).state);
        for token in &tokens {
            assert!(claude.contains(token) && codex.contains(token), "{}", token.display());
        }
        let own = others_credentials("antigravity", &footprint("antigravity", &[]).state);
        assert!(tokens.iter().all(|token| !own.contains(token)), "its own stay");
    }

    #[test]
    fn an_agent_whose_login_may_be_in_the_keyring_says_so() {
        assert!(footprint("antigravity", &[]).keyring, "agy's default login");
        assert!(footprint("codex", &[]).keyring, "its keyring mode");
        assert!(!footprint("claude", &[]).keyring, "a file on Linux");
    }

    #[test]
    fn unknown_agents_write_their_dot_folder_and_odd_ids_nothing() {
        let home = dirs::home_dir().expect("home");
        assert_eq!(footprint("vtcode", &[]).state, [home.join(".vtcode")]);
        assert_eq!(footprint("../x", &[]).state, Vec::<PathBuf>::new());
    }

    #[test]
    fn a_git_folder_locks_its_hooks_and_config_and_a_project_its_trusted_files() {
        let dir = std::env::temp_dir().join(format!("codync-footprint-{}", std::process::id()));
        std::fs::create_dir_all(dir.join(".git")).expect("dir");
        assert!(project_locked(&dir).contains(&dir.join(".git/hooks")));
        let git = project_locked(&dir.join(".git"));
        assert!(git.contains(&dir.join(".git/hooks")) && git.contains(&dir.join(".git/config")));
        assert!(git.contains(&dir.join(".git/config.worktree")), "the main worktree's own config");
        assert!(git.contains(&dir.join(".git/info/lefthook-remotes")));
        std::fs::remove_dir_all(&dir).expect("clean");
    }

    #[test]
    fn a_project_locks_every_name_lefthook_loads() {
        let dir = Path::new("/p");
        let locked = project_locked(dir);
        for name in
            ["lefthook.yml", ".lefthook.yaml", ".config/lefthook.toml", "lefthook-local.json", ".lefthook-local.jsonc"]
        {
            assert!(locked.contains(&dir.join(name)), "{name}");
        }
        assert!(locked.contains(&dir.join(".lefthook")) && locked.contains(&dir.join(".lefthook-local")));
    }
}
