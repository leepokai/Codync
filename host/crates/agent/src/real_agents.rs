//! The e2e sandbox's refusal of real agents: a host started with [`VAR`] (the desktop e2e sandbox,
//! `apps/desktop/tools/dev.mjs --cdp`) downloads, installs and starts no registry build of an agent, nor runs an
//! agent's install script, so a spec never puts a real agent on the computer it runs on. Each refusal is noted in the
//! file [`VAR`] names, one agent per line, for the run's reporter to fail the spec that caused it
//! (`apps/desktop/e2e/real-agent-guard.ts`). CI's upstream agents check starts its hosts without it.

use anyhow::{Error, anyhow};
use std::path::PathBuf;
use tokio::io::AsyncWriteExt;

/// The file each refusal is noted in; unset or empty, nothing is refused.
pub const VAR: &str = "CODYNC_REFUSE_REAL_AGENTS";

fn note_file() -> Option<PathBuf> {
    std::env::var_os(VAR).filter(|file| !file.is_empty()).map(PathBuf::from)
}

/// This host refuses every real agent's registry build and install.
#[must_use]
pub fn refused() -> bool {
    note_file().is_some()
}

/// Refuses `what` (`<agent id> registry build`, `<agent id> install`): notes it in [`VAR`]'s file and gives the
/// error the caller returns.
pub async fn refuse(agent: &str, what: &str) -> Error {
    tracing::error!(agent, what, "refused a real agent: the e2e sandbox starts no real agent");
    if let Some(file) = note_file() {
        let noted = async {
            let mut out = tokio::fs::OpenOptions::new().create(true).append(true).open(&file).await?;
            out.write_all(format!("{agent}\t{what}\n").as_bytes()).await
        };
        if let Err(error) = noted.await {
            tracing::warn!(agent, file = %file.display(), error = format!("{error:#}"), "couldn't note a refused agent");
        }
    }
    anyhow!(
        "{agent}: {what} refused, the e2e sandbox starts no real agent ({VAR}). Give the bot a stand-in's command \
         (docs/guides/test-stack.md#agents-on-this-computer)."
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_refusal_is_noted_for_the_run_and_names_the_agent() {
        let file = std::env::temp_dir().join(format!("codync-refused-agents-{}", std::process::id()));
        let _ = std::fs::remove_file(&file);
        // SAFETY: this test alone sets the variable, and removes it before it ends.
        unsafe { std::env::set_var(VAR, &file) };
        assert!(refused());
        let error = refuse("kimi-code", "registry build").await;
        unsafe { std::env::remove_var(VAR) };
        assert!(format!("{error}").starts_with("kimi-code: registry build refused"));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "kimi-code\tregistry build\n");
        assert!(!refused());
        std::fs::remove_file(&file).unwrap();
    }
}
