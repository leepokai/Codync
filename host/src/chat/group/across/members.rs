//! The bots of other computers in a group of this one: which they are ([`settle`]), whether their computer let them in
//! ([`invited`]), and what goes there when one is taken out ([`changed`], [`disbanded`]). Every call goes to the key the
//! member was added with, and only while that computer is one of the user's own.

use super::{Caller, NOT_OWN, Op, ask, is_gone};
use crate::LockExt;
use crate::analytics::{self, GroupMember};
use crate::hub::Hub;
use crate::network::Recipient;
use crate::network::calls;
use crate::remote::own_computers;
use crate::remote_work::requests::visible;
use crate::store::{BotConfig, EntryKind, Face, Invited, Lane, PeerRule, RemoteMember, Store};
use anyhow::{Result, anyhow, ensure};
use codync_network::{AgentKind, CallError};
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The most bots of other computers in a group.
const MAX: usize = 20;
/// How often a member's computer is asked whether the user let it in: at first they are likely on their way there.
const SOON: Duration = Duration::from_secs(5);
const LATER: Duration = Duration::from_mins(1);
const SOON_FOR: Duration = Duration::from_mins(10);

/// Makes what a client sent as `cfg`'s remote members ready to save over `before`: one that was there stays as it was,
/// and a new one is looked up by its address, with its network or without.
pub fn settle(hub: &Hub, cfg: &mut BotConfig, before: &[RemoteMember]) -> Result<()> {
    let known = |id: &str| before.iter().find(|member| member.id == id).cloned();
    let mut settled: Vec<RemoteMember> = Vec::new();
    for sent in std::mem::take(&mut cfg.remote_members) {
        let member = match known(&sent.id) {
            Some(member) => member,
            None => found(hub, &sent.id).map(|new| known(&new.id).unwrap_or(new))?,
        };
        if settled.iter().all(|other| other.id != member.id) {
            settled.push(member);
        }
    }
    ensure!(settled.len() <= MAX, "A group holds at most {MAX} bots of other computers.");
    cfg.remote_members = settled;
    Ok(())
}

/// Makes or changes a group as a client asked, with `save`. Refused for a bot [`Unheard`] of here, asks the other
/// computers what they offer and tries once more: a computer tells of a bot it just made only when it is asked, while
/// an app that reaches that computer too knows the bot already. `save` changes nothing until [`settle`] took them all.
pub async fn asking_others(
    hub: &Arc<Hub>,
    save: impl Fn(&Arc<Hub>) -> Result<Value> + Send + Sync + 'static,
) -> Result<Value> {
    let save = Arc::new(save);
    let attempt = || {
        let (hub, save) = (hub.clone(), save.clone());
        tokio::task::spawn_blocking(move || save(&hub))
    };
    let unheard = |saved: &Result<Value>| saved.as_ref().is_err_and(anyhow::Error::is::<Unheard>);
    let mut saved = attempt().await?;
    if unheard(&saved) {
        hub.network.ask_others().await;
        saved = attempt().await?;
        if unheard(&saved) {
            analytics::group_remote_member(hub, GroupMember::Unknown);
        }
    }
    saved
}

/// The bots of the user's other computers that a group of this one can take in, by the address each joins with, for the
/// apps' group editor. One whose computer is away can be added all the same: it is asked once it is back.
pub async fn candidates(hub: &Hub) -> Value {
    let computers = hub.network.directory().await.into_iter();
    crate::network::offers::count_unknown(hub, computers.as_slice());
    let bots = computers.filter(|peer| own_computers::is_own(hub, &peer.id.to_string())).flat_map(|peer| {
        let bots = peer.agents.into_iter().filter(|agent| agent.kind == AgentKind::Codync);
        bots.map(move |bot| {
            let id = format!("{}@{}", bot.id, peer.name);
            let Face { avatar_color, avatar_shape } = Face::of(&id);
            json!({"id": id, "name": shown(&bot.name), "about": shown(&bot.about), "avatarColor": avatar_color,
                "avatarShape": avatar_shape, "computer": peer.name, "online": peer.online,
                "cloud": peer.cloud.is_some()})
        })
    });
    json!({"bots": bots.collect::<Vec<_>>()})
}

/// Why [`found`] has no bot by this address: its computer, known here, told of none when it was last asked. Every other
/// reason stays one whatever the computers answer now.
#[derive(Debug)]
struct Unheard(String);

impl std::fmt::Display for Unheard {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} is no Codync bot", self.0)
    }
}

impl std::error::Error for Unheard {}

/// The bot of another computer with this `address`.
fn found(hub: &Hub, address: &str) -> Result<RemoteMember> {
    let Recipient::There(target) = hub.network.recipient(address)? else {
        return Err(anyhow!("no bot of another computer goes by {address}"));
    };
    let slot = hub.network.slot(Some(&target.network))?;
    let peer = calls::peer_named(&slot, &target.address.computer);
    let peer = peer.ok_or_else(|| anyhow!("no computer called {} here", target.address.computer))?;
    let bot = peer.agents.iter().find(|agent| agent.id == target.address.agent && agent.kind == AgentKind::Codync);
    let bot = bot.ok_or_else(|| Unheard(address.to_owned()))?;
    ensure!(own_computers::is_own(hub, &peer.id.to_string()), NOT_OWN);
    // As `candidates` writes it, however the client did.
    let id = hub.network.address_text(&target);
    Ok(RemoteMember {
        face: Face::of(&id),
        id,
        network: target.network,
        key: peer.id.to_string(),
        computer: peer.name.clone(),
        bot: bot.id.clone(),
        name: shown(&bot.name),
        about: shown(&bot.about),
        state: Invited::Asking,
    })
}

/// Another computer's words about its bot, as this one shows them.
fn shown(words: &str) -> String {
    const MAX_CHARS: usize = 300;
    visible(words).split_whitespace().collect::<Vec<_>>().join(" ").chars().take(MAX_CHARS).collect()
}

/// Whether `member`'s computer is `caller`'s.
pub(super) fn is_of(member: &RemoteMember, caller: &Caller) -> bool {
    member.key == caller.key && member.network == caller.network
}

/// The members of `group` that are `caller`'s bots.
pub(super) fn of<'a>(group: &'a BotConfig, caller: &'a Caller) -> impl Iterator<Item = &'a RemoteMember> {
    group.remote_members.iter().filter(move |member| is_of(member, caller))
}

/// Who a remote member is to this computer's access rules, for what the words it says hold here.
pub fn rule(member: &RemoteMember) -> PeerRule {
    PeerRule::Computer {
        network: member.network.clone(),
        computer: member.computer.clone(),
        agent: member.id.split_once('@').map_or(member.id.as_str(), |(agent, _)| agent).to_owned(),
        cloud: None,
    }
}

/// The name of the remote member `id`, in whichever group it is.
pub fn name_of(store: &Store, id: &str) -> Option<String> {
    let rows = store.bots().ok()?;
    let member = rows.into_iter().flat_map(|row| row.config.remote_members).find(|member| member.id == id)?;
    Some(member.name)
}

/// The group `cfg` was saved: whoever left it, or is new, is told where its computer is.
pub fn changed(hub: &Arc<Hub>, before: &[RemoteMember], cfg: &BotConfig) {
    let is_in = |all: &[RemoteMember], member: &RemoteMember| all.iter().any(|other| other.id == member.id);
    for gone in before.iter().filter(|member| !is_in(&cfg.remote_members, member)) {
        crate::chat::rounds::let_side_go(hub, &cfg.id, &gone.id);
        tell_left(hub, &cfg.id, gone);
        analytics::group_remote_member(hub, GroupMember::Removed);
    }
    for new in cfg.remote_members.iter().filter(|member| !is_in(before, member)) {
        analytics::group_remote_member(hub, GroupMember::Added);
        follow(hub, &cfg.id, &new.id);
    }
}

/// The group's row goes by another name now: the members' computers show it.
pub fn renamed(hub: &Arc<Hub>, cfg: &BotConfig) {
    for member in cfg.others() {
        let (hub, group, id) = (hub.clone(), cfg.id.clone(), member.id.clone());
        tokio::spawn(async move { invited(&hub, &group, &id).await });
    }
}

/// The group `cfg` is gone.
pub fn disbanded(hub: &Hub, cfg: &BotConfig) {
    for member in &cfg.remote_members {
        tell_left(hub, &cfg.id, member);
    }
}

/// Tells `member`'s computer that it is out. One that is away learns it when it next asks for the group.
fn tell_left(hub: &Hub, group: &str, member: &RemoteMember) {
    let Some(hub) = hub.me() else { return };
    let (group, member) = (group.to_owned(), member.clone());
    tokio::spawn(async move {
        if let Err(error) = call(&hub, &member, Op::Left, about(&group, &member)).await {
            tracing::info!(error = format!("{error:#}"), "couldn't tell a computer that its bot left a group");
        }
    });
}

/// `{group, bot}`, which every call names.
fn about(group: &str, member: &RemoteMember) -> Value {
    json!({"group": group, "bot": member.bot})
}

/// Every bot and group that is still there.
fn all(store: &Store) -> impl Iterator<Item = BotConfig> {
    store.bots().unwrap_or_default().into_iter().filter(|row| !row.deleted).map(|row| row.config)
}

/// Those a host that starts finds not let in yet are asked after again.
pub fn restore(hub: &Arc<Hub>) {
    for group in all(&hub.store) {
        for member in group.remote_members.iter().filter(|member| member.state != Invited::Allowed) {
            follow(hub, &group.id, &member.id);
        }
    }
}

/// Asks after `member` of `group` until its computer let it in or not.
fn follow(hub: &Arc<Hub>, group: &str, member: &str) {
    let (hub, group, member) = (hub.clone(), group.to_owned(), member.to_owned());
    tokio::spawn(async move {
        let since = Instant::now();
        while invited(&hub, &group, &member).await {
            tokio::time::sleep(if since.elapsed() < SOON_FOR { SOON } else { LATER }).await;
        }
    });
}

/// What its computer says of a member.
#[derive(Deserialize)]
struct Answer {
    state: Standing,
    /// Its id there, which names it whatever it is called later.
    bot: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    about: String,
    #[serde(flatten)]
    face: Face,
}

#[derive(Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
enum Standing {
    Allowed,
    Pending,
    Declined,
    Out,
    /// The cloud is switched off there: the bot stays as it is, and hears nothing meanwhile.
    Off,
}

/// Asks its computer how `member` stands with `group`, for the first time with the question to let it in, and takes it
/// out where it may not take part. Whether that is still open.
pub async fn invited(hub: &Arc<Hub>, group: &str, member: &str) -> bool {
    let Some((cfg, member)) = member_of(&hub.store, group, member) else { return false };
    if own_computers::is_switched_off(hub, &member.key) {
        // With the cloud only switched off here its computer is still the user's: it hears nothing meanwhile and
        // stays. One that left the account goes by [`prune`].
        return member.state != Invited::Allowed;
    }
    let mut args = about(group, &member);
    (args["name"], args["ask"]) = (cfg.name.into(), (member.state == Invited::Asking).into());
    let answer = match call(hub, &member, Op::Join, args).await {
        Ok(answer) => Answer::deserialize(&answer).map_err(|error| error.to_string()),
        Err(CallError::Away(_) | CallError::Lost(_)) => return member.state != Invited::Allowed,
        Err(error) => Err(error.to_string()),
    };
    let computer = &member.computer;
    match answer {
        Ok(answer) if answer.state == Standing::Off => member.state != Invited::Allowed,
        Ok(answer) if matches!(answer.state, Standing::Allowed | Standing::Pending) => {
            let allowed = answer.state == Standing::Allowed;
            let known = RemoteMember {
                state: if allowed { Invited::Allowed } else { Invited::Pending },
                bot: answer.bot,
                name: Some(shown(&answer.name)).filter(|name| !name.is_empty()).unwrap_or(member.name.clone()),
                about: shown(&answer.about),
                face: answer.face.or(member.face.clone()),
                ..member.clone()
            };
            if put(hub, group, &member, Some(known)) && allowed && member.state != Invited::Allowed {
                analytics::group_remote_member(hub, GroupMember::Allowed);
                say(hub, group, &format!("{} on {computer} takes part now.", member.name));
            }
            !allowed
        }
        Ok(_) => {
            let why = format!("{} isn't allowed into this group on {computer}, so it was taken out.", member.name);
            take_out(hub, group, &member, GroupMember::Declined, &why);
            false
        }
        Err(why) => {
            let why = format!("{} on {computer} couldn't join: {why}", member.name);
            take_out(hub, group, &member, GroupMember::Failed, &why);
            false
        }
    }
}

/// `member` of `group` as it is now.
fn member_of(store: &Store, group: &str, member: &str) -> Option<(BotConfig, RemoteMember)> {
    let cfg = crate::chat::group::chats::group(store, group)?;
    let member = cfg.remote_members.iter().find(|one| one.id == member)?.clone();
    Some((cfg, member))
}

/// `member` of `group` is `now` this, or out of it, unless that changed meanwhile: by the user, or by another answer
/// about it. Whether this changed it, so the group is told once.
fn put(hub: &Hub, group: &str, member: &RemoteMember, now: Option<RemoteMember>) -> bool {
    let saved = {
        let _g = hub.emit_lock.locked();
        let Some((mut cfg, before)) = member_of(&hub.store, group, &member.id) else { return false };
        if before != *member || now.as_ref() == Some(member) {
            return false;
        }
        match now {
            Some(now) => {
                cfg.remote_members.iter_mut().filter(|one| one.id == now.id).for_each(|one| *one = now.clone());
            }
            None => cfg.remote_members.retain(|one| one.id != member.id),
        }
        hub.store.save_bot(&cfg)
    };
    if let Err(error) = saved {
        crate::analytics::errors::host_error!(hub, "couldn't save a group's member", error: &error, group);
        return false;
    }
    hub.emit_bot(group);
    true
}

/// Takes `member` out of `group`, which is told `why`, unless that changed meanwhile ([`put`]).
fn take_out(hub: &Hub, group: &str, member: &RemoteMember, what: GroupMember, why: &str) {
    if put(hub, group, member, None) {
        analytics::group_remote_member(hub, what);
        say(hub, group, why);
    }
}

/// A line of `group`'s, which the apps show in their language.
pub fn say(hub: &Hub, group: &str, text: &str) {
    let data = json!({"text": text, "style": crate::agent::bot::NoticeStyle::Info});
    hub.add_entry(&Lane::main(group), EntryKind::Notice, hub.store.max_turn(group), &data);
}

/// The members whose computer left the account or its network leave their groups.
pub fn prune(hub: &Hub) {
    for group in all(&hub.store) {
        for gone in group.remote_members.iter().filter(|m| is_gone(hub, &m.network, &m.key)) {
            crate::chat::rounds::let_side_go(hub, &group.id, &gone.id);
            let why = format!("{} was taken out: {} left your account or the network.", gone.name, gone.computer);
            take_out(hub, &group.id, gone, GroupMember::Removed, &why);
        }
    }
}

/// Asks `member`'s computer `op`.
pub async fn call(hub: &Hub, member: &RemoteMember, op: Op, args: Value) -> Result<Value, CallError> {
    ask(hub, member, op, args).await
}
