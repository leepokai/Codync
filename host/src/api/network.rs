//! Methods for this computer's networks (codync-network): only this computer's own apps call
//! them (`devices::LOCAL_ONLY`), except `networkView`, which paired phones read. `network` names
//! one by its id or name, and may be left out while the computer is in only one. `setAccessRules` changes the whole
//! access table, each network's rows included (`crate::access`).

use super::str_arg;
use crate::hub::Hub;
use crate::network;
use anyhow::{Context, Result};
use serde_json::Value;
use std::ops::ControlFlow;
use std::sync::Arc;

pub(super) async fn call(hub: &Arc<Hub>, method: &str, b: Value) -> Result<ControlFlow<Value, Value>> {
    let text = |k: &str| b[k].as_str().filter(|s| !s.trim().is_empty());
    let which = text("network");
    Ok(ControlFlow::Break(match method {
        "networkStatus" => network::status(hub),
        "networkView" => network::view(hub),
        "networkCreate" => network::create(hub, which, text("name"), text("connector")).await?,
        "networkJoin" => network::join(hub, str_arg(&b, "invite")?, which, text("name"), text("connector")).await?,
        "networkLeave" => network::leave(hub, which).await?,
        "networkInvite" => network::invite(hub, which)?,
        "networkInviteCloud" => {
            let (computer, key) = (str_arg(&b, "computerId")?, str_arg(&b, "boxKey")?);
            crate::remote::network_invites::send(hub, which, computer, key, text("providerName")).await?
        }
        "networkPeers" => network::peers(hub, which).await?,
        "networkRemove" => network::remove(hub, which, str_arg(&b, "computer")?, b["cascade"] == true)?,
        "networkPromote" => network::promote(hub, which, str_arg(&b, "computer")?)?,
        "networkRecover" => network::recover(hub, which, str_arg(&b, "code")?)?,
        "setNetworkRules" => {
            let set = network::set_rules(hub, which, &b["rules"], &b["defaultAccess"]).await?;
            crate::chat::team::conversation::relevel(hub);
            set
        }
        "setAccessRules" => {
            let set = crate::access::api::set(hub, &b["rows"], &b["local"]).await?;
            crate::chat::team::conversation::relevel(hub);
            set
        }
        // What other computers' bots may do here: set by any device that reaches this computer (a paired phone too).
        "remoteGrants" => crate::remote_work::list(hub),
        // Its folders are checked on disk.
        "setRemoteGrants" => {
            let (hub, b) = (hub.clone(), b.clone());
            tokio::task::spawn_blocking(move || crate::remote_work::set(&hub, &b)).await??
        }
        "remoteActivity" => crate::remote_work::activity(hub, &b)?,
        "botComputers" => crate::remote_work::bot_computers::list(hub, &b).await?,
        "setBotComputer" => crate::remote_work::bot_computers::set(hub, &b).await?,
        "stopRemoteWork" => crate::remote_work::bot_computers::stop(hub, &b).await?,
        "remoteBrowse" => crate::remote_work::bot_computers::browse(hub, &b).await?,
        // The bots of other computers that a group here can take in.
        "groupBots" => crate::chat::group::across::members::candidates(hub).await,
        "remoteGrantsThere" => {
            crate::remote_work::grants_there(hub, which, str_arg(&b, "computer")?, str_arg(&b, "bot")?).await?
        }
        // A brake, not access: phones set it too.
        "setSessionWakes" => {
            let limit = serde_json::from_value(b.clone()).context("on and at are required")?;
            network::sessions::set_wake_limit(&hub.store, limit)?;
            network::emit(hub);
            serde_json::json!({})
        }
        _ => return Ok(ControlFlow::Continue(b)),
    }))
}
