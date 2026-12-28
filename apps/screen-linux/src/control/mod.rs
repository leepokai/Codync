//! Where capture and input come from: the xdg `RemoteDesktop` + `ScreenCast` portals (approved
//! once), or, where there are no such portals (a cloud computer's virtual desktop), the X display
//! in `$DISPLAY` straight away.

mod portal_session;
pub mod still;

use crate::x11::{self, X11};
use anyhow::Result;
use codync_computer::input::Event;
use codync_computer::portal;
use codync_screen_protocol::{PROTOCOL, Placement, PortalGrant, Status};
use portal_session::{Portal, Saved};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};
use tokio::sync::{Mutex, MutexGuard};

/// How long a desktop that remembers the approval takes to share again. Past it, its dialog waits for a person.
const REMEMBERS_WITHIN: Duration = Duration::from_secs(10);

/// A screen as the host sees it. `width`/`height` are the coordinate space of input events and of the host's
/// `Display` points.
#[derive(Clone, Debug)]
pub struct Display {
    pub id: u32,
    pub width: f64,
    pub height: f64,
    pub desktop: Option<Placement>,
}

#[derive(Clone)]
pub enum Backend {
    Portal(Portal),
    X11(Arc<X11>),
}

impl Backend {
    pub fn is_active(&self) -> bool {
        match self {
            Self::Portal(p) => p.is_active(),
            Self::X11(_) => true,
        }
    }

    pub fn status(&self) -> Status {
        match self {
            Self::Portal(p) => p.status(),
            Self::X11(x) => x.status(),
        }
    }

    pub fn display(&self, id: Option<u32>) -> Result<Display> {
        match self {
            Self::Portal(p) => p.display(id),
            Self::X11(x) => x.display(id),
        }
    }

    /// A live video source for one display; each pipeline gets its own.
    pub async fn source(&self, d: &Display) -> Result<gst::Element> {
        match self {
            Self::Portal(p) => p.source(d).await,
            Self::X11(x) => x.source(),
        }
    }

    pub async fn input(&self, d: &Display, event: &Event) -> Result<()> {
        match self {
            Self::Portal(p) => p.input(d, event).await,
            Self::X11(x) => {
                let (x, d, event) = (x.clone(), d.clone(), event.clone());
                tokio::task::spawn_blocking(move || x.perform(&d, &event)).await?
            }
        }
    }

    /// A command for this screen's session: on X11 it gets the display.
    pub fn command(&self, program: &str) -> tokio::process::Command {
        let mut command = tokio::process::Command::new(program);
        if let Self::X11(x) = self {
            command.env("DISPLAY", x.name());
        }
        command
    }
}

/// The screen this helper shares and controls, one for as long as it runs.
pub struct Control {
    /// `None` until the portal is set up, or while no X display is reachable ([`Control::backend`]).
    backend: Mutex<Option<Backend>>,
    /// The session has screen sharing portals (once seen, they stay): use them, never the X display.
    portals: AtomicBool,
    saved: Saved,
    /// Held while the desktop is asked, so it never shows two dialogs.
    asking: Mutex<()>,
    /// An earlier approval is still to be opened again.
    reopening: AtomicBool,
    /// When the desktop was first asked for it.
    reopened: OnceLock<Instant>,
}

impl Control {
    pub fn new(data: &Path) -> Self {
        let saved = Saved::new(data);
        Self {
            backend: Mutex::default(),
            portals: AtomicBool::default(),
            reopening: AtomicBool::new(saved.read().is_some()),
            reopened: OnceLock::new(),
            saved,
            asking: Mutex::default(),
        }
    }

    /// The backend, locked: the portal once set up; else, on a session without screen sharing
    /// portals, the X display once it's reachable (it may start after the helper).
    pub async fn backend(&self) -> MutexGuard<'_, Option<Backend>> {
        let mut backend = self.backend.lock().await;
        if backend.is_none()
            && let Some(name) = x11::display_name()
            && !self.portals().await
        {
            *backend = X11::open(&name).map(Backend::X11);
        }
        backend
    }

    /// Whether this session has screen sharing portals. Asked again until it does: they may come
    /// up with the desktop session after the helper started.
    async fn portals(&self) -> bool {
        if !self.portals.load(Ordering::Relaxed) && portal::available().await {
            self.portals.store(true, Ordering::Relaxed);
        }
        self.portals.load(Ordering::Relaxed)
    }

    pub async fn status(&self) -> Status {
        if let Some(backend) = self.backend().await.as_ref() {
            return backend.status();
        }
        let portal = if self.portals().await {
            let waits_for_a_person = self
                .reopened
                .get()
                .is_some_and(|at| at.elapsed() > REMEMBERS_WITHIN);
            (self.reopening() && !waits_for_a_person).then_some(PortalGrant::Reopening)
        } else {
            Some(PortalGrant::Missing)
        };
        Status {
            portal,
            ..status(&[], false, false)
        }
    }

    /// Opens the portal session for the person who asked (a system dialog the first time). A plain X display has
    /// nothing to approve, unless the session's portals came up after the helper chose it. True when it replaced the
    /// screen viewers were watching.
    pub async fn request_permission(&self) -> Result<bool> {
        let _asking = self.asking.lock().await;
        let current = self.backend().await.clone();
        let previous = match &current {
            Some(Backend::X11(_)) if !self.portals().await => return Ok(false),
            Some(Backend::Portal(portal)) if portal.has_input() => return Ok(false),
            Some(Backend::Portal(portal)) if portal.is_active() => Some(portal),
            _ => None,
        };
        // One shared without control: what it remembers would share it the same way.
        let token = if previous.is_none() {
            self.saved.read()
        } else {
            None
        };
        let next = Portal::start(&self.saved, token.as_deref()).await?;
        self.reopening.store(false, Ordering::Relaxed);
        if let Some(previous) = previous {
            previous.close().await?;
        }
        *self.backend.lock().await = Some(Backend::Portal(next));
        Ok(current.is_some())
    }

    pub fn reopening(&self) -> bool {
        self.reopening.load(Ordering::Relaxed)
    }

    /// Opens an earlier approval again, with nobody having asked: at most one dialog, for a desktop that forgot it.
    /// Dismissed, it isn't asked again; anything else that fails (no desktop yet) can be tried again.
    pub async fn reopen(&self) {
        let _asking = self.asking.lock().await;
        if !self.reopening() || !self.portals().await {
            return;
        }
        let Some(token) = self.saved.read() else {
            self.reopening.store(false, Ordering::Relaxed);
            return;
        };
        self.reopened.get_or_init(Instant::now);
        match Portal::start(&self.saved, Some(&token)).await {
            Ok(portal) => *self.backend.lock().await = Some(Backend::Portal(portal)),
            Err(error) if portal::dismissed(&error) => {
                tracing::info!("sharing the screen again was turned down; waiting to be asked");
                self.saved.forget();
            }
            Err(error) => {
                tracing::warn!(
                    error = format!("{error:#}"),
                    "couldn't share the screen again yet"
                );
                return;
            }
        }
        self.reopening.store(false, Ordering::Relaxed);
    }
}

/// The status the host reads.
pub fn status(displays: &[Display], capture: bool, input: bool) -> Status {
    let displays = displays.iter().map(|d| codync_screen_protocol::Display {
        id: d.id,
        name: format!("Display {}", d.id + 1),
        width: d.width,
        height: d.height,
        main: d.id == 0,
        desktop: d.desktop,
    });
    let (major, minor, ..) = gst::version();
    Status {
        protocol: PROTOCOL,
        platform: "linux".into(),
        permission_app: "Codync Screen".into(),
        displays: displays.collect(),
        capture,
        input,
        trickle: true,
        portal: None,
        gstreamer: Some(format!("{major}.{minor}")),
    }
}
