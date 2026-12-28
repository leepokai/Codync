//! What an agent does in the browser, by agent-browser: one process per call, and one daemon of its own per session,
//! which holds the session's tabs and attaches to Chrome through the [`switchboard`](crate::switchboard).

use crate::chrome::{private_folder, write_private};
use anyhow::{Context, Result, anyhow, ensure};
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use tokio::io::AsyncWriteExt;
use tokio::process::Command;

/// Longer than any browser stays open unused; a daemon whose host is gone ends by itself.
const IDLE_MS: &str = "1800000";
const SETUP: Duration = Duration::from_secs(20);

/// One conversation in the browser: its own tabs, on the sign-ins of the whole browser.
pub struct Session {
    program: PathBuf,
    folder: PathBuf,
    name: String,
}

/// What one command of a call did.
#[derive(Debug, Deserialize)]
pub struct Outcome {
    pub success: bool,
    #[serde(default)]
    pub result: Value,
    pub error: Option<String>,
    pub warning: Option<String>,
}

impl Session {
    /// The session `name` of agent-browser at `program`, attached to `address` of a switchboard. Its files are in
    /// `folder`, whose path is short: a Unix socket's may have about a hundred characters.
    pub async fn open(program: &Path, folder: &Path, name: &str, address: &str) -> Result<Self> {
        ensure!(
            !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric()),
            "a session's name is letters and digits"
        );
        private_folder(folder).await?;
        let session = Self { program: program.to_owned(), folder: folder.to_owned(), name: name.to_owned() };
        // One left by an earlier browser is attached to an address that is gone.
        session.close().await;
        let config = json!({
            "cdp": address,
            "session": name,
            "idleTimeout": IDLE_MS,
            "noWebmcp": true,
            "screenshotFormat": "jpeg",
            "screenshotQuality": 70,
        });
        write_private(&session.file("json"), &serde_json::to_vec(&config)?).await?;
        session.close_stream().await?;
        Ok(session)
    }

    /// One of its files, which agent-browser names after the session.
    fn file(&self, extension: &str) -> PathBuf {
        self.folder.join(format!("{}.{extension}", self.name))
    }

    /// Runs `commands` one after another, stopping at the first that fails. They go in through standard input, so
    /// what is typed on a page is in no list of processes.
    pub async fn run(&self, commands: &[Vec<String>], limit: Duration) -> Result<Vec<Outcome>> {
        if self.streams() {
            // Its daemon ended and came back, with its stream open again.
            self.close_stream().await?;
        }
        let output = self
            .output(&["batch", "--json", "--omit-command", "--bail"], &serde_json::to_vec(commands)?, limit)
            .await?;
        if self.streams() {
            self.close_stream().await?;
        }
        outcomes(&output)
    }

    /// Ends the session's daemon.
    pub async fn close(&self) {
        if self.file("pid").exists()
            && let Err(e) = self.output(&["close", "--json"], b"", SETUP).await
        {
            tracing::warn!("browser: a session didn't close: {e:#}");
        }
        // Its address too, and which tab it was on: that one goes with the browser.
        let mine = format!("{}.", self.name);
        let Ok(mut files) = tokio::fs::read_dir(&self.folder).await else { return };
        while let Ok(Some(file)) = files.next_entry().await {
            if file.file_name().to_string_lossy().starts_with(&mine) {
                let _ = tokio::fs::remove_file(file.path()).await;
            }
        }
    }

    /// agent-browser writes its stream's port here while it is open: a port that takes commands without a password.
    fn streams(&self) -> bool {
        self.file("stream").exists()
    }

    async fn close_stream(&self) -> Result<()> {
        self.output(&["stream", "disable", "--json"], b"", SETUP).await?;
        ensure!(!self.streams(), "agent-browser's stream didn't close");
        Ok(())
    }

    async fn output(&self, args: &[&str], input: &[u8], limit: Duration) -> Result<Vec<u8>> {
        let mut command = Command::new(&self.program);
        command.args(args).env_clear().envs(self.environment()).current_dir(&self.folder).kill_on_drop(true);
        command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        #[cfg(windows)]
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        let mut child = command.spawn().context("starting agent-browser")?;
        let mut stdin = child.stdin.take().context("no stdin")?;
        let ran = async {
            // One that ends without reading says why in its answer.
            let _ = stdin.write_all(input).await;
            drop(stdin);
            child.wait_with_output().await
        };
        let output = tokio::time::timeout(limit, ran).await.map_err(|_| anyhow!("the browser took too long"))??;
        Ok(output.stdout)
    }

    /// Nothing of the host's own environment: neither its secrets nor the user's agent-browser settings.
    fn environment(&self) -> Vec<(&'static str, std::ffi::OsString)> {
        let folder = self.folder.as_os_str().to_owned();
        let mut environment = vec![
            ("AGENT_BROWSER_CONFIG", self.file("json").into_os_string()),
            ("AGENT_BROWSER_SOCKET_DIR", folder.clone()),
            ("AGENT_BROWSER_NO_VERSION_CHECK", "1".into()),
            ("HOME", folder.clone()),
        ];
        if cfg!(windows) {
            environment.extend([("USERPROFILE", folder.clone()), ("TEMP", folder.clone()), ("TMP", folder)]);
            environment.extend(std::env::var_os("SystemRoot").map(|root| ("SystemRoot", root)));
        } else {
            environment.extend([("PATH", "/usr/bin:/bin".into()), ("TMPDIR", folder)]);
        }
        environment
    }
}

/// What agent-browser answered: an outcome per command, or one alone when it ran none of them.
fn outcomes(answer: &[u8]) -> Result<Vec<Outcome>> {
    serde_json::from_slice(answer)
        .or_else(|_| serde_json::from_slice(answer).map(|refused| vec![refused]))
        .context("agent-browser's answer isn't one")
}

#[cfg(test)]
mod tests;
