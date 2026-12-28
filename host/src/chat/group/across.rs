//! A group with bots of several of the user's computers (docs/plans/remote-computers-and-groups/groups.md). The computer
//! it was made on owns it: it has the transcript and says whose turn it is. Here is the side of a computer whose bots
//! take part: which it let in ([`joining`]), and the turns the owner gives them ([`turns`]).
//!
//! A group's row here (`BotConfig::owned_by`) names the owner and the bots it was let have, and is itself that
//! permission. Every call is checked against it, and that it comes from one of the user's own computers, by the key the
//! connection proved and never by a name.

mod joining;
mod prompt;
#[cfg(test)]
mod tests;
mod turns;

use crate::hub::Hub;
use crate::network::Slot;
use crate::network::calls::Incoming;
use crate::remote::own_computers;
use crate::remote_work::requests::visible;
use crate::store::{BotConfig, GroupOwner, PeerRule, Store};
use anyhow::{Context, Result, anyhow, ensure};
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;

pub use joining::join;
pub use turns::{Served, Turns};

/// What the owner of a group asks a computer whose bot takes part.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    /// Whether that bot may take part, asking the user here when they weren't asked yet.
    Join,
    /// A turn for it.
    Turn,
    /// How far that turn is, once there is news of it.
    Wait,
    /// The user stopped the group.
    Stop,
    /// The bot was taken out, or the group is gone.
    Left,
}

impl Op {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Join => "group_join",
            Self::Turn => "group_turn",
            Self::Wait => "group_wait",
            Self::Stop => "group_stop",
            Self::Left => "group_left",
        }
    }
}

/// The computer that calls: its key, and what its network calls it now.
struct Caller {
    network: String,
    key: String,
    computer: String,
}

impl Caller {
    /// It as the owner of its group `group`.
    fn owner(&self, group: &str) -> GroupOwner {
        GroupOwner {
            network: self.network.clone(),
            key: self.key.clone(),
            computer: self.computer.clone(),
            group: group.to_owned(),
        }
    }
}

/// The group and the bot here a call is about.
#[derive(Deserialize)]
struct About {
    group: String,
    /// The bot's address name, or its id here, which a `Join` answered with.
    bot: String,
}

/// Answers one call.
pub async fn serve(hub: &Arc<Hub>, op: Op, incoming: Incoming) {
    let Incoming { network, call } = incoming;
    let caller = Caller { network, key: call.peer.to_string(), computer: visible(&call.computer) };
    let answer = answer(hub, op, &caller, &call.args).await;
    let sent = match answer {
        Ok(result) => call.done(result).await,
        Err(error) => call.fail(format!("{error:#}")).await,
    };
    if let Err(error) = sent {
        tracing::debug!(error = format!("{error:#}"), "couldn't answer a group's call");
    }
}

async fn answer(hub: &Arc<Hub>, op: Op, caller: &Caller, args: &Value) -> Result<Value> {
    ensure!(
        own_computers::is_own(hub, &caller.key),
        "only computers in the same Codync account can share a group: sign in to the same account on both"
    );
    match op {
        Op::Join => joining::asked(hub, caller, args),
        Op::Turn => turns::turn(hub, caller, args),
        Op::Wait => turns::wait(hub, caller, args).await,
        Op::Stop => turns::stop(hub, caller, args),
        Op::Left => joining::left(hub, caller, args),
    }
}

/// The groups other computers own that bots of this one are in.
fn rows(store: &Store) -> Result<Vec<BotConfig>> {
    let rows = store.bots()?.into_iter().filter(|row| !row.deleted && row.config.owned_by.is_some());
    Ok(rows.map(|row| row.config).collect())
}

/// Whether `a` and `b` are the same group, whatever its computer is called by now.
fn same_group(a: &GroupOwner, b: &GroupOwner) -> bool {
    a.key == b.key && a.network == b.network && a.group == b.group
}

/// The row here of `owner`'s group.
fn row_of(store: &Store, owner: &GroupOwner) -> Result<Option<BotConfig>> {
    let its = |of: &GroupOwner| same_group(of, owner);
    Ok(rows(store)?.into_iter().find(|row| row.owned_by.as_ref().is_some_and(its)))
}

/// The row here of `owner`'s group, where `bot` was let into it.
fn row_with(store: &Store, owner: &GroupOwner, bot: &str) -> Result<Option<BotConfig>> {
    Ok(row_of(store, owner)?.filter(|row| row.members.iter().any(|member| member == bot)))
}

/// The row and the bot that `about` names, where the user let that bot into `caller`'s group.
fn allowed(hub: &Hub, caller: &Caller, about: &About) -> Result<(BotConfig, BotConfig)> {
    let bot = named(hub, &about.bot)?;
    let row = row_with(&hub.store, &caller.owner(&about.group), &bot.id)?;
    let row = row.ok_or_else(|| anyhow!("{} isn't allowed into that group on this computer", bot.name))?;
    Ok((row, bot))
}

/// The bot here with the address name or id `bot`.
fn named(hub: &Hub, bot: &str) -> Result<BotConfig> {
    let id = hub.network.bot_for(bot).unwrap_or_else(|| bot.to_owned());
    let cfg = crate::chat::team::visible_bot(hub, &id).ok().filter(|cfg| !cfg.is_thread());
    cfg.ok_or_else(|| anyhow!("no bot called {} here", visible(bot)))
}

/// The id a group goes by as the other side of a page here: its row's, so no agent's address is ever taken for one.
fn side_id(row: &str) -> String {
    format!("group:{row}")
}

/// The agent name [`rule`] has a group under.
const AGENT: &str = "group:";

/// Whether `rule` is a group's of another computer.
pub fn is_group(rule: &PeerRule) -> bool {
    matches!(rule, PeerRule::Computer { agent, .. } if agent == AGENT)
}

/// Who the group of `owner` is to this computer's access rules: its computer, under a name no agent there can have, so
/// only a row for all of that computer's agents applies.
fn rule(owner: &GroupOwner) -> PeerRule {
    PeerRule::Computer {
        network: owner.network.clone(),
        computer: owner.computer.clone(),
        agent: AGENT.to_owned(),
        cloud: None,
    }
}

/// What a client's change to `before`, a row of such a group, leaves as it was: the group is its owner's.
pub fn keep(changed: &mut BotConfig, before: &BotConfig) {
    changed.kind = before.kind;
    changed.members.clone_from(&before.members);
    changed.name.clone_from(&before.name);
    changed.description.clone_from(&before.description);
    changed.owned_by.clone_from(&before.owned_by);
}

/// Refused for a group another computer owns: nothing said there is kept here.
pub fn check_here(cfg: &BotConfig) -> Result<()> {
    match &cfg.owned_by {
        Some(owner) => Err(anyhow!("a group of {} takes no message here", owner.computer)),
        None => Ok(()),
    }
}

/// Whether `group` is another computer's and has no bot of this one any more.
pub fn is_left_empty(store: &Store, group: &str) -> bool {
    let row = store.bot(group).ok().flatten().filter(|row| !row.deleted);
    row.is_some_and(|row| row.config.owned_by.is_some() && row.config.members.is_empty())
}

/// The row `row` is gone: so are the pages its bots answered it on, with what runs there.
pub fn over(hub: &Hub, row: &str) {
    for page in crate::chat::team::conversation::with_peer(&hub.store, &side_id(row)) {
        remove(hub, &page.id);
    }
}

/// Drops the groups of `network`'s computers that are no longer in it, or all of them when this computer left it
/// (`slot`: none), as the grants of those go (`remote_work::prune`).
pub fn prune(hub: &Hub, network: &str, slot: Option<&Slot>) {
    let there: Option<Vec<String>> =
        slot.map(|s| s.node.directory().iter().filter(|p| !p.me).map(|p| p.id.to_string()).collect());
    let gone =
        |owner: &GroupOwner| owner.network == network && there.as_ref().is_none_or(|keys| !keys.contains(&owner.key));
    match rows(&hub.store) {
        Ok(rows) => {
            for row in rows.iter().filter(|row| row.owned_by.as_ref().is_some_and(gone)) {
                remove(hub, &row.id);
            }
        }
        Err(error) => tracing::warn!(error = format!("{error:#}"), "couldn't look for groups whose computer left"),
    }
}

fn remove(hub: &Hub, id: &str) {
    if let Err(error) = hub.delete_bot(id) {
        crate::analytics::errors::host_error!(hub, "couldn't remove a group of another computer", error: &error);
    }
}

fn read<T: for<'a> Deserialize<'a>>(args: &Value) -> Result<T> {
    T::deserialize(args).context("this computer can't read that call: update Codync on both")
}

/// An answer with nothing to say but that it is done.
fn done() -> Value {
    json!({})
}
