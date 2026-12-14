//! The models an agent offers, read from a session it opens for that alone.

use super::{Started, probe_dir, start_with};
use crate::LockExt;
use anyhow::{Context, Result, bail};
use codync_agent::acp::Incoming;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::OnceCell;

type InFlightKey = (String, Option<String>);

/// Model lists being fetched, by agent and login profile: a settings screen asks for one from several places at once
/// (the model picker, Permissions), and each would otherwise start the agent. An ask after one came fetches afresh.
#[derive(Default)]
pub struct InFlight(Mutex<HashMap<InFlightKey, Slot>>);

/// One fetch's answer, for every ask that came while it ran (a failure as its text).
type Slot = Arc<OnceCell<Result<Value, String>>>;

impl InFlight {
    pub(crate) async fn get(
        &self,
        backend: &str,
        login_profile: Option<&str>,
        fetch: impl Future<Output = Result<Value>>,
    ) -> Result<Value> {
        let key = (backend.to_owned(), login_profile.map(str::to_owned));
        let slot = self.0.locked().entry(key.clone()).or_default().clone();
        let answer = slot
            .get_or_init(|| async {
                let answer = fetch.await.map_err(|e| format!("{e:#}"));
                self.0.locked().remove(&key);
                answer
            })
            .await;
        answer.clone().map_err(anyhow::Error::msg)
    }
}

/// The agent runs on a registry build that isn't on this computer yet: reading its models doesn't install it, a bot's
/// first start on it does. A settings screen asks for every agent's models at once, which would otherwise download
/// and start each one.
#[derive(Debug)]
pub struct NotDownloaded(String);

impl std::fmt::Display for NotDownloaded {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} isn't installed yet: Codync downloads it the first time a bot starts on it", self.0)
    }
}

impl std::error::Error for NotDownloaded {}

/// Discover the agent's advertised models in an isolated, prompt-free session.
/// This uses the same credentials as actual bot sessions and never reads project files.
pub async fn models(hub: &crate::hub::Hub, backend: &str, login_profile: Option<&str>) -> Result<Value> {
    let login_profile = login_profile.filter(|s| !s.is_empty());
    let build = codync_agent::backends::install_info(backend).await;
    if build["runs"] == "build" && build["build"]["downloaded"] == false {
        let name = codync_agent::registry::agent(backend).and_then(|a| a["name"].as_str().map(str::to_owned));
        return Err(NotDownloaded(name.unwrap_or_else(|| backend.to_owned())).into());
    }
    let running = crate::agent::login_profiles::hold(&hub.store, backend, login_profile)?;
    let Started { acp, mut inbox, report, .. } = start_with(&hub.store, backend, login_profile, &[]).await?;
    crate::analytics::agent_server_started(hub, backend, report);
    let result = tokio::time::timeout(Duration::from_mins(1), async {
        let request = acp.request("session/new", json!({"cwd": probe_dir(), "mcpServers": []}));
        tokio::pin!(request);
        let session = loop {
            tokio::select! {
                result = &mut request => break result?,
                incoming = inbox.recv() => match incoming {
                    Some(Incoming::Request(request)) => {
                        request.refuse(codync_agent::acp::METHOD_NOT_FOUND, "not supported during model discovery").await?;
                    }
                    Some(Incoming::Notification { .. } | Incoming::Update(_)) => {}
                    Some(Incoming::Closed { .. }) | None => bail!("agent closed during model discovery"),
                }
            }
        };
        codync_agent::acp::models::catalog(&acp, &session, backend).await
    })
    .await;
    acp.kill().await;
    drop(running);
    let mut catalog = result.context("the agent's model list timed out")??;
    offer_own_modes(&mut catalog);
    Ok(catalog)
}

/// An agent that lists no modes is offered Codync's two instead, in the same place: Ask (what it asks about waits
/// for the user) and Approve automatically (`codync_agent::modes::{ASK, APPROVE}`).
fn offer_own_modes(catalog: &mut Value) {
    if catalog["modes"].as_array().is_none_or(Vec::is_empty) {
        catalog["modes"] = own_modes();
    }
}

/// The model list of a bot's own command (`custom`), which only its sessions can tell: no models, and Codync's two
/// modes, so its Permissions still choose between asking and approving.
pub fn custom_models() -> Value {
    json!({"models": [], "modes": own_modes()})
}

fn own_modes() -> Value {
    json!([
        {"id": codync_agent::modes::ASK, "name": "Ask me",
         "description": "You'll get an approval card and a notification whenever the agent asks."},
        {"id": codync_agent::modes::APPROVE, "name": "Approve automatically",
         "description": "Tool requests are approved automatically. Your agent's own settings (like Claude Code's permission rules) still apply."},
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hub::Hub;

    #[test]
    fn an_agent_without_modes_is_offered_codyncs_own() {
        let ids = |modes: Value| {
            let mut catalog = json!({"models": [], "modes": modes});
            offer_own_modes(&mut catalog);
            catalog["modes"]
                .as_array()
                .unwrap()
                .iter()
                .map(|m| m["id"].as_str().unwrap().to_owned())
                .collect::<Vec<_>>()
        };
        assert_eq!(ids(json!([])), ["ask", "approveAll"]);
        assert_eq!(ids(json!([{"id": "plan", "name": "Plan"}])), ["plan"], "its own modes stay its only ones");
    }

    /// A registry agent not downloaded yet stays so: its model list says it isn't installed, without fetching it.
    #[tokio::test]
    async fn reading_models_never_installs_an_agent() {
        let hub = crate::chat::calls::context::tests::hub();
        let id = "probe-only-agent";
        let platforms = ["darwin-aarch64", "darwin-x86_64", "linux-aarch64", "linux-x86_64", "windows-x86_64"];
        // Nothing listens on port 9: a download would fail, never install.
        let build = json!({"archive": "http://127.0.0.1:9/agent.tar.gz", "cmd": "./agent"});
        let binary: serde_json::Map<String, Value> =
            platforms.iter().map(|p| ((*p).to_owned(), build.clone())).collect();
        let registry = json!({"agents": [{"id": id, "name": "Probe Only", "version": "1.0.0", "distribution": {"binary": binary}}]});
        let data = crate::service::data_dir();
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(data.join("registry.json"), registry.to_string()).unwrap();
        let error = models(&hub, id, None).await.unwrap_err();
        std::fs::remove_file(data.join("registry.json")).unwrap();
        assert!(error.is::<NotDownloaded>(), "{error:#}");
        assert_eq!(
            error.to_string(),
            "Probe Only isn't installed yet: Codync downloads it the first time a bot starts on it"
        );
        assert!(!data.join("agents").join(id).exists(), "nothing was installed");
    }

    #[tokio::test]
    async fn asks_at_once_start_the_agent_once_and_later_ones_again() {
        let lists = InFlight::default();
        let started = std::sync::atomic::AtomicUsize::new(0);
        let fetch = |ok: bool| {
            let started = &started;
            async move {
                started.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                tokio::time::sleep(Duration::from_millis(20)).await;
                if ok { Ok(json!({"models": []})) } else { Err(anyhow::anyhow!("signed out")) }
            }
        };
        let (a, b) = tokio::join!(lists.get("claude", None, fetch(true)), lists.get("claude", None, fetch(true)));
        assert_eq!((a.unwrap(), b.unwrap()), (json!({"models": []}), json!({"models": []})));
        assert_eq!(started.load(std::sync::atomic::Ordering::SeqCst), 1);
        assert_eq!(
            lists.get("claude", None, fetch(false)).await.unwrap_err().to_string(),
            "signed out",
            "a refresh fetches"
        );
        assert!(lists.get("claude", None, fetch(true)).await.is_ok());
        assert_eq!(started.load(std::sync::atomic::Ordering::SeqCst), 3);
    }

    #[tokio::test]
    async fn login_profiles_do_not_share_in_flight_slots() {
        let lists = InFlight::default();
        let started = std::sync::atomic::AtomicUsize::new(0);
        let fetch = |label: &'static str| {
            let started = &started;
            async move {
                started.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                tokio::time::sleep(Duration::from_millis(25)).await;
                Ok(json!({"models": [{"id": label}]}))
            }
        };
        let (d1, d2, p1_a, p1_b, p2) = tokio::join!(
            lists.get("gemini", None, fetch("default")),
            lists.get("gemini", None, fetch("default-dup")),
            lists.get("gemini", Some("pro-7"), fetch("pro")),
            lists.get("gemini", Some("pro-7"), fetch("pro-dup")),
            lists.get("gemini", Some("ultra-8"), fetch("ultra")),
        );
        assert_eq!(d1.unwrap()["models"][0]["id"], "default");
        assert_eq!(d2.unwrap()["models"][0]["id"], "default");
        assert_eq!(p1_a.unwrap()["models"][0]["id"], "pro");
        assert_eq!(p1_b.unwrap()["models"][0]["id"], "pro");
        assert_eq!(p2.unwrap()["models"][0]["id"], "ultra");
        assert_eq!(started.load(std::sync::atomic::Ordering::SeqCst), 3);
    }

    #[tokio::test]
    async fn models_holds_and_releases_login_profile_across_errors_and_concurrent_guards() {
        use crate::agent::login_profiles::{self, Kind, Refused};

        let dir = std::env::temp_dir().join(format!("codync-models-hold-unit-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let store = crate::store::Store::open(std::path::Path::new(":memory:")).expect("memory store");
        let own = login_profiles::add(&store, "not-installed-test-agent", Kind::ApiKey).await.expect("own profile");
        let own_id = own["id"].as_str().expect("own id").to_owned();
        let other = login_profiles::add(&store, "claude", Kind::ApiKey).await.expect("other profile");
        let other_id = other["id"].as_str().expect("other id").to_owned();
        let identity = crate::remote::identity::Identity::load_or_create(&dir).expect("identity");
        let hub = Hub::new(store, "models-hold-unit".into(), identity, "test".into(), 0);

        // Missing profile fails cleanly with the same message as `start_with`.
        let missing_err = models(&hub, "not-installed-test-agent", Some("missing-profile"))
            .await
            .expect_err("missing profile should fail");
        assert!(missing_err.to_string().contains("removed from this computer"), "{missing_err:#}");

        // Default (`None`), empty (`""` filtered by `models`), and another agent's profile hold no guard.
        assert!(login_profiles::hold(&hub.store, "not-installed-test-agent", None).expect("none").is_none());
        let cross = login_profiles::hold(&hub.store, "not-installed-test-agent", Some(&other_id)).expect("cross");
        assert!(cross.is_none(), "another agent's profile runs on default login without holding");

        // `models()` acquires `Running` in `hold`, then drops it when `start_with` fails so removal succeeds.
        let start_err = models(&hub, "not-installed-test-agent", Some(&own_id))
            .await
            .expect_err("unknown backend should fail in start_with");
        assert!(start_err.to_string().contains("isn't set up"), "{start_err:#}");

        // Concurrent/nested `hold` guards keep `remove` refused until every guard drops (no self-lock or early release).
        let first = login_profiles::hold(&hub.store, "not-installed-test-agent", Some(&own_id))
            .expect("first hold")
            .expect("guard");
        let second = login_profiles::hold(&hub.store, "not-installed-test-agent", Some(&own_id))
            .expect("second hold")
            .expect("guard");
        let err = login_profiles::remove(&hub, &own_id).await.expect_err("held by two guards");
        assert_eq!(err.downcast_ref::<Refused>().map(|r| r.category), Some("in_use"));
        drop(first);
        let err = login_profiles::remove(&hub, &own_id).await.expect_err("still held by second guard");
        assert_eq!(err.downcast_ref::<Refused>().map(|r| r.category), Some("in_use"));
        drop(second);

        login_profiles::remove(&hub, &own_id).await.expect("all guards dropped");
        login_profiles::remove(&hub, &other_id).await.expect("other profile was never held");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
