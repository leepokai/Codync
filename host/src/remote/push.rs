//! Push via the Codync relay (it holds the APNs key; the host only holds opaque
//! per-device tickets the relay issued to the phone).
//!
//! Alerts cover completion, input requests, and failures;
//! none are sent while the phone app is connected (it's in the foreground).

use crate::LockExt;
use crate::hub::{BotStatus, Hub, Runtime};
use crate::remote::crypto;
use crate::store::BotConfig;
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

fn post(url: String, body: Value) {
    tokio::spawn(async move {
        match crate::http().post(&url).json(&body).timeout(Duration::from_secs(10)).send().await {
            Ok(r) if r.status().is_success() => {
                if let Some(notifications) = body["notifications"].as_array() {
                    match r.json::<Value>().await {
                        Ok(reply) => record_batch_results(notifications, &reply),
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

fn record_batch_results(notifications: &[Value], reply: &Value) {
    for result in reply["results"].as_array().into_iter().flatten() {
        let Some(index) = result["index"].as_u64().and_then(|index| usize::try_from(index).ok()) else { continue };
        let Some(ticket) = notifications.get(index).and_then(|item| item["ticket"].as_str()) else { continue };
        if result["status"] == 410 || result["superseded"] == true {
            GONE.locked().push(ticket.to_owned());
        } else if result["status"] != 200 {
            tracing::warn!(status = ?result["status"], "relay rejected a batched notification");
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

/// An alert's title and body as a phone's push and a desktop notification show them: cut to fit.
fn alert_text(title: &str, body: &str) -> (String, String) {
    (codync_agent::acp::truncate(title, 80), codync_agent::acp::truncate(body, 400))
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
fn sealed_alert(hub: &Hub, bot: &BotConfig, from: Option<&str>, title: &str, subtitle: &str, body: &str) -> Value {
    let (title, body) = alert_text(title, body);
    let subtitle = codync_agent::acp::truncate(subtitle, 80);
    let mut secret = json!({"title": title, "subtitle": subtitle, "body": body});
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
fn alert_event(bot: &BotConfig, title: &str, body: &str, kind: AlertKind, link: Option<&WorkflowLink>) -> Value {
    let (title, body) = alert_text(title, body);
    let mut alert = json!({"botId": bot.owner(), "kind": kind, "title": title, "body": body});
    if bot.is_thread() {
        alert["threadId"] = bot.id.clone().into();
    }
    if let Some(link) = link {
        alert["workflowId"] = link.workflow.clone().into();
    }
    json!({"type": "alert", "alert": alert})
}

/// Whether `bot`'s alerts are off. A box thread's follow its bot (a thread's own `notify` is off: the cards it raises
/// in a chat alert as that chat's); the box of threads without a bot is hidden and has none of its own, but its
/// threads are the user's and alert.
fn muted(hub: &Hub, bot: &BotConfig) -> bool {
    if !bot.in_box() {
        return bot.notify == Some(false) || (bot.hidden && !bot.plain);
    }
    match hub.store.bot(bot.owner()) {
        Ok(Some(owner)) => !owner.config.plain && (owner.config.notify == Some(false) || owner.config.hidden),
        Ok(None) => true,
        Err(error) => {
            tracing::warn!(error = format!("{error:#}"), "couldn't read a thread's bot for its alert");
            true
        }
    }
}

/// `bot` is the chat the alert opens; `from` is the member bot speaking when that chat is a group.
pub fn notify(
    hub: &Hub,
    bot: &BotConfig,
    from: Option<&str>,
    title: &str,
    body: &str,
    kind: AlertKind,
    link: Option<&WorkflowLink>,
) {
    purge_dead_tickets(hub);
    if muted(hub, bot) {
        return;
    }
    // Only a thread the user started alerts: one a bot started shows its status mark and nothing else
    // ([notification dots](../../../docs/design/notification-dots.md)).
    if bot.in_box() && !crate::chat::work::user_started(&hub.store, bot) {
        let properties = json!({"kind": kind});
        let properties = properties.as_object().cloned().unwrap_or_default();
        crate::analytics::capture(hub, crate::analytics::Event::ThreadAlertSkipped, properties);
        return;
    }
    // A workflow step's alerts are throttled per step, so two steps of one bot both arrive.
    let repeated = match link {
        Some(link) => throttled_in(&WORKFLOW_SENT, (link.step.clone(), kind), ALERT_GAP),
        None => throttled((bot.id.clone(), kind)),
    };
    if repeated {
        return;
    }
    // Live only (no rev, so no catch-up replays it): a desktop app shows it if its user turned that on.
    let _ = hub.events.send(alert_event(bot, title, body, kind, link));
    if hub.phone_connected() {
        return;
    }
    let Some(relay) = relay_url(hub) else { return };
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
    for t in hub.store.push_tickets() {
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
        notifications.push(json!({
            "ticket": t.ticket,
            "alert": {"title": "Codync", "body": generic},
            "mutableContent": true,
            "threadId": format!("{computer_id}:{}", bot.id),
            "category": kind,
            "data": data,
        }));
    }
    if !notifications.is_empty() {
        post(format!("{relay}/push-batch"), json!({"notifications": notifications}));
    }
}

/// Live Activities carry only status and dates. Task text stays in the encrypted channel.
pub fn live_activity_update(hub: &Hub, bot_id: &str, rt: &Runtime) {
    purge_dead_tickets(hub);
    let Some(relay) = relay_url(hub) else { return };
    let terminal = matches!(rt.status, BotStatus::Idle | BotStatus::Failed);
    let tickets = if terminal { hub.store.take_activity_tickets(bot_id) } else { hub.store.activity_tickets(bot_id) };
    let activity = activity_payload(rt);
    for ticket in tickets {
        post(format!("{relay}/push"), json!({"ticket": ticket, "liveActivity": activity}));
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
        let secret = sealed_alert(&hub, &replied, None, "Bot", "Task complete", "done");
        assert_eq!(secret["waiting"], 2, "the shown bot's card and the one without a bot");
        assert_eq!(secret["unread"], 2, "the reply and the shown bot's card, for older apps");
        assert_eq!(secret["title"], "Bot");
        assert_eq!(secret["faces"][0]["id"], "b1");
    }

    #[test]
    fn a_threads_face_is_its_bots() {
        let hub = hub();
        let owner = bot("b1", "Bot", "/tmp");
        let thread = crate::chat::work::as_thread(&owner, owner.clone(), "thread-1".into(), 0);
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
        assert_eq!(
            alert_event(&bot, "Flow", "Ship it?", AlertKind::NeedsInput, Some(&link))["alert"]["workflowId"],
            "w1"
        );
        assert!(alert_event(&bot, "Bot", "done", AlertKind::Done, None)["alert"].get("workflowId").is_none());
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
}
