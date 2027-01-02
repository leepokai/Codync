//! The `network*` API methods: what the apps show of this computer's networks, and the changes
//! made at the computer (loopback only, like pairing a device).

use super::addresses::Addresses;
use super::saved::{self, Saved};
use super::sessions::{Listed, Live, Session};
use super::{Slot, default_name, start_node, take_in};
use crate::LockExt;
use crate::hub::Hub;
use anyhow::{Context, Result, bail};
use codync_network::rules::ANY;
use codync_network::{Access, Agent, AgentKind, Connector, Node, Peer, Role, Rule};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

/// The `network` event: what `networkView` answers.
pub fn emit(hub: &Hub) {
    let _ = hub.events.send(json!({"type": "network", "network": status(hub)}));
}

/// `networkStatus`, the `network` event and the stream's hello: every network this computer is in
/// (`networks`, the default first), each with its `key` (the network's own id, the same on every
/// computer in it), its computers as last heard, what this computer may do there (`canInvite`,
/// `canRecover`) and to each (`canRemove`, `canPromote`), and its rules;
/// plus whether any cloud row lets assistants in (`assistants`, older apps' switch), whether they can reach this
/// computer at all (`assistantsAvailable`), the account's assistant apps (`cloudAssistants`) and the access rules,
/// grouped (`accessRules`); and the computer's limit on a session's wakes by push (`sessionWakes`, `{on, at}`). Never an
/// invite: phones read it too.
pub fn status(hub: &Hub) -> Value {
    let networks: Vec<Value> =
        hub.network.slots().iter().filter(|s| s.node.name().is_some()).map(|s| network(hub, s)).collect();
    json!({
        "joined": !networks.is_empty(), "networks": networks, "sessions": sessions(hub),
        "assistants": crate::access::assistants_on(&hub.store),
        "assistantsAvailable": crate::chat::team::assistant::available(hub),
        "cloudAssistants": crate::remote::assistants::view(hub),
        "accessRules": crate::access::api::view(hub),
        "sessionWakes": super::sessions::wake_limit(&hub.store),
    })
}

/// How often the listed sessions are looked at again while the host runs.
const LIVE_EVERY: std::time::Duration = std::time::Duration::from_secs(10);

/// Looks again at what the listed sessions' agents do, in the background; the `network` event
/// brings a change.
fn refresh_live(hub: &Arc<Hub>) {
    tokio::spawn(look_again(hub.clone()));
}

/// Keeps the listed sessions' state current, so a Network page left open follows them: a change is
/// a `network` event. ponytail: looks every `LIVE_EVERY` whether or not a page is open (a registry
/// read and one `ps` per listed session); a client's "page open" signal if that ever costs.
pub fn follow_live(hub: &Arc<Hub>) {
    let hub = hub.clone();
    tokio::spawn(async move {
        let mut every = tokio::time::interval(LIVE_EVERY);
        every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            every.tick().await;
            look_again(hub.clone()).await;
        }
    });
}

async fn look_again(hub: Arc<Hub>) {
    let started = crate::store::now_ms();
    let listed: Vec<Session> = listed(&hub).into_iter().map(|l| l.session).collect();
    if listed.is_empty() {
        return;
    }
    let read = tokio::task::spawn_blocking(move || {
        listed.iter().filter_map(|s| Some((s.key.clone(), Live::read(s, &listed)?))).collect::<HashMap<_, _>>()
    });
    if let Ok(now) = read.await
        && hub.network.sessions.renew_live(now, started)
    {
        emit(&hub);
    }
}

/// The coding agents' sessions on this computer the apps show (`Sessions::listed`), a rule that
/// names one (allowing or denying it) keeping it listed.
fn listed(hub: &Hub) -> Vec<Listed> {
    let slots = hub.network.slots();
    let named = |s: &Session| {
        slots.iter().any(|slot| slot.node.rules().iter().any(|r| r.to_agent.eq_ignore_ascii_case(&s.address)))
    };
    hub.network.sessions.listed(&hub.store, named)
}

/// The sessions in the apps' order: each with its address, title, kind (and the registry id of its
/// logo), how it gets its mail (`tier`), what its agent does, and whether it folds under the older ones.
fn sessions(hub: &Hub) -> Vec<Value> {
    listed(hub)
        .into_iter()
        .map(|Listed { session: s, state, older }| {
            json!({
                "address": s.address, "title": s.title, "kind": s.kind,
                "registry": super::sessions::registry(s.kind), "tier": s.tier, "levels": super::sessions::LEVELS,
                "state": state, "runs": state.is_some_and(Live::runs), "older": older, "seen": s.seen,
            })
        })
        .collect()
}

/// What a computer offers under an address name. Of this one's bots, the id too: an app that reaches both computers of a
/// group knows a bot by that, and the network by its address name.
fn agent(hub: &Hub, mine: bool, agent: &Agent) -> Value {
    let mut row = json!({"id": agent.id, "name": agent.name, "kind": agent.kind});
    if mine && agent.kind == AgentKind::Codync {
        row["bot"] = hub.network.bot_for(&agent.id).into();
    }
    row
}

/// The part of a network's rule that names nobody now, in the rule's own words.
#[derive(Serialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "camelCase")]
enum Missing {
    /// The network has no computer of that name, and never gives the name out again: the rule has no effect.
    FromComputer,
    /// No bot or session here goes by that address: the rule has no effect.
    ToAgent,
    /// Its computer offers no such agent. One kept off the network still writes, so the rule may hold it all the same.
    FromAgent,
}

/// The part of `rule` that names nobody now, `computers` being the network's.
fn missing(rule: &Rule, computers: &[Peer], book: &Addresses) -> Result<Option<Missing>> {
    let from = computers.iter().find(|p| p.name.eq_ignore_ascii_case(&rule.from_computer));
    if rule.from_computer != ANY && from.is_none() {
        return Ok(Some(Missing::FromComputer));
    }
    if rule.to_agent != ANY && !book.in_use(&rule.to_agent)? {
        return Ok(Some(Missing::ToAgent));
    }
    let named = |a: &Agent| a.id.eq_ignore_ascii_case(&rule.from_agent);
    // A computer that offers nothing may just not have been heard from yet.
    if rule.from_agent != ANY && from.is_some_and(|p| !p.agents.is_empty() && !p.agents.iter().any(named)) {
        return Ok(Some(Missing::FromAgent));
    }
    Ok(None)
}

/// A network's rules as the apps show them, each with the part of it that names nobody now (`missing`), if one does.
fn rules(hub: &Hub, rules: &[Rule], computers: &[Peer]) -> Vec<Value> {
    let found = Addresses::read(&hub.store)
        .and_then(|book| rules.iter().map(|rule| missing(rule, computers, &book)).collect::<Result<Vec<_>>>())
        .unwrap_or_else(|error| {
            tracing::warn!(error = format!("{error:#}"), "couldn't look up whom the network's rules name");
            vec![None; rules.len()]
        });
    let shown = |(rule, missing): (&Rule, Option<Missing>)| {
        let mut row = json!(rule);
        if let Some(part) = missing {
            row["missing"] = json!(part);
        }
        row
    };
    rules.iter().zip(found).map(shown).collect()
}

fn network(hub: &Hub, slot: &Slot) -> Value {
    let node = &slot.node;
    let mine = node.role();
    let directory = node.directory();
    let rules = rules(hub, &node.rules(), &directory);
    let computers: Vec<Value> = directory
        .into_iter()
        .map(|p| {
            let agents: Vec<Value> = p.agents.iter().map(|a| agent(hub, p.me, a)).collect();
            let may = |rule: fn(Role, Role) -> bool| !p.me && mine.is_some_and(|me| rule(me, p.role));
            json!({
                "name": p.name, "role": p.role, "me": p.me, "online": p.online, "agents": agents,
                "own": !p.me && crate::remote::own_computers::is_own(hub, &p.id.to_string()),
                "canRemove": may(Role::removes), "canPromote": may(Role::promotes),
            })
        })
        .collect();
    json!({
        "id": slot.id, "key": node.network_id(), "name": slot.name, "computer": node.name(), "role": mine,
        "canInvite": mine.is_some_and(Role::invites), "canRecover": mine.is_some_and(|r| r != Role::Owner),
        "connector": slot.connector,
        "computers": computers, "rules": rules, "defaultAccess": node.default_access(),
    })
}

/// `networkView`: `status`, asking the others in the background when what they offer is stale;
/// the `network` event brings what they answer. Before the first bot listing it asks without
/// counting as asked, so that listing still waits for the answers (`Network::directory`).
pub fn view(hub: &Arc<Hub>) -> Value {
    refresh_live(hub);
    let never = hub.network.asked.locked().is_none();
    if never || hub.network.due().is_some() {
        for slot in hub.network.slots() {
            tokio::spawn(async move { slot.node.peers().await });
        }
    }
    status(hub)
}

/// A new network's node in a folder of its own, taken in once `make` (create or join) worked;
/// gone again, folder and all, when it didn't.
async fn add<T>(
    hub: &Arc<Hub>,
    name: &str,
    connector: Option<&str>,
    first: impl AsyncFnOnce(&Node) -> Result<T>,
) -> Result<(Slot, T)> {
    let connector: Connector = connector.map_or(Ok(Connector::Public), str::parse)?;
    let _one = hub.network.changing.lock().await;
    let mut all = saved::load(&hub.store);
    let id = saved::new_id(&all);
    let saved = Saved::new(id.clone(), saved::free_name(&all, name)?, connector);
    let (node, inbox) = start_node(hub, &saved).await?;
    let made = match first(&node).await {
        Ok(it) => it,
        Err(error) => {
            node.shutdown().await;
            let _ = std::fs::remove_dir_all(saved::dir(&id));
            return Err(error);
        }
    };
    all.push(saved.clone());
    saved::save(&hub.store, &all)?;
    let slot = take_in(hub, &saved, node, inbox);
    emit(hub);
    Ok((slot, made))
}

/// `networkCreate`: a new network (`network`, its name) with this computer as its owner, under
/// `name`. Returns its id and name, and the recovery code: the apps show it once, and it is kept
/// nowhere.
pub async fn create(
    hub: &Arc<Hub>,
    network: Option<&str>,
    name: Option<&str>,
    connector: Option<&str>,
) -> Result<Value> {
    let name = name.map_or_else(default_name, str::to_owned);
    let network = network.unwrap_or(saved::DEFAULT_NAME);
    let (slot, code) = add(hub, network, connector, async |node: &Node| node.create(&name)).await?;
    Ok(json!({"network": slot.id, "name": slot.name, "computer": slot.node.name(), "recoveryCode": code}))
}

/// `networkJoin`: joins a network with an invite from its owner or an admin, under the name the
/// invite gives it unless `network` says otherwise.
pub async fn join(
    hub: &Arc<Hub>,
    invite: &str,
    network: Option<&str>,
    name: Option<&str>,
    connector: Option<&str>,
) -> Result<Value> {
    let ticket = codync_network::read_invite(invite)?;
    if let Some(slot) = hub.network.slots().iter().find(|s| s.node.network_id().as_ref() == Some(&ticket.network)) {
        bail!("this computer is already in that network ({})", slot.name);
    }
    let network = network.or(ticket.name.as_deref()).unwrap_or(saved::DEFAULT_NAME);
    let name = name.map_or_else(default_name, str::to_owned);
    add(hub, network, connector, async |node: &Node| node.join(invite, &name).await).await?;
    Ok(status(hub))
}

/// `networkLeave`: stops this computer's node for a network and forgets it here. The others keep
/// listing this computer until the owner or an admin removes it.
pub async fn leave(hub: &Arc<Hub>, network: Option<&str>) -> Result<Value> {
    let _one = hub.network.changing.lock().await;
    let slot = hub.network.slot(network)?;
    hub.network.slots.locked().retain(|s| s.id != slot.id);
    slot.node.shutdown().await;
    let mut all = saved::load(&hub.store);
    all.retain(|s| s.id != slot.id);
    saved::save(&hub.store, &all)?;
    super::offers::drop_network(hub, &slot.id)?;
    crate::access::drop_network(&hub.store, &slot.id)?;
    crate::remote_work::prune(hub, &slot.id, None);
    crate::chat::group::across::prune(hub);
    tokio::task::spawn_blocking(move || std::fs::remove_dir_all(saved::dir(&slot.id)))
        .await?
        .context("couldn't delete the network's folder")?;
    crate::remote::own_computers::changed(hub);
    emit(hub);
    Ok(status(hub))
}

fn joined(hub: &Hub, network: Option<&str>) -> Result<Slot> {
    let slot = hub.network.slot(network)?;
    if slot.node.name().is_none() {
        bail!("this computer isn't in {} yet", slot.name);
    }
    Ok(slot)
}

/// Whether this computer is in the network with id `key`.
pub fn is_in(hub: &Hub, key: &str) -> bool {
    hub.network.slots().iter().any(|s| s.node.network_id().as_deref() == Some(key))
}

/// Whether the computer with key `id` is in this one's network `network` (its id here). While that network still starts,
/// or can't, whoever was in it counts as in it.
pub fn has(hub: &Hub, network: &str, id: &str) -> bool {
    match hub.network.slots().iter().find(|slot| slot.id == network) {
        Some(slot) => slot.node.directory().iter().any(|peer| !peer.me && peer.id.to_string() == id),
        None => saved::load(&hub.store).iter().any(|saved| saved.id == network),
    }
}

/// A one-time invite into a network for a cloud computer (`remote::network_invites`).
pub struct CloudInvite {
    pub invite: String,
    /// The network's connector, as *Add to the network* gives a computer managed over SSH.
    pub connector: String,
    /// The network's id.
    pub network: String,
}

/// `provider`: the name of who runs that computer, when the app knows it.
pub fn invite_for_cloud(hub: &Hub, network: Option<&str>, provider: Option<String>) -> Result<CloudInvite> {
    let slot = joined(hub, network)?;
    let id = slot.node.network_id().context("this computer isn't in that network yet")?;
    Ok(CloudInvite { invite: slot.node.invite_cloud(provider)?, connector: slot.connector.to_string(), network: id })
}

/// `networkInvite`: a one-time invite and when it stops working (Unix ms).
pub fn invite(hub: &Hub, network: Option<&str>) -> Result<Value> {
    let invite = joined(hub, network)?.node.invite()?;
    let lasts = i64::try_from(codync_network::INVITE_FOR.as_millis()).expect("an invite lasts an hour");
    let until = crate::store::now_ms().saturating_add(lasts);
    Ok(json!({"invite": invite, "expiresAt": until}))
}

/// `networkPeers`: asks every computer now, in one network or all of them.
pub async fn peers(hub: &Arc<Hub>, network: Option<&str>) -> Result<Value> {
    let slots = match network {
        Some(_) => vec![joined(hub, network)?],
        None => hub.network.slots(),
    };
    futures::future::try_join_all(slots.iter().map(|s| s.node.peers())).await?;
    *hub.network.asked.locked() = Some(Instant::now());
    Ok(status(hub))
}

pub fn remove(hub: &Hub, network: Option<&str>, computer: &str, cascade: bool) -> Result<Value> {
    joined(hub, network)?.node.remove(computer, cascade)?;
    Ok(json!({}))
}

pub fn promote(hub: &Hub, network: Option<&str>, computer: &str) -> Result<Value> {
    joined(hub, network)?.node.promote(computer)?;
    Ok(json!({}))
}

pub fn recover(hub: &Hub, network: Option<&str>, code: &str) -> Result<Value> {
    joined(hub, network)?.node.recover(code)?;
    Ok(json!({}))
}

/// `setNetworkRules`: who on one network's other computers may write to this computer's bots, in order (the first
/// match decides), replacing only that network's rows of the access rules (`setAccessRules` takes the whole table);
/// `default`: what a computer no rule matches gets there ([`super::DEFAULT_ACCESS`] until the user sets it). Either may
/// be left out, and stays.
pub async fn set_rules(hub: &Hub, network: Option<&str>, rules: &Value, default: &Value) -> Result<Value> {
    use crate::access::{Level, api::to_mailbox};
    let default: Option<Access> =
        serde_json::from_value(default.clone()).context("defaultAccess is deny, ask, auto or allow")?;
    let mut rules: Option<Vec<Rule>> =
        serde_json::from_value(rules.clone()).context("rules are {fromComputer, fromAgent, toAgent, access}")?;
    anyhow::ensure!(rules.is_some() || default.is_some(), "rules or defaultAccess is required");
    for r in rules.iter_mut().flatten() {
        r.access = to_mailbox(hub, &r.to_agent, Level::of(r.access)).access();
    }
    // The saved list has one writer at a time: a create or join holds it while its node starts.
    let _one = hub.network.changing.lock().await;
    let slot = joined(hub, network)?;
    if let Some(rules) = &rules {
        crate::access::set_network(&hub.store, &slot.id, rules)?;
    }
    if let Some(access) = default {
        saved::update(&hub.store, &slot.id, |saved| saved.default_access = Some(access))?;
        slot.node.set_default_access(access);
    }
    crate::access::api::applied(hub);
    Ok(status(hub))
}
