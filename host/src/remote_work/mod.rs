//! Remote computers ([remote computers](../../../docs/features/remote-computers.md)): a bot of another of the user's
//! computers works in a folder, a shell and on the screen of this one, as far as this computer's grant for it allows.
//! This side answers its calls (`network::calls`) and keeps its grants and what they were used for.

pub mod bot_computers;
pub mod computers;
pub mod copy;
pub mod files;
pub mod folder;
pub mod grants;
pub mod home;
pub mod instructions;
pub mod jobs;
pub mod notice;
pub mod paths;
pub mod requests;
pub mod screen;
mod serve;
pub mod tools;
pub mod worktrees;

pub use serve::serve;

use crate::hub::Hub;
use crate::network::calls::{Ask, Op};
use crate::store::RemoteActivity;
use anyhow::{Context, Result};
use grants::{Grant, Sandbox};
use serde_json::{Value, json};

/// How a call from another computer ended here (`remote_call_served`'s `outcome`, and the activity list's).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Served {
    Ok,
    /// Its grant didn't allow it.
    Refused,
    Failed,
}

impl Served {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Refused => "refused",
            Self::Failed => "failed",
        }
    }
}

/// What `computer_id`'s bots may no longer do here stops: their jobs, and their hold on this screen.
pub fn recheck(hub: &Hub, computer_id: &str) {
    jobs::recheck(hub, computer_id);
    screen::recheck(hub, computer_id);
}

/// What the calling bot may do here: its grant, and whether this computer's screen can be used now.
/// The grant `owner` works under here: its own or its computer's `*`, covering the worktrees made for it from the
/// folders it holds too.
pub fn grant_of(hub: &Hub, owner: &jobs::Owner) -> Option<Grant> {
    let generation = grants::generation(&owner.computer_id);
    let mut grant = grants::of(hub, &owner.computer_id, &owner.bot)?;
    grant.generation = generation;
    let made: Vec<String> = worktrees::covered(hub, owner, &grant)
        .iter()
        .map(|m| paths::real(std::path::Path::new(m)).to_string_lossy().into_owned())
        .collect();
    grant.folders.extend(made.iter().cloned());
    grant.made = made;
    Some(grant)
}

fn state_for(hub: &Hub, computer_id: &str, bot: &str) -> Value {
    let grant = grants::of(hub, computer_id, bot);
    let support = crate::sandbox::support();
    json!({
        "grant": grant.map(|g| json!({"files": g.files, "shell": g.shell, "screen": g.screen, "sandbox": g.sandbox,
            "folders": g.folders})),
        "pending": requests::waiting_for(hub, computer_id, bot),
        // Whether this computer can run the sandbox at all, and what it doesn't hold here: where it can't, commands run
        // as they are whatever the switch says.
        "sandboxSupport": computers::SandboxSupport::of(&support),
        "sandboxGaps": support.reason(),
        "computerUse": hub.screen.state()["computerUse"] == true,
        "os": std::env::consts::OS,
        "version": env!("CARGO_PKG_VERSION"),
        "ops": Op::ALL.map(Op::as_str),
    })
}

/// What follows a change to one bot's grant here, set by the user: it is counted, the jobs it no longer allows stop
/// and a screen it may no longer use goes back, and that bot's computer is told, so its next turn starts with the
/// change (an away or older computer hears of it the next time it asks).
pub fn grant_changed(hub: &Hub, changed: &grants::Changed) {
    let Some(grant) = changed.after.as_ref().or(changed.before.as_ref()) else { return };
    crate::analytics::remote_grant_changed(hub, changed);
    sandbox_changed(hub, changed);
    recheck(hub, &grant.computer_id);
    tell_home(hub, grant);
}

/// The user turned the sandbox of a bot's commands off or back on here: kept in the activity list beside what the bot
/// did, and counted. Shell given or taken away with the sandbox off counts too: it is what lets commands run bare.
fn sandbox_changed(hub: &Hub, changed: &grants::Changed) {
    let bare = |g: Option<&Grant>| g.is_some_and(Grant::unsandboxed);
    let (before, after) = (bare(changed.before.as_ref()), bare(changed.after.as_ref()));
    if before == after {
        return;
    }
    let Some(grant) = changed.after.as_ref().or(changed.before.as_ref()) else { return };
    let now = if after { Sandbox::Off } else { Sandbox::On };
    record(hub, &grant.network, &grant.computer, &grant.computer_id, &grant.bot, "sandbox", now.as_str(), Served::Ok);
    crate::analytics::remote_sandbox_changed(hub, now, grant.bot == grants::ANY_BOT);
}

/// Tells `grant`'s computer that what it lets the grant's bot do here changed (`granted`), without waiting.
fn tell_home(hub: &Hub, grant: &Grant) {
    let (Some(hub), Ok(runtime)) = (hub.me(), tokio::runtime::Handle::try_current()) else { return };
    let Some(computer) = named_in(&hub, &grant.network, &grant.computer_id) else { return };
    let caller = codync_network::Caller { agent: grant.bot.clone(), session: String::new() };
    let ask = Ask::new(caller, Op::Granted, json!({"bot": grant.bot}));
    runtime.spawn(async move {
        if let Err(error) = crate::network::calls::ask(&hub, &computer, ask).await {
            tracing::debug!(error = format!("{error:#}"), computer, "couldn't tell a computer its bot's grant changed");
        }
    });
}

/// How a call reaches the computer with key `computer_id` in network `network` (`name.network`), while it is in it.
fn named_in(hub: &Hub, network: &str, computer_id: &str) -> Option<String> {
    let slot = hub.network.slots().into_iter().find(|s| s.id == network)?;
    let peer = slot.node.directory().into_iter().find(|p| !p.me && p.id.to_string() == computer_id)?;
    Some(format!("{}.{}", peer.name, slot.id))
}

/// A bot gives up its own grant here (only its own: a computer's `*` grant stays for its other bots).
fn revoke_own(hub: &Hub, network: &str, computer_id: &str, computer: &str, bot: &str) -> Result<()> {
    let none = Grant {
        network: network.to_owned(),
        computer_id: computer_id.to_owned(),
        computer: computer.to_owned(),
        bot: bot.to_owned(),
        ..Grant::default()
    };
    let changed = grants::set(hub, none)?;
    if changed.before.is_some() {
        crate::analytics::remote_grant_changed(hub, &changed);
    }
    Ok(())
}

/// Keeps a row of what another computer's bot did here.
#[expect(clippy::too_many_arguments, reason = "one row's columns, named at each call")]
pub fn record(
    hub: &Hub,
    network: &str,
    computer: &str,
    computer_id: &str,
    bot: &str,
    op: &str,
    target: &str,
    served: Served,
) {
    let row = RemoteActivity {
        at: crate::store::now_ms(),
        network: network.to_owned(),
        computer_id: computer_id.to_owned(),
        computer: computer.to_owned(),
        bot: bot.to_owned(),
        op: op.to_owned(),
        target: target.to_owned(),
        outcome: served.as_str().to_owned(),
    };
    if let Err(error) = hub.store.add_remote_activity(&row) {
        tracing::warn!(error = format!("{error:#}"), "couldn't keep a remote call in the activity list");
    }
}

/// Drops the grants of `slot`'s computers no longer in its network, or (`slot` is `None`) all of network `network`'s
/// when this computer left it.
pub fn prune(hub: &Hub, network: &str, slot: Option<&crate::network::Slot>) {
    let members: Option<Vec<String>> =
        slot.map(|s| s.node.directory().iter().filter(|p| !p.me).map(|p| p.id.to_string()).collect());
    for gone in grants::prune(hub, network, members.as_deref()) {
        tracing::info!(computer = gone.computer, "a computer left its network: its grants here went");
        recheck(hub, &gone.computer_id);
        crate::analytics::remote_grant_changed(hub, &grants::Changed { before: Some(gone), after: None });
    }
}

/// `remoteGrants`: every grant here, each with its computer's name now and whether it is online.
pub fn list(hub: &Hub) -> Value {
    let peers: Vec<(String, codync_network::Peer)> = hub
        .network
        .slots()
        .into_iter()
        .flat_map(|s| s.node.directory().into_iter().map(move |p| (s.id.clone(), p)))
        .collect();
    let rows: Vec<Value> = grants::all(hub)
        .into_iter()
        .map(|g| {
            let peer = peers.iter().find(|(n, p)| *n == g.network && p.id.to_string() == g.computer_id);
            let mut row = json!(g);
            if let Some((_, p)) = peer {
                row["computer"] = json!(p.name);
                row["online"] = json!(p.online);
            }
            row
        })
        .collect();
    json!({"grants": rows})
}

/// `setRemoteGrants`: the user sets what one bot of another computer may do here (all off revokes it). `computer`
/// is the computer's name in `network`, `bot` its bot's address name there or `*`; `sandbox: "off"` lets its shell run
/// without the sandbox. More for a cloud computer's bot answers `{confirm}`, what the user should know first, and sets
/// nothing until it comes with `confirmCloud`.
pub fn set(hub: &Hub, b: &Value) -> Result<Value> {
    let text =
        |k: &str| b[k].as_str().map(str::trim).filter(|s| !s.is_empty()).with_context(|| format!("`{k}` is required"));
    let slot = hub.network.slot(b["network"].as_str())?;
    let computer = text("computer")?;
    let peer = crate::network::calls::peer_named(&slot, computer)
        .with_context(|| format!("no computer called {computer} in {}", slot.name))?;
    let folders: Vec<String> = match &b["folders"] {
        Value::Null => Vec::new(),
        folders => serde_json::from_value(folders.clone()).context("`folders` is a list of paths")?,
    };
    let grant = Grant {
        network: slot.id.clone(),
        computer_id: peer.id.to_string(),
        computer: peer.name.clone(),
        bot: text("bot")?.to_owned(),
        files: b["files"] == true,
        shell: b["shell"] == true,
        screen: b["screen"] == true,
        // Left out (an older app, the CLI without `--no-sandbox`): on.
        sandbox: if b["sandbox"] == "off" { Sandbox::Off } else { Sandbox::On },
        folders,
        made: Vec::new(),
        generation: 0,
        at: 0,
    };
    // More for a cloud computer's bot is said first; what it has already is the user's, and less needs no word.
    if b["confirmCloud"] != true
        && let Some(cloud) = crate::network::cloud::of(hub, &slot.id, &grant.computer_id)
        && !requests::adds_nothing(hub, &grant)
    {
        return Ok(json!({"confirm": crate::network::cloud::warning(&cloud, computer)}));
    }
    let changed = grants::set(hub, grant)?;
    grant_changed(hub, &changed);
    Ok(list(hub))
}

/// How long asking another computer for its grants may take (`codync-host network grants ask` waits a little
/// longer, so the host's own answer, "away" included, reaches it).
pub const ASK_GRANTS_FOR: std::time::Duration = std::time::Duration::from_secs(30);

/// `remoteGrantsThere`: what `computer` (in `network`, when it names one) lets this computer's bot `bot` (an id or its
/// address name) do there, asked now.
pub async fn grants_there(hub: &Hub, network: Option<&str>, computer: &str, bot: &str) -> Result<Value> {
    let handle = hub.network.handle_of(bot).unwrap_or_else(|| bot.to_owned());
    let caller = codync_network::Caller { agent: handle, session: String::new() };
    let computer = in_network(computer, network);
    let (answer, _) = crate::network::calls::ask(
        hub,
        &computer,
        Ask { limit: ASK_GRANTS_FOR, ..Ask::new(caller, Op::Grants, json!({})) },
    )
    .await?;
    Ok(answer)
}

/// `computer` as `name.network` when `network` is given and it doesn't name one itself.
fn in_network(computer: &str, network: Option<&str>) -> String {
    match (crate::network::split_computer(computer), network) {
        ((_, None), Some(network)) => format!("{computer}.{network}"),
        _ => computer.to_owned(),
    }
}

/// `remoteActivity`: what other computers' bots did here, newest first; of one computer's bot when `computerId` and
/// `bot` name it.
pub fn activity(hub: &Hub, b: &Value) -> Result<Value> {
    let of = b["computerId"].as_str().zip(b["bot"].as_str());
    let limit = b["limit"].as_u64().map_or(200, |l| u32::try_from(l.min(1000)).unwrap_or(1000));
    Ok(json!({"activity": hub.store.remote_activity(of, limit)?}))
}

#[cfg(test)]
mod tests {
    use super::grants::{self, Grant, Sandbox};

    #[test]
    fn turning_the_sandbox_off_or_on_shows_in_the_activity_list() {
        let hub = crate::chat::calls::context::tests::hub();
        let shell = Grant {
            network: "n".into(),
            computer_id: "k1".into(),
            computer: "laptop".into(),
            bot: "coder".into(),
            files: true,
            shell: true,
            folders: vec!["/srv/app".into()],
            ..Grant::default()
        };
        let bare = Grant { sandbox: Sandbox::Off, ..shell.clone() };
        let change = |before: &Grant, after: &Grant| {
            super::sandbox_changed(&hub, &grants::Changed { before: Some(before.clone()), after: Some(after.clone()) });
        };
        change(&shell, &Grant { screen: true, ..shell.clone() });
        change(&shell, &bare);
        change(&bare, &shell);
        let rows = hub.store.remote_activity(Some(("k1", "coder")), 10).expect("read");
        let said: Vec<(&str, &str)> = rows.iter().map(|r| (r.op.as_str(), r.target.as_str())).collect();
        assert_eq!(said.len(), 2, "another change isn't the sandbox's: {said:?}");
        assert!(said.contains(&("sandbox", "off")) && said.contains(&("sandbox", "on")), "{said:?}");
    }

    #[test]
    fn asking_for_grants_waits_past_the_time_an_away_computer_takes_to_show() {
        assert!(super::ASK_GRANTS_FOR > codync_network::AWAY_WITHIN, "an away computer reads as away, not a timeout");
    }

    #[test]
    fn asking_in_a_network_names_the_computer_there_unless_it_names_its_own() {
        assert_eq!(super::in_network("vps", Some("home")), "vps.home");
        assert_eq!(super::in_network("vps.work", Some("home")), "vps.work");
        assert_eq!(super::in_network("vps", None), "vps");
    }
}
