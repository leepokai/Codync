//! Viewers of the screen (phones, the desktop app): prepared WebRTC sessions, offers, takeover and the on/off switch.

use super::quality::{Profile, Summary, Tuner};
use super::{Control, EndedViewer, KV_ENABLED, Screen, ScreenError, Viewer, ViewerState};
use crate::LockExt;
use crate::hub::Hub;
use anyhow::{Context, Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

/// WebRTC ICE servers. Credentials are memory-only and must not be logged.
#[derive(Clone, Serialize, Deserialize)]
pub struct IceServer {
    pub urls: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credential: Option<String>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IceConfig {
    pub ice_servers: Vec<IceServer>,
    pub expires_at: i64,
}

impl Default for IceConfig {
    fn default() -> Self {
        Self { ice_servers: vec![], expires_at: crate::store::now_ms() + 3_600_000 }
    }
}

impl Screen {
    /// Reserve one session before the phone gathers ICE; the host keeps the exact configuration.
    pub fn prepare(&self, owner: &str, ice: IceConfig, trickle: bool) -> Result<Value> {
        self.with_link(|link| {
            let trickle = trickle && self.status.locked().trickle;
            let mut sessions = self.sessions.locked();
            let now = crate::store::now_ms();
            // Started/failed viewers stay registered until their watcher closes the helper.
            self.end_viewers(&mut sessions, |_, v| v.state == ViewerState::Prepared && v.pending_until <= now);
            if sessions.len() >= 32 || sessions.values().filter(|v| v.owner == owner).count() >= 4 {
                bail!("too many screen sessions; close another screen and try again");
            }
            let session = uuid::Uuid::new_v4().to_string();
            let result = json!({"session": session, "iceServers": ice.ice_servers, "expiresAt": ice.expires_at, "trickle": trickle});
            // A first guess until the helper reports the selected pair: TURN handed out means away from home.
            let tuner = Tuner::new(if ice.ice_servers.is_empty() { Profile::Lan } else { Profile::Remote });
            sessions.insert(
                session,
                Viewer {
                    owner: owner.to_owned(),
                    ice,
                    tuner,
                    summary: Summary::default(),
                    state: ViewerState::Prepared,
                    error: None,
                    opened_at: now,
                    pending_until: now + 60_000,
                    link_id: link.id,
                    signaling: trickle.then(super::signaling::Signaling::new),
                },
            );
            Ok(result)
        })
    }

    pub fn owns_session(&self, session: &str, owner: &str) -> bool {
        self.sessions.locked().get(session).is_some_and(|v| v.owner == owner)
    }

    /// Answers an offer on a session `prepare` reserved.
    pub async fn offer(&self, owner: &str, sdp: &str, session: &str, display: Option<u32>) -> Result<Value> {
        let link = self.link()?;
        if !self.status.locked().capture {
            bail!("Codync isn't allowed to record this computer's screen yet. Allow it in System Settings there.");
        }
        let (ice, trickle, profile) = {
            let mut sessions = self.sessions.locked();
            let viewer = sessions.get_mut(session).filter(|v| v.owner == owner).context("unknown screen session")?;
            let now = crate::store::now_ms();
            if viewer.expired(now) {
                bail!("screen connection expired; reconnect to continue");
            }
            if viewer.link_id != link.id {
                bail!("screen helper changed; reconnect");
            }
            let trickle = viewer.signaling.is_some();
            if let Some(signaling) = &mut viewer.signaling {
                signaling.begin_offer()?;
            }
            (viewer.ice.clone(), trickle, viewer.tuner.profile())
        };
        let mut params = profile.params();
        params.as_object_mut().expect("profile params are an object").extend([
            ("session".into(), json!(session)),
            ("sdp".into(), json!(sdp)),
            ("trickle".into(), json!(trickle)),
            ("display".into(), json!(display)),
            ("iceServers".into(), json!(ice.ice_servers)),
        ]);
        let res = link.request("answer", params).await;
        let res = match res {
            Ok(res) => res,
            Err(error) => {
                // A helper can finish after the RPC times out. Keep retrying close until it acknowledges.
                if let Some(viewer) = self.sessions.locked().get_mut(session) {
                    viewer.state = ViewerState::Failed;
                    viewer.error = Some(ScreenError::Offer);
                }
                if let Err(close_error) = self.close(session).await {
                    tracing::warn!(error = format!("{close_error:#}"), "couldn't close failed screen session");
                }
                return Err(error);
            }
        };
        let answer = res["sdp"].as_str().ok_or_else(|| anyhow!("the screen helper sent no answer"))?;
        let accepted = {
            let mut sessions = self.sessions.locked();
            if let Some(viewer) = sessions.get_mut(session) {
                if let Some(signaling) = &mut viewer.signaling {
                    signaling.answered()?;
                }
                if viewer.state == ViewerState::Prepared {
                    viewer.state = ViewerState::Started;
                }
                true
            } else {
                false
            }
        };
        if !accepted || !self.enabled() {
            self.close(session).await?;
            bail!("screen session closed while connecting");
        }
        self.emit();
        Ok(json!({"session": session, "sdp": answer}))
    }

    pub async fn close(&self, session: &str) -> Result<()> {
        self.fail_signaling(session, "screen session closed");
        let link = self.link.locked().clone();
        if let Some(link) = link {
            link.request("close", json!({"session": session})).await?;
        }
        self.session_closed(session);
        Ok(())
    }

    pub(super) fn session_closed(&self, session: &str) {
        if self.remove_session(session) {
            self.emit();
        }
    }

    #[cfg(any(unix, test))]
    pub(super) fn session_connected(&self, session: &str) {
        if let Some(viewer) = self.sessions.locked().get_mut(session)
            && viewer.state != ViewerState::Failed
        {
            viewer.state = ViewerState::Connected;
        }
    }

    #[cfg(any(unix, test))]
    pub(super) fn session_failed(&self, session: &str, error: Option<&str>) -> bool {
        if let Some(viewer) = self.sessions.locked().get_mut(session) {
            viewer.state = ViewerState::Failed;
            viewer.error = Some(ScreenError::from_helper(error));
        }
        self.remove_session(session)
    }

    /// A `stats` report: logs it, adds it to the session's summary, and returns the profile it was on and
    /// the one to switch to, when the selected pair's path or the link's bandwidth calls for another one.
    #[cfg(any(unix, test))]
    pub(super) fn session_stats(&self, session: &str, sample: &super::quality::Sample) -> Option<(Profile, Profile)> {
        let mut sessions = self.sessions.locked();
        let viewer = sessions.get_mut(session)?;
        let path = sample.path();
        sample.log(session, path);
        viewer.summary.add(sample, path);
        let previous = viewer.tuner.profile();
        viewer.tuner.next(sample, path).map(|next| (previous, next))
    }

    /// The helper didn't apply `tried`: the session is back on `previous`, so the next report asks again.
    /// Whether it's the session's first failed `tune` (the one `host.log` keeps).
    #[cfg(any(unix, test))]
    pub(super) fn tune_failed(&self, session: &str, tried: Profile, previous: Profile) -> bool {
        self.sessions.locked().get_mut(session).is_some_and(|viewer| viewer.tuner.revert(tried, previous))
    }

    pub(super) fn remove_session(&self, session: &str) -> bool {
        let mut sessions = self.sessions.locked();
        let removed = self.end_viewers(&mut sessions, |id, _| id == session);
        // The device that took over has gone (another may still be watching, view only): control goes back to the bots.
        let mut control = self.control.locked();
        if control.user.as_ref().is_some_and(|owner| !sessions.values().any(|v| &v.owner == owner)) {
            control.user = None;
        }
        removed
    }

    /// Removes the viewers `ends` picks; every removal goes through here, so each one's watcher reports how it ended.
    /// Whether any was removed.
    pub(super) fn end_viewers(
        &self,
        sessions: &mut HashMap<String, Viewer>,
        ends: impl Fn(&str, &Viewer) -> bool,
    ) -> bool {
        let now = crate::store::now_ms();
        let mut ended = self.ended.locked();
        let before = sessions.len();
        sessions.retain(|id, viewer| {
            let end = ends(id, viewer);
            if end {
                ended.insert(id.clone(), viewer.ended(now));
            }
            !end
        });
        sessions.len() < before
    }

    /// How `session` ended, once (`watch_viewer` reports it).
    fn take_ended(&self, session: &str) -> Option<EndedViewer> {
        self.ended.locked().remove(session)
    }

    /// `owner` (a device key) takes the screen from the bots, or hands it back.
    pub fn takeover(&self, owner: &str, on: bool) {
        self.control.locked().user = on.then(|| owner.to_owned());
        self.emit();
    }

    /// Only callable from this computer (see `api/devices.rs`).
    pub async fn set_enabled(&self, store: &crate::store::Store, on: bool) -> Result<()> {
        if on && cfg!(windows) {
            anyhow::bail!("Remote screen isn't available on Windows yet.");
        }
        store.kv_set(KV_ENABLED, if on { "1" } else { "0" })?;
        *self.enabled.locked() = Some(on);
        if !on {
            let link = self.link.locked().clone();
            if let Some(link) = link
                && let Err(error) = link.request("closeAll", json!({})).await
            {
                tracing::warn!(error = format!("{error:#}"), "couldn't close screen sessions");
            }
            self.end_viewers(&mut self.sessions.locked(), |_, _| true);
            *self.control.locked() = Control::default();
        }
        self.emit();
        Ok(())
    }
}

/// Media bypasses the API, so keep checking the device lease while a viewer is connected.
pub async fn watch_viewer(hub: Arc<Hub>, session: String, owner: String) {
    loop {
        tokio::time::sleep(Duration::from_secs(5)).await;
        let expired = {
            let sessions = hub.screen.sessions.locked();
            let Some(viewer) = sessions.get(&session) else { break };
            let now = crate::store::now_ms();
            viewer.expired(now)
        };
        if expired || !crate::api::devices::may_view_screen(&hub, &owner) || !hub.screen.enabled() {
            if let Err(error) = hub.screen.close(&session).await {
                tracing::warn!(error = format!("{error:#}"), "couldn't close expired screen session");
                continue;
            }
            break;
        }
    }
    if let Some(ended) = hub.screen.take_ended(&session) {
        let summary = Value::Object(ended.fields());
        tracing::info!(session, %summary, "screen session ended");
        crate::analytics::remote_screen_finished(&hub, &owner, &ended);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::screen::helper::Link;
    use crate::screen::quality::{Path, Sample};
    use std::sync::Mutex;
    use std::sync::atomic::AtomicI64;
    use tokio::sync::{broadcast, mpsc};

    #[test]
    fn an_ended_session_is_reported_once_with_how_far_it_got() {
        let (tx, _) = broadcast::channel(8);
        let screen = Screen::new(Some(true), tx);
        let (tx, _) = mpsc::unbounded_channel();
        *screen.link.locked() =
            Some(Arc::new(Link { id: 1, tx, pending: Mutex::default(), next_id: AtomicI64::new(1) }));
        let id = screen.prepare("phone", IceConfig::default(), false).unwrap()["session"].as_str().unwrap().to_owned();
        screen.sessions.locked().get_mut(&id).unwrap().state = ViewerState::Connected;
        assert!(screen.remove_session(&id));
        let ended = screen.take_ended(&id).unwrap();
        assert_eq!(ended.outcome, "connected");
        assert!(!ended.relay, "no TURN servers were handed out");
        assert!(screen.take_ended(&id).is_none(), "reported once");
        assert!(!screen.remove_session(&id));
    }

    #[test]
    fn stats_reports_tune_the_session_and_add_up_for_its_end() {
        let (tx, _) = broadcast::channel(8);
        let screen = Screen::new(Some(true), tx);
        let (tx, _) = mpsc::unbounded_channel();
        *screen.link.locked() =
            Some(Arc::new(Link { id: 1, tx, pending: Mutex::default(), next_id: AtomicI64::new(1) }));
        let id = screen.prepare("phone", IceConfig::default(), false).unwrap()["session"].as_str().unwrap().to_owned();
        let sample: Sample = serde_json::from_value(json!({
            "localType": "host", "localAddress": "100.101.1.2", "remoteType": "host", "remoteAddress": "100.90.3.4",
            "rttMs": 40, "fps": 30, "width": 1600, "height": 900, "packetsSent": 100, "packetsLost": 1,
        }))
        .unwrap();
        assert_eq!(screen.session_stats(&id, &sample), Some((Profile::Lan, Profile::Remote)), "no TURN: guessed LAN");
        assert_eq!(screen.session_stats(&id, &sample), None);
        assert!(screen.tune_failed(&id, Profile::Remote, Profile::Lan), "the first failure is logged");
        assert!(!screen.tune_failed(&id, Profile::Remote, Profile::Lan), "a later one only at debug");
        assert_eq!(
            screen.session_stats(&id, &sample),
            Some((Profile::Lan, Profile::Remote)),
            "a failed tune is asked again"
        );
        assert!(screen.remove_session(&id));
        let ended = screen.take_ended(&id).unwrap();
        assert_eq!(ended.summary.path, Some(Path::Tailscale));
        assert_eq!(ended.summary.min_size, Some((1600, 900)));
        assert_eq!(ended.summary.median_rtt_ms(), Some(40.0));
        let sent = crate::analytics::tests::queued(|hub| crate::analytics::remote_screen_finished(hub, "k", &ended));
        let p = &sent[0]["properties"];
        assert_eq!(
            json!([p["path"], p["rtt_ms"], p["loss_pct"], p["avg_fps"], p["min_width"], p["max_height"], p["outcome"]]),
            json!(["tailscale", 40.0, 1.0, 30.0, 1600, 900, "abandoned"]),
            "remote_screen_finished carries the summary"
        );
        assert!(screen.session_stats("gone", &sample).is_none());
    }

    #[test]
    fn a_failed_session_reports_a_bounded_error_category_and_never_raw_text() {
        let (tx, _) = broadcast::channel(8);
        let screen = Screen::new(Some(true), tx);
        let (tx, _) = mpsc::unbounded_channel();
        *screen.link.locked() =
            Some(Arc::new(Link { id: 1, tx, pending: Mutex::default(), next_id: AtomicI64::new(1) }));
        let id = screen.prepare("phone", IceConfig::default(), false).unwrap()["session"].as_str().unwrap().to_owned();
        assert!(screen.session_failed(&id, Some("encode")));
        let ended = screen.take_ended(&id).unwrap();
        assert_eq!(ended.outcome, "failed");
        assert_eq!(ended.error, Some(ScreenError::Encode));
        let sent = crate::analytics::tests::queued(|hub| crate::analytics::remote_screen_finished(hub, "k", &ended));
        assert_eq!(sent[0]["properties"]["outcome"], "failed");
        assert_eq!(sent[0]["properties"]["error"], "encode");

        let raw_id =
            screen.prepare("phone", IceConfig::default(), false).unwrap()["session"].as_str().unwrap().to_owned();
        assert!(screen.session_failed(&raw_id, Some("/secret/path/ximagesrc failed")));
        let raw_ended = screen.take_ended(&raw_id).unwrap();
        assert_eq!(raw_ended.error, Some(ScreenError::Other));
        let sent =
            crate::analytics::tests::queued(|hub| crate::analytics::remote_screen_finished(hub, "k", &raw_ended));
        assert_eq!(sent[0]["properties"]["error"], "other");
    }

    #[test]
    fn prepared_sessions_are_bounded_and_do_not_count_as_viewers() {
        let (tx, _) = broadcast::channel(8);
        let screen = Screen::new(Some(true), tx);
        let (tx, _) = mpsc::unbounded_channel();
        *screen.link.locked() =
            Some(Arc::new(Link { id: 1, tx, pending: Mutex::default(), next_id: AtomicI64::new(1) }));
        let config = IceConfig {
            ice_servers: vec![IceServer {
                urls: vec!["turns:turn.cloudflare.com:443?transport=tcp".into()],
                username: Some("u".into()),
                credential: Some("secret".into()),
            }],
            ..IceConfig::default()
        };
        let prepared = screen.prepare("phone", config, false).unwrap();
        let id = prepared["session"].as_str().unwrap();
        assert!(screen.owns_session(id, "phone"));
        assert!(!screen.owns_session(id, "other"));
        assert_eq!(prepared["iceServers"][0]["credential"], "secret");
        assert_eq!(screen.state()["viewers"], 0);
        assert!(!screen.state().to_string().contains("secret"));
        for _ in 0..3 {
            screen.prepare("phone", IceConfig::default(), false).unwrap();
        }
        assert!(screen.prepare("phone", IceConfig::default(), false).is_err());
        for viewer in screen.sessions.locked().values_mut() {
            viewer.pending_until = 0;
        }
        assert!(screen.prepare("phone", IceConfig::default(), false).is_ok());
        let live = screen.prepare("watching", IceConfig::default(), false).unwrap();
        let live_id = live["session"].as_str().unwrap();
        {
            let mut sessions = screen.sessions.locked();
            let viewer = sessions.get_mut(live_id).unwrap();
            viewer.state = ViewerState::Started;
            viewer.ice.expires_at = 0;
        }
        screen.prepare("another", IceConfig::default(), false).unwrap();
        assert!(
            screen.owns_session(live_id, "watching"),
            "credential expiry must still close the helper through the viewer watcher"
        );
        *screen.enabled.locked() = Some(false);
        assert!(screen.prepare("phone", IceConfig::default(), false).is_err());
    }

    #[test]
    fn control_goes_back_to_the_bots_when_the_device_that_took_over_leaves() {
        let (tx, _) = broadcast::channel(8);
        let screen = Screen::new(Some(true), tx);
        let (tx, _) = mpsc::unbounded_channel();
        *screen.link.locked() =
            Some(Arc::new(Link { id: 1, tx, pending: Mutex::default(), next_id: AtomicI64::new(1) }));
        let session = |owner: &str| {
            screen.prepare(owner, IceConfig::default(), false).unwrap()["session"].as_str().unwrap().to_owned()
        };
        let watching = session("desktop");
        let phone = session("phone");
        screen.takeover("phone", true);
        assert!(screen.remove_session(&phone));
        assert_eq!(screen.state()["userControl"], false, "a view-only picture elsewhere keeps no takeover alive");
        screen.takeover("desktop", true);
        let again = session("desktop");
        assert!(screen.remove_session(&watching));
        assert_eq!(screen.state()["userControl"], true, "its other session still has the screen");
        assert!(screen.remove_session(&again));
        assert_eq!(screen.state()["userControl"], false);
    }
}
