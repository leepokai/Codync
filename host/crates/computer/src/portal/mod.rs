//! One xdg `RemoteDesktop` session with a `ScreenCast` stream of every monitor, as GNOME and KDE offer them: what their
//! dialog asks for once, the streams' `PipeWire` connection, and input ([`Session::perform`]). Reading frames takes a
//! `PipeWire` client, which is the caller's.

mod input;

use crate::input::{Event, Point};
use anyhow::{Context, Result, bail};
use ashpd::desktop::remote_desktop::{DeviceType, RemoteDesktop, SelectDevicesOptions};
use ashpd::desktop::screencast::{CursorMode, Screencast, SelectSourcesOptions, SourceType};
use ashpd::desktop::{PersistMode, ResponseError};
use futures_util::StreamExt;
use std::os::fd::OwnedFd;
use std::sync::{Mutex, MutexGuard, PoisonError};

/// A monitor of the session.
#[derive(Clone, Debug)]
pub struct Monitor {
    /// The `PipeWire` node with its picture.
    pub node: u32,
    /// Where the desktop places it, in logical pixels; KDE 5 doesn't say.
    pub position: (i32, i32),
    /// Its size in logical pixels (physical ones on GNOME without fractional scaling).
    pub size: (i32, i32),
}

pub struct Session {
    remote: RemoteDesktop,
    screencast: Screencast,
    handle: ashpd::desktop::Session<RemoteDesktop>,
    monitors: Vec<Monitor>,
    input: bool,
    token: Option<String>,
    /// Where a button held down is, until it is let go.
    held: Mutex<Option<Point>>,
}

impl Session {
    /// Asks the desktop for the monitors, the pointer and the keyboard: its dialog, or none when `token` is one it
    /// still honors.
    pub async fn start(token: Option<&str>) -> Result<Self> {
        let remote = RemoteDesktop::new().await.context("the RemoteDesktop portal isn't available")?;
        let screencast = Screencast::new().await.context("the ScreenCast portal isn't available")?;
        let handle = remote.create_session(Default::default()).await?;
        let started = match Self::ask(&remote, &screencast, &handle, token).await {
            Ok(started) => started,
            Err(error) => {
                // It would stay for as long as this process runs.
                if let Err(error) = handle.close().await {
                    tracing::debug!(error = format!("{error:#}"), "the desktop already ended the session");
                }
                return Err(error);
            }
        };
        let (monitors, input, token) = started;
        if input {
            // Without a mouse plugged in, GNOME adds a pointer at the first event and apps miss a click sent with it:
            // a motion of nothing adds it now.
            if let Err(error) = remote.notify_pointer_motion(&handle, 0.0, 0.0, Default::default()).await {
                tracing::debug!(error = format!("{error:#}"), "the pointer couldn't be woken");
            }
        }
        Ok(Self { remote, screencast, handle, monitors, input, token, held: Mutex::default() })
    }

    /// What was granted on `session`: the monitors, whether input too, and what asks for the same again.
    async fn ask(
        remote: &RemoteDesktop,
        screencast: &Screencast,
        session: &ashpd::desktop::Session<RemoteDesktop>,
        token: Option<&str>,
    ) -> Result<(Vec<Monitor>, bool, Option<String>)> {
        let devices = SelectDevicesOptions::default()
            .set_devices(DeviceType::Keyboard | DeviceType::Pointer)
            .set_persist_mode(PersistMode::ExplicitlyRevoked)
            .set_restore_token(token);
        remote.select_devices(session, devices).await?;
        let sources = SelectSourcesOptions::default()
            .set_cursor_mode(CursorMode::Embedded)
            .set_sources(ashpd::enumflags2::BitFlags::from(SourceType::Monitor))
            .set_multiple(true);
        screencast.select_sources(session, sources).await?;
        let started = remote
            .start(session, None, Default::default())
            .await?
            .response()
            .context("remote access to this screen was not allowed")?;
        let monitors: Vec<Monitor> = started
            .streams()
            .iter()
            .map(|s| Monitor {
                node: s.pipe_wire_node_id(),
                position: s.position().unwrap_or((0, 0)),
                size: s.size().unwrap_or((1920, 1080)),
            })
            .collect();
        if monitors.is_empty() {
            bail!("the portal shared no screen");
        }
        let input = started.devices().contains(DeviceType::Pointer | DeviceType::Keyboard);
        Ok((monitors, input, started.restore_token().map(str::to_owned)))
    }

    pub fn monitors(&self) -> &[Monitor] {
        &self.monitors
    }

    /// Whether the pointer and the keyboard were allowed too.
    pub fn input(&self) -> bool {
        self.input
    }

    /// What asks for the same again without a dialog, on a desktop that remembers.
    pub fn token(&self) -> Option<&str> {
        self.token.as_deref()
    }

    /// The streams' `PipeWire` connection; each reader needs its own.
    pub async fn pipewire(&self) -> Result<OwnedFd> {
        Ok(self.screencast.open_pipe_wire_remote(&self.handle, Default::default()).await?)
    }

    /// `event` on `monitor`, one of this session's, its positions in points of which `scale` make a logical pixel:
    /// where [`clicks_count_frame_pixels`], the picture's pixels; else 1.
    pub async fn perform(&self, monitor: &Monitor, scale: f64, event: &Event) -> Result<()> {
        input::perform(self, monitor, scale, event).await
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "`LockExt` is the host's; this recovers a poisoned lock the same way"
    )]
    fn held(&self) -> MutexGuard<'_, Option<Point>> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub async fn close(&self) -> Result<()> {
        Ok(self.handle.close().await?)
    }

    /// Waits until the desktop ends the session (someone stopped sharing there).
    pub async fn closed(&self) -> Result<()> {
        self.handle.receive_closed().await?.next().await;
        Ok(())
    }
}

/// Whether `error`, of [`Session::start`], is the person at the computer saying no.
pub fn dismissed(error: &anyhow::Error) -> bool {
    error.chain().any(|cause| {
        matches!(cause.downcast_ref::<ashpd::Error>(), Some(ashpd::Error::Response(ResponseError::Cancelled)))
    })
}

/// Whether a click's position counts pixels of the monitor's stream (GNOME) rather than the desktop's logical ones.
pub async fn clicks_count_frame_pixels() -> bool {
    let look = async {
        let bus = zbus::fdo::DBusProxy::new(&zbus::Connection::session().await?).await?;
        anyhow::Ok(bus.name_has_owner("org.gnome.Mutter.ScreenCast".try_into()?).await?)
    };
    look.await.unwrap_or(false)
}

/// Whether this session offers both portals (D-Bus may start xdg-desktop-portal to answer).
pub async fn available() -> bool {
    match probe().await {
        Ok(()) => true,
        Err(error) => {
            tracing::debug!(error = format!("{error:#}"), "no screen sharing portal on this session");
            false
        }
    }
}

async fn probe() -> Result<()> {
    let conn = zbus::Connection::session().await?;
    let properties = zbus::fdo::PropertiesProxy::builder(&conn)
        .destination("org.freedesktop.portal.Desktop")?
        .path("/org/freedesktop/portal/desktop")?
        .build()
        .await?;
    for interface in ["org.freedesktop.portal.RemoteDesktop", "org.freedesktop.portal.ScreenCast"] {
        properties
            .get(zbus::names::InterfaceName::from_static_str(interface)?, "version")
            .await
            .with_context(|| format!("{interface} isn't offered"))?;
    }
    Ok(())
}
