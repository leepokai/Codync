//! Events outside API calls: the host's own start (and a cloud computer's keeper and sleep), a phone added, a phone
//! connecting.

use super::{Analytics, Event, capture, platform, platform_of};
use crate::LockExt as _;
use crate::hub::Hub;
use crate::remote::pairing_requests::Answer;
use serde_json::{Map, Value};

/// The version this host last started as (`host_started.updated_from`); empty when the install
/// was just made and hasn't started yet (`open_store`).
pub const KV_STARTED: &str = "analytics_version";

/// How a phone was added (`device_paired`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Via {
    /// A pairing code redeemed.
    Qr,
    /// An account access request approved.
    Account,
}

/// `host_started`, once per start of the host; `service`: run by launchd, systemd or Windows' runner.
/// `loopback`: listening on this computer only (`install --bind 127.0.0.1`).
pub fn host_started(hub: &Hub, service: bool, loopback: bool) {
    let version = env!("CARGO_PKG_VERSION");
    let p = started(hub.store.kv_get(KV_STARTED).as_deref(), version, service, loopback);
    if let Err(e) = hub.store.kv_set(KV_STARTED, version) {
        tracing::warn!(error = format!("{e:#}"), "couldn't save the version this host started as");
    }
    capture(hub, Event::HostStarted, p);
}

/// `host_started`'s properties, from the version the host last started as (`None`: a host
/// from before this was kept, which is neither new nor known to have changed).
fn started(last: Option<&str>, version: &str, service: bool, loopback: bool) -> Map<String, Value> {
    let mut p = Map::new();
    p.insert("first_run".into(), (last == Some("")).into());
    if let Some(from) = last.filter(|v| !v.is_empty() && *v != version) {
        p.insert("updated_from".into(), from.into());
    }
    p.insert("service".into(), service.into());
    p.insert("loopback".into(), loopback.into());
    p
}

/// How a Codync Cloud computer's keeper stood when its host started (`cloud_keeper_checked`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeeperState {
    /// It had its vault key.
    Unlocked,
    /// Still waiting for its key from the Codync cloud after the host's short wait.
    Locked,
    /// Nothing listening on its socket.
    Missing,
}

/// When the host reads the login shell's PATH for its agents.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PathStage {
    /// As the host starts.
    Startup,
    /// After an install, or a client's `refreshBackends`.
    Refresh,
}

/// `login_path_unreadable` (and a warning) when `state` says the login shell's PATH couldn't be read.
pub fn login_path_checked(hub: &Hub, state: codync_agent::backends::LoginPath, stage: PathStage) {
    if state == codync_agent::backends::LoginPath::Read {
        return;
    }
    tracing::warn!(?stage, "couldn't read the login shell's PATH: agents may miss the user's tools");
    let stage = match stage {
        PathStage::Startup => "startup",
        PathStage::Refresh => "refresh",
    };
    let mut p = Map::new();
    p.insert("stage".into(), stage.into());
    capture(hub, Event::LoginPathUnreadable, p);
}

/// `cloud_keeper_checked`, once per start of a cloud computer's host: how its keeper stood, and whether `sudo` still
/// worked for its agents (which would leave the keeper's secrets open to them).
pub fn cloud_keeper_checked(hub: &Hub, state: KeeperState, sudo: bool) {
    let state = match state {
        KeeperState::Unlocked => "unlocked",
        KeeperState::Locked => "locked",
        KeeperState::Missing => "missing",
    };
    capture(
        hub,
        Event::CloudKeeperChecked,
        Map::from_iter([("state".into(), state.into()), ("sudo".into(), sudo.into())]),
    );
}

/// What came of a cloud computer's host asking the cloud to put it to sleep (`cloud_sleep_asked`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SleepOutcome {
    /// The cloud took it: the machine stops.
    Asleep,
    /// The cloud answered with an update to install instead.
    Update,
    /// Refused while a device is connected.
    InUse,
    /// Any other error.
    Failed,
}

/// `cloud_sleep_asked`: an idle cloud computer's host asked to sleep; `routine`: to be woken for its next routine.
pub fn cloud_sleep_asked(hub: &Hub, outcome: SleepOutcome, routine: bool) {
    let outcome = match outcome {
        SleepOutcome::Asleep => "asleep",
        SleepOutcome::Update => "update",
        SleepOutcome::InUse => "in_use",
        SleepOutcome::Failed => "failed",
    };
    capture(
        hub,
        Event::CloudSleepAsked,
        Map::from_iter([("outcome".into(), outcome.into()), ("routine".into(), routine.into())]),
    );
}

/// How a phone stands with this computer's account after pairing (`device_paired`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PairedAccount {
    /// In the computer's account, or the computer joined the phone's.
    Joined,
    /// Signed in, and the computer stayed out of its account.
    PhoneOnly,
    /// A phone with no account.
    SignedOut,
}

impl PairedAccount {
    /// From whether the phone is signed in, and what the computer answered if it asked (in the phone's account, it
    /// doesn't).
    pub fn of(signed_in: bool, answer: Option<Answer>) -> Self {
        match (signed_in, answer) {
            (false, _) => Self::SignedOut,
            (true, Some(Answer::PhoneOnly)) => Self::PhoneOnly,
            (true, _) => Self::Joined,
        }
    }
}

/// `device_paired`: a phone was added to this computer.
pub fn device_paired(hub: &Hub, via: Via, device_platform: &str, automatic: bool, account: PairedAccount) {
    let mut p = Map::new();
    p.insert("via".into(), (if via == Via::Qr { "qr" } else { "account" }).into());
    p.insert("platform".into(), platform(device_platform).into());
    p.insert("automatic".into(), automatic.into());
    let account = match account {
        PairedAccount::Joined => "joined",
        PairedAccount::PhoneOnly => "phone_only",
        PairedAccount::SignedOut => "signed_out",
    };
    p.insert("account".into(), account.into());
    capture(hub, Event::DevicePaired, p);
}

/// `phone_connected`: a paired phone opened a channel, counted once per phone per UTC day. `relayed`: it came through
/// a relay rather than over Wi-Fi or Tailscale.
pub fn phone_connected(hub: &Hub, key: &str, relayed: bool) {
    if !hub.analytics.first_today(key, chrono::Utc::now().date_naive()) {
        return;
    }
    let mut p = Map::new();
    p.insert("platform".into(), platform_of(hub, key).into());
    p.insert("route".into(), (if relayed { "relay" } else { "direct" }).into());
    capture(hub, Event::PhoneConnected, p);
}

/// `channel_handshake_failed`: a device's `hello` got no `welcome`, counted once per device and reason per UTC day.
pub fn handshake_failed(hub: &Hub, key: &str, reason: crate::remote::channel::HandshakeFailure) {
    if !hub.analytics.first_today(&format!("handshake:{}:{key}", reason.as_str()), chrono::Utc::now().date_naive()) {
        return;
    }
    let mut p = Map::new();
    p.insert("reason".into(), reason.as_str().into());
    p.insert("platform".into(), platform_of(hub, key).into());
    capture(hub, Event::ChannelHandshakeFailed, p);
}

/// `push_trimmed`: a sealed notification had to drop faces or trim its body to stay within the 4 KiB payload budget.
pub fn push_trimmed(hub: &Hub, cut: crate::remote::push::Trim) {
    let mut p = Map::new();
    p.insert("cut".into(), cut.as_str().into());
    capture(hub, Event::PushTrimmed, p);
}

/// `join_from_phone_answered`: the computer answered a paired phone's Add to account.
pub fn join_from_phone_answered(hub: &Hub, approved: bool) {
    let mut p = Map::new();
    p.insert("outcome".into(), (if approved { "approved" } else { "declined" }).into());
    capture(hub, Event::JoinFromPhoneAnswered, p);
}

/// Where advertising on the local network failed (`discovery_failed`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiscoveryStage {
    Start,
    Update,
}

/// `discovery_failed`: a computer in no account couldn't advertise on the local network.
pub fn discovery_failed(hub: &Hub, stage: DiscoveryStage) {
    let mut p = Map::new();
    p.insert("stage".into(), (if stage == DiscoveryStage::Start { "start" } else { "update" }).into());
    capture(hub, Event::DiscoveryFailed, p);
}

/// What triggered a relay probe or timeout (`relay_probe`'s `trigger`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RelayProbeTrigger {
    Connect,
    Periodic,
    Wake,
}

/// Outcome of a relay connection timeout, periodic keepalive failure, or sleep/wake probe.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RelayProbeOutcome {
    Answered,
    ConnectTimeout,
    SendTimeout,
    ReplyTimeout,
    SilentTimeout,
}

/// `relay_probe`: privacy-safe outcome for relay connect/keepalive timeouts and sleep/wake probes
/// (never includes relay URLs, tokens, or error messages).
pub fn relay_probe(
    hub: &Hub,
    trigger: RelayProbeTrigger,
    outcome: RelayProbeOutcome,
    kind: crate::remote::cloud::RelayKind,
) {
    let trigger = match trigger {
        RelayProbeTrigger::Connect => "connect",
        RelayProbeTrigger::Periodic => "periodic",
        RelayProbeTrigger::Wake => "wake",
    };
    let outcome = match outcome {
        RelayProbeOutcome::Answered => "answered",
        RelayProbeOutcome::ConnectTimeout => "connect_timeout",
        RelayProbeOutcome::SendTimeout => "send_timeout",
        RelayProbeOutcome::ReplyTimeout => "reply_timeout",
        RelayProbeOutcome::SilentTimeout => "silent_timeout",
    };
    let relay = match kind {
        crate::remote::cloud::RelayKind::Codync => "codync",
        crate::remote::cloud::RelayKind::Private => "private",
    };
    let mut p = Map::new();
    p.insert("trigger".into(), trigger.into());
    p.insert("outcome".into(), outcome.into());
    p.insert("relay".into(), relay.into());
    capture(hub, Event::RelayProbe, p);
}

impl Analytics {
    /// Whether `phone` connects for the first time on `day`. Memory only: a restart may count one more.
    fn first_today(&self, phone: &str, day: chrono::NaiveDate) -> bool {
        self.phones.locked().insert(phone.to_owned(), day) != Some(day)
    }
}

/// `remote_screen_finished`: how a viewer's screen session ended, on which client, and the session's
/// [`EndedViewer::fields`](crate::screen::EndedViewer::fields) (never an address).
pub fn remote_screen_finished(hub: &Hub, key: &str, ended: &crate::screen::EndedViewer) {
    let mut p = ended.fields();
    p.insert("platform".into(), platform_of(hub, key).into());
    capture(hub, Event::RemoteScreenFinished, p);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analytics::tests::queued;
    use serde_json::json;

    #[test]
    fn a_pairing_says_how_the_phone_stands_with_the_account() {
        assert_eq!(PairedAccount::of(false, Some(Answer::PhoneOnly)), PairedAccount::SignedOut);
        assert_eq!(PairedAccount::of(true, Some(Answer::PhoneOnly)), PairedAccount::PhoneOnly);
        assert_eq!(PairedAccount::of(true, Some(Answer::Join)), PairedAccount::Joined);
        assert_eq!(PairedAccount::of(true, None), PairedAccount::Joined, "the computer is in the phone's account");
    }

    #[test]
    fn a_phone_counts_once_a_day() {
        let store = crate::store::Store::open(std::path::Path::new(":memory:")).unwrap();
        let a = Analytics::load(&store);
        let day = chrono::NaiveDate::from_ymd_opt(2026, 10, 19).unwrap();
        let next = day.succ_opt().unwrap();
        assert!(a.first_today("k1", day));
        assert!(!a.first_today("k1", day), "reconnecting the same day");
        assert!(a.first_today("k2", day), "another phone");
        assert!(a.first_today("k1", next), "the next day");
        assert!(!a.first_today("k1", next));
    }

    #[test]
    fn a_start_says_whether_it_is_new_or_updated() {
        let p = |last, service| Value::Object(started(last, "2.20.0", service, false));
        assert_eq!(p(Some(""), true), json!({"first_run": true, "service": true, "loopback": false}));
        assert_eq!(
            p(Some("2.19.3"), false),
            json!({"first_run": false, "updated_from": "2.19.3", "service": false, "loopback": false})
        );
        assert_eq!(p(Some("2.20.0"), true), json!({"first_run": false, "service": true, "loopback": false}));
        assert_eq!(
            p(None, true),
            json!({"first_run": false, "service": true, "loopback": false}),
            "a host from before this was kept"
        );
        assert_eq!(started(None, "2.20.0", true, true)["loopback"], json!(true));
    }

    #[test]
    fn an_unreadable_login_path_is_reported_with_its_stage() {
        use codync_agent::backends::LoginPath;
        let sent = queued(|hub| {
            login_path_checked(hub, LoginPath::Read, PathStage::Startup);
            login_path_checked(hub, LoginPath::Unreadable, PathStage::Startup);
            login_path_checked(hub, LoginPath::Unreadable, PathStage::Refresh);
        });
        let own = |e: &Value| json!({"event": e["event"], "stage": e["properties"]["stage"]});
        assert_eq!(
            sent.iter().map(own).collect::<Vec<_>>(),
            [
                json!({"event": "login_path_unreadable", "stage": "startup"}),
                json!({"event": "login_path_unreadable", "stage": "refresh"}),
            ]
        );
    }

    #[test]
    fn a_cloud_computer_reports_its_keeper_and_sudo_once_per_start() {
        let sent = queued(|hub| {
            cloud_keeper_checked(hub, KeeperState::Missing, true);
            cloud_keeper_checked(hub, KeeperState::Unlocked, false);
            cloud_keeper_checked(hub, KeeperState::Locked, false);
        });
        let own = |e: &Value| json!({"event": e["event"], "state": e["properties"]["state"], "sudo": e["properties"]["sudo"]});
        assert_eq!(
            sent.iter().map(own).collect::<Vec<_>>(),
            [
                json!({"event": "cloud_keeper_checked", "state": "missing", "sudo": true}),
                json!({"event": "cloud_keeper_checked", "state": "unlocked", "sudo": false}),
                json!({"event": "cloud_keeper_checked", "state": "locked", "sudo": false}),
            ]
        );
        // Nothing else of its own: no slot, URL or secret, only the properties every host event carries.
        let mut keys: Vec<&str> = sent[0]["properties"].as_object().unwrap().keys().map(String::as_str).collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            [
                "$lib",
                "$os",
                "$process_person_profile",
                "$session_id",
                "app_version",
                "arch",
                "computer",
                "env",
                "state",
                "sudo"
            ]
        );
    }

    #[test]
    fn a_cloud_computer_reports_what_came_of_asking_to_sleep() {
        let sent = queued(|hub| {
            cloud_sleep_asked(hub, SleepOutcome::Asleep, true);
            cloud_sleep_asked(hub, SleepOutcome::Update, false);
            cloud_sleep_asked(hub, SleepOutcome::InUse, false);
            cloud_sleep_asked(hub, SleepOutcome::Failed, true);
        });
        let own = |e: &Value| json!({"event": e["event"], "outcome": e["properties"]["outcome"], "routine": e["properties"]["routine"]});
        assert_eq!(
            sent.iter().map(own).collect::<Vec<_>>(),
            [
                json!({"event": "cloud_sleep_asked", "outcome": "asleep", "routine": true}),
                json!({"event": "cloud_sleep_asked", "outcome": "update", "routine": false}),
                json!({"event": "cloud_sleep_asked", "outcome": "in_use", "routine": false}),
                json!({"event": "cloud_sleep_asked", "outcome": "failed", "routine": true}),
            ]
        );
    }

    #[test]
    fn relay_probe_reports_only_privacy_safe_enum_fields() {
        use crate::remote::cloud::RelayKind;
        let sent = queued(|hub| {
            relay_probe(hub, RelayProbeTrigger::Wake, RelayProbeOutcome::Answered, RelayKind::Codync);
            relay_probe(hub, RelayProbeTrigger::Wake, RelayProbeOutcome::ReplyTimeout, RelayKind::Private);
            relay_probe(hub, RelayProbeTrigger::Connect, RelayProbeOutcome::ConnectTimeout, RelayKind::Codync);
        });
        let own = |e: &Value| {
            json!({
                "event": e["event"],
                "trigger": e["properties"]["trigger"],
                "outcome": e["properties"]["outcome"],
                "relay": e["properties"]["relay"],
            })
        };
        assert_eq!(
            sent.iter().map(own).collect::<Vec<_>>(),
            [
                json!({"event": "relay_probe", "trigger": "wake", "outcome": "answered", "relay": "codync"}),
                json!({"event": "relay_probe", "trigger": "wake", "outcome": "reply_timeout", "relay": "private"}),
                json!({"event": "relay_probe", "trigger": "connect", "outcome": "connect_timeout", "relay": "codync"}),
            ]
        );
        let mut keys: Vec<&str> = sent[0]["properties"].as_object().unwrap().keys().map(String::as_str).collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            [
                "$lib",
                "$os",
                "$process_person_profile",
                "$session_id",
                "app_version",
                "arch",
                "computer",
                "env",
                "outcome",
                "relay",
                "trigger",
            ]
        );
    }
}
