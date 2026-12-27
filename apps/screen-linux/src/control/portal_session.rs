//! The desktop's portal session (`codync_computer::portal`), which viewers and bots share: approved once, then opened
//! again from what the desktop gave to remember it by.

use super::Display;
use crate::source;
use anyhow::{Result, anyhow};
use codync_computer::portal::{Monitor, Session, clicks_count_frame_pixels};
use codync_screen_protocol::{Placement, PortalGrant, Status};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone)]
pub struct Portal(Arc<Inner>);

struct Inner {
    session: Session,
    /// Each of the session's monitors as a display.
    displays: Vec<Display>,
    active: AtomicBool,
}

impl Portal {
    /// Asks the desktop, without a dialog when it still honors `token`.
    pub async fn start(saved: &Saved, token: Option<&str>) -> Result<Self> {
        let session = Session::start(token).await?;
        if let Some(token) = session.token() {
            saved.write(token);
        }
        let displays = match displays(&session).await {
            Ok(displays) => displays,
            Err(error) => {
                // Nobody would use it, and each new try would leave another one open.
                if let Err(error) = session.close().await {
                    tracing::warn!(
                        error = format!("{error:#}"),
                        "couldn't end a session that can't be used"
                    );
                }
                return Err(error);
            }
        };
        let portal = Self(Arc::new(Inner {
            session,
            displays,
            active: AtomicBool::new(true),
        }));
        // Ending sharing in the system UI must make setup available again.
        let watched = portal.clone();
        tokio::spawn(async move {
            if let Err(error) = watched.0.session.closed().await {
                tracing::warn!(
                    error = format!("{error:#}"),
                    "could not watch the screen sharing session"
                );
            }
            watched.0.active.store(false, Ordering::Relaxed);
        });
        Ok(portal)
    }

    pub fn is_active(&self) -> bool {
        self.0.active.load(Ordering::Relaxed)
    }

    pub fn has_input(&self) -> bool {
        self.is_active() && self.0.session.input()
    }

    pub fn status(&self) -> Status {
        let grant = if self.0.session.token().is_some() {
            PortalGrant::Remembered
        } else {
            PortalGrant::Forgotten
        };
        Status {
            portal: self.is_active().then_some(grant),
            ..super::status(&self.0.displays, self.is_active(), self.has_input())
        }
    }

    pub fn display(&self, id: Option<u32>) -> Result<Display> {
        let found = self.0.displays.get(id.unwrap_or(0) as usize);
        found
            .cloned()
            .ok_or_else(|| anyhow!("That display isn't connected anymore."))
    }

    /// The monitor shown as `d`.
    fn monitor(&self, d: &Display) -> Result<&Monitor> {
        let found = self.0.session.monitors().get(d.id as usize);
        found.ok_or_else(|| anyhow!("That display isn't connected anymore."))
    }

    /// The display's stream on a fresh PipeWire remote (each pipeline owns its fd).
    pub async fn source(&self, d: &Display) -> Result<gst::Element> {
        source::pipewire(self.0.session.pipewire().await?, self.monitor(d)?.node)
    }

    pub async fn input(&self, d: &Display, event: &codync_computer::input::Event) -> Result<()> {
        let scale = d.desktop.map_or(1.0, |at| at.scale);
        self.0.session.perform(self.monitor(d)?, scale, event).await
    }

    pub async fn close(&self) -> Result<()> {
        self.0.session.close().await
    }
}

/// Each monitor of `session` as a display.
async fn displays(session: &Session) -> Result<Vec<Display>> {
    let frame_pixels = clicks_count_frame_pixels().await;
    let mut displays = vec![];
    for (id, monitor) in (0..).zip(session.monitors()) {
        let frame = if frame_pixels {
            let source = source::pipewire(session.pipewire().await?, monitor.node)?;
            match source::size(source).await {
                Ok(size) => Some(size),
                Err(error) => {
                    tracing::warn!(
                        error = format!("{error:#}"),
                        "couldn't measure a monitor's picture: clicks may miss on it"
                    );
                    None
                }
            }
        } else {
            None
        };
        displays.push(display(id, monitor, frame));
    }
    Ok(displays)
}

/// `monitor` in the units its clicks count in: its `frame`'s pixels where that is known to be so, else the desktop's.
fn display(id: u32, monitor: &Monitor, frame: Option<(i32, i32)>) -> Display {
    let logical = f64::from(monitor.size.0);
    let (width, height) = frame.unwrap_or(monitor.size);
    Display {
        id,
        width: f64::from(width),
        height: f64::from(height),
        desktop: Some(Placement {
            x: f64::from(monitor.position.0),
            y: f64::from(monitor.position.1),
            scale: if logical > 0.0 {
                f64::from(width) / logical
            } else {
                1.0
            },
        }),
    }
}

/// What the desktop gave to open the session again without its dialog, in Codync's data folder.
pub struct Saved(PathBuf);

impl Saved {
    pub fn new(data: &Path) -> Self {
        Self(data.join("screen-restore-token"))
    }

    pub fn read(&self) -> Option<String> {
        let token = std::fs::read_to_string(&self.0).ok()?;
        Some(token.trim().to_owned()).filter(|t| !t.is_empty())
    }

    fn write(&self, token: &str) {
        use std::io::Write as _;
        use std::os::unix::fs::OpenOptionsExt as _;
        let mut file = std::fs::OpenOptions::new();
        let file = file
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&self.0);
        if let Err(error) = file.and_then(|mut file| file.write_all(token.as_bytes())) {
            tracing::warn!(%error, "couldn't save what the desktop remembers the approval by");
        }
    }

    pub fn forget(&self) {
        if let Err(error) = std::fs::remove_file(&self.0)
            && error.kind() != std::io::ErrorKind::NotFound
        {
            tracing::warn!(%error, "couldn't forget the approval");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_monitor_counts_its_frames_pixels_where_clicks_do() {
        // GNOME's fractional scaling: 2560×1600 at 200 % beside a 1920 wide one.
        let monitor = Monitor {
            node: 7,
            position: (1920, 0),
            size: (1280, 800),
        };
        let gnome = display(1, &monitor, Some((2560, 1600)));
        assert_eq!((gnome.width, gnome.height), (2560.0, 1600.0));
        assert_eq!(
            gnome.desktop,
            Some(Placement {
                x: 1920.0,
                y: 0.0,
                scale: 2.0
            })
        );
        let kde = display(1, &monitor, None);
        assert_eq!((kde.width, kde.height), (1280.0, 800.0));
        assert_eq!(kde.desktop.unwrap().scale, 1.0);
    }

    #[test]
    fn what_is_remembered_is_only_this_users_to_read() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = std::env::temp_dir().join(format!("codync-saved-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let saved = Saved::new(&dir);
        assert_eq!(saved.read(), None);
        saved.write("token");
        assert_eq!(saved.read().as_deref(), Some("token"));
        let mode = std::fs::metadata(&saved.0).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        saved.forget();
        saved.forget();
        assert_eq!(saved.read(), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
