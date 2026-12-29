//! `codync-host network`: this computer's network of the user's computers (codync-network).

use crate::local_api::{local_call, local_call_for};
use anyhow::{Result, bail};
use clap::Subcommand;
use codync_network::AgentKind;
use codync_network::hooks::{HookEvent, hook_input, hook_output};
use serde_json::{Value, json};
use std::io::IsTerminal;
use std::time::Duration;
use tokio::io::AsyncReadExt;

mod setup;

#[derive(clap::Args)]
pub struct NetworkArgs {
    /// The running host's port (also after the action).
    #[arg(long, global = true, default_value_t = crate::service::DEFAULT_PORT)]
    port: u16,
    /// Which network, by name, when this computer is in several (for create and join: the new
    /// network's name; join takes the invite's otherwise).
    #[arg(long, global = true)]
    network: Option<String>,
    #[command(subcommand)]
    action: Option<Action>,
}

#[derive(Subcommand)]
enum Action {
    /// This computer and the others, as last heard (the default).
    Status,
    /// Start a network with this computer as its owner; prints the recovery code once.
    Create {
        /// This computer's name in the network (default: its host name).
        name: Option<String>,
        /// How computers reach each other without a direct path: public, private or a relay URL.
        #[arg(long)]
        connector: Option<String>,
    },
    /// A one-time invite for another computer, good for an hour (owner and admins).
    Invite,
    /// Join with an invite from the owner or an admin.
    Join {
        invite: String,
        name: Option<String>,
        #[arg(long)]
        connector: Option<String>,
    },
    /// Ask every computer now.
    Peers,
    /// Stop being in a network on this computer (the others list it until it is removed there).
    Leave,
    /// Take a computer out of the network for good.
    Remove {
        computer: String,
        /// Also void every computer it admitted (for a stolen one).
        #[arg(long)]
        cascade: bool,
    },
    /// Make a computer an admin: it can invite and remove members (owner).
    Promote { computer: String },
    /// Make this computer the owner with the network's recovery code, which it asks for (or reads from a pipe).
    Recover {
        /// The code. Left out it is asked for, so it stays out of the shell's history and the list of programs.
        code: Option<String>,
    },
    /// What bots of the user's other computers may do on this one (files, shell, screen), and what they did.
    Grants {
        #[command(subcommand)]
        action: Option<GrantsAction>,
    },
    /// Run by a coding agent's hook: tells its session, at its next step, that letters wait for it.
    Hook { agent: HookAgent },
    /// Gives the coding agents installed here (or the ones named) a Network mailbox: adds the
    /// `codync` MCP server, and the hooks that tell a session of new letters, to each one's config.
    Setup {
        agents: Vec<setup::SetupAgent>,
        /// Take them out again (only what this command added).
        #[arg(long)]
        remove: bool,
    },
}

#[derive(Subcommand)]
enum GrantsAction {
    /// Every grant on this computer (the default).
    List,
    /// Sets what one bot of another computer may do here; with no grant flags, revokes it.
    Set {
        /// The other computer, by its name in the network.
        computer: String,
        /// The bot's address name on it, or `*` for every one of its bots.
        bot: String,
        /// Read, write and search files in the folders.
        #[arg(long)]
        files: bool,
        /// Run commands in the folders, as this computer's user (also gives files).
        #[arg(long)]
        shell: bool,
        /// See and control this computer's screen.
        #[arg(long)]
        screen: bool,
        /// Run the shell's commands without the sandbox: they reach everything this computer's user can, Codync's own
        /// data included, not only the folders.
        #[arg(long)]
        no_sandbox: bool,
        /// Give it to a cloud computer's bot without being asked whether you trust its provider.
        #[arg(long)]
        yes: bool,
        /// A folder on this computer the files and shell stay in (repeat for more).
        #[arg(long = "folder")]
        folders: Vec<String>,
    },
    /// What another computer lets one of this computer's bots do there, asked now.
    Ask {
        computer: String,
        /// The bot's address name here.
        bot: String,
    },
    /// What other computers' bots did here, newest first.
    Activity,
}

/// The agents whose hooks name their sessions the way their MCP servers do (checked against each).
#[derive(Clone, Copy, clap::ValueEnum)]
enum HookAgent {
    Codex,
    Copilot,
    Grok,
}

impl HookAgent {
    fn kind(self) -> AgentKind {
        match self {
            Self::Codex => AgentKind::Codex,
            Self::Copilot => AgentKind::Copilot,
            Self::Grok => AgentKind::Grok,
        }
    }
}

pub async fn run(args: NetworkArgs) -> Result<()> {
    let port = args.port;
    let network = args.network;
    match args.action.unwrap_or(Action::Status) {
        Action::Status => print_status(&local_call(port, "networkStatus", json!({})).await?),
        Action::Create { name, connector } => {
            let body = json!({"name": name, "connector": connector, "network": network});
            let v = local_call(port, "networkCreate", body).await?;
            println!("Created a network with {} as its owner.", v["computer"].as_str().unwrap_or("this computer"));
            println!("Recovery code (shown once; keep it in a password manager: it makes another computer the owner");
            println!("if this one is lost):\n  {}", v["recoveryCode"].as_str().unwrap_or_default());
            println!(
                "Add a computer: `codync-host network invite` here, then `codync-host network join <invite>` there."
            );
        }
        Action::Invite => {
            let v = local_call(port, "networkInvite", json!({"network": network})).await?;
            println!("{}", v["invite"].as_str().unwrap_or_default());
            println!(
                "One use, for an hour, while this computer stays on: `codync-host network join '<invite>'` on the other one."
            );
        }
        Action::Join { invite, name, connector } => {
            let body = json!({"invite": invite, "name": name, "connector": connector, "network": network});
            print_status(&local_call(port, "networkJoin", body).await?);
        }
        Action::Peers => print_status(&local_call(port, "networkPeers", json!({"network": network})).await?),
        Action::Leave => {
            print_status(&local_call(port, "networkLeave", json!({"network": network})).await?);
        }
        Action::Remove { computer, cascade } => {
            let body = json!({"computer": computer, "cascade": cascade, "network": network});
            local_call(port, "networkRemove", body).await?;
            println!("Removed {computer}.");
        }
        Action::Promote { computer } => {
            local_call(port, "networkPromote", json!({"computer": computer, "network": network})).await?;
            println!("{computer} is an admin.");
        }
        Action::Grants { action } => grants(port, network, action.unwrap_or(GrantsAction::List)).await?,
        Action::Hook { agent } => hook(port, agent.kind()).await,
        Action::Setup { agents, remove } => setup::run(port, agents, remove).await?,
        Action::Recover { code } => {
            let code = match code {
                Some(code) => code,
                None => crate::ask::read_secret("Recovery code: ")?,
            };
            local_call(port, "networkRecover", json!({"code": code, "network": network})).await?;
            println!("This computer is the owner now. Remove the lost one with `codync-host network remove <name>`.");
        }
    }
    Ok(())
}

async fn grants(port: u16, network: Option<String>, action: GrantsAction) -> Result<()> {
    let answer = match action {
        GrantsAction::List => local_call(port, "remoteGrants", json!({})).await?,
        GrantsAction::Set { computer, bot, files, shell, screen, no_sandbox, yes, folders } => {
            let sandbox = if no_sandbox { "off" } else { "on" };
            let mut body = json!({"network": network, "computer": computer, "bot": bot, "files": files, "shell": shell,
                "screen": screen, "sandbox": sandbox, "folders": folders, "confirmCloud": yes});
            let answer = local_call(port, "setRemoteGrants", body.clone()).await?;
            if let Some(warning) = answer["confirm"].as_str() {
                eprintln!("{warning}");
                if !std::io::stdin().is_terminal() {
                    bail!("Nothing was given. Add `--yes` if you trust that provider.");
                }
                if !crate::ask::ask_yes_no("Allow it? [y/N] ").await? {
                    bail!("Nothing was given.");
                }
                body["confirmCloud"] = true.into();
                local_call(port, "setRemoteGrants", body).await?
            } else {
                answer
            }
        }
        GrantsAction::Ask { computer, bot } => {
            let body = json!({"network": network, "computer": computer, "bot": bot});
            local_call_for(port, "remoteGrantsThere", body, crate::remote_work::ASK_GRANTS_FOR + Duration::from_secs(5))
                .await?
        }
        GrantsAction::Activity => local_call(port, "remoteActivity", json!({})).await?,
    };
    println!("{}", serde_json::to_string_pretty(&answer)?);
    Ok(())
}

/// The longest a hook waits for its stdin and the host's answer, and again for its confirmation.
const HOOK_WAIT: Duration = Duration::from_secs(2);
/// The most of a hook's stdin read (a tool's whole output can be on it).
const HOOK_STDIN_MAX: u64 = 4 << 20;

/// Prints what the agent reads, or nothing. Never fails the agent's step: a host that's down, an
/// event it doesn't answer, stdin it can't read (or that stays open) all print nothing.
async fn hook(port: u16, kind: AgentKind) {
    // A bot's own agent: its mail comes through the host, not this.
    if std::env::var_os(crate::mcp::BOT_ENV).is_some() {
        return;
    }
    let ask = async {
        let mut stdin = String::new();
        tokio::io::stdin().take(HOOK_STDIN_MAX).read_to_string(&mut stdin).await.ok()?;
        let (session, event) = serde_json::from_str(&stdin).ok().as_ref().and_then(hook_input)?;
        let answer =
            local_call_for(port, "networkHook", json!({"kind": kind, "session": session}), HOOK_WAIT).await.ok()?;
        Some((session, event, answer))
    };
    let Ok(Some((session, event, answer))) = tokio::time::timeout(HOOK_WAIT, ask).await else { return };
    let (Some(notice), Some(letter)) = (answer["notice"].as_str(), answer["letter"].as_str()) else { return };
    let told = json!({"kind": kind, "session": session, "told": letter});
    let confirm = local_call_for(port, "networkHook", told, HOOK_WAIT);
    match event {
        // A `Stop` that blocks keeps the turn going: only once the host saved the notice as told, so
        // a host that can't save it, or letters read or told meanwhile, let the turn end.
        HookEvent::Stop => {
            if confirm.await.is_ok_and(|v| v["saved"] == true) {
                println!("{}", hook_output(kind, event, notice));
            }
        }
        // After a tool: told first; unconfirmed, the next hook tells it again, which costs nothing.
        HookEvent::PostToolUse => {
            println!("{}", hook_output(kind, event, notice));
            let _ = confirm.await;
        }
    }
}

fn print_status(v: &Value) {
    let networks = v["networks"].as_array().map_or(&[][..], Vec::as_slice);
    if networks.is_empty() {
        println!("This computer isn't in a network. Create one (`codync-host network create`) or join with an invite.");
        return;
    }
    for n in networks {
        let text = |key: &str| n[key].as_str().unwrap_or_default();
        println!("{}: {} ({}) · connector {}", text("name"), text("computer"), text("role"), text("connector"));
        for c in n["computers"].as_array().into_iter().flatten() {
            let state = if c["me"] == true {
                "this computer"
            } else if c["online"] == true {
                "online"
            } else {
                "away"
            };
            let bots: Vec<&str> =
                c["agents"].as_array().into_iter().flatten().filter_map(|a| a["id"].as_str()).collect();
            let name = c["name"].as_str().unwrap_or_default();
            let role = c["role"].as_str().unwrap_or_default();
            println!("  {name:<20} {role:<7} {state:<14} {}", bots.join(", "));
        }
    }
}
