//! `codync-host`: runs coding-agent bots over ACP and serves the Codync apps.

mod access;
mod actions;
mod agent;
mod analytics;
mod analytics_cli;
mod api;
mod ask;
mod background;
mod browser;
mod chat;
mod cloud_cli;
mod command_words;
mod compat;
mod dev_servers;
mod environment;
mod git;
mod hub;
mod icons;
mod import;
mod import_cli;
mod keeper;
mod local_api;
mod local_peer;
mod logging;
mod market;
mod mcp;
mod network;
mod network_cli;
mod opened;
mod pair_cli;
mod prompt;
mod remote;
mod remote_work;
mod routines;
mod sandbox;
mod screen;
mod send_cli;
mod service;
mod store;
mod test_host;
mod tui;
mod update;
mod usage;
mod voice;
mod watchdog;
mod workflows;

use codync_agent::{backends, shell};
use local_api::local_call;
use remote::identity;

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use serde_json::json;
use std::fmt::Write as _;
use std::future::IntoFuture;
use std::io::Read;
use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

/// Poison-tolerant locking. Every critical section in the host is a short,
/// self-contained update, so a panic elsewhere never leaves the data half
/// written — and a daemon must not wedge every later caller over one panic.
pub trait LockExt<T> {
    fn locked(&self) -> MutexGuard<'_, T>;
}

impl<T> LockExt<T> for Mutex<T> {
    #[expect(clippy::disallowed_methods, reason = "the one place that locks a std mutex directly")]
    fn locked(&self) -> MutexGuard<'_, T> {
        self.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// One shared HTTP client (connection pool + TLS config) for the whole process.
pub fn http() -> &'static reqwest::Client {
    static CLIENT: LazyLock<reqwest::Client> = LazyLock::new(|| {
        // Only fails without system CA certificates (bare containers).
        reqwest::Client::builder().build().expect("TLS setup failed: install the ca-certificates package")
    });
    &CLIENT
}

#[derive(Parser)]
#[command(
    name = "codync-host",
    version,
    about = "Codync host: runs your coding-agent bots and serves the Codync phone app"
)]
struct Cli {
    #[command(subcommand)]
    cmd: Option<Sub>,
}

/// Whether this version's command line takes `args` (what follows `codync-host`).
fn takes_args<'a>(args: impl Iterator<Item = &'a str>) -> bool {
    Cli::try_parse_from(std::iter::once("codync-host").chain(args)).is_ok()
}

#[derive(Subcommand)]
enum Sub {
    /// Run the host in the foreground (what the background service runs).
    Serve {
        #[arg(long, default_value_t = service::DEFAULT_PORT)]
        port: u16,
        /// Address to bind for this run. Defaults to the one `install --bind` saved, else all
        /// interfaces so the phone can reach it over Tailscale/LAN.
        #[arg(long)]
        bind: Option<std::net::IpAddr>,
    },
    /// Show a one-time pairing QR code for the Codync iOS app (the host must be running).
    Pair {
        #[arg(long, default_value_t = service::port())]
        port: u16,
        /// Print machine-readable JSON instead of a QR code.
        #[arg(long)]
        json: bool,
    },
    /// This computer's identity and local API details (for SSH setups).
    Info {
        #[arg(long, default_value_t = service::port())]
        port: u16,
        #[arg(long)]
        json: bool,
    },
    /// List or revoke the devices allowed to use this computer.
    Devices {
        #[arg(long, default_value_t = service::port())]
        port: u16,
        #[command(subcommand)]
        action: Option<DevicesAction>,
    },
    /// List, approve or deny devices asking to use this computer: account devices, and phones pairing with a
    /// computer in no account.
    Access {
        #[arg(long, default_value_t = service::port())]
        port: u16,
        #[command(subcommand)]
        action: Option<pair_cli::AccessAction>,
    },
    /// Show or change the Codync cloud (reach this computer from anywhere).
    Cloud(cloud_cli::CloudArgs),
    /// Turn this computer's usage analytics on or off, as Settings does (the Windows installer asks with it).
    Analytics(analytics_cli::AnalyticsArgs),
    /// Your other computers: create a network, invite them, see who is around.
    Network(network_cli::NetworkArgs),
    /// Import bots from another app's export file (`--skill` prints the skill that writes one in Grok Bot).
    Import(import_cli::ImportArgs),
    /// Write this computer's bots and group chats to a file another computer's import reads.
    Export(import_cli::ExportArgs),
    /// Install and start the host as a background service (launchd / systemd --user). Installed again, it keeps its port.
    Install {
        #[arg(long, default_value_t = service::port())]
        port: u16,
        /// Address the service listens on, kept through updates: `127.0.0.1` (this computer
        /// and the relay only) or `0.0.0.0` (every interface, the default). Omitted: unchanged.
        #[arg(long)]
        bind: Option<std::net::IpAddr>,
    },
    /// Stop and remove the background service.
    Uninstall,
    /// Stop the background service, keeping its configuration and all data.
    Stop,
    /// Whether the background service starts at login (macOS and Windows): the desktop app keeps it in step with
    /// its Open at login. The service stays installed either way.
    Login {
        #[arg(value_parser = ["on", "off"])]
        state: String,
    },
    /// The desktop app's full Quit: stop the host and its agents, and keep it from starting at login until the
    /// app opens again (which installs the service again). Data and settings stay.
    Quit,
    /// Update a standalone host, or inspect/configure its automatic updates.
    Update {
        #[arg(long, conflicts_with_all = ["status", "worker"])]
        check: bool,
        /// Read update progress without checking or installing a release.
        #[arg(long, conflicts_with = "worker")]
        status: bool,
        #[arg(long, value_parser = ["on", "off"], conflicts_with_all = ["check", "status", "worker"])]
        auto: Option<String>,
        /// Allow a manual update to interrupt active bots (their sessions resume).
        #[arg(long)]
        force: bool,
        /// Install this release instead of the latest (never one older than the running host).
        #[arg(long, conflicts_with_all = ["check", "status", "auto"])]
        target: Option<String>,
        #[arg(long, default_value_t = service::port())]
        port: u16,
        #[arg(long)]
        json: bool,
        #[arg(long, hide = true)]
        worker: bool,
    },
    /// The versions and environment of this host (JSON). The desktop app reads `environment`
    /// from it before installing the host; hosts before 2.19.3 also read `minApp` from a
    /// downloaded update.
    #[command(hide = true)]
    Compat,
    /// Show whether the host is installed and running.
    Status {
        #[arg(long, default_value_t = service::port())]
        port: u16,
    },
    /// Claude Code statusLine command: forwards usage limits to the host, then prints
    /// the wrapped command's status line or a short default.
    Statusline {
        #[arg(long, default_value_t = service::port())]
        port: u16,
        /// The status line command to wrap, as one shell-quoted word (`--command='<command>'`).
        #[arg(long)]
        command: Option<String>,
        /// An older wrap's words (`-- <command>`), until the next install or host start rewrites it.
        #[arg(last = true, hide = true)]
        wrapped: Vec<String>,
    },
    /// Rotate the local API token used by this computer's own apps and helpers.
    ResetToken,
    /// Send a message to a bot, optionally waiting for its reply.
    Send(send_cli::SendArgs),
    /// Message your bots from this terminal.
    Tui {
        /// Host to connect to (default: this computer). The API only answers local
        /// callers: for another computer, forward its port with `ssh -L` and use the tunnel.
        #[arg(long)]
        url: Option<String>,
        /// Token for `--url` (default: this computer's `~/.codync/token`).
        #[arg(long, env = "CODYNC_TOKEN", hide_env_values = true)]
        token: Option<String>,
        #[arg(long, default_value_t = service::port())]
        port: u16,
    },
    /// npm on this computer's Node, else on Codync's own (downloaded first): what setup
    /// terminals install npm CLIs with.
    #[command(hide = true)]
    Npm {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    /// Add Codync's own Node.js, for agents that run on it (an agent's setup step).
    #[command(hide = true)]
    Node,
    /// Keep a Codync Cloud computer's secrets, so its agents can use them but never read them (its own system
    /// service there).
    #[command(hide = true)]
    Keeper,
    /// Hold one agent's stdio so it outlives a host restart (`agent::shim`). The host spawns this itself.
    #[command(hide = true, name = "agent-shim")]
    AgentShim { socket: std::path::PathBuf },
    /// Codync's own ACP adapter for Claude Code or Codex (`codync_agent::native`), started as `cli`. The host
    /// starts this itself, as the agent of a bot on that harness.
    #[command(hide = true, name = "agent-native")]
    AgentNative { harness: String, cli: std::path::PathBuf },
    /// Built-in MCP servers that bots are started with (stdio).
    #[command(hide = true)]
    Mcp {
        #[command(subcommand)]
        server: McpServer,
    },
}

#[derive(Subcommand)]
enum DevicesAction {
    /// Show every allowed device (the default).
    List,
    /// Remove a device's access; it disconnects at once.
    Revoke { key: String },
}

#[derive(Subcommand)]
enum McpServer {
    /// Launch a local connector without exposing its credentials in ACP config.
    Local {
        #[arg(long)]
        connector: String,
        /// The bot whose chat hears when it can't start (none from sessions started before hosts sent it).
        #[arg(long)]
        bot: Option<String>,
        #[arg(long, default_value_t = service::port())]
        port: u16,
    },
    /// A connector or project server as a sandboxed session gets it: the listing the bot's chat got, every call
    /// refused (`mcp::listed`).
    Listed {
        #[arg(long)]
        connector: Option<String>,
        /// With `name`: the bot whose project's server it is.
        #[arg(long)]
        bot: Option<String>,
        #[arg(long)]
        name: Option<String>,
        #[arg(long, default_value_t = service::port())]
        port: u16,
    },
    /// Invite the user to connect services securely.
    Connectors {
        #[arg(long)]
        bot: String,
        #[arg(long, default_value_t = service::port())]
        port: u16,
    },
    /// Workflows on this computer, as a script a bot can read and rewrite.
    Workflows {
        #[arg(long)]
        bot: String,
        #[arg(long, default_value_t = service::port())]
        port: u16,
    },
    /// Scheduled and event-triggered bot routines.
    Routines {
        #[arg(long)]
        bot: String,
        #[arg(long, default_value_t = service::port())]
        port: u16,
    },
    /// Send the user chat messages.
    Chat {
        #[arg(long)]
        bot: String,
        #[arg(long, default_value_t = service::port())]
        port: u16,
        /// For the lead bot: it may suggest a plan thread (`open_plan`).
        #[arg(long)]
        lead: bool,
    },
    /// Discover and ask the user's other bots for help.
    Team {
        #[arg(long)]
        bot: String,
        #[arg(long, default_value_t = service::port())]
        port: u16,
    },
    /// Create bots and change any bot's setup, for a bot that may manage the team.
    Manage {
        #[arg(long)]
        bot: String,
        #[arg(long, default_value_t = service::port())]
        port: u16,
    },
    /// Search the bot's own chat history.
    Memory {
        #[arg(long)]
        bot: String,
        #[arg(long, default_value_t = service::port())]
        port: u16,
    },
    /// For a Claude Code, Codex or other coding agent's session on this computer that isn't a Codync
    /// bot: each session gets its own Network address and mailbox, lists the user's bots and the
    /// other sessions (here and on their other computers), messages them and reads its mail.
    /// It also starts and follows threads on this computer's agents, at the level the user gave.
    /// `codync-host network setup` adds it to the agents installed here.
    Network {
        #[arg(long, default_value_t = service::port())]
        port: u16,
        /// An outside app's token from Codync's settings (MCP access): its level, bots and folders
        /// apply; without one, the computer's level for its own sessions does.
        #[arg(long, env = "CODYNC_MCP_TOKEN", hide_env_values = true)]
        token: Option<String>,
    },
    /// Tools of the apps connected through Composio.
    Composio {
        #[arg(long)]
        bot: String,
        #[arg(long, default_value_t = service::port())]
        port: u16,
    },
    /// A server of a bot's project `.mcp.json`, run in the project folder; the chat hears when it doesn't start.
    Project {
        #[arg(long)]
        bot: String,
        #[arg(long)]
        name: String,
        #[arg(long, default_value_t = service::port())]
        port: u16,
        #[arg(long)]
        dir: std::path::PathBuf,
        /// The server's command and its arguments.
        #[arg(last = true, required = true)]
        command: Vec<String>,
    },
    /// A remote connector, with its sign-in handled by the host.
    Remote {
        #[arg(long)]
        connector: String,
        #[arg(long, default_value_t = service::port())]
        port: u16,
    },
    /// Work on the user's other computers (`remote`), for a bot.
    RemoteWork {
        #[arg(long)]
        bot: String,
        #[arg(long, default_value_t = service::port())]
        port: u16,
    },
    /// The bot's own browser.
    Browser {
        #[arg(long)]
        bot: String,
        #[arg(long, default_value_t = service::port())]
        port: u16,
    },
    /// See and operate this computer's desktop.
    Computer {
        #[arg(long)]
        bot: String,
        #[arg(long, default_value_t = service::port())]
        port: u16,
    },
}

/// The database id + local API token live in the database; the token is mirrored to
/// `~/.codync/token` (0600) for local helpers like the statusline command.
fn open_store() -> Result<(store::Store, String, String)> {
    let dir = service::make_data_dir().with_context(|| format!("creating {}", service::data_dir().display()))?;
    let db = dir.join("codync.db");
    let store = store::Store::open(&db).with_context(|| format!("opening {}", db.display()))?;
    let host_id = if let Some(v) = store.kv_get("host_id") {
        v
    } else {
        let v = uuid::Uuid::new_v4().to_string();
        store.kv_set("host_id", &v)?;
        // A new install, whichever command made it: its first start is `host_started.first_run`.
        store.kv_set(analytics::KV_STARTED, "")?;
        v
    };
    let token = match store.kv_get("token") {
        Some(v) => v,
        None => rotate_token(&store)?,
    };
    Ok((store, host_id, token))
}

fn rotate_token(store: &store::Store) -> Result<String> {
    let t = format!("{}{}", uuid::Uuid::new_v4().simple(), uuid::Uuid::new_v4().simple());
    store.kv_set("token", &t)?;
    write_token_file(&t)?;
    Ok(t)
}

fn write_token_file(token: &str) -> Result<()> {
    let path = service::data_dir().join("token");
    std::fs::write(&path, token).with_context(|| format!("writing {}", path.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))
            .with_context(|| format!("restricting {}", path.display()))?;
    }
    Ok(())
}

fn main() -> Result<()> {
    // Inside a Linux sandbox whose network is limited: this program opens its ports, then becomes the agent.
    #[cfg(target_os = "linux")]
    if std::env::args_os().nth(1).is_some_and(|arg| arg == codync_sandbox::RELAY_ARG) {
        let error = codync_sandbox::enter_relay(&std::env::args_os().skip(2).collect::<Vec<_>>());
        eprintln!("codync sandbox: {error}");
        std::process::exit(126);
    }
    // One workflow script, spawned by the host. It caps its address space, so it runs before any runtime threads exist.
    if std::env::args_os().nth(1).is_some_and(|arg| arg == workflows::SCRIPT_WORKER_ARG) {
        return workflows::script_worker();
    }
    // `sandbox-run <policy> -- <program…>`, which the host puts in front of a sandboxed agent's command line: it
    // becomes the program, so it runs before any runtime threads exist.
    if std::env::args_os().nth(1).is_some_and(|arg| arg == sandbox::RUN_ARG) {
        sandbox::run_args(&std::env::args_os().skip(2).collect::<Vec<_>>());
    }
    host_main()
}

#[tokio::main]
async fn host_main() -> Result<()> {
    // Every TLS connection (the relay, HTTPS) uses aws-lc-rs, also in builds that have ring too.
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    agent::init_runtime();
    let cli = Cli::parse();
    match cli.cmd.unwrap_or(Sub::Serve { port: service::DEFAULT_PORT, bind: None }) {
        Sub::Serve { port, bind } => serve(bind, port).await,
        Sub::Pair { port, json } => pair_cli::pair(port, json).await,
        Sub::Info { port, json } => info(port, json).await,
        Sub::Send(args) => send_cli::run(args).await,
        Sub::Import(args) => import_cli::run(args).await,
        Sub::Export(args) => import_cli::export(args).await,
        Sub::Devices { port, action } => match action.unwrap_or(DevicesAction::List) {
            DevicesAction::List => {
                let v = local_call(port, "devices", json!({})).await?;
                for d in v["devices"].as_array().into_iter().flatten() {
                    println!(
                        "{}  {} ({}, {}){}",
                        d["key"].as_str().unwrap_or_default(),
                        d["name"].as_str().unwrap_or_default(),
                        d["platform"].as_str().unwrap_or_default(),
                        d["source"].as_str().unwrap_or_default(),
                        if d["connected"] == true { "  connected" } else { "" }
                    );
                }
                Ok(())
            }
            DevicesAction::Revoke { key } => {
                local_call(port, "revokeDevice", json!({"key": key})).await?;
                println!("Revoked.");
                Ok(())
            }
        },
        Sub::Access { port, action } => pair_cli::access(port, action.unwrap_or(pair_cli::AccessAction::List)).await,
        Sub::Cloud(args) => cloud_cli::run(args).await,
        Sub::Analytics(args) => analytics_cli::run(args).await,
        Sub::Network(args) => network_cli::run(args).await,
        Sub::Install { port, bind } => {
            open_store()?;
            if let Some(addr) = bind {
                service::bind::save(addr)?;
            }
            if let Some(settings) = statusline_settings() {
                match service::ensure_statusline(&settings) {
                    Ok(true) => println!(
                        "Claude Code's status line now also reports usage limits to Codync (your own status line still shows)."
                    ),
                    Ok(false) => {}
                    Err(e) => eprintln!("Couldn't set Claude Code's status line: {e}"),
                }
            }
            service::install(port)?;
            service::note_port(port)?;
            println!("Codync host installed and started on port {port}. Run `codync-host pair` to connect your phone.");
            Ok(())
        }
        Sub::Compat => {
            println!(
                "{}",
                serde_json::json!({"version": env!("CARGO_PKG_VERSION"), "minApp": compat::MIN_APP, "environment": environment::Environment::current().name()})
            );
            Ok(())
        }
        Sub::Update { check, status, auto, force, target, port, json, worker } => {
            let status = if let Some(auto) = auto {
                update::set_automatic(auto == "on")?
            } else if status {
                update::status()?
            } else if check {
                update::check().await?
            } else if !worker && service::installed() {
                tokio::task::spawn_blocking(move || {
                    update::spawn_worker(port, force, target.as_deref(), update::Trigger::Cli)
                })
                .await??;
                update::status()?
            } else {
                update::apply(port, force, worker, target.as_deref()).await?
            };
            if json {
                println!("{}", serde_json::to_string_pretty(&status)?);
            } else {
                println!(
                    "Host {} · {}",
                    status["currentVersion"].as_str().unwrap_or("unknown"),
                    status["state"]["phase"].as_str().unwrap_or("ready")
                );
                println!("Automatic updates: {}", if status["automatic"] == true { "on" } else { "off" });
                if let Some(version) = status["state"]["availableVersion"].as_str() {
                    println!("Available version: {version}");
                }
                if let Some(error) = status["state"]["error"].as_str() {
                    println!("Last error: {error}");
                }
            }
            Ok(())
        }
        Sub::Stop => {
            tokio::task::spawn_blocking(service::stop).await??;
            println!("Codync host stopped.");
            Ok(())
        }
        Sub::Login { state } => {
            let on = state == "on";
            tokio::task::spawn_blocking(move || service::set_login_start(on)).await??;
            println!("The Codync host {} at login.", if on { "starts" } else { "doesn't start" });
            Ok(())
        }
        Sub::Quit => {
            tokio::task::spawn_blocking(service::stop).await??;
            tokio::task::spawn_blocking(service::uninstall).await?;
            // A running turn's agent outlives the host in its shim: a Quit ends it too.
            agent::shim::stop_all().await;
            println!("Codync host stopped; it starts again when Codync opens.");
            Ok(())
        }
        Sub::Uninstall => {
            service::uninstall();
            // The service stopped leaves a running turn to its agent's shim: nothing comes back for it.
            agent::shim::stop_all().await;
            if environment::Environment::current() == environment::Environment::Main
                && let Some(home) = dirs::home_dir()
                && let Err(e) = service::restore_statusline(&home.join(".claude/settings.json"))
            {
                eprintln!("Couldn't restore Claude Code's status line: {e:#}");
            }
            println!("Codync host service removed. Data is kept in {}", service::data_dir().display());
            Ok(())
        }
        Sub::Status { port } => {
            let health = local_api::health(port).await;
            let running = health.as_ref().is_ok_and(|(running, _)| *running);
            let bind = service::bind::load().map_or_else(|e| format!("{e:#}"), |addr| addr.to_string());
            println!(
                "installed: {}\nrunning:   {running}\nport:      {port}\nbind:      {bind}\ndata:      {}",
                service::installed(),
                service::data_dir().display()
            );
            if let Err(taken @ local_api::Unreached::NotYours(_)) = health {
                println!("{taken}");
            }
            Ok(())
        }
        Sub::Node => codync_agent::node::add().await,
        Sub::Keeper => keeper::run().await,
        Sub::Npm { args } => std::process::exit(codync_agent::node::npm(&args).await?),
        Sub::Statusline { port, command, wrapped } => {
            statusline(port, command.unwrap_or_else(|| wrapped.join(" "))).await;
            Ok(())
        }
        Sub::ResetToken => {
            let (store, _, _) = open_store()?;
            rotate_token(&store)?;
            println!("Token rotated. Restart the host so local helpers pick it up.");
            Ok(())
        }
        Sub::Mcp { server: McpServer::Connectors { bot, port } } => {
            mcp::serve(bot, port, mcp::Server::Connectors).await
        }
        Sub::Mcp { server: McpServer::Browser { bot, port } } => mcp::serve(bot, port, mcp::Server::Browser).await,
        Sub::Mcp { server: McpServer::Computer { bot, port } } => mcp::serve(bot, port, mcp::Server::Computer).await,
        Sub::Mcp { server: McpServer::Routines { bot, port } } => mcp::serve(bot, port, mcp::Server::Routines).await,
        Sub::Mcp { server: McpServer::Workflows { bot, port } } => mcp::serve(bot, port, mcp::Server::Workflows).await,
        Sub::Mcp { server: McpServer::Chat { bot, port, lead } } => mcp::serve_chat(bot, port, lead).await,
        Sub::Mcp { server: McpServer::Team { bot, port } } => mcp::serve(bot, port, mcp::Server::Team).await,
        Sub::Mcp { server: McpServer::Manage { bot, port } } => mcp::serve(bot, port, mcp::Server::Manage).await,
        Sub::Mcp { server: McpServer::Memory { bot, port } } => mcp::serve(bot, port, mcp::Server::Memory).await,
        Sub::Mcp { server: McpServer::Composio { bot, port } } => mcp::serve(bot, port, mcp::Server::Composio).await,
        Sub::Mcp { server: McpServer::RemoteWork { bot, port } } => {
            mcp::serve(bot, port, mcp::Server::RemoteWork).await
        }
        Sub::Mcp { server: McpServer::Network { port, token } } => mcp::serve_network(port, token).await,
        Sub::Mcp { server: McpServer::Local { connector, bot, port } } => mcp::serve_local(connector, bot, port).await,
        Sub::Mcp { server: McpServer::Remote { connector, port } } => mcp::serve_remote(connector, port).await,
        Sub::Mcp { server: McpServer::Listed { connector, bot, name, port } } => {
            let listed = match (connector, bot, name) {
                (Some(id), _, _) => mcp::listed::Listed::Connector { id },
                (None, Some(bot), Some(name)) => mcp::listed::Listed::Project { bot, name },
                _ => anyhow::bail!("--connector, or --bot and --name"),
            };
            mcp::listed::serve(listed, port).await
        }
        Sub::Mcp { server: McpServer::Project { bot, name, port, dir, command } } => {
            agent::project_settings::run::serve(agent::project_settings::run::Args { bot, name, port, dir, command })
                .await
        }
        Sub::Tui { url, token, port } => tui::run(url, port, token).await,
        Sub::AgentShim { socket } => codync_agent::shim::serve(socket).await,
        Sub::AgentNative { harness, cli } => {
            let runtime = codync_agent::native::Runtime::of(&harness)
                .ok_or_else(|| anyhow::anyhow!("Codync has no adapter of its own for {harness}"))?;
            // Its stdout is the protocol: lines go to stderr, which the host logs as the agent's.
            tracing_subscriber::fmt()
                .with_writer(std::io::stderr)
                .with_ansi(false)
                .with_env_filter("codync_agent=info,agent=info")
                .init();
            codync_agent::native::run(runtime, cli).await
        }
    }
}

async fn serve(bind: Option<std::net::IpAddr>, port: u16) -> Result<()> {
    let _instance_lock = tokio::task::spawn_blocking(service::lock_host).await??;
    tokio::task::spawn_blocking(service::capture_binary_identity).await??;
    let bind = match bind {
        Some(addr) => addr,
        None => tokio::task::spawn_blocking(service::bind::load).await??,
    };
    // Before anyone calls: this user's programs ask whose the host is.
    #[cfg(windows)]
    let shown = local_peer::show_user();
    let listener =
        tokio::net::TcpListener::bind((bind, port)).await.with_context(|| format!("binding {bind}:{port}"))?;
    // Answers at once, `starting` until the API is ready: a slow start (many bots) isn't a host that doesn't answer.
    // Who calls: only this user's own programs on this computer may use the API, and change some settings at all.
    let startup = api::Startup::default();
    let up_since = std::time::Instant::now();
    let app = startup.router().into_make_service_with_connect_info::<api::Peer>();
    let mut server = tokio::spawn(axum::serve(listener, app).into_future());
    // Logging isn't up yet, so a failure has nowhere to go: `logging::rotate_loop` looks again at once and tells.
    let _ = tokio::task::spawn_blocking(|| logging::rotate(&service::data_dir().join("host.log"))).await?;
    logging::init();
    #[cfg(windows)]
    if let Err(error) = shown {
        tracing::warn!(error = format!("{error:#}"), "couldn't show this user's other programs whose host this is");
    }
    // An update swaps the binary without `install`: bring a status line we wrap to the current form.
    if let Some(settings) = statusline_settings()
        && let Err(e) = tokio::task::spawn_blocking(move || service::refresh_statusline(&settings)).await?
    {
        tracing::warn!(error = format!("{e:#}"), "couldn't refresh Claude Code's status line");
    }
    let (store, host_id, token) = open_store()?;
    let identity = identity::Identity::load_or_create(&service::data_dir())?;
    // The port is this host's now, so no older host still reads or writes what this takes over.
    let progress = startup.clone();
    let computer = identity.computer_id();
    let (store, upgraded) = tokio::task::spawn_blocking(move || {
        upgrade(&store, || progress.upgrading(computer, up_since)).map(|upgraded| (store, upgraded))
    })
    .await??;
    write_token_file(&token)?;
    service::note_port(port)?;
    let login_path = tokio::task::spawn_blocking(backends::hydrate_path).await?;
    // Looked up now, so the first client already reads the real answer.
    git::installed();
    let hub = hub::Hub::new(store, host_id, identity, token, port);
    agent::shim::enable(&hub).await;
    // Before any actor starts, as each takes its own.
    hub.adoptions.restore(&hub);
    agent::bypass_to_turbo::run(&hub).await;
    agent::auth::seed_used(&hub.store).await;
    hub.start()?;
    network::start(&hub).await;
    let managed = remote::managed::is_managed(&hub.store);
    let install = tokio::task::spawn_blocking(move || update::install_report(managed)).await?;
    analytics::host_started(&hub, service::started_by_service(), bind.is_loopback(), install);
    analytics::login_path_checked(&hub, login_path, analytics::PathStage::Startup);
    if let Some((from, took)) = upgraded {
        analytics::database_upgraded(&hub, from, took);
    }
    if watchdog::restarted(&service::data_dir()) {
        analytics::capture(&hub, analytics::Event::HostRestartedStuck, serde_json::Map::new());
    }
    watchdog::start(&hub, service::data_dir(), service::started_by_service());
    let agent_checks = background::start(&hub, bind);
    tokio::spawn(commit_identity_upgrade());
    startup.ready(api::router(hub.clone()));
    tracing::info!(version = env!("CARGO_PKG_VERSION"), %bind, port, "codync-host listening");
    // SSE/WebSocket clients can stay connected forever. Stop agents immediately
    // on the signal instead of waiting for those connections to finish.
    tokio::select! {
        result = &mut server => result??,
        () = shutdown_signal() => {},
    }
    // No new connections while agents stop (the spawned server would keep accepting).
    server.abort();
    hub.shutdown().await;
    background::stop_agent_checks(agent_checks).await;
    codync_agent::acp::stop_all().await;
    analytics::flush_now(&hub).await;
    tracing::info!("codync-host stopped");
    // A keychain read may still wait on an unlock prompt; dropping the runtime would wait for it.
    std::process::exit(0)
}

/// Brings an older host's database up to date, `tell`ing the updater that waits for this host first. Answers the schema it had
/// and how long it took; none when it was up to date.
fn upgrade(store: &store::Store, tell: impl FnOnce()) -> Result<Option<(i64, Duration)>> {
    let Some(from) = store.older()? else {
        store.take_over()?;
        return Ok(None);
    };
    let started = std::time::Instant::now();
    tell();
    tracing::info!(from, to = store::SCHEMA, "bringing the database up to date");
    store.take_over()?;
    let took = started.elapsed();
    tracing::info!(from, seconds = took.as_secs(), "the database is up to date");
    Ok(Some((from, took)))
}

/// Makes a pending `identity.json` upgrade final once this host has run past the updater's
/// 30-second health check: a rollback before then restarts an older host, which reads only v1.
async fn commit_identity_upgrade() {
    tokio::time::sleep(Duration::from_secs(120)).await;
    let committed = tokio::task::spawn_blocking(|| identity::Identity::commit_upgrade(&service::data_dir())).await;
    if let Err(e) = committed.map_err(anyhow::Error::from).and_then(|r| r) {
        tracing::warn!(error = format!("{e:#}"), "couldn't finish upgrading identity.json");
    }
}

/// Resolves on Ctrl-C or SIGTERM.
async fn shutdown_signal() {
    let ctrl_c = async {
        if let Err(error) = tokio::signal::ctrl_c().await {
            tracing::warn!(error = format!("{error:#}"), "can't listen for Ctrl-C");
            std::future::pending::<()>().await;
        }
    };
    #[cfg(unix)]
    let term = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut s) => {
                s.recv().await;
            }
            Err(error) => {
                tracing::warn!(error = format!("{error:#}"), "can't listen for SIGTERM");
                std::future::pending::<()>().await;
            }
        }
    };
    #[cfg(not(unix))]
    let term = std::future::pending::<()>();
    tokio::select! {
        () = ctrl_c => {}
        () = term => {}
    }
}

/// Reads the identity and token only; never creates them (that's `serve`'s job).
async fn info(port: u16, as_json: bool) -> Result<()> {
    let dir = service::data_dir();
    // local-key-ok: shown to this user, whose desktop app on another computer runs this over SSH.
    let (Some(id), Ok(token)) = (identity::Identity::load(&dir)?, std::fs::read_to_string(dir.join("token"))) else {
        eprintln!("start codync-host once first");
        std::process::exit(1);
    };
    let running = local_api::health(port).await.is_ok_and(|(running, _)| running);
    let v = json!({
        "name": service::host_name(),
        "computerId": id.computer_id(),
        "signKey": id.sign_pub_b64(),
        "boxKey": id.box_pub_b64(),
        "version": env!("CARGO_PKG_VERSION"),
        "port": port,
        "token": token.trim(),
        "running": running,
    });
    if as_json {
        println!("{v}");
    } else {
        println!(
            "name:     {}\ncomputer: {}\nversion:  {}\nport:     {port}\nrunning:  {running}",
            v["name"].as_str().unwrap_or_default(),
            v["computerId"].as_str().unwrap_or_default(),
            env!("CARGO_PKG_VERSION"),
        );
    }
    Ok(())
}

/// Claude Code's settings, when its status line reports usage to this host: production on Unix.
/// Windows: the shell Claude Code runs status lines in varies (Git Bash, PowerShell), so the
/// line stays the user's; usage still comes from `claude -p /usage` and ACP.
fn statusline_settings() -> Option<std::path::PathBuf> {
    (cfg!(unix) && environment::Environment::current() == environment::Environment::Main)
        .then(dirs::home_dir)
        .flatten()
        .map(|home| home.join(".claude/settings.json"))
}

/// Never blocks Claude Code: 1 s budget, all errors ignored.
async fn statusline(port: u16, wrapped: String) {
    let mut input = String::new();
    let _ = std::io::stdin().read_to_string(&mut input);
    let v: serde_json::Value = serde_json::from_str(&input).unwrap_or_default();
    // A session on a login profile says which, so its limits land on that profile's row.
    let profile = std::env::var(agent::login_profiles::PROFILE_VAR).ok();
    // Its id is a UUID: anything else isn't one of ours.
    let from = profile.filter(|id| uuid::Uuid::parse_str(id).is_ok()).map(|id| format!("?loginProfile={id}"));
    if let Some(key) = local_api::Key::own() {
        let report = http()
            .post(format!("http://127.0.0.1:{port}/ingest/statusline{}", from.unwrap_or_default()))
            .json(&v)
            .timeout(Duration::from_secs(1));
        let _ = key.send(report).await;
    }
    if !wrapped.trim().is_empty() {
        // The user's own status line gets the same JSON on stdin.
        use std::io::Write;
        if let Ok(mut child) = shell::line(&wrapped).std().stdin(std::process::Stdio::piped()).spawn() {
            if let Some(mut stdin) = child.stdin.take() {
                let _ = stdin.write_all(input.as_bytes());
            }
            let _ = child.wait();
        }
        return;
    }
    let model = v["model"]["display_name"].as_str().unwrap_or("Claude");
    let mut line = model.to_owned();
    for (k, label) in [("five_hour", "5h"), ("seven_day", "7d")] {
        if let Some(p) = v["rate_limits"][k]["used_percentage"].as_f64() {
            let _ = write!(line, " · {label} {p:.0}%");
        }
    }
    println!("{line}");
}
