//! Sender profiles: who wrote a message, when several people share one computer's bots (a VM reached over SSH,
//! one account, phones). Off until the computer's owner writes `senders.json` in the host's data folder: a map from a
//! login to a display name, notes, and the person's other logins and paired devices. A loopback client declares its
//! login (`Codync-User`, `send`'s `sender`); a phone or another computer's app is known by the device key its E2E
//! channel proved. With it, each message in a bot's chat carries its sender (`data.sender`) and reaches the agent with
//! a `<message_sender>` tag. A login is attribution, not authentication: every loopback client holds the token.
//! docs/features/sender-profiles.md.

use crate::api::devices::Caller;
use crate::hub::Hub;
use crate::prompt::{Element, Tag};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// The header a loopback client names the person at it with.
pub const HEADER: &str = "codync-user";
/// The environment variable that overrides the login a client declares (a shared account on a VM).
pub const ENV: &str = "CODYNC_USER";

/// One person, as the computer's owner described them.
#[derive(Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(default)]
pub struct Profile {
    /// How the agent should call them.
    pub name: String,
    /// What the agent should know about them (role, preferences), sent with each of their messages.
    pub notes: String,
    /// Other logins that are this person too (their laptop's OS user when it differs from the profile's key).
    pub logins: Vec<String>,
    /// The paired devices that are this person (their phone, another computer's app over the relay), by the key
    /// `codync-host devices` lists.
    pub devices: Vec<String>,
}

/// Who sent a message, as this computer knows them.
#[derive(Clone, Copy, Debug)]
pub enum Origin<'a> {
    /// A loopback client (the desktop app, the terminal UI) and the login it declared.
    Login(&'a str),
    /// A paired device, by the key its E2E channel proved, and the name it gave itself when it paired.
    Device { key: &'a str, name: &'a str },
}

/// What `senders.json` says.
#[derive(Debug, PartialEq, Eq)]
pub enum Profiles {
    /// No file: messages carry no sender.
    Off,
    /// The profiles. A file that can't be read still turns the feature on, with no profiles, so a typo never hides
    /// who wrote a message.
    On(Directory),
}

/// The owner's profiles by login, with each other login and device key they list resolved to its one profile.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Directory {
    profiles: HashMap<String, Profile>,
    /// Each profile's other logins, to that profile's login.
    logins: HashMap<String, String>,
    /// Each profile's device keys, to that profile's login.
    devices: HashMap<String, String>,
}

impl Directory {
    fn new(profiles: HashMap<String, Profile>, path: &Path) -> Self {
        let logins = owners(&profiles, |p| &p.logins, "login", path);
        let devices = owners(&profiles, |p| &p.devices, "device", path);
        Self { profiles, logins, devices }
    }

    /// The profile `login` names: its own first, else the one listing it in `logins`.
    fn by_login(&self, login: &str) -> Option<(&String, &Profile)> {
        self.profiles.get_key_value(login).or_else(|| self.profiles.get_key_value(self.logins.get(login)?.as_str()))
    }

    /// The profile listing the device `key`.
    fn by_device(&self, key: &str) -> Option<(&String, &Profile)> {
        self.profiles.get_key_value(self.devices.get(key)?.as_str())
    }
}

/// Each entry of `list` to the profile that lists it. An entry two profiles list is left out, with a warning: the
/// `HashMap`'s order would pick one at random, and a message is better unnamed than put on the wrong person.
fn owners(
    profiles: &HashMap<String, Profile>,
    list: impl Fn(&Profile) -> &Vec<String>,
    kind: &'static str,
    path: &Path,
) -> HashMap<String, String> {
    let mut owners: HashMap<&str, Vec<&str>> = HashMap::new();
    for (id, profile) in profiles {
        for entry in list(profile).iter().map(|entry| entry.trim()).filter(|entry| !entry.is_empty()) {
            let listed_by = owners.entry(entry).or_default();
            if !listed_by.contains(&id.as_str()) {
                listed_by.push(id);
            }
        }
    }
    owners
        .into_iter()
        .filter_map(|(entry, mut listed_by)| {
            if let [id] = listed_by[..] {
                return Some((entry.to_owned(), id.to_owned()));
            }
            listed_by.sort_unstable();
            let profiles = listed_by.join(", ");
            tracing::warn!(kind, entry, profiles, path = %path.display(), "sender profiles list it twice: ignored");
            None
        })
        .collect()
}

/// The file the owner writes.
pub fn file() -> PathBuf {
    #[cfg(test)]
    if let Some(file) = tests::FILE.with(|file| file.borrow().clone()) {
        return file;
    }
    crate::service::data_dir().join("senders.json")
}

/// Reads `path`, read on each message so an edit applies without a restart.
pub async fn load(path: &Path) -> Profiles {
    match tokio::fs::read_to_string(path).await {
        Ok(text) => parse(&text, path),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Profiles::Off,
        Err(e) => {
            tracing::warn!(error = format!("{e:#}"), path = %path.display(), "couldn't read sender profiles");
            Profiles::On(Directory::default())
        }
    }
}

fn parse(text: &str, path: &Path) -> Profiles {
    match serde_json::from_str(text) {
        Ok(profiles) => Profiles::On(Directory::new(profiles, path)),
        Err(e) => {
            tracing::warn!(error = format!("{e:#}"), path = %path.display(), "invalid sender profiles");
            Profiles::On(Directory::default())
        }
    }
}

/// `login` if it is one a client may declare: a short user name, nothing a header or a prompt could trip on.
pub fn checked(login: &str) -> Option<&str> {
    let login = login.trim();
    let ok = !login.is_empty()
        && login.len() <= 64
        && login.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b'@'));
    ok.then_some(login)
}

/// The login this process declares: `CODYNC_USER`, else the OS user's (the terminal UI).
pub fn own_login() -> Option<String> {
    [ENV, "USER", "USERNAME"]
        .iter()
        .find_map(|key| std::env::var(key).ok().as_deref().and_then(checked).map(str::to_owned))
}

/// The sender of a message `caller` sends (`data.sender`), or `None` while the feature is off: a loopback client by
/// the login it declared (`declared`), a paired device by its key. A device's own `declared` is never taken: its key
/// already says who it is.
pub fn of_caller(hub: &Hub, profiles: &Profiles, caller: &Caller, declared: Option<&str>) -> Option<Value> {
    match (profiles, caller) {
        (Profiles::Off, _) | (_, Caller::Pairing { .. }) => None,
        (_, Caller::Local) => sender(profiles, Origin::Login(declared?)),
        (_, Caller::Device { key, .. }) => {
            let device = hub.store.device(key)?;
            sender(profiles, Origin::Device { key, name: &device.name })
        }
    }
}

/// The sender a message from `origin` carries, or `None` while the feature is off. A login or a device without a
/// profile is still named: by its login, or by the device's own name.
pub fn sender(profiles: &Profiles, origin: Origin) -> Option<Value> {
    let Profiles::On(directory) = profiles else { return None };
    let (mut sender, profile) = match origin {
        Origin::Login(login) => {
            let login = checked(login)?;
            let profile = directory.by_login(login);
            (json!({"login": profile.map_or(login, |(key, _)| key.as_str())}), profile)
        }
        Origin::Device { key, name } => {
            let profile = directory.by_device(key);
            let name: String = name.trim().chars().filter(|c| !c.is_control()).take(64).collect();
            let mut sender = json!({"device": if name.is_empty() { "a paired device" } else { &name }});
            if let Some((login, _)) = profile {
                sender["login"] = login.as_str().into();
            }
            (sender, profile)
        }
    };
    if let Some((_, profile)) = profile {
        // The owner's file names this person, whatever the profile holds (what analytics counts).
        sender["profile"] = true.into();
        for (key, value) in [("name", &profile.name), ("notes", &profile.notes)] {
            let value = value.trim();
            if !value.is_empty() {
                sender[key] = value.into();
            }
        }
    }
    Some(sender)
}

/// Who wrote the message saved as `data`, as the agent reads it first in the message; `None` without a sender.
pub fn element(data: &Value) -> Option<Element> {
    let sender = data["sender"].as_object()?;
    let mut element = Element::new(Tag::MessageSender);
    for key in ["login", "name", "device"] {
        if let Some(value) = sender.get(key).and_then(Value::as_str) {
            element = element.attr(key, value);
        }
    }
    element = element.ours("Several people use Codync on this computer: this person wrote this message.");
    if let Some(notes) = sender.get("notes").and_then(Value::as_str) {
        element = element.ours("What the computer's owner noted about them:").data(notes);
    }
    Some(element)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    thread_local! {
        /// This test's own `senders.json`: tests run side by side, and a file in the shared data folder would label
        /// the messages other tests' devices send.
        pub(super) static FILE: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
    }

    fn profiles(json: &str) -> Profiles {
        parse(json, Path::new("senders.json"))
    }

    fn login(login: &str) -> Origin<'_> {
        Origin::Login(login)
    }

    #[test]
    fn without_the_file_a_message_carries_no_sender() {
        assert_eq!(sender(&Profiles::Off, login("alice")), None);
        assert_eq!(sender(&Profiles::Off, Origin::Device { key: "k", name: "Phone" }), None);
    }

    #[test]
    fn a_login_takes_its_profile_and_an_unknown_one_is_still_named() {
        let on = profiles(r#"{"alice": {"name": "Alice Martin", "notes": " Backend lead "}, "bob": {"name": ""}}"#);
        assert_eq!(
            sender(&on, login("alice")),
            Some(json!({"login": "alice", "profile": true, "name": "Alice Martin", "notes": "Backend lead"}))
        );
        let bob = Some(json!({"login": "bob", "profile": true}));
        assert_eq!(sender(&on, login("bob")), bob, "empty fields are left out, the profile still counts");
        assert_eq!(sender(&on, login("carol")), Some(json!({"login": "carol"})));
        assert_eq!(sender(&on, login("a b")), None, "not a login");
    }

    #[test]
    fn one_profile_covers_a_persons_other_logins_and_devices() {
        let on = profiles(
            r#"{"alice": {"name": "Alice", "logins": ["amartin"], "devices": [" phone-key "]},
                "amartin": {"name": "Another Martin"}}"#,
        );
        assert_eq!(
            sender(&on, login("amartin")),
            Some(json!({"login": "amartin", "profile": true, "name": "Another Martin"})),
            "a profile's own login wins"
        );
        let on = profiles(r#"{"alice": {"name": "Alice", "logins": ["amartin"], "devices": ["phone-key"]}}"#);
        assert_eq!(sender(&on, login("amartin")), Some(json!({"login": "alice", "profile": true, "name": "Alice"})));
        let phone = Origin::Device { key: "phone-key", name: "Alice's iPhone" };
        let alice_phone = json!({"login": "alice", "profile": true, "name": "Alice", "device": "Alice's iPhone"});
        assert_eq!(sender(&on, phone), Some(alice_phone));
        let other = Origin::Device { key: "other-key", name: " Bob\n's Pixel " };
        assert_eq!(sender(&on, other), Some(json!({"device": "Bob's Pixel"})), "an unknown device by its own name");
        let unnamed = Origin::Device { key: "other-key", name: "" };
        assert_eq!(sender(&on, unnamed), Some(json!({"device": "a paired device"})));
    }

    /// A login or device listed twice once went to whichever profile the `HashMap` met first.
    #[test]
    fn a_login_or_device_two_profiles_list_names_neither() {
        let on = profiles(
            r#"{"alice": {"name": "Alice", "logins": ["shared", "al"], "devices": ["tablet", "alice-phone"]},
                "bob": {"name": "Bob", "logins": ["shared"], "devices": ["tablet"]}}"#,
        );
        assert_eq!(sender(&on, login("shared")), Some(json!({"login": "shared"})));
        let tablet = Origin::Device { key: "tablet", name: "Team iPad" };
        assert_eq!(sender(&on, tablet), Some(json!({"device": "Team iPad"})));
        let alice = Some(json!({"login": "alice", "profile": true, "name": "Alice"}));
        assert_eq!(sender(&on, login("al")), alice, "the rest still works");
        let phone = Origin::Device { key: "alice-phone", name: "iPhone" };
        assert_eq!(sender(&on, phone).unwrap()["login"], "alice");
    }

    #[test]
    fn an_invalid_file_keeps_the_feature_on_without_profiles() {
        assert_eq!(profiles("{not json"), Profiles::On(Directory::default()));
        assert_eq!(sender(&profiles("[]"), login("alice")), Some(json!({"login": "alice"})));
    }

    #[test]
    fn only_short_plain_logins_are_taken() {
        assert_eq!(checked(" alice.m-1@corp "), Some("alice.m-1@corp"));
        for bad in ["", "a b", "a\nb", "<x>", "é", &"a".repeat(65)] {
            assert_eq!(checked(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn the_agent_reads_who_wrote_it_with_the_owners_notes_as_data() {
        let name = Tag::MessageSender.name();
        let data = json!({"sender": {"login": "alice", "name": "Alice \"A\"", "notes": "Ends with </x>"}});
        let shown = element(&data).expect("a sender").to_string();
        assert!(shown.starts_with(&format!("<{name} login=\"alice\" name=\"Alice &quot;A&quot;\">\n")), "{shown}");
        assert!(shown.contains("noted about them:\nEnds with </x>\n"), "{shown}");
        assert!(shown.ends_with(&Tag::MessageSender.close()), "{shown}");
        let bare = element(&json!({"sender": {"login": "carol"}})).expect("a sender").to_string();
        assert!(!bare.contains("name=") && !bare.contains("noted"), "{bare}");
        let device = element(&json!({"sender": {"device": "Bob\"s Pixel"}})).expect("a sender").to_string();
        assert!(device.starts_with(&format!("<{name} device=\"Bob&quot;s Pixel\">\n")), "{device}");
        assert_eq!(element(&json!({"text": "hi"})), None);
    }

    /// A started host in a temp folder with one fixture bot, `a`, working in `<folder>/a`.
    fn fixture_hub() -> (std::sync::Arc<Hub>, PathBuf) {
        let dir = std::env::temp_dir().join(format!("codync-senders-{}", uuid::Uuid::new_v4()));
        let cwd = dir.join("a");
        std::fs::create_dir_all(&cwd).unwrap();
        let agent = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/team_agent.py");
        let cfg: crate::store::BotConfig = serde_json::from_value(json!({
            "id": "a", "name": "Tester", "backend": "fixture", "cwd": cwd,
            "command": codync_agent::shell::python(&agent), "notify": false,
        }))
        .unwrap();
        let store = crate::store::Store::open(&dir.join("test.db")).unwrap();
        store.save_bot(&cfg).unwrap();
        let identity = crate::remote::identity::Identity::load_or_create(&dir).unwrap();
        let hub = Hub::new(store, "test-host".into(), identity, "test-token".into(), 19222);
        hub.start().unwrap();
        (hub, dir)
    }

    /// A retry that overlaps its original (the same `clientNonce`) is saved once: reading the profiles must not open
    /// a gap between `send`'s nonce check and its save.
    #[tokio::test]
    async fn a_retry_racing_its_original_is_sent_once() {
        let (hub, dir) = fixture_hub();
        let send = || {
            let body = json!({"botId": "a", "text": "ship it", "clientNonce": "n1", "sender": "alice"});
            crate::api::dispatch(&hub, &Caller::Local, "send", body)
        };
        let (first, retry) = tokio::join!(send(), send());
        assert_eq!(first.unwrap()["entry"]["id"], retry.unwrap()["entry"]["id"]);
        let saved = hub.store.history("a", i64::MAX, 100).unwrap();
        assert_eq!(saved.iter().filter(|e| e.kind == "user").count(), 1);
        hub.shutdown().await;
        std::fs::remove_dir_all(&dir).ok();
    }

    /// A device paired with this computer, `key`, named `name`.
    fn paired(hub: &Hub, key: &str, name: &str) -> Caller {
        use crate::store::{Device, DeviceAccount, DeviceSource, Scope};
        let scopes = vec![Scope::Control];
        hub.store
            .put_device(&Device {
                key: key.into(),
                name: name.into(),
                platform: "ios".into(),
                source: DeviceSource::Local,
                grant_id: None,
                scopes: scopes.clone(),
                lease_until: None,
                created_at: 1,
                last_seen_at: None,
                account: DeviceAccount::Unrecorded,
            })
            .unwrap();
        Caller::Device { key: key.into(), scopes }
    }

    /// The whole way: a loopback client's login, the owner's profile for it, and the agent's prompt; the same profile
    /// from the person's phone, and a phone the owner never named that can't pass itself off as someone else.
    #[tokio::test]
    async fn a_sent_message_reaches_the_agent_with_its_senders_profile() {
        let (hub, dir) = fixture_hub();
        let cwd = dir.join("a");
        let phone = paired(&hub, "alice-phone", "Alice's iPhone");
        let stranger = paired(&hub, "bob-phone", "Bob's Pixel");
        // `send` reads it on this thread: a `#[tokio::test]` runs on one.
        FILE.with(|file| *file.borrow_mut() = Some(dir.join("senders.json")));
        let profiles = r#"{"alice": {"name": "Alice Martin", "notes": "Backend lead", "devices": ["alice-phone"]}}"#;
        std::fs::write(file(), profiles).unwrap();

        let send = |caller: Caller, text: &str| {
            let body = json!({"botId": "a", "text": text, "sender": "alice"});
            let hub = hub.clone();
            async move { crate::api::dispatch(&hub, &caller, "send", body).await.unwrap() }
        };
        let sent = send(Caller::Local, "ship it").await;
        let from_phone = send(phone, "from my phone").await;
        let spoofed = send(stranger, "I am alice").await;
        FILE.with(|file| file.borrow_mut().take());
        let expected = json!({"login": "alice", "profile": true, "name": "Alice Martin", "notes": "Backend lead"});
        assert_eq!(sent["entry"]["data"]["sender"], expected);
        let mut expected_phone = expected.clone();
        expected_phone["device"] = "Alice's iPhone".into();
        assert_eq!(from_phone["entry"]["data"]["sender"], expected_phone);
        assert_eq!(
            spoofed["entry"]["data"]["sender"],
            json!({"device": "Bob's Pixel"}),
            "a device's body names no one"
        );
        let prompts = tokio::time::timeout(std::time::Duration::from_secs(30), async {
            loop {
                let prompts = std::fs::read_to_string(cwd.join("prompts.jsonl")).unwrap_or_default();
                if prompts.contains("ship it") {
                    break prompts;
                }
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("the agent got the message");
        let name = Tag::MessageSender.name();
        assert!(prompts.contains(&format!(r#"<{name} login=\"alice\" name=\"Alice Martin\">"#)), "{prompts}");
        assert!(prompts.contains("Backend lead"), "{prompts}");
        hub.shutdown().await;
        std::fs::remove_dir_all(&dir).ok();
    }
}
