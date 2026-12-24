//! Which coding harnesses this machine has, and how to drive each over ACP.
//!
//! Detection works like Orca's preflight: hydrate PATH from the user's login
//! shell (GUI apps and launchd get a bare PATH), add the usual install dirs
//! (Homebrew, ~/.local/bin, nvm, bun, volta, asdf, mise, pnpm…), then look for
//! each known CLI. Launching prefers the installed CLI's own ACP mode and falls
//! back to the official ACP registry build (npx / uvx / downloaded binary), which
//! is resolved only when it's tried: an installed CLI that starts never downloads
//! a second copy.

use crate::shell;
use crate::{acp, node, registry};
use serde_json::{Value, json};
use std::path::Path;

pub mod antigravity;
mod catalog;
mod codex_login;
mod install_info;
mod kimi;
mod search_path;
mod sign_in;
mod workbuddy;
pub use catalog::HARNESSES;
pub(crate) use codex_login::codex_login;
pub use install_info::install_info;
#[cfg(any(test, feature = "test-support"))]
pub use search_path::TestSearchPath;
pub use search_path::{LoginPath, hydrate_path, on_path, which, which_in};
pub use sign_in::{
    SignInCheck, agent_checks_off, apply_prompt_refusal, clear_prompt_refused, cli_signed_in, end_checks,
    note_prompt_refused, refresh_sign_in, run_cli, run_cli_within, set_signed_in, signed_in,
};
pub use workbuddy::{move_saved_session_aside, session_proves_sign_in};

/// Variables a harness's process gets, whatever login it runs on.
pub fn apply_process_env(id: &str, env: &mut Vec<(String, String)>) {
    workbuddy::apply_process_env(id, env);
    antigravity::apply_process_env(id, env);
}

/// What a launch candidate runs: some harnesses start differently on their own CLI and on the registry build.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Server {
    /// A command the user set for the bot, run as it is.
    Custom,
    /// The harness's own installed CLI (its ACP mode).
    Cli,
    /// The ACP registry build.
    Registry,
}

impl Server {
    /// The server `candidate` runs; `custom` when it is the bot's own command.
    pub fn of(candidate: &registry::Candidate, custom: bool) -> Self {
        match candidate {
            _ if custom => Self::Custom,
            registry::Candidate::Ready(_) => Self::Cli,
            registry::Candidate::Build(_) => Self::Registry,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Custom => "custom",
            Self::Cli => "cli",
            Self::Registry => "registry",
        }
    }
}

/// `cmd` made ready to run `id` on `server` with the launch environment `env`. An error means this
/// candidate can't serve that login: the next one is tried. Its file work runs off the async workers.
pub async fn prepare_launch(
    id: &str,
    server: Server,
    cmd: registry::Cmd,
    env: &[(String, String)],
) -> anyhow::Result<registry::Cmd> {
    // `antigravity-acp` too: the registry build alone, which usage readings run on.
    if agent_id(id) != "antigravity" {
        return Ok(cmd);
    }
    let env = env.to_vec();
    tokio::task::spawn_blocking(move || antigravity::prepare(server, cmd, &env)).await?
}

/// Checks `acp`, `id` started on `server` in `env`, from its `initialize` answer `init`: an `agy` that isn't the
/// official server with the session operations Codync needs, or that can't read the login the registry build signed
/// in, fails, so the registry build is tried next.
pub async fn check_start(
    id: &str,
    server: Server,
    acp: &acp::Acp,
    init: &Value,
    env: &[(String, String)],
) -> anyhow::Result<()> {
    if id == "antigravity" && server == Server::Cli { antigravity::check_started(acp, init, env).await } else { Ok(()) }
}

/// Whether a sign-in or check keeps the registry build behind the installed CLI. Others start the
/// CLI alone, as resolving the registry build can mean a long download; `agy` too often can't serve a
/// login (too old, a profile signed in through the registry build) for Antigravity to.
pub fn checks_fall_back(id: &str) -> bool {
    id == "antigravity"
}

/// Ways to start a backend, best first ([`launch_candidates_async`]), and why its own CLI isn't among them.
pub struct Launch {
    pub candidates: Vec<registry::Candidate>,
    pub cli_skipped: Option<antigravity::Fallback>,
}

impl From<Vec<registry::Candidate>> for Launch {
    fn from(candidates: Vec<registry::Candidate>) -> Self {
        Self { candidates, cli_skipped: None }
    }
}

/// Which server a harness with a choice of two (Antigravity: `agy acp` or the registry build) started on, and why
/// not its own CLI. `server` is `None` when nothing started.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LaunchReport {
    pub server: Option<Server>,
    pub fallback: Option<antigravity::Fallback>,
}

/// Why `id`'s own CLI hasn't served a launch going through its candidates: ruled out before them, or failed when tried.
#[derive(Clone, Copy, Debug)]
pub struct LaunchTrail {
    reports: bool,
    fallback: Option<antigravity::Fallback>,
}

impl LaunchTrail {
    /// Antigravity reports every launch, another harness only one that skipped an archived CLI.
    pub fn new(id: &str, cli_skipped: Option<antigravity::Fallback>) -> Self {
        let reports = id == "antigravity" || cli_skipped == Some(antigravity::Fallback::Archived);
        Self { reports, fallback: cli_skipped }
    }

    /// The candidate on `server` failed with `error`.
    pub fn failed(&mut self, server: Server, error: &anyhow::Error) {
        if server == Server::Cli {
            self.fallback = Some(antigravity::Fallback::of_launch(error));
        }
    }

    /// What to report once the candidate on `server` started; `None` for a harness with one server or the bot's
    /// own command.
    pub fn started(&self, server: Server) -> Option<LaunchReport> {
        let fallback = self.fallback.filter(|_| server == Server::Registry);
        (self.reports && server != Server::Custom).then_some(LaunchReport { server: Some(server), fallback })
    }

    /// What to report when no candidate started.
    pub fn gave_up(&self) -> Option<LaunchReport> {
        self.reports.then_some(LaunchReport { server: None, fallback: self.fallback })
    }
}

pub struct Harness {
    pub id: &'static str,
    pub name: &'static str,
    /// CLI names that mean "installed on this machine".
    pub bins: &'static [&'static str],
    /// The installed CLI's native ACP mode (`{bin}` = resolved binary path), or Codync's own adapter for it when it
    /// starts with [`CODYNC`] (the app's binary, which runs [`native::run`](crate::native::run)).
    pub local: Option<&'static str>,
    /// Entry in the ACP registry (adapter or pinned build); for a harness Codync adapts itself only its id, which bots
    /// and clients still name it by, never started.
    pub registry: Option<&'static str>,
    /// What to tell someone setting it up by hand.
    pub setup: &'static str,
    /// How Codync installs the CLI for you (in a setup terminal).
    pub install: Option<Install>,
    /// Shell command that signs in, run in a setup terminal (`{bin}` = the CLI); `None` when only the
    /// agent's own ACP sign-in methods reach the session Codync runs.
    pub login: Option<&'static str>,
    /// How to tell whether it's signed in without starting it.
    pub signed_in: Option<SignInCheck>,
}

/// A [`Harness::local`] that starts with this runs the app's own binary, whose `agent-native <harness> <cli>`
/// subcommand serves [`native::run`](crate::native::run).
pub const CODYNC: &str = "{codync}";

impl Harness {
    /// A backend id is this harness's: its own id or its registry entry's.
    fn answers_to(&self, id: &str) -> bool {
        self.id == id || self.registry == Some(id)
    }
}

#[derive(Clone, Copy)]
pub enum Install {
    /// A vendor install script (`curl … | bash`), Unix only.
    Script(&'static str),
    /// Vendor install scripts for Unix and for Windows (PowerShell).
    Scripts { unix: &'static str, windows: &'static str },
    /// A global npm package, installed on the computer's Node or else Codync's (`codync-host npm`).
    Npm(&'static str),
}

impl Install {
    /// `None`: nothing Codync can run on this platform.
    pub fn command(self) -> Option<String> {
        match self {
            Self::Script(s) | Self::Scripts { unix: s, .. } if cfg!(unix) => Some(s.to_owned()),
            Self::Script(_) => None,
            Self::Scripts { windows, .. } => Some(windows.to_owned()),
            Self::Npm(pkg) => super::setup::get()
                .exe
                .as_ref()
                .map(|exe| format!("{} npm install -g {pkg}", shell::quote(&exe.to_string_lossy()))),
        }
    }
}

pub fn harness(id: &str) -> Option<&'static Harness> {
    HARNESSES.iter().find(|h| h.id == id)
}

/// The harness a bot's `backend` is: by its own id or its registry entry's.
pub fn harness_of(backend: &str) -> Option<&'static Harness> {
    HARNESSES.iter().find(|h| h.answers_to(backend))
}

/// The agent `backend` is: its harness id, also for its registry entry's. One with no harness goes by its own id.
pub fn agent_id(backend: &str) -> &str {
    harness_of(backend).map_or(backend, |h| h.id)
}

/// `id`'s CLI is on this computer.
pub fn installed(id: &str) -> bool {
    cli_path(id).is_some()
}

/// Where `backend`'s CLI is installed (by its harness id or its registry entry's), if it is.
pub fn cli_path(backend: &str) -> Option<std::path::PathBuf> {
    harness_of(backend).and_then(installed_cli)
}

/// `backend`'s ACP registry entry: its harness's, or its own when it has no harness.
pub fn registry_build(backend: &str) -> Option<Value> {
    match harness_of(backend) {
        Some(h) => h.registry.and_then(registry::agent),
        None => registry::agent(backend),
    }
}

// MARK: listing + launching

/// What gets `name` running where its CLI is installed but Codync has nothing to run it with: its adapter runs on
/// Node.js (`node`, missing here), or has no build the registry names yet.
fn cant_run(name: &str, node: Option<node::State>) -> String {
    if node == Some(node::State::Missing) {
        format!("{name} is installed, but it needs Node.js to run in Codync. Add Node.js from {name} in Extensions.")
    } else {
        format!(
            "{name} is installed, but Codync can't run it yet. Update {name} and check this computer's internet connection."
        )
    }
}

/// [`list`] off the async threads, once a new host's first registry download has ended (or takes too long).
pub async fn list_async() -> anyhow::Result<Vec<Value>> {
    registry::first_download().await;
    Ok(tokio::task::spawn_blocking(list).await?)
}

/// Every harness the phone can pick, installed ones first. Async host code uses [`list_async`]: this one may run
/// `agy --version` on the calling thread.
pub fn list() -> Vec<Value> {
    let registry = registry::agents();
    let mut out: Vec<Value> = HARNESSES
        .iter()
        .filter(|h| catalog::offered(h.id))
        .map(|h| {
            let path = installed_cli(h);
            let reg = h.registry.and_then(|id| registry.iter().find(|a| a["id"] == id));
            let native = path.is_some() && h.local.is_some();
            let build = reg.is_some_and(|a| registry::launch_kind(a).is_some());
            // As its launch decides ([`antigravity_candidates`]): an `agy` too old for `agy acp` needs the registry
            // build, which isn't known until the registry's first download ends.
            let runnable = build || if h.id == "antigravity" { antigravity::cli().is_ok() } else { native };
            let needs_node = if native { workbuddy::runs_on_node(h.id) } else { reg.is_some_and(registry::needs_node) };
            let node = if needs_node { node::state() } else { None };
            let installed = path.is_some();
            json!({
                "id": h.id,
                "name": h.name,
                "installed": installed,
                "available": installed && runnable,
                "path": path.map(|p| p.to_string_lossy().into_owned()),
                "description": reg.and_then(|a| a["description"].as_str()).unwrap_or_default(),
                "installHint": if installed && !runnable { cant_run(h.name, node) } else { h.setup.to_owned() },
                "signedIn": signed_in(h.id),
                "canInstall": h.install.and_then(Install::command).is_some(),
                "node": node.map(node::State::name),
                "command": h.local.unwrap_or_default(),
                "registry": h.registry,
                "cheapest": crate::models_chain::cheapest_model(h.id),
                "curated": true,
            })
        })
        .collect();
    // Registry agents we don't know by name: runnable, but you sign in yourself.
    for a in &registry {
        let id = a["id"].as_str().unwrap_or_default();
        if id.is_empty() || HARNESSES.iter().any(|h| h.answers_to(id)) || id == "github-copilot" {
            continue;
        }
        out.push(json!({
            "id": id,
            "name": a["name"],
            "installed": false,
            "available": registry::launch_kind(a).is_some(),
            "path": null,
            "description": a["description"],
            "installHint": format!("Codync installs it automatically. Sign in to {} on this computer first if it needs an account.", a["name"].as_str().unwrap_or(id)),
            "signedIn": signed_in(id),
            "node": node::state().filter(|_| registry::needs_node(a)).map(node::State::name),
            "command": "",
            "registry": id,
            "curated": false,
        }));
    }
    out.sort_by_key(|v| (!v["installed"].as_bool().unwrap_or(false), !v["curated"].as_bool().unwrap_or(false)));
    out
}

/// `program` is some other harness's CLI (not `backend`'s own).
pub fn belongs_to_other(backend: &str, program: &str) -> bool {
    // WorkBuddy's CLI shares CodeBuddy Code's file name. The app path decides which one it is.
    if workbuddy::is_cli(program) {
        return backend != "workbuddy";
    }
    let name = Path::new(program).file_name().and_then(|n| n.to_str()).unwrap_or(program);
    let own = |h: &Harness| h.answers_to(backend);
    HARNESSES.iter().any(|h| !own(h) && h.bins.contains(&name))
        && !HARNESSES.iter().any(|h| own(h) && h.bins.contains(&name))
}

/// The CLI names `backend`'s harness goes by.
pub fn bins(backend: &str) -> &'static [&'static str] {
    HARNESSES.iter().find(|h| h.answers_to(backend)).map_or(&[], |h| h.bins)
}

/// Why `backend`'s agent quit, from the stderr it left: a CLI too old for its ACP mode is told to update,
/// anything else is the line that explains it.
pub fn exit_reason(backend: &str, stderr_tail: &str) -> Option<String> {
    let outdated = catalog::OUTDATED.iter().any(|(id, says)| *id == backend && stderr_tail.contains(says));
    match harness(backend).filter(|_| outdated) {
        Some(h) => {
            // Codync's own npm: the computer may have no `npm` of its own.
            let update = match h.install.filter(|i| matches!(i, Install::Npm(_))).and_then(Install::command) {
                // `Install::command` quotes for `cmd`: PowerShell would need `&` before a quoted path.
                Some(install) => {
                    let shell = if cfg!(windows) { " in Command Prompt" } else { "" };
                    format!("Update it (run `{install}@latest`{shell} on this computer) and try again.")
                }
                None => "Update it and try again.".to_owned(),
            };
            Some(format!("The {} on this computer is too old to run in Codync. {update}", h.name))
        }
        None => acp::stderr_reason(stderr_tail),
    }
}

/// `e` from `backend`'s agent, with why it quit (`exit_reason`) when it went away during the request.
pub async fn explain_exit(
    backend: &str,
    e: anyhow::Error,
    inbox: &mut tokio::sync::mpsc::UnboundedReceiver<acp::Incoming>,
) -> anyhow::Error {
    let Some(tail) = acp::exit_tail(&e, inbox).await else { return e };
    let Some(why) = exit_reason(backend, &tail) else { return e };
    if acp::first_session::lost_race(backend, &tail) {
        return e.context(acp::Failure::new(acp::FailureKind::StartRace, why));
    }
    e.context(why)
}

pub fn is_known(id: &str) -> bool {
    harness(id).is_some() || registry::agent(id).is_some()
}

/// Ways to start this backend, best first: the installed CLI's own ACP mode (Codync's own adapter for Claude Code and
/// Codex), then the registry build, for a CLI that isn't installed, has no ACP mode of its own, or is too old for it.
/// A harness Codync adapts itself never falls back to a registry build.
/// Host code uses [`launch_candidates_async`]: this one runs `agy --version` on the calling thread.
pub fn launch_candidates(id: &str) -> anyhow::Result<Vec<registry::Candidate>> {
    if id == "antigravity" {
        return antigravity_candidates().map(|launch| launch.candidates);
    }
    let h = harness(id);
    let build = match h {
        Some(h) if adapted_natively(h) => None,
        Some(h) => h.registry.and_then(registry::agent),
        None => registry::agent(id),
    };
    let out: Vec<_> = local_candidate(id)
        .map(registry::Candidate::Ready)
        .into_iter()
        .chain(build.map(registry::Candidate::Build))
        .collect();
    if out.is_empty() {
        let hint = h.map_or("Check that it's installed on this computer.", |h| h.setup);
        let name = h.map_or(id, |h| h.name);
        return Err(acp::Failure::error(
            acp::FailureKind::NotSetUp,
            format!("{name} isn't set up on this computer. {hint}"),
        ));
    }
    Ok(out)
}

pub async fn launch_candidates_async(id: &str) -> anyhow::Result<Launch> {
    if id == "antigravity" {
        return tokio::task::spawn_blocking(antigravity_candidates).await?;
    }
    let candidates = launch_candidates(id)?;
    let archived = id == "kimi" && which("kimi").as_deref().is_some_and(kimi::archived);
    Ok(Launch { candidates, cli_skipped: archived.then_some(antigravity::Fallback::Archived) })
}

/// Native `agy acp` first, then the registry build only on a platform that has
/// one. An old or missing CLI is not a reason to offer a build-less platform.
fn antigravity_candidates() -> anyhow::Result<Launch> {
    let h = harness("antigravity").expect("the catalog has Antigravity");
    let mut out = Vec::new();
    let cli = antigravity::cli();
    if let Ok(cli) = &cli {
        out.push(registry::Candidate::Ready(antigravity::command(cli)));
    }
    let build = h.registry.and_then(registry::agent);
    if let Some(build) = build.filter(|_| antigravity::registry_build_available()) {
        out.push(registry::Candidate::Build(build));
    }
    if out.is_empty() {
        return Err(acp::Failure::error(
            acp::FailureKind::NotSetUp,
            format!("{} isn't set up on this computer. {}", h.name, h.setup),
        ));
    }
    Ok(Launch { candidates: out, cli_skipped: cli.err() })
}

/// The registry build that *is* the harness's CLI (same npm package), so it can
/// sign in without the CLI installed. Adapters (claude-acp…) don't count.
fn registry_cli(h: &Harness) -> Option<Value> {
    let Some(Install::Npm(pkg)) = h.install else { return None };
    let agent = registry::agent(h.registry?)?;
    let npx = agent["distribution"]["npx"]["package"].as_str()?;
    (npx == pkg || npx.strip_prefix(pkg).is_some_and(|v| v.starts_with('@'))).then_some(agent)
}

/// Codync's own sign-in command for `id` can run now.
pub fn login_available(id: &str) -> bool {
    harness(id).is_some_and(|h| {
        h.login.is_some_and(|login| installed_cli(h).is_some() || !login.contains("{bin}") || registry_cli(h).is_some())
    })
}

/// Codync's own sign-in command for `id`, with `{bin}` resolved. It can be finished from any device.
pub async fn login_command(id: &str) -> anyhow::Result<String> {
    let login = harness(id).and_then(|h| h.login);
    resolved_login(id, login).await
}

/// [`login_command`] for someone sitting at this computer: through its browser, which the agent sends back to a port
/// on this computer, for an agent whose other sign-in some accounts refuse (`ChatGPT` workspaces can turn device
/// codes off).
pub async fn browser_login_command(id: &str) -> anyhow::Result<String> {
    if id == "codex" { resolved_login(id, Some("{bin} login")).await } else { login_command(id).await }
}

async fn resolved_login(id: &str, login: Option<&str>) -> anyhow::Result<String> {
    let (h, login) = harness(id).zip(login).ok_or_else(|| anyhow::anyhow!("no sign-in command for {id}"))?;
    let bin = match installed_cli(h) {
        Some(p) => shell::quote(&p.to_string_lossy()),
        None => match registry_cli(h) {
            Some(agent) => registry::command(&agent, |_| {}).await?.program,
            None if !login.contains("{bin}") => String::new(),
            None => anyhow::bail!("Install {} first.", h.name),
        },
    };
    Ok(login.replace("{bin}", &bin))
}

/// Where this harness's CLI is installed: on `PATH`, inside the `WorkBuddy` app, or `agy` in `~/.local/bin`. The
/// archived Kimi CLI's `kimi` isn't Kimi Code's: Kimi Code isn't installed.
fn installed_cli(h: &Harness) -> Option<std::path::PathBuf> {
    if h.id == "antigravity" {
        return antigravity::installed();
    }
    h.bins
        .iter()
        .find_map(|b| which(b))
        .filter(|p| !(h.id == "kimi" && kimi::archived(p)))
        .or_else(|| (h.id == "workbuddy").then(workbuddy::find).flatten())
}

/// The installed CLI's own ACP mode, if it has one and it's installed.
fn local_candidate(id: &str) -> Option<registry::Cmd> {
    let h = harness(id)?;
    let template = h.local?;
    let cli = shell::quote(&installed_cli(h)?.to_string_lossy());
    if let Some(args) = template.strip_prefix(CODYNC) {
        let app = crate::setup::get().exe.as_ref()?;
        return Some(registry::Cmd {
            program: shell::quote(&app.to_string_lossy()),
            args: args.trim().replace("{bin}", &cli),
        });
    }
    let args = template.strip_prefix("{bin}").unwrap_or(template).trim().to_owned();
    Some(registry::Cmd { program: cli, args })
}

/// Whether Codync's own adapter drives the harness ([`native`](crate::native)), never a registry build.
fn adapted_natively(h: &Harness) -> bool {
    h.local.is_some_and(|l| l.starts_with(CODYNC))
}

#[cfg(test)]
mod tests;
