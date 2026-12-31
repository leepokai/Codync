//! Letting a bot into another computer's group: its owner asks, the user allows it once on a card in that bot's chat,
//! and the group gets a row here with that bot. The card says what comes with it. At which level the bot works there is
//! no setting of its own: it is what this computer's access rules give the owner's computer, read at each turn.

use super::{About, Caller, done, is_gone, named, read, remove, row_of, row_with, rows, rule, same_group, side_id};
use crate::LockExt;
use crate::access::Level;
use crate::actions::{self, Gate, Kind};
use crate::chat::team::conversation;
use crate::hub::Hub;
use crate::network;
use crate::remote::own_computers;
use crate::remote_work::requests::visible;
use crate::store::{ActionRow, ActionState, BotConfig, BotKind, GroupOwner};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// How long a card waits for the user.
const WAITS: Duration = Duration::from_hours(24);
/// Cards waiting at once, from every computer.
const MAX_WAITING: usize = 20;
/// The longest a group's name reads here, in characters.
const MAX_NAME: usize = 80;

/// One change at a time to who is in which group: two quick ones never both miss each other.
static CHANGING: Mutex<()> = Mutex::new(());

#[derive(Deserialize)]
struct Wanted {
    #[serde(flatten)]
    about: About,
    name: String,
    /// The user just added the bot there: a card goes up here unless one waits. Else this only says how it stands.
    #[serde(default)]
    ask: bool,
}

/// How a bot stands with a group.
#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
enum Standing {
    Allowed,
    /// Its card waits.
    Pending,
    /// The user declined, or didn't answer within a day.
    Declined,
    /// Never asked, or taken out here since.
    Out,
    /// Nobody can say for now: the cloud is switched off here, so no computer counts as the user's own meanwhile.
    Off,
}

/// What an allowed card does ([`join`]), and what tells it from another's.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Card {
    owner: GroupOwner,
    /// The group's name.
    name: String,
    /// The bot here, by its id.
    member: String,
}

impl Card {
    fn is_for(&self, owner: &GroupOwner, bot: &str) -> bool {
        same_group(&self.owner, owner) && self.member == bot
    }
}

/// How the bot stands with the caller's group, and its id here, which names it whatever it is called later. Asks the
/// user here where the caller just added it.
pub fn asked(hub: &Arc<Hub>, caller: &Caller, args: &Value) -> Result<Value> {
    let wanted: Wanted = read(args)?;
    let bot = named(hub, &wanted.about.bot)?;
    let name = shown(&wanted.name);
    ensure!(!name.is_empty() && !wanted.about.group.is_empty(), "a group has a name and an id");
    let _one = CHANGING.locked();
    let owner = caller.owner(&wanted.about.group);
    let mut standing = standing(hub, &owner, &bot.id)?;
    match standing {
        Standing::Allowed => renamed(hub, &owner, &name)?,
        Standing::Declined | Standing::Out if wanted.ask => {
            put_up(hub, &bot, &Card { owner, name, member: bot.id.clone() })?;
            standing = Standing::Pending;
        }
        _ => {}
    }
    Ok(told(standing, &bot))
}

/// The answer to [`asked`] while the cloud is switched off here, which says nothing of the bot.
pub fn off(args: &Value) -> Result<Value> {
    let about: About = read(args)?;
    Ok(json!({"state": Standing::Off, "bot": about.bot}))
}

/// The answer to [`asked`]: how `bot` stands, and what it is called now.
fn told(standing: Standing, bot: &BotConfig) -> Value {
    json!({"state": standing, "bot": bot.id, "name": bot.name, "about": bot.description,
        "avatarColor": bot.avatar_color, "avatarShape": bot.avatar_shape})
}

/// `name` as it reads here: its owner chose it.
fn shown(name: &str) -> String {
    visible(name).split_whitespace().collect::<Vec<_>>().join(" ").chars().take(MAX_NAME).collect()
}

fn standing(hub: &Hub, owner: &GroupOwner, bot: &str) -> Result<Standing> {
    if row_with(&hub.store, owner, bot)?.is_some() {
        return Ok(Standing::Allowed);
    }
    let up = |state| Ok::<_, anyhow::Error>(cards(hub, state)?.iter().any(|(_, card)| card.is_for(owner, bot)));
    Ok(if up(ActionState::Pending)? || up(ActionState::Approved)? || up(ActionState::Executing)? {
        Standing::Pending
    } else if up(ActionState::Denied)? || up(ActionState::Expired)? {
        Standing::Declined
    } else {
        Standing::Out
    })
}

/// The cards of this kind in `state`.
fn cards(hub: &Hub, state: ActionState) -> Result<Vec<(ActionRow, Card)>> {
    let of = |row: ActionRow| {
        let card = Card::deserialize(&row.payload).ok()?;
        Some((row, card))
    };
    let rows = hub.store.actions_in(state)?.into_iter().filter(|row| row.kind == Kind::GroupJoin.as_str());
    Ok(rows.filter_map(of).collect())
}

/// Puts the card up in `bot`'s chat.
fn put_up(hub: &Arc<Hub>, bot: &BotConfig, card: &Card) -> Result<()> {
    let Card { owner, name, .. } = card;
    level(hub, owner, bot)?;
    if cards(hub, ActionState::Pending)?.len() >= MAX_WAITING {
        bail!("{MAX_WAITING} requests are waiting on that computer already. Allow or decline some there first.");
    }
    let computer = &owner.computer;
    let cloud = network::cloud::of(hub, &owner.network, &owner.key);
    let says = [
        cloud.map(|cloud| network::cloud::warning(&cloud, computer)),
        Some(format!("{} gets the group's messages and answers them, working on this computer.", bot.name)),
        Some(format!("Its answers go to {computer}, which keeps the group. Its own chat stays here.")),
        Some(format!("What it may do for them is up to this computer's access rules for {computer}.")),
    ];
    let ask = actions::Ask {
        kind: Kind::GroupJoin,
        payload: serde_json::to_value(card)?,
        title: format!("Let {} take part in the group {name} on {computer}?", bot.name),
        detail: says.into_iter().flatten().collect::<Vec<_>>().join("\n"),
        gate: Gate::Always,
        deadline: tokio::time::Instant::now() + WAITS,
    };
    let posted = actions::post(hub, &bot.id, None, ask)?;
    let (hub, bot) = (hub.clone(), bot.id.clone());
    tokio::spawn(async move {
        if let Err(error) = actions::shown(&hub, &bot, posted).await {
            tracing::info!(error = format!("{error:#}"), "a group's request ended without its bot");
        }
    });
    Ok(())
}

/// The user allowed a card (`actions::exec`): its bot is in the group.
pub fn join(hub: &Hub, payload: &Value) -> Result<Value> {
    let Card { owner, name, member } = Card::deserialize(payload)?;
    let _one = CHANGING.locked();
    let there = hub.store.bot(&member)?.is_some_and(|row| !row.deleted);
    ensure!(there, "The bot was deleted before this was allowed.");
    let its_own = own_computers::is_own(hub, &owner.key) && network::has(hub, &owner.network, &owner.key);
    ensure!(its_own, "{} left your account or the network before this was allowed.", owner.computer);
    let mut row = match row_of(&hub.store, &owner)? {
        Some(row) => row,
        None => new_row(hub, owner, &name)?,
    };
    if !row.members.contains(&member) {
        row.members.push(member);
        save(hub, &row)?;
        if let Some(hub) = hub.me() {
            super::reading::start(&hub, &row.id);
        }
    }
    Ok(json!({"joined": true}))
}

fn new_row(hub: &Hub, owner: GroupOwner, name: &str) -> Result<BotConfig> {
    let mut row: BotConfig =
        serde_json::from_value(json!({"id": uuid::Uuid::new_v4().to_string(), "name": name, "kind": BotKind::Group}))?;
    row.owned_by = Some(owner);
    row.created_at = crate::store::now_ms();
    row.position = hub.new_bot_position()?;
    Ok(row)
}

fn save(hub: &Hub, row: &BotConfig) -> Result<()> {
    {
        let _g = hub.emit_lock.locked();
        hub.store.save_bot(row)?;
    }
    hub.emit_bot(&row.id);
    Ok(())
}

/// The group's row goes by what the group and its computer are called now.
fn renamed(hub: &Hub, owner: &GroupOwner, name: &str) -> Result<()> {
    let mut row = row_of(&hub.store, owner)?.context("that group is gone")?;
    if row.name != name || row.owned_by.as_ref() != Some(owner) {
        name.clone_into(&mut row.name);
        row.owned_by = Some(owner.clone());
        save(hub, &row)?;
    }
    Ok(())
}

/// The bot was taken out of the caller's group there, or the group is gone: its card goes, or its place here, with what
/// runs for it.
pub fn left(hub: &Hub, caller: &Caller, args: &Value) -> Result<Value> {
    let about: About = read(args)?;
    let _one = CHANGING.locked();
    let bot = named(hub, &about.bot)?;
    let owner = caller.owner(&about.group);
    for (row, card) in cards(hub, ActionState::Pending)? {
        if card.is_for(&owner, &bot.id) {
            actions::withdraw(hub, &row, "it was taken out of the group");
        }
    }
    let Ok(Some(mut row)) = row_with(&hub.store, &owner, &bot.id) else { return Ok(done()) };
    row.members.retain(|member| *member != bot.id);
    if row.members.is_empty() {
        remove(hub, &row.id);
        return Ok(done());
    }
    save(hub, &row)?;
    let pages = conversation::with_peer(&hub.store, &side_id(&row.id));
    for page in pages.iter().filter(|page| page.members.contains(&bot.id)) {
        remove(hub, &page.id);
        super::files::forget(&bot, &row.id);
    }
    Ok(done())
}

/// The groups of computers that left the account or their network ([`is_gone`]) go, with what runs for them, and the
/// cards that ask for one. Back again, it has to ask again.
pub fn prune(hub: &Hub) {
    let _one = CHANGING.locked();
    if let Err(error) = drop_gone(hub) {
        tracing::warn!(error = format!("{error:#}"), "couldn't look for groups whose computer left");
    }
}

fn drop_gone(hub: &Hub) -> Result<()> {
    let gone = |owner: &GroupOwner| is_gone(hub, &owner.network, &owner.key);
    for (row, _) in cards(hub, ActionState::Pending)?.iter().filter(|(_, card)| gone(&card.owner)) {
        actions::withdraw(hub, row, "the group's computer left");
    }
    for row in rows(&hub.store)?.iter().filter(|row| row.owned_by.as_ref().is_some_and(gone)) {
        remove(hub, &row.id);
    }
    Ok(())
}

/// What the rules here let the group's computer do with `bot`, refused where they don't let it write to it, and where
/// the user keeps that bot from every other computer.
pub fn level(hub: &Hub, owner: &GroupOwner, bot: &BotConfig) -> Result<Level> {
    ensure!(bot.offered_to_network, "{} isn't offered to other computers", bot.name);
    let level = conversation::lets(hub, &rule(owner), &bot.id);
    ensure!(level.sends(), "this computer's access rules don't let {} write to {}", owner.computer, bot.name);
    Ok(level)
}
