//! What the agents' usage readers take from the host: an agent started the way bots start it, the session kept for
//! its readings, and how each check ended, for usage analytics.

use crate::LockExt;
use crate::agent::auth;
use crate::analytics::{self, Event};
use crate::hub::Hub;
use codync_agent::usage::{App, Stage, Started};
use futures::future::BoxFuture;
use serde_json::json;
use std::collections::BTreeSet;
use std::sync::Mutex;

/// Agents whose last reading failed, so a failure is reported once, not every poll.
static FAILING: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());
/// Agents and the reasons their readings were skipped this run, so a skip is reported once, not every poll.
static SKIPPED: Mutex<BTreeSet<(String, Stage)>> = Mutex::new(BTreeSet::new());

impl App for Hub {
    fn start<'a>(
        &'a self,
        backend: &'a str,
        extra: &'a [(&'a str, &'a str)],
    ) -> BoxFuture<'a, anyhow::Result<Started>> {
        Box::pin(async move {
            let auth::Started { acp, inbox, init, .. } = auth::start_with(&self.store, backend, None, extra).await?;
            Ok(Started { acp, inbox, init, dir: auth::probe_dir() })
        })
    }

    fn kept_session(&self, backend: &str) -> Option<String> {
        self.store.kv_get(&session_key(backend))
    }

    fn keep_session(&self, backend: &str, id: &str) -> anyhow::Result<()> {
        self.store.kv_set(&session_key(backend), id)
    }

    /// For usage analytics (`usage_read_failed`, `usage_read_skipped`): a failure or a skip once, not on every poll.
    fn report(&self, agent: &str, check: Result<(), Stage>) {
        self.report_failure(agent, agent, check);
    }
}

impl Hub {
    /// Reports a failure under `key` (the agent, or one of its login profiles) once, as `agent`'s; whether a failure
    /// was sent now. A reading that stopped where it was expected to ([`Stage::skipped`]: no usage command, no login it
    /// can use) is no failure: it goes out once per run as `usage_read_skipped`.
    fn report_failure(&self, key: &str, agent: &str, check: Result<(), Stage>) -> bool {
        let Err(stage) = check else {
            FAILING.locked().remove(key);
            return false;
        };
        if stage.skipped() {
            FAILING.locked().remove(key);
            self.report_skip(key, agent, stage);
            return false;
        }
        tracing::debug!(agent, key, ?stage, "couldn't read the agent's usage");
        let first = FAILING.locked().insert(key.to_owned());
        if first {
            let properties = json!({"agent": agent, "stage": stage});
            analytics::capture(self, Event::UsageReadFailed, properties.as_object().cloned().unwrap_or_default());
        }
        first
    }

    fn report_skip(&self, key: &str, agent: &str, reason: Stage) {
        tracing::debug!(agent, key, ?reason, "usage reading skipped");
        if SKIPPED.locked().insert((key.to_owned(), reason)) {
            let properties = json!({"agent": agent, "reason": reason});
            analytics::capture(self, Event::UsageReadSkipped, properties.as_object().cloned().unwrap_or_default());
        }
    }
}

fn session_key(backend: &str) -> String {
    format!("usage.session.{backend}")
}

fn profile_session_key(backend: &str, profile: &str) -> String {
    format!("usage.session.{backend}.{profile}")
}

/// An agent started on one login profile: its own environment, session and failure report.
pub(super) struct ProfileApp<'a> {
    hub: &'a Hub,
    profile: &'a str,
}

impl<'a> ProfileApp<'a> {
    pub(super) fn new(hub: &'a Hub, profile: &'a str) -> Self {
        Self { hub, profile }
    }
}

impl App for ProfileApp<'_> {
    fn start<'a>(
        &'a self,
        backend: &'a str,
        extra: &'a [(&'a str, &'a str)],
    ) -> BoxFuture<'a, anyhow::Result<Started>> {
        let profile = self.profile;
        Box::pin(async move {
            let auth::Started { acp, inbox, init, .. } =
                auth::start_with(&self.hub.store, backend, Some(profile), extra).await?;
            Ok(Started { acp, inbox, init, dir: auth::probe_dir() })
        })
    }

    fn kept_session(&self, backend: &str) -> Option<String> {
        self.hub.store.kv_get(&profile_session_key(backend, self.profile))
    }

    fn keep_session(&self, backend: &str, id: &str) -> anyhow::Result<()> {
        self.hub.store.kv_set(&profile_session_key(backend, self.profile), id)
    }

    fn report(&self, agent: &str, check: Result<(), Stage>) {
        self.hub.report_failure(&codync_agent::usage::profile_key(agent, self.profile), agent, check);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use codync_agent::usage::Stage;

    #[test]
    fn a_profile_has_its_own_session_key() {
        assert_eq!(session_key("antigravity"), "usage.session.antigravity");
        assert_eq!(profile_session_key("antigravity", "one"), "usage.session.antigravity.one");
        assert_ne!(profile_session_key("antigravity", "one"), profile_session_key("antigravity", "two"));
    }

    #[test]
    fn a_profile_failure_reports_the_backend_and_profile_once() {
        let hub = crate::usage::services::tests::hub();
        let (agent, profile) = ("usage-test-797", "one");
        let key = codync_agent::usage::profile_key(agent, profile);
        assert!(hub.report_failure(&key, agent, Err(Stage::Parse)), "the first failure is sent");
        assert!(!hub.report_failure(&key, agent, Err(Stage::Parse)), "not again on the next poll");
        ProfileApp::new(&hub, profile).report(agent, Err(Stage::Parse));
        assert!(FAILING.locked().contains(&key), "the key keeps the backend and the profile");

        hub.report(agent, Err(Stage::Parse));
        hub.report(agent, Ok(()));
        assert!(!FAILING.locked().contains(agent), "a default reading clears its own key");
        assert!(FAILING.locked().contains(&key), "and leaves the profile's");
        ProfileApp::new(&hub, profile).report(agent, Ok(()));
        assert!(!FAILING.locked().contains(&key), "the profile's reading clears its own key");
    }

    #[test]
    fn a_session_without_the_usage_command_is_no_failure() {
        let hub = crate::usage::services::tests::hub();
        let (agent, profile) = ("usage-test-no-command", "one");
        let key = codync_agent::usage::profile_key(agent, profile);
        assert!(!hub.report_failure(&key, agent, Err(Stage::NoCommand)), "no failure is sent");
        assert!(!FAILING.locked().contains(&key), "nor kept as failing");
        assert!(hub.report_failure(&key, agent, Err(Stage::Timeout)), "a real failure still is");
        assert!(!hub.report_failure(&key, agent, Err(Stage::NoCommand)), "and a skip after it isn't one");
        assert!(!FAILING.locked().contains(&key), "it clears the failure");
    }

    #[test]
    fn a_skipped_reading_is_reported_once_per_reason() {
        let (agent, profile) = ("usage-test-skipped", "one");
        let key = codync_agent::usage::profile_key(agent, profile);
        let sent = analytics::tests::queued(|hub| {
            for _ in 0..2 {
                hub.report_failure(&key, agent, Err(Stage::SignedOut));
            }
            hub.report_failure(&key, agent, Err(Stage::NoCommand));
        });
        let skipped: Vec<_> = sent.iter().filter(|e| e["event"] == "usage_read_skipped").collect();
        let reasons: Vec<_> = skipped.iter().map(|e| e["properties"]["reason"].clone()).collect();
        assert_eq!(reasons, ["signed_out", "no_command"], "{sent:?}");
        assert!(skipped.iter().all(|e| e["properties"]["agent"] == agent));
        assert!(!sent.iter().any(|e| e["event"] == "usage_read_failed"), "a skip is no failure");
    }
}
