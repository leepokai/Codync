//! The e2e sandbox's refusal of real agents: a host started with [`VAR`] (the desktop e2e sandbox,
//! `apps/desktop/tools/dev.mjs --cdp`) downloads, installs and starts no registry build of an agent, nor runs an
//! agent's install script, so a spec never puts a real agent on the computer it runs on. Each refusal is noted in the
//! file [`VAR`] names, one agent per line, for the run's reporter to fail the spec that caused it
//! (`apps/desktop/e2e/real-agent-guard.ts`). CI's upstream agents check starts its hosts without it.

use anyhow::{Error, anyhow};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use tokio::io::AsyncWriteExt;

/// The file each refusal is noted in; unset or empty, nothing is refused.
pub const VAR: &str = "CODYNC_REFUSE_REAL_AGENTS";

fn note_file() -> Option<PathBuf> {
    note_file_from(std::env::var_os(VAR))
}

fn note_file_from(value: Option<OsString>) -> Option<PathBuf> {
    value.filter(|file| !file.is_empty()).map(PathBuf::from)
}

/// This host refuses every real agent's registry build and install.
#[must_use]
pub fn refused() -> bool {
    note_file().is_some()
}

/// Refuses `what` (`<agent id> registry build`, `<agent id> install`): notes it in [`VAR`]'s file and gives the
/// error the caller returns.
pub async fn refuse(agent: &str, what: &str) -> Error {
    refuse_noting_in(note_file().as_deref(), agent, what).await
}

async fn refuse_noting_in(file: Option<&Path>, agent: &str, what: &str) -> Error {
    tracing::error!(agent, what, "refused a real agent: the e2e sandbox starts no real agent");
    if let Some(file) = file {
        let noted = async {
            let mut out = tokio::fs::OpenOptions::new().create(true).append(true).open(file).await?;
            out.write_all(format!("{agent}\t{what}\n").as_bytes()).await?;
            // Tokio can return from write_all with the append still queued. The reporter reads immediately.
            out.flush().await
        };
        if let Err(error) = noted.await {
            tracing::warn!(agent, file = %file.display(), error = format!("{error:#}"), "couldn't note a refused agent");
        }
    }
    // interface-text-ok: for whoever runs the e2e sandbox
    anyhow!(
        "{agent}: {what} refused, the e2e sandbox starts no real agent ({VAR}). Give the bot a stand-in's command \
         (docs/guides/test-stack.md#agents-on-this-computer)."
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    // The variable is never set here: tests run in parallel in one process, and the crate's registry tests would
    // see every registry build refused while it was.
    #[test]
    fn only_a_named_file_turns_the_refusal_on() {
        assert_eq!(note_file_from(None), None);
        assert_eq!(note_file_from(Some(OsString::new())), None);
        assert_eq!(note_file_from(Some("/tmp/refused".into())), Some(PathBuf::from("/tmp/refused")));
    }

    #[tokio::test]
    async fn a_refusal_is_noted_for_the_run_and_names_the_agent() {
        let file = std::env::temp_dir().join(format!("codync-refused-agents-{}", uuid::Uuid::new_v4()));
        let error = refuse_noting_in(Some(&file), "kimi-code", "registry build").await;
        assert!(format!("{error}").starts_with("kimi-code: registry build refused"));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "kimi-code\tregistry build\n");
        std::fs::remove_file(&file).unwrap();
    }

    #[test]
    fn refusal_waits_for_the_log_append() {
        let runtime = tokio::runtime::Builder::new_current_thread().max_blocking_threads(1).build().unwrap();
        runtime.block_on(async {
            let file = std::env::temp_dir().join(format!("codync-refused-agents-{}", uuid::Uuid::new_v4()));
            let mut refusal = std::pin::pin!(refuse_noting_in(Some(&file), "kimi-code", "install"));
            // Queue the open, then hold the only blocking worker so it cannot perform the append yet.
            assert!(futures::poll!(&mut refusal).is_pending());
            let (ready, opened) = tokio::sync::oneshot::channel();
            let (release, hold) = std::sync::mpsc::channel();
            let worker = tokio::task::spawn_blocking(move || {
                ready.send(()).unwrap();
                hold.recv().unwrap();
            });
            opened.await.unwrap();
            let waiting = futures::poll!(&mut refusal).is_pending();
            release.send(()).unwrap();
            worker.await.unwrap();
            assert!(waiting, "refusal returned while the log append was still queued");
            let error = refusal.await;
            assert!(error.to_string().starts_with("kimi-code: install refused"));
            assert_eq!(std::fs::read_to_string(&file).unwrap(), "kimi-code\tinstall\n");
            std::fs::remove_file(&file).unwrap();
        });
    }

    #[tokio::test]
    async fn an_unwritable_log_still_refuses_the_install() {
        let error = refuse_noting_in(Some(&std::env::temp_dir()), "kimi-code", "install").await;
        assert!(error.to_string().starts_with("kimi-code: install refused"));
    }
}
