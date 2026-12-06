//! Durable drafts: each chat's text, and the paths of the files dropped on it (the files stay where they are). A
//! path gone by the next start is left out of its draft, counted (`missing_files`) and no longer saved.
use super::app::Editor;
use anyhow::Result;
use serde::Serialize;
use serde::de::DeserializeOwned;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};

type Files = HashMap<String, Vec<PathBuf>>;

pub struct Drafts {
    path: PathBuf,
    files_path: PathBuf,
    saved: HashMap<String, String>,
    saved_files: Files,
    /// Saved paths that no longer pointed at a file when the drafts were read.
    pub missing_files: u32,
}

impl Drafts {
    pub async fn load(url: &str) -> Result<Self> {
        use std::fmt::Write as _;
        let digest = Sha256::digest(url.as_bytes()).iter().fold(String::with_capacity(64), |mut out, byte| {
            let _ = write!(out, "{byte:02x}");
            out
        });
        let dir = crate::service::data_dir();
        Self::at(dir.join(format!("tui-drafts-{digest}.json")), dir.join(format!("tui-draft-files-{digest}.json")))
            .await
    }

    async fn at(path: PathBuf, files_path: PathBuf) -> Result<Self> {
        let drafts = tokio::task::spawn_blocking(move || -> Result<Self> {
            let saved = read(&path)?;
            let mut saved_files: Files = read(&files_path)?;
            let mut missing_files = 0;
            for paths in saved_files.values_mut() {
                let before = paths.len();
                paths.retain(|p| p.is_file());
                missing_files += u32::try_from(before - paths.len()).unwrap_or(u32::MAX);
            }
            saved_files.retain(|_, paths| !paths.is_empty());
            Ok(Self { path, files_path, saved, saved_files, missing_files })
        })
        .await??;
        if drafts.missing_files > 0 {
            write(drafts.files_path.clone(), &drafts.saved_files).await?;
        }
        Ok(drafts)
    }

    pub fn restore(&self) -> HashMap<String, Editor> {
        self.saved.iter().map(|(key, text)| (key.clone(), Editor::with(text))).collect()
    }

    pub fn restore_files(&self) -> Files {
        self.saved_files.clone()
    }

    pub async fn save(&mut self, drafts: &HashMap<String, Editor>, files: &Files) -> Result<()> {
        let next: HashMap<_, _> = drafts
            .iter()
            .filter(|(_, editor)| !editor.text.is_empty())
            .map(|(key, editor)| (key.clone(), editor.text.clone()))
            .collect();
        if next != self.saved {
            write(self.path.clone(), &next).await?;
            self.saved = next;
        }
        let next_files: Files =
            files.iter().filter(|(_, paths)| !paths.is_empty()).map(|(k, p)| (k.clone(), p.clone())).collect();
        if next_files != self.saved_files {
            write(self.files_path.clone(), &next_files).await?;
            self.saved_files = next_files;
        }
        Ok(())
    }
}

/// The saved map at `path`; none saved yet is empty.
fn read<T: DeserializeOwned + Default>(path: &Path) -> Result<T> {
    match std::fs::read(path) {
        Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(T::default()),
        Err(e) => Err(e.into()),
    }
}

/// `value` written to `path` in one step: a private temporary file, renamed over it.
async fn write(path: PathBuf, value: &impl Serialize) -> Result<()> {
    let bytes = serde_json::to_vec(value)?;
    tokio::task::spawn_blocking(move || -> Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let temporary = path.with_extension(format!("{}.tmp", uuid::Uuid::new_v4()));
        let result = (|| -> Result<()> {
            let mut options = std::fs::OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(0o600);
            }
            let mut file = options.open(&temporary)?;
            file.write_all(&bytes)?;
            file.sync_all()?;
            std::fs::rename(&temporary, &path)?;
            Ok(())
        })();
        if result.is_err() {
            let _ = std::fs::remove_file(temporary);
        }
        result
    })
    .await?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn reopening_restores_exact_text_and_clears_only_the_sent_destination() {
        let dir = std::env::temp_dir().join(format!("codync-drafts-{}", uuid::Uuid::new_v4()));
        let (path, files_path) = (dir.join("drafts.json"), dir.join("files.json"));
        let mut store = Drafts::at(path.clone(), files_path.clone()).await.unwrap();
        let mut drafts = HashMap::from([
            ("bot".into(), Editor::with("  中文\nunfinished 🐱\n")),
            ("other".into(), Editor::with("other bot")),
        ]);
        store.save(&drafts, &Files::new()).await.unwrap();
        let restored = Drafts::at(path.clone(), files_path.clone()).await.unwrap().restore();
        assert_eq!(restored["bot"].text, drafts["bot"].text);
        drafts.remove("bot");
        store.save(&drafts, &Files::new()).await.unwrap();
        let restored = Drafts::at(path, files_path).await.unwrap().restore();
        assert!(!restored.contains_key("bot"));
        assert_eq!(restored["other"].text, "other bot");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn a_drafts_files_come_back_and_a_gone_one_is_counted() {
        let dir = std::env::temp_dir().join(format!("codync-draft-files-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let (kept, gone) = (dir.join("a.png"), dir.join("b.txt"));
        std::fs::write(&kept, b"png").unwrap();
        std::fs::write(&gone, b"txt").unwrap();
        let (path, files_path) = (dir.join("drafts.json"), dir.join("files.json"));
        let mut store = Drafts::at(path.clone(), files_path.clone()).await.unwrap();
        let files = Files::from([("bot".into(), vec![kept.clone(), gone.clone()]), ("empty".into(), vec![])]);
        store.save(&HashMap::new(), &files).await.unwrap();
        std::fs::remove_file(&gone).unwrap();
        let reopened = Drafts::at(path.clone(), files_path.clone()).await.unwrap();
        assert_eq!(reopened.restore_files(), Files::from([("bot".into(), vec![kept.clone()])]));
        assert_eq!(reopened.missing_files, 1);
        let again = Drafts::at(path, files_path).await.unwrap();
        assert_eq!(again.restore_files(), Files::from([("bot".into(), vec![kept])]));
        assert_eq!(again.missing_files, 0);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
