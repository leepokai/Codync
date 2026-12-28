//! What the browser downloaded: files under names of Chrome's making, in one folder of the host, with what each page
//! called them.

use crate::LockExt;
use crate::chrome::private_folder;
use crate::switchboard::{Event, Switchboard};
use anyhow::Result;
use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::{broadcast, watch};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Going,
    Done,
    Failed,
}

#[derive(Clone, Debug)]
pub struct Download {
    /// Its file's name in the folder.
    id: String,
    /// What the page called it, a name alone.
    pub name: String,
    pub state: State,
}

pub struct Downloads {
    folder: PathBuf,
    list: Mutex<Vec<Download>>,
    /// Counts the changes of `list`.
    changes: watch::Sender<u64>,
}

impl Downloads {
    /// Has Chrome save what it downloads in `folder`, and follows it.
    pub(crate) async fn follow(board: &Arc<Switchboard>, folder: &Path) -> Result<Arc<Self>> {
        private_folder(folder).await?;
        let downloads =
            Arc::new(Self { folder: folder.to_owned(), list: Mutex::default(), changes: watch::channel(0).0 });
        let mut events = board.events();
        let save = json!({"behavior": "allowAndName", "downloadPath": folder, "eventsEnabled": true});
        board.call(None, "Browser.setDownloadBehavior", save).await?;
        let following = downloads.clone();
        tokio::spawn(async move {
            loop {
                match events.recv().await {
                    Ok(event) => following.heard(&event),
                    Err(broadcast::error::RecvError::Lagged(_)) => {}
                    Err(broadcast::error::RecvError::Closed) => return,
                }
            }
        });
        Ok(downloads)
    }

    fn heard(&self, event: &Event) {
        let Some(id) = event.params["guid"].as_str().filter(|_| event.session.is_none()) else { return };
        let mut list = self.list.locked();
        match event.method.as_str() {
            "Browser.downloadWillBegin" => {
                let name = event.params["suggestedFilename"].as_str().unwrap_or_default();
                let name =
                    name.rsplit(['/', '\\']).next().filter(|n| !matches!(*n, "" | "." | "..")).unwrap_or("download");
                list.push(Download { id: id.to_owned(), name: name.to_owned(), state: State::Going });
            }
            "Browser.downloadProgress" => {
                let Some(download) = list.iter_mut().find(|d| d.id == id) else { return };
                download.state = match event.params["state"].as_str() {
                    Some("completed") => State::Done,
                    Some("canceled") => State::Failed,
                    _ => State::Going,
                };
            }
            _ => return,
        }
        drop(list);
        self.changes.send_modify(|n| *n += 1);
    }

    /// Every download since the browser opened, oldest first.
    pub fn all(&self) -> Vec<Download> {
        self.list.locked().clone()
    }

    /// The `number`th of [`Self::all`], from 0, once it has ended or `wait` is over.
    pub async fn ended(&self, number: usize, wait: Duration) -> Option<Download> {
        let mut changes = self.changes.subscribe();
        let get = || self.list.locked().get(number).cloned();
        let ended = async {
            loop {
                changes.mark_unchanged();
                match get() {
                    Some(download) if download.state == State::Going && changes.changed().await.is_ok() => {}
                    other => return other,
                }
            }
        };
        tokio::time::timeout(wait, ended).await.unwrap_or_else(|_| get())
    }

    /// Where a finished one is.
    pub fn file(&self, download: &Download) -> PathBuf {
        self.folder.join(&download.id)
    }
}

#[cfg(test)]
mod tests;
