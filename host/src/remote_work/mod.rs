//! Remote computers ([remote computers](../../../docs/features/remote-computers.md)): a bot of another of the user's
//! computers works in a folder, a shell and on the screen of this one, as far as this computer's grant for it allows.
//! This side answers its calls (`network::calls`) and keeps its grants and what they were used for.

pub mod files;
pub mod grants;
pub mod jobs;
pub mod paths;

use crate::hub::Hub;
use crate::network::calls::{Incoming, Op};
use crate::store::RemoteActivity;
use anyhow::{Context, Result};
use grants::Grant;
use serde_json::{Value, json};

/// How a call from another computer ended here (`remote_call_served`'s `outcome`, and the activity list's).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Served {
    Ok,
    Failed,
}

impl Served {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Failed => "failed",
        }
    }
}

/// Answers one of this module's ops.
pub async fn serve(hub: &Hub, op: Op, incoming: Incoming) {
    let Incoming { network, call } = incoming;
    let computer_id = call.peer.to_string();
    let bot = call.caller.agent.clone();
    let answer = match op {
        Op::Grants => Ok(state_for(hub, &computer_id, &bot)),
        Op::Revoke => revoke_own(hub, &network, &computer_id, &call.computer, &bot)
            .map(|()| json!({}))
            .map_err(|error| format!("{error:#}")),
    };
    let served = if answer.is_ok() { Served::Ok } else { Served::Failed };
    if op != Op::Grants {
        record(hub, &network, &call.computer, &computer_id, &bot, op.as_str(), "", served);
    }
    crate::analytics::remote_call_served(hub, op, served, false);
    let sent = match answer {
        Ok(result) => call.done(result).await,
        Err(reason) => call.fail(reason).await,
    };
    if let Err(error) = sent {
        tracing::debug!(error = format!("{error:#}"), "the caller stopped listening");
    }
}

/// What the calling bot may do here: its grant, and whether this computer's screen can be used now.
fn state_for(hub: &Hub, computer_id: &str, bot: &str) -> Value {
    let grant = grants::of(hub, computer_id, bot);
    json!({
        "grant": grant.map(|g| json!({"files": g.files, "shell": g.shell, "screen": g.screen, "folders": g.folders})),
        "computerUse": hub.screen.state()["computerUse"] == true,
        "os": std::env::consts::OS,
        "version": env!("CARGO_PKG_VERSION"),
        "ops": Op::ALL.map(Op::as_str),
    })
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
/// is the computer's name in `network`, `bot` its bot's address name there or `*`.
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
        folders,
        at: 0,
    };
    let changed = grants::set(hub, grant)?;
    crate::analytics::remote_grant_changed(hub, &changed);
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
    let (answer, _) =
        crate::network::calls::ask(hub, &computer, caller, Op::Grants, json!({}), 0, ASK_GRANTS_FOR).await?;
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
