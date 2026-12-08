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

    /// For usage analytics (`usage_read_failed`): a failure once, not on every poll.
    fn report(&self, agent: &str, check: Result<(), Stage>) {
        self.report_failure(agent, agent, check);
    }
}

impl Hub {
    fn report_profile(&self, agent: &str, profile: &str, check: Result<(), Stage>) {
        self.report_failure(&format!("{agent}:{profile}"), agent, check);
    }

    fn report_failure(&self, key: &str, agent: &str, check: Result<(), Stage>) {
        let Err(stage) = check else {
            FAILING.locked().remove(key);
            return;
        };
        tracing::debug!(agent, key, ?stage, "couldn't read the agent's usage");
        if FAILING.locked().insert(key.to_owned()) {
            let properties = json!({"agent": agent, "stage": stage});
            analytics::capture(self, Event::UsageReadFailed, properties.as_object().cloned().unwrap_or_default());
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
    pub hub: &'a Hub,
    pub profile: &'a str,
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
        self.hub.report_profile(agent, self.profile, check);
    }
}

pub(super) async fn read_antigravity_profile(hub: &Hub, profile: &str) -> Option<Vec<codync_agent::usage::Window>> {
    let app = ProfileApp { hub, profile };
    let slot = crate::agent::login_profiles::env(&hub.store, "antigravity", Some(profile))
        .ok()
        .and_then(|(env, _)| env.into_iter().find(|(name, _)| name == "GEMINI_HOME").map(|(_, value)| value))
        .map(std::path::PathBuf::from);
    codync_agent::usage::antigravity::collect_profile(&app, profile, slot.as_deref()).await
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
        FAILING.locked().clear();
        let hub = crate::usage::services::tests::hub();
        let app = ProfileApp { hub: &hub, profile: "one" };
        app.report("antigravity", Err(Stage::Parse));
        assert!(FAILING.locked().contains("antigravity:one"), "the key keeps the backend and the profile");
        assert!(!FAILING.locked().contains("one:one"), "the profile isn't joined twice");
        hub.report("antigravity", Ok(()));
        assert!(
            FAILING.locked().contains("antigravity:one"),
            "a later default reading does not clear the profile's failure"
        );
        FAILING.locked().clear();
        hub.report("antigravity", Ok(()));
        assert!(FAILING.locked().is_empty(), "a later default reading clears its own key");
    }
}
