//! A side question's approval cards: the side agent works in the bot's own permission mode, so what that mode asks
//! about becomes an ordinary approval card in the chat (`side: true`), which only the user answers. Codync never
//! picks an option for it: a card nobody answers in [`WAIT`] expires and the side question stops.
//!
//! The bot's actor holds its own cards (`agent::bot`); a side question runs beside it, so its cards are held here:
//! `respondPermission` hands a press on one to [`answer`].

use crate::LockExt;
use crate::agent::bot::tool_label::ToolLabel;
use crate::agent::bot::{Scripts, allows};
use crate::hub::Hub;
use crate::remote::push::{self, AlertKind, AlertSource, Words};
use crate::store::{BotConfig, Entry, EntryKind, Lane};
use anyhow::{Result, anyhow};
use codync_agent::acp::{Permission, Request};
use codync_agent::events::Event;
use serde_json::json;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use tokio::sync::mpsc;
use tokio::time::Instant;

/// How long a side question's card waits for the user before it expires.
#[cfg(not(test))]
pub(crate) const WAIT: std::time::Duration = std::time::Duration::from_mins(10);
#[cfg(test)]
pub(crate) const WAIT: std::time::Duration = std::time::Duration::from_secs(3);

/// A press on a card: its entry id and the option picked (`None`: dismissed).
type Pick = (String, Option<String>);

/// The side questions' open cards, by entry id: where a press goes.
#[derive(Default)]
pub struct Cards(Mutex<HashMap<String, mpsc::UnboundedSender<Pick>>>);

/// The user's press on approval card `card` (`respondPermission`, a voice call): a side question's goes to [`answer`],
/// one of Codync's own actions' to its row (no actor needs to hold it), any other to the actor that asked.
pub fn press(hub: &Arc<Hub>, card: &Entry, option: Option<String>) -> Result<()> {
    if let Some(step) = card.data["workflowApproval"].as_str() {
        return crate::workflows::cards::press(hub, card, step, option.as_deref());
    }
    if card.data["side"] == true {
        return answer(hub, &card.id, option.as_deref());
    }
    if card.data["action"].is_string() {
        return crate::actions::press(hub, card, option.as_deref());
    }
    let owner = crate::chat::work::card_actor(card);
    hub.send_cmd(&owner, crate::agent::bot::Cmd::Permission { entry_id: card.id.clone(), option_id: option })
}

/// Hands the user's press on side card `entry_id` to the side question waiting on it, and marks the card with it at
/// once. A second press on a card already answered changes nothing; a card no side question waits on any more (it
/// ended, or the host restarted) is marked expired.
fn answer(hub: &Hub, entry_id: &str, option: Option<&str>) -> Result<()> {
    // Held until the card is marked, so a second press (another device, a voice call) sees it answered.
    let mut cards = hub.side_cards.0.locked();
    match cards.remove(entry_id) {
        Some(tx) if tx.send((entry_id.to_owned(), option.map(str::to_owned))).is_ok() => {
            let settled = if option.is_some() { Settled::Answered } else { Settled::Cancelled };
            settle(hub, entry_id, settled, option.map(str::to_owned));
            Ok(())
        }
        _ if hub.store.entry(entry_id).is_some_and(|e| Settled::answered(&e.data["status"])) => Ok(()),
        _ => {
            settle(hub, entry_id, Settled::Expired, None);
            Err(anyhow!("this side question has ended, so its request can't be answered"))
        }
    }
}

/// How a card ended: the status its entry shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Settled {
    Answered,
    /// The user dismissed it: the agent hears `cancelled`.
    Cancelled,
    /// Nobody answered in time, or its side question ended first.
    Expired,
}

impl Settled {
    fn status(self) -> &'static str {
        match self {
            Self::Answered => "answered",
            Self::Cancelled => "cancelled",
            Self::Expired => "expired",
        }
    }

    /// Whether a card's `status` says the user already answered it (picked an option or dismissed it).
    fn answered(status: &serde_json::Value) -> bool {
        [Self::Answered, Self::Cancelled].iter().any(|s| status == s.status())
    }
}

/// Marks card `entry_id` as `settled`, with the option picked, unless it was settled already.
fn settle(hub: &Hub, entry_id: &str, settled: Settled, option: Option<String>) {
    let Some(e) = hub.store.entry(entry_id) else { return };
    if e.data["status"] != "pending" {
        return;
    }
    mark(hub, e, settled, option);
}

/// Marks card `e` as `settled`, with the option picked.
fn mark(hub: &Hub, mut e: Entry, settled: Settled, option: Option<String>) {
    e.data["status"] = settled.status().into();
    e.data["selected"] = option.into();
    hub.set_entry(&e.id, &e.data);
}

/// What became of the card a side question waited on next.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Outcome {
    /// The user picked an option (or dismissed it) and the agent was told; `allowed`: one that allows what it asked.
    Answered { allowed: bool },
    /// Nobody answered card `title` in [`WAIT`]: the side question stops.
    Expired { title: String },
}

/// One side question's open cards. Dropped (the question ended), every card still open expires.
pub(crate) struct Waiting {
    hub: Arc<Hub>,
    tx: mpsc::UnboundedSender<Pick>,
    rx: mpsc::UnboundedReceiver<Pick>,
    open: HashMap<String, Open>,
    /// The scripts its agent runs, which a request may name without saying them.
    scripts: Scripts,
}

/// A card shown and the agent's request behind it.
struct Open {
    request: Request,
    title: String,
    until: Instant,
}

impl Waiting {
    pub(crate) fn new(hub: &Arc<Hub>) -> Self {
        let (tx, rx) = mpsc::unbounded_channel();
        Self { hub: hub.clone(), tx, rx, open: HashMap::new(), scripts: Scripts::default() }
    }

    /// Notes what the side agent's next request may only name.
    pub(crate) fn hear(&mut self, event: &Event) {
        if let Event::ToolStarted(call) | Event::ToolUpdated(call) = event {
            self.scripts.hear(call);
        }
    }

    /// Whether a card waits on the user.
    pub(crate) fn any(&self) -> bool {
        !self.open.is_empty()
    }

    /// Shows the side agent's `request` (asking `permission`) as an approval card in `cfg`'s chat, in the turn the
    /// chat is on, and tells the user it needs them.
    pub(crate) fn ask(&mut self, cfg: &BotConfig, request: Request, permission: &Permission) -> Result<()> {
        let named = permission.tool.title.as_deref().filter(|t| !t.is_empty());
        let title = named.unwrap_or(ToolLabel::UNNAMED).to_owned();
        let held = self.hub.ceilings.access(&cfg.id);
        let (mut data, cut) = crate::agent::bot::approval_card(permission, &title, &cfg.cwd, held, &self.scripts);
        if cut {
            crate::analytics::approval_cut(&self.hub, &cfg.backend);
        }
        if named.is_none() {
            data["tool"] = json!(ToolLabel::unnamed());
        }
        data["side"] = true.into();
        let turn = self.hub.store.live_turn(&cfg.id);
        let card = self
            .hub
            .add_entry(&Lane::main(&cfg.id), EntryKind::Permission, turn, &data)
            .ok_or_else(|| anyhow!("couldn't show the side question's request"))?;
        self.hub.side_cards.0.locked().insert(card.id.clone(), self.tx.clone());
        push::notify(
            &self.hub,
            cfg,
            None,
            Words::Ours(&format!("{} needs you", cfg.name)),
            Words::of(&title, named.is_none()),
            AlertKind::NeedsInput,
            AlertSource::Card,
            None,
        );
        crate::analytics::side_card(&self.hub, &cfg.backend, crate::analytics::SideCard::Shown);
        self.open.insert(card.id, Open { request, title, until: Instant::now() + WAIT });
        Ok(())
    }

    /// Waits for the user to answer an open card, or for the oldest to expire; forever when none is open. Safe to
    /// drop at any await (the caller selects on it): nothing is awaited once a card leaves `open`, and the answer
    /// is written to the agent on a task of its own.
    pub(crate) async fn next(&mut self, agent: &str) -> Outcome {
        let until = self.open.values().map(|o| o.until).min();
        tokio::select! {
            Some((id, option)) = self.rx.recv() => {
                let allowed = self.hub.store.entry(&id).is_some_and(|card| allows(&card, option.as_deref()));
                let Some(open) = self.open.remove(&id) else { return Outcome::Answered { allowed } };
                let card = if option.is_some() {
                    crate::analytics::SideCard::Answered
                } else {
                    crate::analytics::SideCard::Cancelled
                };
                tokio::spawn(async move {
                    if let Err(error) = open.request.choose(option.as_deref()).await {
                        tracing::warn!(error = format!("{error:#}"), "couldn't tell a side agent the user's answer");
                    }
                });
                crate::analytics::side_card(&self.hub, agent, card);
                Outcome::Answered { allowed }
            }
            () = sleep_until(until) => {
                let id = self.open.iter().min_by_key(|(_, o)| o.until).map(|(id, _)| id.clone()).unwrap_or_default();
                let title = self.expire(&id).unwrap_or_default();
                crate::analytics::side_card(&self.hub, agent, crate::analytics::SideCard::Expired);
                Outcome::Expired { title }
            }
        }
    }

    /// Expires open card `id` (its request dropped, which tells the agent `cancelled`) and returns its title. A
    /// card still open never reached the agent, even one a press already marked (it was queued as the question
    /// ended): it shows expired, not an answer the agent never got.
    fn expire(&mut self, id: &str) -> Option<String> {
        let open = self.open.remove(id)?;
        self.hub.side_cards.0.locked().remove(id);
        if let Some(e) = self.hub.store.entry(id) {
            mark(&self.hub, e, Settled::Expired, None);
        }
        Some(open.title)
    }
}

impl Drop for Waiting {
    fn drop(&mut self) {
        let ids: Vec<String> = self.open.keys().cloned().collect();
        for id in ids {
            self.expire(&id);
        }
    }
}

/// Sleeps until `until`, or forever without one.
async fn sleep_until(until: Option<Instant>) {
    match until {
        Some(until) => tokio::time::sleep_until(until).await,
        None => std::future::pending().await,
    }
}

/// A side question stopped because nobody answered its card in [`WAIT`].
#[derive(Debug)]
pub(crate) struct Expired {
    pub(crate) title: String,
}

impl std::fmt::Display for Expired {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "The side question stopped: its request \"{}\" waited {} minutes with no answer.",
            self.title,
            WAIT.as_secs().div_ceil(60)
        )
    }
}

impl std::error::Error for Expired {}
