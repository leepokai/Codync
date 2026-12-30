//! A group with bots of several of the user's computers (docs/plans/remote-computers-and-groups/groups.md). The computer
//! it was made on owns it: it has the transcript and says whose turn it is. Here is the side of a computer whose bots
//! take part: which it let in ([`joining`]), the turns the owner gives them ([`turns`]), what is said there, which it
//! reads from the owner ([`reading`]), and what is written there from here ([`writing`]). The owner's is in
//! [`members`], in what it tells the others ([`telling`]) and takes from them ([`posting`]), and in its rounds, which
//! give turns to bots here and elsewhere alike (`chat::rounds::away`).
//!
//! A group's row here (`BotConfig::owned_by`) names the owner and the bots it was let have, and is itself that
//! permission. Every call is checked against it, and that it comes from one of the user's own computers, by the key the
//! connection proved and never by a name.

pub mod files;
mod joining;
pub mod members;
mod posting;
mod prompt;
pub mod reading;
mod telling;
#[cfg(test)]
mod tests;
mod turns;
pub mod writing;

use crate::hub::Hub;
use crate::network::calls::{self, Ask, Incoming};
use crate::network::{self, Slot};
use crate::remote::own_computers;
use crate::remote_work::requests::visible;
use crate::store::{BotConfig, GroupOwner, PeerRule, RemoteMember, Store};
use anyhow::{Context, Result, anyhow, ensure};
use codync_network::{CallError, MAX_CHUNK, Peer};
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;

pub use joining::join;
pub use turns::{Served, Turns, ended};

/// Whether the apps offer other computers' bots for a group: not before every app shows such a group. Tests ask for it.
pub fn offered() -> bool {
    std::env::var_os("CODYNC_GROUPS_ACROSS").is_some()
}

/// What the owner of a group asks a computer whose bot takes part, and that one the owner.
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
    /// What is new there, once there is something.
    Follow,
    /// Older messages, or those with given words.
    History,
    /// The user read it.
    Seen,
    /// A message of the user's or a bot's there.
    Post,
    /// A piece of a file of its.
    File,
    /// The user stopped the group there, reacted to a message, or took a bot out of it.
    Act,
}

impl Op {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Join => "group_join",
            Self::Turn => "group_turn",
            Self::Wait => "group_wait",
            Self::Stop => "group_stop",
            Self::Left => "group_left",
            Self::Follow => "group_follow",
            Self::History => "group_history",
            Self::Seen => "group_seen",
            Self::Post => "group_post",
            Self::File => "group_file",
            Self::Act => "group_act",
        }
    }
}

/// The computer that calls: its key, and what its network calls it now.
#[derive(Clone)]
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
    let Incoming { network, mut call } = incoming;
    let caller = Caller { network, key: call.peer.to_string(), computer: visible(&call.computer) };
    let answer = answer(hub, op, &caller, &call.args).await;
    let sent = async {
        let (mut result, mut data) = match answer {
            Ok(answer) => answer,
            Err(error) => return call.fail(format!("{error:#}")).await,
        };
        // Beside the result, which holds less.
        if let Some(messages) = result.get_mut(MESSAGES).map(Value::take) {
            data = serde_json::to_vec(&messages)?;
        }
        for piece in data.chunks(MAX_CHUNK) {
            call.chunk(piece).await?;
        }
        call.done(result).await
    };
    if let Err(error) = sent.await {
        tracing::debug!(error = format!("{error:#}"), "couldn't answer a group's call");
    }
}

/// What a call comes to, and the data beside it.
async fn answer(hub: &Arc<Hub>, op: Op, caller: &Caller, args: &Value) -> Result<(Value, Vec<u8>)> {
    if op == Op::Join && own_computers::is_switched_off(hub, &caller.key) {
        return Ok((joining::off(args)?, Vec::new()));
    }
    ensure!(
        own_computers::is_own(hub, &caller.key),
        "only computers in the same Codync account can share a group: sign in to the same account on both"
    );
    let result = match op {
        Op::File => return files::piece(hub, caller, args).await,
        Op::Join => joining::asked(hub, caller, args),
        Op::Turn => turns::turn(hub, caller, args),
        Op::Wait => turns::wait(hub, caller, args).await,
        Op::Stop => turns::stop(hub, caller, args),
        Op::Left => joining::left(hub, caller, args),
        Op::Follow => telling::follow(hub, caller, args).await,
        Op::History => telling::history(hub, caller, args),
        Op::Seen => telling::seen(hub, caller, args),
        Op::Post => posting::post(hub, caller, args).await,
        Op::Act => posting::act(hub, caller, args),
    };
    Ok((result?, Vec::new()))
}

/// The part of an answer that goes as its data, and the most of it.
const MESSAGES: &str = "messages";
const MAX_MESSAGES: usize = 16 * 1024 * 1024;

/// One of the user's other computers, by what never changes and what it was called last.
#[derive(Clone, Copy)]
pub struct There<'a> {
    network: &'a str,
    key: &'a str,
    computer: &'a str,
}

impl<'a> From<&'a GroupOwner> for There<'a> {
    fn from(owner: &'a GroupOwner) -> Self {
        Self { network: &owner.network, key: &owner.key, computer: &owner.computer }
    }
}

impl<'a> From<&'a Caller> for There<'a> {
    fn from(caller: &'a Caller) -> Self {
        Self { network: &caller.network, key: &caller.key, computer: &caller.computer }
    }
}

impl<'a> From<&'a RemoteMember> for There<'a> {
    fn from(member: &'a RemoteMember) -> Self {
        Self { network: &member.network, key: &member.key, computer: &member.computer }
    }
}

const NOT_OWN: &str = "Only computers in your Codync account can share a group: sign in to the same account on both.";

/// Asks the computer `there` `op`.
async fn ask<'a>(hub: &Hub, there: impl Into<There<'a>>, op: Op, args: Value) -> Result<Value, CallError> {
    let (mut answer, data) = call(hub, there.into(), op, args).await?;
    if !data.is_empty() {
        answer[MESSAGES] = serde_json::from_slice(&data).map_err(|error| CallError::Lost(error.to_string()))?;
    }
    Ok(answer)
}

/// How long the owner has for a message with files, which it fetches before it answers.
const WITH_FILES: Duration = Duration::from_mins(20);

/// [`ask`], with the data beside the answer. The computer is found by its key, whatever it is called now, and hears
/// nothing once it isn't the user's own any more.
async fn call(hub: &Hub, there: There<'_>, op: Op, args: Value) -> Result<(Value, Vec<u8>), CallError> {
    let There { network, key, computer } = there;
    let away = || CallError::Away(computer.to_owned());
    let slot = hub.network.slot(Some(network)).map_err(|_| away())?;
    let peer = peer(&slot, key).ok_or_else(away)?;
    if !own_computers::is_own(hub, key) {
        return Err(CallError::Refused(NOT_OWN.to_owned()));
    }
    let computer = format!("{}.{}", peer.name, slot.name);
    let caller = codync_network::Caller { agent: AGENT.to_owned(), session: String::new() };
    let brings = op == Op::Post && args["files"].as_array().is_some_and(|files| !files.is_empty());
    let mut ask = Ask { max: MAX_MESSAGES, ..Ask::new(caller, calls::Op::Group(op), args) };
    if brings {
        ask.limit = WITH_FILES;
    }
    calls::ask(hub, &computer, ask).await
}

/// The other computer of `slot`'s network with `key`.
fn peer(slot: &Slot, key: &str) -> Option<Peer> {
    slot.node.directory().into_iter().find(|peer| !peer.me && peer.id.to_string() == key)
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
    // Its row shows them; they aren't kept here.
    changed.remote_members = Vec::new();
}

/// Refused for a group another computer owns: what is said there is kept there.
pub fn check_here(cfg: &BotConfig) -> Result<()> {
    match &cfg.owned_by {
        Some(owner) => Err(anyhow!("that works on {}, which has this group", owner.computer)),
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
    reading::forget(hub, row);
    for page in crate::chat::team::conversation::with_peer(&hub.store, &side_id(row)) {
        for bot in page.members.iter().filter_map(|bot| hub.store.bot(bot).ok().flatten()) {
            files::forget(&bot.config, row);
        }
        remove(hub, &page.id);
    }
}

/// A computer left the account or a network, or this one did: the groups it owned go here, and its bots leave the groups
/// of this one.
pub fn prune(hub: &Hub) {
    joining::prune(hub);
    members::prune(hub);
}

/// Whether the computer with `key` left this one's account or `network`. The account's list, not `is_own`: with the
/// cloud only switched off, the computers are still the user's.
fn is_gone(hub: &Hub, network: &str, key: &str) -> bool {
    !own_computers::is_listed(hub, key) || !network::has(hub, network, key)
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
