//! `codync-screen`: Remote screen for Linux. The host (`codync-host`) starts it
//! while Remote screen is on; it connects to `~/.codync/screen.sock` and serves
//! the same JSON-RPC as the macOS helper (`codync-screen-protocol`):
//! capture and input through the xdg `RemoteDesktop` + `ScreenCast` portals
//! (approved once, then restored from a saved token) or, without them, straight
//! from the X display (`x11/`), video as H.264 over GStreamer `webrtcbin`, and
//! the accessibility tree over AT-SPI.

mod a11y;
mod backend;
mod bus;
mod candidates;
mod check;
mod connection;
mod encoding;
mod input;
mod link;
mod negotiation;
mod peer;
mod portal;
mod portal_input;
mod sessions;
mod stats;
mod stream;
mod video;
mod x11;

use anyhow::{Context, Result, anyhow, bail};
use backend::{Backend, Display};
use codync_screen_protocol::{
    Answered, Done, Notification, Permission, PortalGrant, Refusal, Request, ScreenshotReply,
    SessionState, Status, StreamFailure,
};
use input::{Event, Press};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, PoisonError};
use std::time::Duration;
use tokio::net::UnixStream;
use tokio::sync::{Mutex, mpsc};

fn data_dir() -> PathBuf {
    std::env::var_os("CODYNC_HOME").map_or_else(
        || dirs::home_dir().expect("HOME must be set").join(".codync"),
        PathBuf::from,
    )
}

/// Messages to the host, one JSON line each.
pub type Outbox = mpsc::UnboundedSender<Value>;

/// The press held down, and the viewer session that pressed it (`None`: a bot's `input`).
#[derive(Default)]
struct Held {
    owner: Option<String>,
    press: Option<(Display, Press)>,
}

pub struct Helper {
    /// `None` until the portal is set up, or while no X display is reachable (`current_backend`).
    backend: Arc<Mutex<Option<Backend>>>,
    /// The session has screen sharing portals (once seen, they stay): use them, never the X display.
    portals: AtomicBool,
    /// A viewer's `Down` on its display, until its `Up`.
    held: std::sync::Mutex<Held>,
    last_status: Mutex<Option<Status>>,
    sessions: sessions::Sessions,
    out: Outbox,
    /// GStreamer calls `ended` from its own threads, outside the Tokio runtime.
    rt: tokio::runtime::Handle,
}

#[tokio::main]
async fn main() -> Result<()> {
    // The host asks whether this can run here, without starting it.
    if std::env::args().any(|arg| arg == "--check") {
        return check::run(std::env::args().any(|arg| arg == "x11")).await;
    }
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "codync_screen=info".into()),
        )
        .init();
    gst::init().context("starting GStreamer")?;
    // Starting the helper must not display a system dialog. Setup explicitly opens a session.
    let backend = Arc::new(Mutex::new(None));
    // The host that started us: the only one we talk to (`peer.rs`).
    let host = std::os::unix::process::parent_id();
    let mut refused: HashMap<Refusal, u64> = HashMap::new();
    let mut logged = peer::RefusalLog::default();
    loop {
        if std::os::unix::process::parent_id() != host {
            tracing::info!("codync-host that started us is gone; quitting");
            return Ok(());
        }
        match UnixStream::connect(data_dir().join("screen.sock")).await {
            Ok(sock) => {
                if let Err(reason) = peer::check_host(&sock, host) {
                    let count = refused.entry(reason).or_default();
                    *count += 1;
                    if logged.should_log(reason, std::time::Instant::now()) {
                        tracing::warn!(
                            ?reason,
                            count = *count,
                            "refused a process on screen.sock that isn't our codync-host"
                        );
                    }
                    drop(sock);
                    tokio::time::sleep(Duration::from_secs(2)).await;
                    continue;
                }
                tracing::info!("connected to codync-host");
                // A refusal after this host is the start of a new streak: log it at once.
                logged = peer::RefusalLog::default();
                if let Err(error) = serve(sock, &backend, std::mem::take(&mut refused)).await {
                    tracing::warn!(error = format!("{error:#}"), "host link ended");
                }
            }
            Err(error) => tracing::debug!(%error, "codync-host isn't listening yet"),
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
}

async fn serve(
    sock: UnixStream,
    backend: &Arc<Mutex<Option<Backend>>>,
    refused: HashMap<Refusal, u64>,
) -> Result<()> {
    let (out, outbox) = mpsc::unbounded_channel::<Value>();
    let helper = Arc::new(Helper {
        backend: backend.clone(),
        portals: AtomicBool::default(),
        held: std::sync::Mutex::default(),
        last_status: Mutex::new(None),
        sessions: sessions::Sessions::default(),
        out: out.clone(),
        rt: tokio::runtime::Handle::current(),
    });
    for (reason, count) in refused {
        let _ = helper.notify(&Notification::Refused { reason, count });
    }
    helper.send_status().await;
    let watched = helper.clone();
    let status_task = tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(3)).await;
            watched.send_status().await;
        }
    });
    let serving = helper.clone();
    let result = link::serve(sock, out, outbox, move |request| {
        let helper = serving.clone();
        async move { handle(&helper, request).await }
    })
    .await;
    status_task.abort();
    helper.sessions.close_all().await;
    helper.release_held(None).await;
    result
}

async fn handle(h: &Arc<Helper>, request: Request) -> Result<Value> {
    // Close requests remain valid before setup; whatever needs the screen asks for the granted session.
    let reply = match request {
        Request::RequestPermission(p) => {
            if p.permission != Permission::Portal {
                bail!("Linux uses the screen sharing portal");
            }
            h.request_permission().await?;
            h.send_status().await;
            json!(Done {})
        }
        Request::CloseAll(_) => {
            h.sessions.close_all().await;
            h.release_held(None).await;
            json!(Done {})
        }
        Request::Close(p) => {
            h.sessions.close(&p.session).await;
            h.release_held(Some(&p.session)).await;
            json!(Done {})
        }
        Request::Answer(p) => {
            let backend = h.backend().await?;
            let sdp = h
                .sessions
                .answer(p.session.clone(), &p.sdp, async {
                    let d = backend.display(p.display)?;
                    let source = backend.source(&d).await?;
                    let session = stream::Session::new(&d, &source, h, &p)?;
                    let answer = session.answer(&p.sdp).await?;
                    Ok((session, answer))
                })
                .await?;
            json!(Answered { sdp })
        }
        Request::Tune(p) => {
            let encoding = encoding::Encoding::new(p.encoding);
            h.sessions.tune(&p.session, encoding).await?;
            json!(Done {})
        }
        Request::Candidate(p) => {
            h.sessions.candidate(&p.session, &p.candidate).await?;
            json!(Done {})
        }
        Request::Screenshot(p) => {
            let backend = h.backend().await?;
            let source = backend.source(&backend.display(Some(p.display))?).await?;
            let data = stream::screenshot(source, p.width, p.height).await?;
            json!(ScreenshotReply { data })
        }
        Request::Input(p) => {
            let backend = h.backend().await?;
            let display = backend.display(Some(p.display))?;
            let event = Event::parse(&json!(p.event))?;
            h.input(&backend, &display, None, event).await?;
            json!(Done {})
        }
        Request::UiTree(p) => {
            let display = h.backend().await?.display(Some(p.display))?;
            json!(a11y::frontmost(&display).await?)
        }
        Request::OpenApp(p) => {
            input::open_app(&h.backend().await?, &p.name).await?;
            json!(Done {})
        }
        Request::FocusedField(_) | Request::DriverTools(_) | Request::DriverCall(_) => {
            bail!("only Codync Screen on macOS answers this")
        }
    };
    Ok(reply)
}

impl Helper {
    async fn backend(&self) -> Result<Backend> {
        self.current_backend()
            .await
            .clone()
            .filter(Backend::is_active)
            .ok_or_else(|| anyhow!("Set up Computer access in Codync on this computer first."))
    }

    /// One input event from `owner`'s session. An `Up` lets go of the modifiers its `Down`
    /// pressed, not the ones it carries: the user may let go of a modifier before the button.
    async fn input(
        &self,
        backend: &Backend,
        d: &Display,
        owner: Option<&str>,
        event: Event,
    ) -> Result<()> {
        let event = {
            let mut held = self.held();
            if matches!(event, Event::Down(_)) {
                held.owner = owner.map(str::to_owned);
            }
            input::track_held(&mut held.press, d, event)
        };
        backend.input(d, &event).await
    }

    /// Lets go of a `Down` whose viewer left before its `Up`: `owner`'s only, so a viewer leaving
    /// never ends another one's drag; `None` lets go of any.
    async fn release_held(&self, owner: Option<&str>) {
        let Some((d, press)) = ({
            let mut held = self.held();
            if owner.is_some() && held.owner.as_deref() != owner {
                return;
            }
            held.press.take()
        }) else {
            return;
        };
        let released = match self.backend().await {
            Ok(backend) => backend.input(&d, &Event::Up(press)).await,
            Err(error) => Err(error),
        };
        if let Err(error) = released {
            tracing::debug!(
                error = format!("{error:#}"),
                "couldn't let go of a held button"
            );
        }
    }

    fn held(&self) -> std::sync::MutexGuard<'_, Held> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }

    async fn send_status(&self) {
        let status = self.current_backend().await.as_ref().map(Backend::status);
        let status = match status {
            Some(status) => status,
            None => Status {
                portal: (!self.portals().await).then_some(PortalGrant::Missing),
                ..backend::status(&[], false, false)
            },
        };
        let mut last = self.last_status.lock().await;
        if last.as_ref() == Some(&status) {
            return;
        }
        *last = Some(status.clone());
        // Fails only once the host link is gone; the next link starts a new Helper that sends its status first.
        let _ = self.notify(&Notification::Status(status));
    }

    /// One notification to the host; fails once the host link is gone.
    fn notify(&self, notification: &Notification) -> Result<()> {
        let mut message = json!(notification);
        message["jsonrpc"] = json!("2.0");
        self.out
            .send(message)
            .map_err(|_| anyhow!("the host link closed"))
    }

    /// Tells the host a session's state. It fails only once the host link is gone, and the host drops every session
    /// of a helper whose link ended, so a lost notice changes nothing there.
    fn notify_session(&self, id: &str, state: SessionState) {
        let session = id.to_owned();
        if let Err(error) = self.notify(&Notification::Session { session, state }) {
            tracing::debug!(%error, session = id, ?state, "session notice not sent");
        }
    }

    /// A session's WebRTC connection ended on its own.
    pub fn ended(self: &Arc<Self>, id: &str) {
        let this = self.clone();
        let id = id.to_owned();
        self.rt.spawn(async move {
            this.sessions.close(&id).await;
            this.notify_session(&id, SessionState::Closed);
            this.release_held(Some(&id)).await;
        });
    }

    async fn connected(self: &Arc<Self>, id: &str, peer: &gst::Element) {
        if let Some(first) = self.sessions.connected(id, peer).await {
            self.notify_session(id, SessionState::Connected);
            if first {
                stats::watch(self.clone(), id.to_owned(), peer.clone());
            }
        }
    }

    async fn ended_peer(&self, id: &str, peer: &gst::Element) {
        self.sessions
            .close_peer(id, peer, || {
                self.notify_session(id, SessionState::Closed);
            })
            .await;
        self.release_held(Some(id)).await;
    }

    /// Session `id`'s pipeline failed: it ends, and the host hears why. Only while `peer` is still its connection, so
    /// a late error of a pipeline already replaced ends nothing.
    pub fn failed(self: &Arc<Self>, id: &str, peer: gst::Element, error: StreamFailure) {
        let this = self.clone();
        let id = id.to_owned();
        self.rt.spawn(async move {
            this.sessions
                .close_peer(&id, &peer, || {
                    this.notify_session(&id, SessionState::Failed { error });
                })
                .await;
            this.release_held(Some(&id)).await;
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_viewer_leaving_lets_go_only_of_its_own_press() {
        let (out, _events) = mpsc::unbounded_channel();
        let helper = Helper {
            backend: Arc::new(Mutex::new(None)),
            portals: AtomicBool::new(false),
            held: std::sync::Mutex::default(),
            last_status: Mutex::new(None),
            sessions: sessions::Sessions::default(),
            out,
            rt: tokio::runtime::Handle::current(),
        };
        let display = Display {
            id: 0,
            x: 0,
            y: 0,
            width: 100.0,
            height: 100.0,
        };
        let press = Press {
            at: (1.0, 1.0),
            button: input::Button::Left,
            modifiers: vec![],
        };
        *helper.held() = Held {
            owner: Some("a".into()),
            press: Some((display, press)),
        };
        helper.release_held(Some("b")).await;
        assert!(
            helper.held().press.is_some(),
            "another viewer's drag goes on"
        );
        helper.release_held(Some("a")).await;
        assert!(
            helper.held().press.is_none(),
            "its own viewer leaving lets go"
        );
    }
}
