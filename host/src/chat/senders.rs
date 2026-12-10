//! Sender profiles: who wrote a message, when several people share one computer's bots (a VM reached over SSH,
//! one account). Off until the computer's owner writes `senders.json` in the host's data folder: a map from the login
//! a client declares (`Codync-User` on loopback calls, `send`'s `sender`) to a display name and notes. With it, each
//! message in a bot's chat carries its sender (`data.sender`) and reaches the agent led by a `<message_sender>` tag.
//! A login is attribution, not authentication: everyone on a loopback client already holds the computer's token.
//! docs/features/sender-profiles.md.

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
}

/// What `senders.json` says.
#[derive(Debug, PartialEq, Eq)]
pub enum Profiles {
    /// No file: messages carry no sender.
    Off,
    /// The profiles by login. A file that can't be read still turns the feature on, with no profiles, so a typo
    /// never hides who wrote a message.
    On(HashMap<String, Profile>),
}

/// The file the owner writes.
pub fn file() -> PathBuf {
    crate::service::data_dir().join("senders.json")
}

/// Reads `path`, read on each message so an edit applies without a restart.
pub async fn load(path: &Path) -> Profiles {
    match tokio::fs::read_to_string(path).await {
        Ok(text) => parse(&text, path),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Profiles::Off,
        Err(e) => {
            tracing::warn!(error = format!("{e:#}"), path = %path.display(), "couldn't read sender profiles");
            Profiles::On(HashMap::new())
        }
    }
}

fn parse(text: &str, path: &Path) -> Profiles {
    match serde_json::from_str(text) {
        Ok(profiles) => Profiles::On(profiles),
        Err(e) => {
            tracing::warn!(error = format!("{e:#}"), path = %path.display(), "invalid sender profiles");
            Profiles::On(HashMap::new())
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

/// The sender a message from `login` carries (`data.sender`), or `None` while the feature is off. A login without a
/// profile is still named.
pub fn sender(profiles: &Profiles, login: Option<&str>) -> Option<Value> {
    let Profiles::On(profiles) = profiles else { return None };
    let login = checked(login?)?;
    let mut sender = json!({"login": login});
    if let Some(profile) = profiles.get(login) {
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
    let sender = &data["sender"];
    let login = sender["login"].as_str()?;
    let mut element = Element::new(Tag::MessageSender).attr("login", login);
    if let Some(name) = sender["name"].as_str() {
        element = element.attr("name", name);
    }
    element = element.ours("Several people use Codync on this computer: this person wrote this message.");
    if let Some(notes) = sender["notes"].as_str() {
        element = element.ours("What the computer's owner noted about them:").data(notes);
    }
    Some(element)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::devices::Caller;

    fn profiles(json: &str) -> Profiles {
        parse(json, Path::new("senders.json"))
    }

    #[test]
    fn without_the_file_a_message_carries_no_sender() {
        assert_eq!(sender(&Profiles::Off, Some("alice")), None);
    }

    #[test]
    fn a_login_takes_its_profile_and_an_unknown_one_is_still_named() {
        let on = profiles(r#"{"alice": {"name": "Alice Martin", "notes": " Backend lead "}, "bob": {"name": ""}}"#);
        assert_eq!(
            sender(&on, Some("alice")),
            Some(json!({"login": "alice", "name": "Alice Martin", "notes": "Backend lead"}))
        );
        assert_eq!(sender(&on, Some("bob")), Some(json!({"login": "bob"})), "empty fields are left out");
        assert_eq!(sender(&on, Some("carol")), Some(json!({"login": "carol"})));
        assert_eq!(sender(&on, None), None, "a client that declares no one");
        assert_eq!(sender(&on, Some("a b")), None, "not a login");
    }

    #[test]
    fn an_invalid_file_keeps_the_feature_on_without_profiles() {
        assert_eq!(profiles("{not json"), Profiles::On(HashMap::new()));
        assert_eq!(sender(&profiles("[]"), Some("alice")), Some(json!({"login": "alice"})));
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
        assert_eq!(element(&json!({"text": "hi"})), None);
    }

    /// A started host in a temp folder with one fixture bot, `a`, working in `<folder>/a`.
    fn fixture_hub() -> (std::sync::Arc<crate::hub::Hub>, PathBuf) {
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
        let hub = crate::hub::Hub::new(store, "test-host".into(), identity, "test-token".into(), 19222);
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

    /// The whole way: a loopback client's login, the owner's profile for it, and the agent's prompt.
    #[tokio::test]
    async fn a_sent_message_reaches_the_agent_with_its_senders_profile() {
        let (hub, dir) = fixture_hub();
        let cwd = dir.join("a");
        // The unit tests' own data folder: other tests send no `sender`, so the file changes nothing for them.
        std::fs::create_dir_all(crate::service::data_dir()).unwrap();
        std::fs::write(file(), r#"{"alice": {"name": "Alice Martin", "notes": "Backend lead"}}"#).unwrap();

        let body = json!({"botId": "a", "text": "ship it", "sender": "alice"});
        let sent = crate::api::dispatch(&hub, &Caller::Local, "send", body).await.unwrap();
        std::fs::remove_file(file()).ok();
        let expected = json!({"login": "alice", "name": "Alice Martin", "notes": "Backend lead"});
        assert_eq!(sent["entry"]["data"]["sender"], expected);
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
