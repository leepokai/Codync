//! Files on their way into a bot's browser and out of it, held to what the bot itself may read and write.

use super::bot_root;
use crate::hub::Hub;
use crate::sandbox;
use crate::store::BotConfig;
use anyhow::{Context, Result, ensure};
use codync_browser::downloads::{Download, Downloads, State};
use codync_sandbox::Policy;
use std::path::{Path, PathBuf};

/// The largest file a bot puts on a page or takes from one.
const MAX: u64 = 500 * 1024 * 1024;

/// What the bot handed to its browser: a page can be given nothing else.
pub(super) fn uploads(bot: &str) -> PathBuf {
    bot_root(bot).join("uploads")
}

pub(super) fn downloads(bot: &str) -> PathBuf {
    bot_root(bot).join("downloads")
}

/// Empties both, before the browser opens.
pub(super) async fn clear(bot: &str) -> Result<()> {
    for folder in [uploads(bot), downloads(bot)] {
        remove(&folder).await?;
        tokio::fs::create_dir_all(&folder).await?;
    }
    Ok(())
}

/// Deletes `folder`, which may not be there.
pub(super) async fn remove(folder: &Path) -> Result<()> {
    match tokio::fs::remove_dir_all(folder).await {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error.into()),
        _ => Ok(()),
    }
}

/// A copy of the file `named` by `cfg`'s agent, under its own name, where the browser may read it.
pub(super) async fn stage(hub: &Hub, cfg: &BotConfig, named: &str) -> Result<PathBuf> {
    let reader = sandbox::reader(&hub.store, cfg);
    let (from, to) = (Path::new(&cfg.cwd).join(named), uploads(cfg.owner()));
    tokio::task::spawn_blocking(move || staged(reader.as_ref(), &from, &to)).await?
}

/// [`stage`]'s copy of `from` into the folder `to`, when `reader` lets the agent read it.
pub(super) fn staged(reader: Option<&Policy>, from: &Path, to: &Path) -> Result<PathBuf> {
    let real = dunce::canonicalize(from).with_context(|| format!("finding {}", from.display()))?;
    sandbox::check_read(reader, &real)?;
    let mut file = crate::opened::file(&real)?;
    ensure!(file.metadata()?.len() <= MAX, "{} is over 500 MB", real.display());
    let folder = to.join(uuid::Uuid::new_v4().to_string());
    std::fs::create_dir_all(&folder)?;
    let copy = folder.join(from.file_name().context("not a file")?);
    std::io::copy(&mut file, &mut std::fs::File::create_new(&copy)?)?;
    Ok(copy)
}

/// Copies `download` to `to`, a path `cfg`'s agent gave: a folder keeps the download's own name. Never over a file that
/// is there.
pub(super) async fn save(
    hub: &Hub,
    cfg: &BotConfig,
    all: &Downloads,
    download: &Download,
    to: &str,
) -> Result<PathBuf> {
    ensure!(download.state == State::Done, "{} isn't downloaded", download.name);
    let policy = sandbox::copier(&hub.store, cfg).await?;
    let (from, to, name) = (all.file(download), Path::new(&cfg.cwd).join(to), download.name.clone());
    tokio::task::spawn_blocking(move || saved(policy.as_ref(), &from, to, &name)).await?
}

/// [`save`]'s copy of the file `from` to `to`, when `policy` lets the agent write there.
pub(super) fn saved(policy: Option<&Policy>, from: &Path, mut to: PathBuf, name: &str) -> Result<PathBuf> {
    if to.is_dir() {
        to.push(name);
    }
    let file_name = to.file_name().context("not a file's path")?.to_owned();
    let folder = crate::remote_work::paths::real(to.parent().context("not a file's path")?);
    let to = folder.join(&file_name);
    sandbox::check_write(policy, &to)?;
    let mut from = std::fs::File::open(from)?;
    ensure!(from.metadata()?.len() <= MAX, "it is over 500 MB");
    let mut options = cap_std::fs::OpenOptions::new();
    let mut file = crate::opened::folder(&folder)?
        .open_with(&file_name, options.write(true).create_new(true))
        .with_context(|| format!("creating {}", to.display()))?;
    std::io::copy(&mut from, &mut file)?;
    Ok(to)
}
