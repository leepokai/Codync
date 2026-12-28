//! Push via the Codync relay (it holds the APNs key; the host only holds opaque
//! per-device tickets the relay issued to the phone).
//!
//! Only a phone that just acknowledged this conversation skips its alert.

use crate::LockExt;
use crate::hub::{BotStatus, Hub, Runtime};
use crate::remote::crypto;
use crate::store::{BotConfig, NotificationLevel, PushTicket};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

/// Alert kinds (wire values double as the APNs category).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum AlertKind {
    Done,
    NeedsInput,
    Failed,
}

/// What an alert is news of: whether the user is waiting for it decides how loud a reply or report arrives.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum AlertSource {
    /// An answer to the user's own message, in the bot's chat or a room, or work started by it.
    Reply,
    /// A thread's answer or report: it waits in the thread, so only what needs the user sounds below `All`.
    Thread,
    /// The bot's report of work it did for the user.
    Report,
    /// A workflow's Notification node.
    Workflow,
    /// A routine's run.
    Routine,
    /// A follow-up the bot set itself.
    FollowUp,
    /// The bot going on after a thread answered or asked it something.
    Continuation,
    /// A group member speaking without the user having asked.
    Unprompted,
    /// A card waiting on the user.
    Card,
}

impl AlertSource {
    const fn awaited(self) -> bool {
        matches!(self, Self::Reply | Self::Report | Self::Workflow)
    }
}

/// Only matching devices receive an alert. Input requests and failures reach every enabled level.
fn allows_alert(level: NotificationLevel, kind: AlertKind, source: AlertSource) -> bool {
    kind != AlertKind::Done
        || match level {
            NotificationLevel::All => true,
            NotificationLevel::Important => source.awaited(),
            NotificationLevel::Needed => false,
        }
}

/// (bot id, kind) → last alert. Workflow steps keep a separate table so two steps on one bot don't swallow each other.
static LAST_SENT: LazyLock<Mutex<HashMap<(String, AlertKind), Instant>>> = LazyLock::new(Mutex::default);
static WORKFLOW_SENT: LazyLock<Mutex<HashMap<(String, AlertKind), Instant>>> = LazyLock::new(Mutex::default);

/// Where a workflow notification opens. The ids go on the APNs `data`, which the phone reads as `userInfo`.
pub struct WorkflowLink {
    pub workflow: String,
    pub run: Option<String>,
    pub step: String,
    pub node: String,
}
/// Tickets the relay reported as dead (app uninstalled / token rotated); purged on the next push.
static GONE: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Seconds between the Unix epoch and Swift's `Date` reference date (2001-01-01).
const SWIFT_REFERENCE_EPOCH: f64 = 978_307_200.0;

/// The push relay's former address: `*.workers.dev` is blocked in mainland China (#570), and phone builds from
/// before the move still register it.
const WORKERS_DEV_RELAY: &str = "https://codync-relay.kevin2005ha.workers.dev";
const RELAY: &str = "https://push.codync.dev";

fn relay_url(hub: &Hub) -> Option<String> {
    std::env::var("CODYNC_RELAY_URL")
        .ok()
        .or_else(|| hub.store.kv_get("relay_url").map(reachable_relay))
        .filter(|u| !u.is_empty())
}

/// The same relay Worker on its custom domain, which mainland China reaches.
fn reachable_relay(url: String) -> String {
    if url == WORKERS_DEV_RELAY { RELAY.to_owned() } else { url }
}

/// The least time between two alerts of one kind for one bot (or one workflow step).
const ALERT_GAP: Duration = Duration::from_secs(5);

/// True when `key` was sent less than `ALERT_GAP` ago; otherwise records now.
fn throttled(key: (String, AlertKind)) -> bool {
    throttled_in(&LAST_SENT, key, ALERT_GAP)
}

fn throttled_in(
    table: &Mutex<HashMap<(String, AlertKind), Instant>>,
    key: (String, AlertKind),
    min_gap: Duration,
) -> bool {
    let mut last = table.locked();
    // Keys past the gap can't hold anything back: dropping them keeps one entry per recent alert, not per step ever.
    last.retain(|_, at| at.elapsed() < min_gap);
    if last.contains_key(&key) {
        return true;
    }
    last.insert(key, Instant::now());
    false
}

/// `sent` holds each batched notification's `alert_pushed`, sent only for the ones the relay accepts.
fn post(url: String, body: Value, sent: Vec<Option<crate::analytics::Pending>>) {
    tokio::spawn(async move {
        match crate::http().post(&url).json(&body).timeout(Duration::from_secs(10)).send().await {
            Ok(r) if r.status().is_success() => {
                if let Some(notifications) = body["notifications"].as_array() {
                    match r.json::<Value>().await {
                        Ok(reply) => record_batch_results(notifications, &reply, sent),
                        Err(error) => tracing::warn!(error = format!("{error:#}"), "invalid relay batch response"),
                    }
                }
            }
            Ok(r) if r.status() == reqwest::StatusCode::GONE => {
                if let Some(t) = body["ticket"].as_str() {
                    GONE.locked().push(t.to_owned());
                }
            }
            Ok(r) => tracing::warn!(%url, status = %r.status(), "relay rejected push"),
            Err(error) => tracing::warn!(%url, error = format!("{error:#}"), "relay unreachable"),
        }
    });
}

fn record_batch_results(notifications: &[Value], reply: &Value, mut sent: Vec<Option<crate::analytics::Pending>>) {
    for result in reply["results"].as_array().into_iter().flatten() {
        let Some(index) = result["index"].as_u64().and_then(|index| usize::try_from(index).ok()) else { continue };
        let Some(ticket) = notifications.get(index).and_then(|item| item["ticket"].as_str()) else { continue };
        if result["status"] == 410 || result["superseded"] == true {
            GONE.locked().push(ticket.to_owned());
        } else if result["status"] != 200 {
            tracing::warn!(status = ?result["status"], "relay rejected a batched notification");
        } else if let Some(event) = sent.get_mut(index).and_then(Option::take) {
            event.send();
        }
    }
}

fn purge_dead_tickets(hub: &Hub) {
    for t in std::mem::take(&mut *GONE.locked()) {
        if let Err(error) = hub.store.remove_push_ticket(&t) {
            tracing::warn!(error = format!("{error:#}"), "couldn't forget a dead push ticket");
        }
    }
}

/// The chat (a thread's bot), its first two members (a group's avatar) and the speaker, just enough for the phone
/// to draw their faces even when its roster copy is older than the bot.
fn faces(hub: &Hub, bot: &BotConfig, from: Option<&str>) -> Vec<Value> {
    // A thread's face is its bot's, under the bot's id: the one its alert names (`botId`).
    let face = |c: &BotConfig| {
        json!({"id": c.owner(), "kind": c.kind, "members": c.members, "name": c.name,
            "avatarColor": c.avatar_color, "avatarShape": c.avatar_shape})
    };
    let mut ids: Vec<&str> = bot.members.iter().take(2).map(String::as_str).collect();
    if let Some(from) = from.filter(|f| *f != bot.id && !ids.contains(f)) {
        ids.push(from);
    }
    std::iter::once(face(bot))
        .chain(ids.into_iter().filter_map(|id| hub.store.bot(id).ok().flatten()).map(|r| face(&r.config)))
        .collect()
}

/// A text of an alert, by whose words it is: a device shows Codync's own in its app's language, and a bot's or a
/// person's as they wrote it.
#[derive(Clone, Copy, Debug)]
pub enum Words<'a> {
    Ours(&'a str),
    Theirs(&'a str),
}

impl<'a> Words<'a> {
    /// `text`, which is Codync's own when `ours`.
    pub const fn of(text: &'a str, ours: bool) -> Self {
        if ours { Self::Ours(text) } else { Self::Theirs(text) }
    }

    const fn text(self) -> &'a str {
        match self {
            Self::Ours(text) | Self::Theirs(text) => text,
        }
    }
}

/// An alert's title and body as a phone's push and a desktop notification show them, cut to fit, and in `ours` which of
/// them are Codync's own words.
fn alert_text(title: Words, body: Words) -> Value {
    let ours: Vec<_> = [("title", title), ("body", body)]
        .into_iter()
        .filter_map(|(field, words)| matches!(words, Words::Ours(_)).then_some(field))
        .collect();
    json!({
        "title": codync_agent::acp::truncate(title.text(), 80),
        "body": codync_agent::acp::truncate(body.text(), 400),
        "ours": ours,
    })
}

/// The most a sealed alert's JSON may take. Sealing adds the X-Wing ciphertext and a tag
/// (`crypto::PUSH_OVERHEAD`), base64 a third, and the relay's APNs or FCM payload around it
/// (generic text, ids, a workflow's link) stays under 800 bytes: under the 4 KiB both allow.
const SEALED_MAX: usize = 1300;
const _: () = assert!((SEALED_MAX + crypto::PUSH_OVERHEAD).div_ceil(3) * 4 + 800 <= 4096);

/// What [`fit`] had to leave out of an alert (`push_trimmed.cut`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trim {
    Faces,
    Body,
}

impl Trim {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Faces => "faces",
            Self::Body => "body",
        }
    }
}

/// `secret` as the JSON to seal, within [`SEALED_MAX`]: first without the faces (the phone draws them from its
/// own roster copy), then with the body cut shorter.
fn fit(mut secret: Value) -> (String, Option<Trim>) {
    let text = secret.to_string();
    if text.len() <= SEALED_MAX {
        return (text, None);
    }
    if let Some(o) = secret.as_object_mut() {
        o.remove("faces");
    }
    let text = secret.to_string();
    if text.len() <= SEALED_MAX {
        return (text, Some(Trim::Faces));
    }
    trim_body(&mut secret);
    (secret.to_string(), Some(Trim::Body))
}

/// Cuts `secret`'s body to its longest prefix (plus an ellipsis) whose JSON fits [`SEALED_MAX`]; when not even
/// the ellipsis fits, shortens the subtitle too.
fn trim_body(secret: &mut Value) {
    let body = secret["body"].as_str().unwrap_or_default().trim_end_matches('…').to_owned();
    // The first `n` characters plus an ellipsis.
    let cut = |n: usize| -> Value {
        if body.is_empty() {
            return "".into();
        }
        let end = body.char_indices().nth(n).map_or(body.len(), |(i, _)| i);
        format!("{}…", &body[..end]).into()
    };
    let (mut lo, mut hi) = (0usize, body.chars().count());
    while lo < hi {
        let mid = lo + (hi - lo).div_ceil(2);
        secret["body"] = cut(mid);
        if secret.to_string().len() <= SEALED_MAX {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    secret["body"] = cut(lo);
    if secret.to_string().len() > SEALED_MAX {
        secret["subtitle"] = codync_agent::acp::truncate(secret["subtitle"].as_str().unwrap_or_default(), 40).into();
    }
}

/// What an alert seals for the phone: its text, the faces to draw and the unread total for the app icon.
fn sealed_alert(hub: &Hub, bot: &BotConfig, from: Option<&str>, title: Words, subtitle: &str, body: Words) -> Value {
    let mut secret = alert_text(title, body);
    secret["subtitle"] = codync_agent::acp::truncate(subtitle, 80).into();
    if let Some(from) = from.filter(|f| *f != bot.id) {
        secret["from"] = from.into();
    }
    secret["faces"] = faces(hub, bot, from).into();
    // The phone adds its other computers' counts and badges the app icon with the sum: what waits on the user
    // (`waiting`); `unread` for apps from before that.
    let totals = hub.store.totals();
    secret["unread"] = totals.unread.into();
    secret["waiting"] = totals.waiting.into();
    secret
}

/// The `alert` event: what a desktop app shows as a system notification, the same text a phone's push opens to.
/// A workflow's alert names the workflow, so clicking it opens the workflow rather than the bot's chat.
/// A thread's alert names its bot and the thread (`threadId`), so clicking it opens the thread.
fn alert_event(
    bot: &BotConfig,
    title: Words,
    body: Words,
    kind: AlertKind,
    source: AlertSource,
    level: Option<NotificationLevel>,
    link: Option<&WorkflowLink>,
) -> Value {
    // The device levels that sound for this one, the bot's own level already applied: a desktop app or terminal UI
    // only looks its setting up.
    let rings: Vec<_> = [NotificationLevel::All, NotificationLevel::Important, NotificationLevel::Needed]
        .into_iter()
        .filter(|device| allows_alert(level.unwrap_or(*device), kind, source))
        .collect();
    let mut alert = alert_text(title, body);
    alert["botId"] = bot.owner().into();
    alert["kind"] = json!(kind);
    alert["rings"] = json!(rings);
    if bot.is_thread() {
        alert["threadId"] = bot.id.clone().into();
    }
    if let Some(link) = link {
        alert["workflowId"] = link.workflow.clone().into();
    }
    json!({"type": "alert", "alert": alert})
}

/// Who hears an alert of a bot's: no one, or every device, at the bot's own level (`None`: each device's own).
enum Audience {
    Muted,
    Devices(Option<NotificationLevel>),
}

/// The audience of `bot`'s alerts. A box thread's follow its bot (a thread's own `notify` is off: the cards it raises in a chat alert
/// as that chat's); the box of threads without a bot is hidden and has none of its own, but its threads are the
/// user's and alert.
fn audience(hub: &Hub, bot: &BotConfig) -> Audience {
    let of = |muted: bool, level| if muted { Audience::Muted } else { Audience::Devices(level) };
    if !bot.in_box() {
        return of(bot.notify == Some(false) || (bot.hidden && !bot.plain), bot.notification_level);
    }
    match hub.store.bot(bot.owner()) {
        Ok(Some(owner)) => {
            let c = owner.config;
            of(!c.plain && (c.notify == Some(false) || c.hidden), c.notification_level)
        }
        Ok(None) => Audience::Muted,
        Err(error) => {
            tracing::warn!(error = format!("{error:#}"), "couldn't read a thread's bot for its alert");
            Audience::Muted
        }
    }
}

/// The apps send `markRead` for a visible chat. A silent socket must not keep that receipt alive.
/// Keep even the quiet tickets in registration order for the relay's deduplication pass.
fn recipients(
    hub: &Hub,
    bot: &str,
    level: Option<NotificationLevel>,
    kind: AlertKind,
    source: AlertSource,
) -> Vec<(PushTicket, Option<NotificationLevel>)> {
    let tickets = hub.store.push_tickets();
    let phones = hub.phone_clients.locked();
    let now = tokio::time::Instant::now();
    tickets
        .into_iter()
        .map(|ticket| {
            let read = phones.get(&ticket.device_key).and_then(|phone| phone.read.as_ref());
            let visible = read.is_some_and(|(id, at)| id == bot && now.duration_since(*at) < Duration::from_secs(10));
            let effective = level.or(ticket.level).unwrap_or(NotificationLevel::All);
            let ring = !visible && allows_alert(effective, kind, source);
            (ticket, ring.then_some(effective))
        })
        .collect()
}

/// `bot` is the chat the alert opens; `from` is the member bot speaking when that chat is a group.
#[expect(clippy::too_many_arguments, reason = "one alert's parts, each passed once by a handful of callers")]
pub fn notify(
    hub: &Hub,
    bot: &BotConfig,
    from: Option<&str>,
    title: Words,
    body: Words,
    kind: AlertKind,
    source: AlertSource,
    link: Option<&WorkflowLink>,
) {
    purge_dead_tickets(hub);
    let Audience::Devices(level) = audience(hub, bot) else { return };
    // Only a thread the user started alerts: one a bot started shows its status mark and nothing else
    // ([notification dots](../../../docs/design/notification-dots.md)).
    if bot.in_box() && !crate::chat::work::user_started(&hub.store, bot) {
        let properties = json!({"kind": kind});
        let properties = properties.as_object().cloned().unwrap_or_default();
        crate::analytics::capture(hub, crate::analytics::Event::ThreadAlertSkipped, properties);
        return;
    }
    // A thread's news waits in the thread: what sounds at Important is the bot's answer in its own chat.
    let source = if bot.in_box() && matches!(source, AlertSource::Reply | AlertSource::Report) {
        AlertSource::Thread
    } else {
        source
    };
    // A workflow step's alerts are throttled per step, so two steps of one bot both arrive.
    let repeated = match link {
        Some(link) => throttled_in(&WORKFLOW_SENT, (link.step.clone(), kind), ALERT_GAP),
        None => throttled((bot.id.clone(), kind)),
    };
    if repeated {
        return;
    }
    // Live only (no rev, so no catch-up replays it): a desktop app shows it if its user turned that on.
    let _ = hub.events.send(alert_event(bot, title, body, kind, source, level, link));
    let Some(relay) = relay_url(hub) else { return };
    let tickets = recipients(hub, &bot.id, level, kind, source);
    if !tickets.iter().any(|(_, level)| level.is_some()) {
        return;
    }
    // The relay and APNs only see a generic line; the real one is sealed to each device (§6.7).
    let generic = match kind {
        AlertKind::NeedsInput => "A bot needs your response. Open Codync to review.",
        AlertKind::Done => "Your task is complete. Open Codync to read the result.",
        AlertKind::Failed => "A task could not finish. Open Codync to review the issue.",
    };
    let subtitle = match kind {
        AlertKind::Done => "Task complete",
        AlertKind::NeedsInput => "Response needed",
        AlertKind::Failed => "Task failed",
    };
    let (secret, trimmed) = fit(sealed_alert(hub, bot, from, title, subtitle, body));
    if let Some(cut) = trimmed {
        crate::analytics::push_trimmed(hub, cut);
    }
    let computer_id = hub.identity.computer_id();
    let mut notifications = Vec::new();
    let mut sent = Vec::new();
    for (t, level) in tickets {
        let Some(level) = level else {
            // Only the relay can identify multiple registrations of one phone. Preserve their
            // order so the latest wins and the host can retire older tickets at any level.
            notifications.push(json!({"ticket": t.ticket, "deduplicateOnly": true}));
            sent.push(None);
            continue;
        };
        let mut data = json!({"botId": bot.owner(), "computerId": computer_id, "ctx": t.ctx});
        if bot.is_thread() {
            data["threadId"] = bot.id.clone().into();
        }
        if let Some(link) = link {
            data["workflowId"] = link.workflow.clone().into();
            data["stepId"] = link.step.clone().into();
            if !link.node.is_empty() {
                data["nodeId"] = link.node.clone().into();
            }
            if let Some(run) = &link.run {
                data["runId"] = run.clone().into();
            }
        }
        // A ticket without an X-Wing key (registered by an app from before them) gets the generic text only.
        if let Some(key) =
            t.push_key.as_deref().and_then(|k| crypto::unb64(k).ok()).filter(|k| crypto::check_kem_public(k).is_ok())
        {
            match crypto::seal_push(&hub.identity.cid_raw(), &key, secret.as_bytes(), &crypto::random()) {
                Ok(sealed) => data["sealed"] = sealed.into(),
                Err(error) => tracing::warn!(error = format!("{error:#}"), "couldn't seal a notification"),
            }
        }
        sent.push(crate::analytics::alert_pushed(hub, kind, source, level));
        notifications.push(json!({
            "ticket": t.ticket,
            "alert": {"title": "Codync", "body": generic},
            "mutableContent": true,
            "threadId": format!("{computer_id}:{}", bot.id),
            "category": kind,
            "data": data,
        }));
    }
    post(format!("{relay}/push-batch"), json!({"notifications": notifications}), sent);
}

/// Live Activities carry only status and dates. Task text stays in the encrypted channel.
pub fn live_activity_update(hub: &Hub, bot_id: &str, rt: &Runtime) {
    purge_dead_tickets(hub);
    let Some(relay) = relay_url(hub) else { return };
    let terminal = matches!(rt.status, BotStatus::Idle | BotStatus::Failed);
    let tickets = if terminal { hub.store.take_activity_tickets(bot_id) } else { hub.store.activity_tickets(bot_id) };
    let activity = activity_payload(rt);
    for ticket in tickets {
        post(format!("{relay}/push"), json!({"ticket": ticket, "liveActivity": activity}), Vec::new());
    }
}

/// A Live Activity's status as the relay checks it (`relay/src/index.ts` `liveActivityAps`): one Worker serves every
/// host version and refuses a word it doesn't know, so this wire keeps the words hosts before 2.57.0 send.
fn activity_status(status: BotStatus) -> &'static str {
    match status {
        BotStatus::Idle => "idle",
        BotStatus::Working => "working",
        BotStatus::NeedsYou => "needsInput",
        BotStatus::Failed => "error",
    }
}

fn activity_payload(rt: &Runtime) -> Value {
    let started_at = rt.started_at.map(|ms| ms as f64 / 1000.0 - SWIFT_REFERENCE_EPOCH);
    let terminal = matches!(rt.status, BotStatus::Idle | BotStatus::Failed);
    let timestamp = crate::store::now_ms() / 1000;
    json!({
        "event": if terminal { "end" } else { "update" },
        "timestamp": timestamp,
        "staleDate": timestamp + 15 * 60,
        "contentState": {"status": activity_status(rt.status), "activity": "", "startedAt": started_at},
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::calls::context::tests::{bot, hub};
    use crate::store::{EntryKind, Lane};

    #[test]
    fn only_notifications_the_relay_accepted_count_as_pushed() {
        let notifications = vec![json!({"ticket": "a"}), json!({"ticket": "b"}), json!({"ticket": "c"})];
        let (accepted, mut accepted_sent) = crate::analytics::Pending::probe();
        let (rejected, mut rejected_sent) = crate::analytics::Pending::probe();
        let (gone, mut gone_sent) = crate::analytics::Pending::probe();
        let reply = json!({"results": [
            {"index": 0, "status": 200},
            {"index": 1, "status": 500},
            {"index": 2, "status": 410},
        ]});
        record_batch_results(&notifications, &reply, vec![Some(accepted), Some(rejected), Some(gone)]);
        assert!(accepted_sent());
        assert!(!rejected_sent());
        assert!(!gone_sent());
        GONE.locked().retain(|t| t != "c");
    }

    #[test]
    fn the_workers_dev_relay_is_reached_on_its_custom_domain() {
        assert_eq!(reachable_relay(WORKERS_DEV_RELAY.to_owned()), RELAY);
        assert_eq!(reachable_relay("https://relay.example.com".to_owned()), "https://relay.example.com");
    }

    #[test]
    fn a_sealed_alert_fits_the_relay_payload_with_its_x_wing_ciphertext() {
        let face = json!({"id": "b", "kind": "group", "members": vec!["m"; 40], "name": "n".repeat(60)});
        let full = json!({"title": "t".repeat(80), "subtitle": "s", "body": "長".repeat(133), "faces": vec![face; 4]});
        let (text, cut) = fit(full.clone());
        assert_eq!(cut, Some(Trim::Faces), "the faces go first");
        assert!(text.len() <= SEALED_MAX && text.contains(&"長".repeat(133)), "the body stays whole");

        let escaped = json!({"title": "t", "subtitle": "s", "body": "\u{1}".repeat(400)});
        let (text, cut) = fit(escaped);
        assert_eq!(cut, Some(Trim::Body));
        assert!(text.len() <= SEALED_MAX);
        // Binary search keeps ~200 escaped chars rather than collapsing the whole body to "…".
        let kept: Value = serde_json::from_str(&text).unwrap();
        assert!(kept["body"].as_str().unwrap().chars().count() > 150);

        let small = json!({"title": "t", "subtitle": "s", "body": "b"});
        assert_eq!(fit(small.clone()), (small.to_string(), None));

        // The worst whole payload: sealed at the budget, plus a workflow alert's ids and the relay's own fields.
        let sealed = crypto::b64(&vec![0u8; SEALED_MAX + crypto::PUSH_OVERHEAD]);
        let id = "x".repeat(64);
        let payload = json!({"aps": {"alert": {"title": "Codync", "body": "Response needed"}, "mutable-content": 1,
            "thread-id": format!("{}:{id}", "c".repeat(22)), "category": "needsInput"},
            "botId": id, "computerId": "c".repeat(22), "ctx": id, "threadId": id, "workflowId": id, "stepId": id,
            "nodeId": id, "runId": id, "sealed": sealed});
        assert!(payload.to_string().len() < 4096, "{} bytes", payload.to_string().len());
    }

    #[test]
    fn an_alert_seals_what_waits_on_the_user_and_the_unread_total() {
        let hub = hub();
        let card = json!({"status": "pending", "title": "Run it?"});
        // A reply and no card; a card; a card in a hidden bot's chat; a card in the threads without a bot.
        let replied = bot("b1", "Bot", "/tmp");
        let asks = bot("b2", "Asks", "/tmp");
        let hidden = BotConfig { hidden: true, ..bot("b3", "Hidden", "/tmp") };
        let plain = BotConfig { hidden: true, plain: true, ..bot("b4", "No bot", "/tmp") };
        for cfg in [&replied, &asks, &hidden, &plain] {
            hub.store.save_bot(cfg).unwrap();
        }
        hub.store
            .insert_entry(&Lane::main("b1"), EntryKind::Agent, 1, &json!({"text": "done", "final": true}))
            .unwrap();
        for id in ["b2", "b3", "b4"] {
            hub.store.insert_entry(&Lane::main(id), EntryKind::Permission, 1, &card).unwrap();
        }
        let secret =
            sealed_alert(&hub, &replied, None, Words::Theirs("Bot"), "Task complete", Words::Ours("Finished."));
        assert_eq!(secret["waiting"], 2, "the shown bot's card and the one without a bot");
        assert_eq!(secret["unread"], 2, "the reply and the shown bot's card, for older apps");
        assert_eq!(secret["title"], "Bot");
        assert_eq!(secret["ours"], json!(["body"]), "a phone translates what Codync says, never a name");
        assert_eq!(secret["faces"][0]["id"], "b1");
    }

    #[test]
    fn a_threads_face_is_its_bots() {
        let hub = hub();
        let owner = bot("b1", "Bot", "/tmp");
        let thread = crate::chat::work::as_side(&owner, owner.clone(), "thread-1".into(), 0);
        assert_eq!(faces(&hub, &thread, None)[0]["id"], "b1");
    }

    #[test]
    fn alert_records_past_their_gap_are_dropped() {
        let table = Mutex::default();
        assert!(!throttled_in(&table, ("s1".into(), AlertKind::Done), Duration::ZERO));
        assert!(!throttled_in(&table, ("s2".into(), AlertKind::Done), Duration::ZERO));
        assert_eq!(table.locked().len(), 1);
    }

    #[test]
    fn a_workflow_alert_names_its_workflow() {
        let bot = bot("b1", "Bot", "/tmp");
        let link = WorkflowLink { workflow: "w1".into(), run: None, step: "s1".into(), node: String::new() };
        let alert = |body, kind, link| {
            alert_event(&bot, Words::Theirs("Flow"), Words::Theirs(body), kind, AlertSource::Card, None, link)
        };
        assert_eq!(alert("Ship it?", AlertKind::NeedsInput, Some(&link))["alert"]["workflowId"], "w1");
        assert!(alert("done", AlertKind::Done, None)["alert"].get("workflowId").is_none());
    }

    #[test]
    fn activity_failure_ends_with_error_and_never_includes_task_text() {
        let payload = activity_payload(&Runtime {
            status: BotStatus::Failed,
            activity: "secret file".into(),
            ..Runtime::default()
        });
        assert_eq!(payload["event"], "end");
        assert_eq!(payload["contentState"]["status"], "error");
        assert_eq!(payload["contentState"]["activity"], "");
    }

    #[test]
    fn waiting_for_input_stays_live_with_a_freshness_deadline() {
        let payload = activity_payload(&Runtime {
            status: BotStatus::NeedsYou,
            started_at: Some(978_307_201_000),
            ..Runtime::default()
        });
        assert_eq!(payload["event"], "update");
        assert_eq!(payload["contentState"]["startedAt"], 1.0);
        assert_eq!(payload["staleDate"].as_i64().unwrap() - payload["timestamp"].as_i64().unwrap(), 900);
    }

    #[test]
    fn levels_filter_completed_work_but_always_allow_input_and_failures() {
        use NotificationLevel::{All, Important, Needed};
        for source in [
            AlertSource::Reply,
            AlertSource::Report,
            AlertSource::Workflow,
            AlertSource::Routine,
            AlertSource::FollowUp,
            AlertSource::Continuation,
            AlertSource::Unprompted,
            AlertSource::Card,
        ] {
            for level in [All, Important, Needed] {
                assert!(allows_alert(level, AlertKind::NeedsInput, source), "{level:?} {source:?}");
                assert!(allows_alert(level, AlertKind::Failed, source), "{level:?} {source:?}");
            }
            let waited = matches!(source, AlertSource::Reply | AlertSource::Report | AlertSource::Workflow);
            assert!(allows_alert(All, AlertKind::Done, source), "{source:?}");
            assert_eq!(allows_alert(Important, AlertKind::Done, source), waited, "{source:?}");
            assert!(!allows_alert(Needed, AlertKind::Done, source), "{source:?}");
        }
    }

    const NAME: Words = Words::Theirs("Bot");
    const DONE: Words = Words::Theirs("Done.");

    /// The relay's requests, answered one at a time.
    async fn relay(hub: &Hub) -> tokio::sync::mpsc::UnboundedReceiver<Value> {
        use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("a free port");
        let url = format!("http://{}", listener.local_addr().expect("its address"));
        hub.store.kv_set("relay_url", &url).expect("the relay is saved");
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                let mut request = Vec::new();
                let mut chunk = [0; 4096];
                while let Ok(n) = socket.read(&mut chunk).await {
                    request.extend_from_slice(&chunk[..n]);
                    let body = request.windows(4).position(|w| w == b"\r\n\r\n").map(|at| &request[at + 4..]);
                    if let Some(body) = body.and_then(|b| serde_json::from_slice::<Value>(b).ok()) {
                        let _ = tx.send(body);
                        break;
                    }
                    if n == 0 {
                        break;
                    }
                }
                // Closed after each answer: a pooled connection the mock already dropped would lose the next push.
                let _ = socket.write_all(b"HTTP/1.1 200 OK\r\nconnection: close\r\ncontent-length: 2\r\n\r\n{}").await;
            }
        });
        rx
    }

    async fn next(pushes: &mut tokio::sync::mpsc::UnboundedReceiver<Value>) -> Value {
        tokio::time::timeout(Duration::from_secs(10), pushes.recv()).await.expect("in time").expect("pushed")
    }

    #[tokio::test]
    async fn only_the_phone_that_just_read_this_chat_skips_its_push() {
        use crate::api::{devices::Caller, dispatch, events_stream};

        let hub = hub();
        let mut pushes = relay(&hub).await;
        let chat = bot("reading", "Chat", "/work");
        hub.store.save_bot(&chat).expect("saved");
        for key in ["one", "two"] {
            hub.store.add_push_ticket(key, key, None, None, "Phone", None).expect("ticket");
        }
        let caller = Caller::Device { key: "one".into(), scopes: vec![crate::store::Scope::Control] };
        let open = || events_stream(&hub, 0, Some("ios"), &caller).expect("events");
        let first = open();
        let second = open();
        let read = async || {
            dispatch(&hub, &caller, "markRead", json!({"botId": chat.id})).await.expect("read");
        };
        let alert = |bot: &BotConfig, kind| notify(&hub, bot, None, NAME, DONE, kind, AlertSource::Reply, None);
        let both = |batch: Value| {
            let notices = &batch["notifications"];
            assert_eq!(notices[0]["ticket"], "one");
            assert_eq!(notices[1]["ticket"], "two");
            assert!(notices[0]["alert"].is_object() && notices[1]["alert"].is_object());
        };
        read().await;
        drop(first);
        alert(&chat, AlertKind::Done);
        let batch = next(&mut pushes).await;
        assert_eq!(batch["notifications"][0], json!({"ticket": "one", "deduplicateOnly": true}));
        assert_eq!(batch["notifications"][1]["ticket"], "two");
        assert!(batch["notifications"][1]["alert"].is_object());
        alert(&bot("elsewhere", "Elsewhere", "/work"), AlertKind::Done);
        both(next(&mut pushes).await);

        // A half-open socket stays subscribed but sends no further receipts.
        tokio::time::pause();
        tokio::time::advance(Duration::from_secs(10)).await;
        tokio::time::resume();
        alert(&chat, AlertKind::NeedsInput);
        both(next(&mut pushes).await);
        read().await;
        drop(second);
        alert(&chat, AlertKind::Failed);
        both(next(&mut pushes).await);
    }

    #[tokio::test]
    async fn each_phone_hears_an_alert_at_its_own_level_and_a_bots_level_beats_it() {
        use NotificationLevel::{All, Important, Needed};
        let hub = hub();
        let mut pushes = relay(&hub).await;
        for (ticket, level) in [("important", Some(Important)), ("old-app", None), ("needed", Some(Needed))] {
            hub.store.add_push_ticket(ticket, ticket, None, None, "Phone", level).expect("registered");
        }
        let tickets = |batch: Value| {
            batch["notifications"]
                .as_array()
                .expect("a batch")
                .iter()
                .filter(|n| n["deduplicateOnly"] != true)
                .map(|n| {
                    assert!(n.get("silent").is_none());
                    n["ticket"].as_str().expect("ticket").to_owned()
                })
                .collect::<Vec<_>>()
        };
        let mut b = bot("level-1", "Bot", "/tmp");
        notify(&hub, &b, None, NAME, DONE, AlertKind::Done, AlertSource::Routine, None);
        let batch = next(&mut pushes).await;
        assert_eq!(batch["notifications"][0], json!({"ticket": "important", "deduplicateOnly": true}));
        assert_eq!(batch["notifications"][2], json!({"ticket": "needed", "deduplicateOnly": true}));
        assert_eq!(tickets(batch), ["old-app"]);

        b.id = "level-2".into();
        notify(&hub, &b, None, NAME, DONE, AlertKind::Done, AlertSource::Reply, None);
        assert_eq!(tickets(next(&mut pushes).await), ["important", "old-app"]);

        b.id = "level-3".into();
        b.notification_level = Some(All);
        notify(&hub, &b, None, NAME, DONE, AlertKind::Done, AlertSource::Routine, None);
        assert_eq!(tickets(next(&mut pushes).await), ["important", "old-app", "needed"]);

        b.id = "level-4".into();
        b.notification_level = Some(Needed);
        notify(&hub, &b, None, NAME, DONE, AlertKind::Done, AlertSource::Reply, None);
        assert!(tokio::time::timeout(Duration::from_millis(500), pushes.recv()).await.is_err());
    }
}
