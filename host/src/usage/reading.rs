//! What the agents' usage readers take from the host: an agent started the way bots start it, the session kept for
//! its readings, and how each check ended, for usage analytics.

use crate::LockExt;
use crate::agent::auth;
use crate::analytics::{self, Event};
use crate::hub::Hub;
use crate::store::Store;
use codync_agent::usage::{App, Stage, Started};
use futures::future::BoxFuture;
use serde_json::json;
use std::collections::BTreeSet;
use std::sync::Mutex;

type Key = (String, Option<String>);

/// Agent logins whose last reading failed, so a failure is reported once per login, not every poll.
static FAILING: Mutex<BTreeSet<Key>> = Mutex::new(BTreeSet::new());

fn key(agent: &str, account: Option<&str>) -> Key {
    (agent.to_owned(), account.map(str::to_owned))
}

impl App for Hub {
    fn start<'a>(
        &'a self,
        backend: &'a str,
        account: Option<&'a str>,
        extra: &'a [(&'a str, &'a str)],
    ) -> BoxFuture<'a, anyhow::Result<Started>> {
        Box::pin(async move {
            let auth::Started { acp, inbox, init, .. } = auth::start_with(&self.store, backend, account, extra).await?;
            Ok(Started { acp, inbox, init, dir: auth::probe_dir() })
        })
    }

    fn kept_session(&self, backend: &str, account: Option<&str>) -> Option<String> {
        self.store.kv_get(&session_key(backend, account))
    }

    fn keep_session(&self, backend: &str, account: Option<&str>, id: &str) -> anyhow::Result<()> {
        self.store.kv_set(&session_key(backend, account), id)
    }

    /// For usage analytics (`usage_read_failed`): a failure once per login, not on every poll.
    fn report(&self, agent: &str, account: Option<&str>, check: Result<(), Stage>) {
        let login = key(agent, account);
        let Err(stage) = check else {
            FAILING.locked().remove(&login);
            return;
        };
        tracing::debug!(agent, account, ?stage, "couldn't read the agent's usage");
        if FAILING.locked().insert(login) {
            let properties = json!({"agent": agent, "stage": stage});
            analytics::capture(self, Event::UsageReadFailed, properties.as_object().cloned().unwrap_or_default());
        }
    }
}

/// A login profile was removed: its kept usage session and failure state go with it.
pub fn forget_profile(store: &Store, backend: &str, profile: &str) {
    FAILING.locked().remove(&key(backend, Some(profile)));
    if let Err(error) = store.kv_delete(&session_key(backend, Some(profile))) {
        tracing::warn!(backend, error = format!("{error:#}"), "couldn't forget the usage session");
    }
}

fn session_key(backend: &str, account: Option<&str>) -> String {
    match account {
        Some(profile) => format!("usage.session.{backend}/{profile}"),
        None => format!("usage.session.{backend}"),
    }
}

#[cfg(test)]
mod tests {
    use super::super::services::tests::hub;
    use super::*;

    #[test]
    fn session_keys_keep_default_compatible_and_isolate_profiles() {
        assert_eq!(session_key("antigravity", None), "usage.session.antigravity");
        assert_eq!(session_key("antigravity", Some("p1")), "usage.session.antigravity/p1");
        assert_eq!(session_key("antigravity", Some("p2")), "usage.session.antigravity/p2");

        let hub = hub();
        hub.keep_session("antigravity", None, "s-default").unwrap();
        hub.keep_session("antigravity", Some("p1"), "s-p1").unwrap();
        hub.keep_session("antigravity", Some("p2"), "s-p2").unwrap();

        assert_eq!(hub.kept_session("antigravity", None).as_deref(), Some("s-default"));
        assert_eq!(hub.kept_session("antigravity", Some("p1")).as_deref(), Some("s-p1"));
        assert_eq!(hub.kept_session("antigravity", Some("p2")).as_deref(), Some("s-p2"));

        forget_profile(&hub.store, "antigravity", "p1");
        assert_eq!(hub.kept_session("antigravity", Some("p1")), None);
        assert_eq!(hub.kept_session("antigravity", None).as_deref(), Some("s-default"));
        assert_eq!(hub.kept_session("antigravity", Some("p2")).as_deref(), Some("s-p2"));
    }

    #[test]
    fn failing_state_is_isolated_per_agent_and_profile() {
        let hub = hub();
        let agent = format!("test-failing-{}", uuid::Uuid::new_v4());

        hub.report(&agent, None, Err(Stage::Start));
        hub.report(&agent, Some("p1"), Err(Stage::Timeout));
        assert!(FAILING.locked().contains(&key(&agent, None)));
        assert!(FAILING.locked().contains(&key(&agent, Some("p1"))));
        assert!(!FAILING.locked().contains(&key(&agent, Some("p2"))));

        hub.report(&agent, None, Ok(()));
        assert!(!FAILING.locked().contains(&key(&agent, None)));
        assert!(FAILING.locked().contains(&key(&agent, Some("p1"))), "default recovery leaves profile failing");

        forget_profile(&hub.store, &agent, "p1");
        assert!(!FAILING.locked().contains(&key(&agent, Some("p1"))), "removed profile drops failure state");
    }
}
