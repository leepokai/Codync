//! The user in a bot's browser: watching a conversation's tab, taking the browser over, giving it back.

use super::{Closed, Conversation, Open, Slot, allowed, conversation, setup, show};
use crate::LockExt;
use crate::analytics::Event;
use crate::chat::decision;
use crate::hub::Hub;
use anyhow::{Context, Result, bail, ensure};
use codync_browser::view::{Input, forget_passwords};
use serde::Serialize;
use serde_json::{Map, Value, json};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::watch;

/// The browser goes back to the bot this long after the user last looked.
pub(super) const AWAY: Duration = Duration::from_mins(5);
/// How long a call of the bot's waits for the user to be done, before it is told.
const WAIT: Duration = Duration::from_secs(40);
/// How long an app waits while the browser opens or closes: less than it waits for an answer.
const BUSY: Duration = Duration::from_secs(8);
/// A look after this long without one is another time of watching.
const LOOKED_AWAY: Duration = Duration::from_mins(1);

/// The user has the browser.
pub(super) struct Control {
    /// The conversation they took it over in.
    pub(super) conversation: String,
    since: Instant,
    device: String,
    lease: Option<uuid::Uuid>,
    seen: Instant,
    /// Gone with their control, which stops what they were still doing.
    ends: watch::Sender<()>,
}

/// Identifies the calling app. Each new takeover has its own receipt, never broadcast to other viewers.
#[derive(Clone, Copy)]
pub(crate) struct Viewer<'a> {
    device: &'a str,
    receipt: Option<uuid::Uuid>,
    instance: Option<uuid::Uuid>,
}

impl<'a> Viewer<'a> {
    pub(crate) fn read(device: &'a str, body: &Value) -> Result<Self> {
        let parse = |key: &str| {
            body.get(key)
                .filter(|v| !v.is_null())
                .map(|v| v.as_str().and_then(|s| s.parse().ok()).context("Invalid browser session."))
                .transpose()
        };
        Ok(Self { device, receipt: parse("lease")?, instance: parse("instance")? })
    }
}

impl Control {
    pub(super) fn expired(&self) -> bool {
        self.seen.elapsed() >= AWAY
    }

    fn owns(&self, id: &str, viewer: Viewer<'_>) -> bool {
        self.conversation == id && self.device == viewer.device && self.lease == viewer.receipt && !self.expired()
    }
}

/// The card that asks the user to do something in a conversation's tab, and what it calls being done.
pub(super) type Card = (String, String);

/// Why the bot has its browser again; the `by` of `browser_handed_back`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum HandedBack {
    User,
    /// They answered the bot's card instead.
    Card,
    /// Nobody looked for a while.
    Away,
}

/// The browser that chat or thread `id` has its tabs in, and whose it is.
fn slot_of(hub: &Hub, id: &str) -> Result<(Arc<Slot>, String)> {
    let cfg = hub.store.bot(id)?.filter(|row| !row.deleted).context("unknown bot")?.config;
    Ok((hub.browsers.slot(cfg.owner()), cfg.owner().to_owned()))
}

/// Runs `then` on the open browser that has tabs of `id`; none when there is no such.
async fn on_open<T>(
    hub: &Hub,
    id: &str,
    then: impl AsyncFnOnce(&str, &mut Open, &Arc<Conversation>) -> Result<T>,
) -> Result<Option<T>> {
    let (slot, bot) = slot_of(hub, id)?;
    let Ok(mut open) = tokio::time::timeout(BUSY, slot.0.lock()).await else { return Ok(None) };
    let Some(open) = open.as_mut() else { return Ok(None) };
    let Some(conversation) = open.conversations.get(id).cloned() else { return Ok(None) };
    then(&bot, open, &conversation).await.map(Some)
}

const NOT_OPEN: &str = "The browser isn't open.";
const NOT_THEIRS: &str = "Take over first.";

/// The user looks at `on` now.
fn look(hub: &Hub, on: &Conversation) {
    if on.looked.locked().replace(Instant::now()).is_none_or(|last| last.elapsed() > LOOKED_AWAY) {
        crate::analytics::capture(hub, Event::BrowserWatched, Map::new());
    }
}

/// Inspect the conversation without starting a viewer, extending its lifetime or changing control.
pub(crate) async fn session(hub: &Hub, id: &str) -> Result<Value> {
    let result = on_open(hub, id, async |bot, open, on| {
        let cfg = super::access(hub, id, |_, _| Ok(None))?;
        if cfg.is_none_or(|cfg| cfg.owner() != bot) {
            return Ok(json!({"open": false}));
        }
        let pages = open.chrome.board().pages_of(&on.address);
        let tabs: Vec<_> =
            pages.into_iter().map(|(target, url)| json!({"id": target, "site": super::site_of(&url)})).collect();
        // A busy agent is active now. Waiting for its turn here would invert the browser locks.
        let last = on.turn.try_lock().map_or_else(|_| Instant::now(), |turn| *turn);
        let active = on.looked.locked().map_or(last, |seen| seen.max(last));
        Ok(json!({
            "open": !tabs.is_empty(), "botId": id, "ownerId": bot, "instance": on.instance.to_string(),
            "tabs": tabs, "inactiveSeconds": active.elapsed().as_secs(),
            "control": holder(open, id), "asks": asks(hub, on),
        }))
    })
    .await;
    let outcome = match &result {
        Ok(Some(data)) if data["open"] == true => "open",
        Ok(_) => "unavailable",
        Err(_) => "refused",
    };
    let props = Map::from_iter([("outcome".into(), outcome.into())]);
    crate::analytics::capture(hub, Event::BrowserInspected, props);
    Ok(result?.unwrap_or_else(|| json!({"open": false})))
}

/// `browserFrame`: what there is to see in `id`'s tab once it isn't picture `after` any more.
pub(crate) async fn frame(hub: &Hub, id: &str, after: u64, viewer: Viewer<'_>) -> Result<Value> {
    let closed = || json!({"open": false});
    let Some((on, mut changes)) =
        on_open(hub, id, async |_, open, on| Ok((on.clone(), open.chrome.board().changes()))).await?
    else {
        return Ok(closed());
    };
    look(hub, &on);
    let instance = on.instance;
    let after = if viewer.instance.is_some_and(|expected| expected != instance) { 0 } else { after };
    // Wake long polls on a change of control even if no pixels changed.
    let shown = tokio::select! {
        shown = on.view.next(after) => shown,
        _ = changes.changed() => on.view.next(0).await,
    };
    *on.looked.locked() = Some(Instant::now());
    // It may have closed or changed hands meanwhile.
    let now = on_open(hub, id, async |bot, open, on| {
        if instance != on.instance || super::access(hub, id, |_, _| Ok(None))?.is_none_or(|cfg| cfg.owner() != bot) {
            return Ok(None);
        }
        let control = match &mut open.control {
            Some(c) if c.owns(id, viewer) => {
                c.seen = Instant::now();
                Holder::User
            }
            Some(_) => Holder::Elsewhere,
            None => Holder::Bot,
        };
        let url = open.chrome.board().front(&on.address).map(|(_, url)| url).filter(|url| url != "about:blank");
        Ok(Some(json!({"open": true, "number": shown.number, "control": control, "dialog": shown.dialog, "url": url,
            "instance": instance.to_string()})))
    });
    let Some(mut frame) = now.await?.flatten() else { return Ok(closed()) };
    if let Some(picture) = shown.picture.filter(|_| shown.number != after) {
        frame["picture"] = json!({"jpeg": picture.jpeg, "width": picture.width, "height": picture.height});
    }
    Ok(frame)
}

/// Who has the browser, for whoever looks at one conversation's tab.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Holder {
    Bot,
    User,
    /// The user, in another conversation of the bot.
    Elsewhere,
}

pub(super) fn holder(open: &Open, id: &str) -> Holder {
    match &open.control {
        None => Holder::Bot,
        Some(control) if control.conversation == id => Holder::User,
        Some(_) => Holder::Elsewhere,
    }
}

/// Whether `on`'s card still waits for the user: one they answered themselves asks for nobody.
pub(super) fn asks(hub: &Hub, on: &Conversation) -> bool {
    on.card.locked().as_ref().is_some_and(|(card, _)| decision::pending_card(&hub.store, card).is_ok())
}

/// `browserInput`: what the user does in `id`'s tab, one after another, while they have the browser. What isn't done
/// when it goes back to the bot never is: the bot could read it.
pub(crate) async fn input(hub: &Hub, id: &str, inputs: &Value, viewer: Viewer<'_>) -> Result<()> {
    // Never the reader's own words, which quote what was typed.
    let inputs: Vec<Input> = serde_json::from_value(inputs.clone()).map_err(|_| anyhow::anyhow!("unknown input"))?;
    let on = on_open(hub, id, async |_, open, on| {
        allowed(hub, id)?;
        let control = open.control.as_mut().filter(|control| control.owns(id, viewer)).context(NOT_THEIRS)?;
        control.seen = Instant::now();
        Ok((on.clone(), control.ends.subscribe()))
    });
    let (on, mut ends) = on.await?.context(NOT_OPEN)?;
    tokio::select! {
        biased;
        _ = ends.changed() => bail!(NOT_THEIRS),
        done = act(&on, inputs) => done,
    }
}

async fn act(on: &Conversation, inputs: Vec<Input>) -> Result<()> {
    // In the order they came, also when the next ones come before these are done.
    let _one = on.typing.lock().await;
    *on.looked.locked() = Some(Instant::now());
    for mut input in inputs {
        if let Input::Go { url } = &mut input {
            *url = super::tools::address(url)?;
        }
        on.view.act(input).await?;
    }
    Ok(())
}

/// `browserControl`: the user takes the browser over from `id`'s tab, or gives it back.
pub(crate) async fn control(hub: &Arc<Hub>, id: &str, take: bool, viewer: Viewer<'_>) -> Result<Value> {
    on_open(hub, id, async |bot, open, on| {
        if take {
            return acquire(hub, bot, open, on, id, viewer, viewer.instance.is_some());
        }
        ensure!(open.control.as_ref().is_some_and(|c| c.owns(id, viewer)), NOT_THEIRS);
        hand_back(hub, bot, open, HandedBack::User).await?;
        Ok(json!({}))
    })
    .await?
    .context(NOT_OPEN)
}

/// The slot stays locked from the instance check through granting control.
fn acquire(
    hub: &Hub,
    bot: &str,
    open: &mut Open,
    on: &Conversation,
    id: &str,
    viewer: Viewer<'_>,
    leased: bool,
) -> Result<Value> {
    ensure!(allowed(hub, id)?.owner() == bot && viewer.instance.is_none_or(|v| v == on.instance), NOT_OPEN);
    if let Some(control) = &mut open.control {
        // Reclaiming after an interruption requires a fresh user action and invalidates any old input.
        if leased && viewer.receipt.is_some() && control.owns(id, viewer) {
            control.ends = watch::Sender::default();
            control.seen = Instant::now();
            let lease = uuid::Uuid::new_v4();
            control.lease = Some(lease);
            open.chrome.board().hold(true);
            return Ok(json!({"lease":lease.to_string(),"instance":on.instance.to_string()}));
        }
        super::refused(hub, "browser_busy");
        bail!("The browser is already in use. Hand it back on the device that took over first.");
    }
    look(hub, on);
    open.chrome.board().hold(true);
    let asked = asks(hub, on);
    crate::analytics::capture(hub, Event::BrowserTakenOver, Map::from_iter([("asked".to_owned(), asked.into())]));
    if !asked {
        *on.card.locked() = None;
    }
    let since = Instant::now();
    let lease = leased.then(uuid::Uuid::new_v4);
    open.control = Some(Control {
        conversation: id.to_owned(),
        device: viewer.device.to_owned(),
        lease,
        seen: since,
        since,
        ends: watch::Sender::default(),
    });
    show(hub, bot, Some(open));
    Ok(lease.map_or_else(|| json!({}), |token| json!({"lease":token.to_string(),"instance":on.instance.to_string()})))
}

/// The card that is over once the browser goes back: one the user went away from still asks for them.
pub(super) fn settled(card: &mut Option<Card>, by: HandedBack) -> Option<Card> {
    if by == HandedBack::Away { None } else { card.take() }
}

/// The bot has its browser again, and hears it when it had asked for the user. While a page may still hold a password,
/// it stays the user's, and this is an error.
pub(super) async fn hand_back(hub: &Arc<Hub>, bot: &str, open: &mut Open, by: HandedBack) -> Result<()> {
    let Some(control) = &mut open.control else { return Ok(()) };
    // The one before goes, which stops what they were still doing.
    control.ends = watch::Sender::default();
    let since = control.since;
    let on = open.conversations.get(&control.conversation);
    if let Some(on) = on {
        // Once nothing of theirs is under way, no field fills again after it is emptied.
        drop(on.typing.lock().await);
    }
    let views: Vec<_> = open.conversations.values().map(|on| on.view.clone()).collect();
    if let Err(error) = forget_passwords(open.chrome.board(), &views).await
        && open.chrome.running()
    {
        tracing::warn!(error = format!("{error:#}"), "couldn't empty every password field of a bot's browser");
        bail!(
            "The browser can't go back to the bot yet: a page doesn't answer, and may still hold a password. Try \
             again, or close the browser."
        );
    }
    open.control = None;
    open.chrome.board().hold(false);
    let mut p = Map::new();
    p.insert("by".into(), json!(by));
    p.insert("seconds".into(), since.elapsed().as_secs().into());
    crate::analytics::capture(hub, Event::BrowserHandedBack, p);
    let card = on.and_then(|on| settled(&mut on.card.locked(), by));
    if let Some((card, done)) = card.filter(|_| by == HandedBack::User) {
        let hub = hub.clone();
        tokio::spawn(async move {
            // The user may have answered it already.
            if let Err(error) = decision::respond(&hub, &card, &done, None).await {
                tracing::debug!("browser: the bot's card didn't take the answer: {error:#}");
            }
        });
    }
    show(hub, bot, Some(open));
    Ok(())
}

/// Waits while the user has the browser of `id`'s bot, or says so when they take long.
pub(super) async fn wait(hub: &Arc<Hub>, id: &str) -> Result<()> {
    let until = Instant::now() + WAIT;
    let (slot, bot) = slot_of(hub, id)?;
    loop {
        let mut changes = {
            let mut open = slot.0.lock().await;
            let Some(open) = open.as_mut() else { return Ok(()) };
            let Some(control) = &open.control else { return Ok(()) };
            let card = open.conversations.get(&control.conversation).and_then(|on| on.card.locked().clone());
            if card.is_some_and(|(card, _)| decision::pending_card(&hub.store, &card).is_err()) {
                return hand_back(hub, &bot, open, HandedBack::Card).await;
            }
            open.chrome.board().changes()
        };
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            super::refused(hub, "user_in_control");
            bail!(
                "The user has the browser now. End your turn, or go on with what doesn't need it. To hear when they \
                 are done, use ask_user."
            );
        }
        // Answering the card changes nothing of the browser, so it is looked at now and then.
        let _ = tokio::time::timeout(left.min(Duration::from_secs(2)), changes.changed()).await;
    }
}

/// `ask_user`: a card in the chat that asks for the user at `on`'s tab. Handing the browser back answers it.
pub(super) async fn ask(hub: &Arc<Hub>, id: &str, on: &Conversation, args: &Value) -> Result<Value> {
    let text = |key: &str| super::tools::text(args, key);
    let (reason, done, cannot) = (text("reason")?, text("done")?, text("cannot")?);
    let (slot, bot) = slot_of(hub, id)?;
    let shows_a_page = |open: &Open| {
        open.chrome.board().front(&on.address).is_some_and(|(_, url)| !url.is_empty() && url != "about:blank")
    };
    ensure!(slot.0.lock().await.as_ref().is_some_and(shows_a_page), "Open the page they are to act on first.");
    let card = decision::post_question(
        hub,
        id,
        &json!({"question": reason, "options": [done, cannot]}),
        hub.browsers.reminds(&bot),
    )
    .await?;
    let card = card["decisionId"].as_str().context("the card wasn't posted")?.to_owned();
    *on.card.locked() = Some((card, done.trim().to_owned()));
    crate::analytics::capture(hub, Event::BrowserUserAsked, Map::new());
    show(hub, &bot, slot.0.lock().await.as_ref());
    Ok(super::call::said(
        "The card is up, and the page is there for the user to take over. When they are done, their answer comes to \
         you as a message of its own. End your turn now, or go on with what doesn't need this browser.",
    ))
}

/// `browserOpen`: the user opens the browser of `id` themselves, such as to sign in before the bot needs it.
pub(crate) async fn open(hub: &Arc<Hub>, id: &str, viewer: Viewer<'_>, leased: bool) -> Result<Value> {
    let cfg = allowed(hub, id)?;
    let program = setup::ready(hub)?;
    let on = conversation(hub, &cfg, &program).await?;
    on_open(hub, id, async |bot, open, current| {
        ensure!(current.instance == on.instance, NOT_OPEN);
        if open.control.is_some() {
            return acquire(hub, bot, open, current, id, viewer, leased);
        }
        let board = open.chrome.board();
        if board.front(&on.address).is_none() {
            board.open_tab(&on.address).await?;
        }
        acquire(hub, bot, open, current, id, viewer, leased)
    })
    .await?
    .context(NOT_OPEN)
}

/// `browserStop`: the user closes the browser `id`'s tabs are in.
pub(crate) async fn stop(hub: &Hub, id: &str, expected: Option<&Value>) -> Result<()> {
    let (slot, bot) = slot_of(hub, id)?;
    let mut guard = slot.0.lock().await;
    if let Some(expected) = expected {
        let open = guard.as_ref().context(NOT_OPEN)?;
        // The user can still shut down this browser after restricting the bot's network.
        ensure!(open.conversations.contains_key(id), NOT_OPEN);
        let mut current = Map::new();
        for (key, on) in &open.conversations {
            if open.chrome.board().front(&on.address).is_some() {
                current.insert(key.clone(), on.instance.to_string().into());
            }
        }
        ensure!(current.contains_key(id) && expected.as_object() == Some(&current), "The browser changed. Try again.");
    }
    if let Some(open) = guard.take() {
        super::close(hub, &bot, open, Closed::ByUser).await;
    }
    Ok(())
}

/// Only a tab in the inspected instance can be closed. Do not wait behind an agent holding the turn.
pub(crate) async fn close_tab(hub: &Hub, id: &str, instance: &str, tab: &str) -> Result<()> {
    let result = on_open(hub, id, async |bot, open, on| {
        ensure!(allowed(hub, id)?.owner() == bot && on.instance.to_string() == instance, NOT_OPEN);
        ensure!(open.control.is_none(), "Hand back the browser first.");
        let _turn = on.turn.try_lock().context("The browser is busy. Try again.")?;
        let board = open.chrome.board();
        let pages = board.pages_of(&on.address);
        ensure!(pages.iter().any(|(target, _)| target == tab), NOT_OPEN);
        if pages.len() == 1 {
            open.leave(id).await;
        } else {
            let mut changes = board.changes();
            board.call(None, "Target.closeTarget", json!({"targetId":tab})).await?;
            tokio::time::timeout(BUSY, async {
                while board.pages_of(&on.address).iter().any(|(target, _)| target == tab) {
                    changes.changed().await?;
                }
                anyhow::Ok(())
            })
            .await
            .context("The browser is busy. Try again.")??;
        }
        show(hub, bot, Some(open));
        Ok(())
    })
    .await
    .and_then(|result| result.context(NOT_OPEN));
    let outcome = if result.is_ok() { "closed" } else { "refused" };
    let props = Map::from_iter([("outcome".into(), outcome.into())]);
    crate::analytics::capture(hub, Event::BrowserTabClosed, props);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn even_a_matching_receipt_requires_the_same_device_conversation_and_live_grant() {
        let now = Instant::now();
        let mut control = Control {
            conversation: "thread".into(),
            device: "phone".into(),
            lease: Some(uuid::Uuid::new_v4()),
            seen: now,
            since: now,
            ends: watch::Sender::default(),
        };
        let viewer = Viewer { device: "phone", receipt: control.lease, instance: None };
        assert!(control.owns("thread", viewer));
        assert!(!control.owns("chat", viewer));
        assert!(!control.owns("thread", Viewer { device: "desktop", ..viewer }));
        control.seen = now.checked_sub(AWAY).expect("five minutes ago");
        assert!(!control.owns("thread", viewer));
    }
}
