//! The e2e sandbox's refusal of real agents: a host started with [`VAR`] (the desktop e2e sandbox,
//! `apps/desktop/tools/dev.mjs --cdp`) downloads, installs and starts no registry build of an agent, nor runs an
//! agent's install script, so a spec never puts a real agent on the computer it runs on. Nor does it start an agent
//! CLI already installed there to work on anything (a message, a side question, a background job), so none reaches the
//! account it is signed in to: only a bot's own command and the stand-ins in [`PATH_FIRST_VAR`]'s folders do. Each
//! refusal is noted in the file [`VAR`] names, one agent per line, for the run's reporter to fail the spec that caused
//! it (`apps/desktop/e2e/real-agent-guard.ts`). CI's upstream agents check starts its hosts without it.

use crate::backends::{self, PATH_FIRST_VAR};
use crate::registry::Cmd;
use crate::shell;
use anyhow::{Error, Result, anyhow};
use std::ffi::{OsStr, OsString};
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

/// Refuses `cmd`, the installed CLI `backend`'s bot would run on, unless it is a stand-in. The command itself is read,
/// not where the CLI is looked up, so nothing found or kept elsewhere lets a real one through.
pub async fn check_cli(backend: &str, cmd: &Cmd) -> Result<()> {
    if !refused() || runs_stand_in(backend, cmd, &std::env::var_os(PATH_FIRST_VAR).unwrap_or_default()) {
        return Ok(());
    }
    Err(refuse(backend, "installed CLI").await)
}

/// Whether `cmd` runs one of `backend`'s CLIs from the folders `first` lists.
fn runs_stand_in(backend: &str, cmd: &Cmd, first: &OsStr) -> bool {
    let command = format!(" {} ", cmd.acp());
    std::env::split_paths(first).filter(|dir| !dir.as_os_str().is_empty()).any(|dir| {
        let cli = |bin: &&str| format!(" {} ", shell::quote(&dir.join(bin).to_string_lossy()));
        backends::bins(backend).iter().any(|bin| command.contains(&cli(bin)))
    })
}

/// Refuses `what` (`<agent id> registry build`, `<agent id> install`, `<agent id> installed CLI`): notes it in
/// [`VAR`]'s file and gives the error the caller returns.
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

    #[test]
    fn only_a_command_from_the_stand_ins_folder_is_a_stand_in() {
        let first = std::env::join_paths(["/repo/stand ins", "/more"]).unwrap();
        let runs = |backend: &str, program: &str, args: &str| {
            runs_stand_in(backend, &Cmd { program: program.into(), args: args.into() }, &first)
        };
        let agy = shell::quote(&Path::new("/repo/stand ins").join("agy").to_string_lossy());
        let claude = shell::quote(&Path::new("/more").join("claude").to_string_lossy());
        assert!(runs("antigravity", &format!("{agy} acp --app-data-dir antigravity-acp"), ""));
        assert!(runs("claude", "/app/codync-host", &format!("agent-native claude {claude}")), "behind an adapter");
        assert!(!runs("antigravity", "/home/me/.local/bin/agy acp", ""), "the computer's own");
        assert!(!runs("antigravity", &claude, ""), "another agent's");
        assert!(!runs("claude", &format!("{claude}-real"), ""), "a longer name");
        assert!(!runs_stand_in("claude", &Cmd { program: "/claude".into(), args: String::new() }, OsStr::new("")));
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
