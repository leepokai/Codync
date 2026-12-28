//! The browser's download, once for all bots of this computer.

use super::program_root;
use crate::LockExt;
use crate::analytics::Event;
use crate::hub::Hub;
use anyhow::{Result, bail};
use codync_browser::chrome::Chrome;
use codync_browser::install::{self as program, Failure, Installed};
use serde::Serialize;
use serde_json::{Map, json};
use std::sync::Arc;
use std::time::Instant;

/// How far this computer's browser is, as apps show it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub(crate) enum Setup {
    /// Not here: no bot asked for it yet.
    #[default]
    Missing,
    Downloading {
        percent: u8,
    },
    Ready,
    Failed {
        reason: Failure,
    },
}

fn set(hub: &Hub, setup: Setup) {
    let before = std::mem::replace(&mut *hub.browsers.setup.locked(), setup);
    if before != setup {
        let _ = hub.events.send(json!({"type": "browser", "browser": hub.browsers.state()}));
    }
}

/// At start: what is already here is ready, and a bot whose browser is on gets the version this host wants, in the
/// background. What earlier versions left goes, as no browser runs yet.
pub(crate) fn resume(hub: &Arc<Hub>) {
    let wanted = hub.store.bots().is_ok_and(|bots| bots.iter().any(|row| !row.deleted && row.config.browser));
    if program::installed(&program_root()).is_some() {
        set(hub, Setup::Ready);
    } else if wanted {
        install(hub);
    }
    tokio::task::spawn_blocking(|| {
        if program::installed(&program_root()).is_some()
            && let Err(error) = program::remove_others(&program_root())
        {
            tracing::warn!("couldn't delete an older browser: {error:#}");
        }
    });
}

/// Downloads the browser unless it is here or on its way.
pub(crate) fn install(hub: &Arc<Hub>) {
    if program::installed(&program_root()).is_none() && !crate::test_host::downloads_the_browser() {
        return set(hub, Setup::Failed { reason: Failure::Download });
    }
    {
        let mut setup = hub.browsers.setup.locked();
        if matches!(*setup, Setup::Downloading { .. } | Setup::Ready) {
            return;
        }
        *setup = Setup::Downloading { percent: 0 };
    }
    let _ = hub.events.send(json!({"type": "browser", "browser": hub.browsers.state()}));
    let hub = hub.clone();
    tokio::spawn(async move {
        let began = Instant::now();
        let progress = |percent| set(&hub, Setup::Downloading { percent });
        let installed = match program::install(&program_root(), crate::http(), progress).await {
            Ok(installed) => try_out(&installed).await,
            Err(error) => Err(error),
        };
        let mut p = Map::new();
        p.insert("ok".into(), installed.is_ok().into());
        p.insert("seconds".into(), began.elapsed().as_secs().into());
        match installed {
            Ok(()) => set(&hub, Setup::Ready),
            Err(error) => {
                let reason = Failure::of(&error).unwrap_or(Failure::Unpack);
                tracing::warn!("couldn't install the browser: {error:#}");
                p.insert("failure".into(), json!(reason));
                set(&hub, Setup::Failed { reason });
            }
        }
        crate::analytics::capture(&hub, Event::BrowserInstalled, p);
    });
}

/// Opens the browser once and closes it: what this computer lacks (Linux libraries, leave for Chrome's own sandbox)
/// shows where the user turned it on, not first in a bot's turn.
async fn try_out(installed: &Installed) -> Result<()> {
    let folder = super::root().join("trial");
    let started = Chrome::start(&installed.chrome, &folder.join("profile"), &folder.join("downloads")).await;
    let result = match started {
        Ok(chrome) => {
            chrome.close().await;
            Ok(())
        }
        Err(error) => Err(error),
    };
    if let Err(error) = tokio::fs::remove_dir_all(&folder).await {
        tracing::warn!("couldn't delete the browser's trial folder: {error}");
    }
    result
}

/// A bot's browser opened: whatever kept it from that is over.
pub(super) fn works(hub: &Hub) {
    set(hub, Setup::Ready);
}

/// The browser's programs, or why a bot can't have them yet. One that is missing is fetched meanwhile.
pub(super) fn ready(hub: &Arc<Hub>) -> Result<Installed> {
    let setup = *hub.browsers.setup.locked();
    if let Setup::Downloading { percent } = setup {
        bail!("The browser is still being downloaded to this computer ({percent}%). Try again in a minute.");
    }
    if let Some(installed) = program::installed(&program_root()) {
        return Ok(installed);
    }
    // Deleted by hand since.
    *hub.browsers.setup.locked() = Setup::Missing;
    install(hub);
    match setup {
        Setup::Failed { reason } => bail!("{} It is being tried again now.", reason.sentence()),
        _ => bail!("The browser is being downloaded to this computer. Try again in a minute."),
    }
}
