//! Installs that run on their own: an agent's install (or Codync's Node.js) belongs to the host, not to the sheet that
//! started it. Clients see where each one stands (`agentSetups` in `hello` and the stream's hello, then the
//! `agentSetups` event on every change), show it beside the agent, and attach to its terminal again whenever they
//! open it.

use serde::Serialize;
use std::time::{Duration, Instant};

/// Output this long quiet, ending in what reads as a question, is a command waiting for the user.
pub(super) const PROMPT_IDLE: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 6 });
/// How much of the end of the output is read for a question.
const TAIL: usize = 1024;

/// Where an install stands, as the apps show it beside the agent.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SetupState {
    Running,
    /// It stopped at a question (a prompt, a password, Enter to go on): it waits for someone to answer in its terminal.
    NeedsInput,
    Done,
    Failed,
}

impl SetupState {
    pub(super) fn of(exit: Option<i32>, waiting: bool) -> Self {
        match exit {
            None if waiting => Self::NeedsInput,
            None => Self::Running,
            Some(0) => Self::Done,
            Some(_) => Self::Failed,
        }
    }

    pub fn analytics_outcome(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::NeedsInput => "needs_input",
            Self::Done => "done",
            Self::Failed => "failed",
        }
    }
}

/// One install, for the apps: `backend` is empty for Codync's Node.js, which belongs to the computer.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Setup {
    pub backend: String,
    pub step: super::Step,
    /// The terminal to attach to (`/term/<id>`).
    pub term: String,
    /// What it runs, for the user to read: `npm install -g <package>`, the vendor's script, `codync-host node`.
    pub command: String,
    pub state: SetupState,
    /// The exit code once it ended.
    pub code: Option<i32>,
    /// Seconds since it started.
    pub elapsed: u64,
}

/// An install that ended, for analytics.
#[derive(Clone, Debug)]
pub struct Finished {
    pub backend: String,
    pub step: super::Step,
    pub state: SetupState,
}

/// `banner` (the command line as run) without the path to Codync's own executable, which says nothing to the user:
/// `'/Applications/Codync.app/…/codync-host' npm install -g x` reads `npm install -g x`.
pub(super) fn shown_command(banner: &str) -> String {
    // Quoted as `shell::quote` does: '…' on Unix, "…" on Windows, bare when it needs none.
    let quoted = |q: char| banner.strip_prefix(q).and_then(|rest| rest.split_once(q));
    let own = quoted('\'').or_else(|| quoted('"')).or_else(|| banner.split_once(' '));
    match own {
        Some((exe, rest)) if exe.ends_with("codync-host") || exe.ends_with("codync-host.exe") => {
            let rest = rest.trim_start();
            if rest == "node" { "codync-host node".to_owned() } else { rest.to_owned() }
        }
        _ => banner.to_owned(),
    }
}

/// Whether the terminal output `scrollback`, quiet since `printed_at`, has stopped at a question.
pub(super) fn waits_for_input(scrollback: &[u8], printed_at: Instant, now: Instant) -> bool {
    now.duration_since(printed_at) >= PROMPT_IDLE && asks(scrollback)
}

/// Whether the last line the terminal shows reads as a question to the user.
fn asks(scrollback: &[u8]) -> bool {
    let tail = &scrollback[scrollback.len().saturating_sub(TAIL)..];
    let text = strip_escapes(&String::from_utf8_lossy(tail));
    // What is on screen of the last line: a carriage return draws over what came before it.
    let line = text.rsplit('\n').next().unwrap_or_default();
    let line = line.rsplit('\r').find(|part| !part.trim().is_empty()).unwrap_or_default().trim();
    if line.is_empty() {
        return false;
    }
    let lower = line.to_lowercase();
    ["(y/n)", "[y/n]", "y/n", "password", "passphrase", "press enter", "press any key", "continue?"]
        .iter()
        .any(|cue| lower.contains(cue))
        || line.ends_with(['?', ':', '>', '›', ')', ']'])
}

/// `text` without its terminal escapes (colors, cursor moves, titles).
fn strip_escapes(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\x1b' {
            out.push(c);
            continue;
        }
        match chars.next() {
            // CSI: parameters, then one final byte in @..~.
            Some('[') => {
                for c in chars.by_ref() {
                    if ('@'..='~').contains(&c) {
                        break;
                    }
                }
            }
            // OSC: up to BEL or ESC \.
            Some(']') => {
                while let Some(c) = chars.next() {
                    if c == '\x07' || (c == '\x1b' && chars.next_if_eq(&'\\').is_some()) {
                        break;
                    }
                }
            }
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_question_is_waiting() {
        assert!(asks(b"Need to install the following packages:\r\ncreate-thing@1.0.0\r\nOk to proceed? (y) "));
        assert!(asks(b"\x1b[1mPassword:\x1b[0m "));
        assert!(asks(b"Press Enter to continue"));
        assert!(asks(b"\x1b[32m?\x1b[0m Which provider? \x1b[2m\xe2\x80\xba\x1b[0m"));
    }

    #[test]
    fn progress_and_finished_lines_are_not() {
        assert!(!asks(b"added 12 packages in 3s\r\n"));
        assert!(!asks(b"\x1b[2m$ npm install -g x\x1b[0m\r\n"));
        // A spinner drawn over itself with carriage returns.
        assert!(!asks("\r⠋ Downloading\r⠙ Downloading".as_bytes()));
        assert!(!asks(b""));
    }

    #[test]
    fn waits_only_once_quiet() {
        let start = Instant::now();
        let asked = b"Continue? [Y/n] ";
        assert!(!waits_for_input(asked, start, start + Duration::from_millis(100)));
        assert!(waits_for_input(asked, start, start + PROMPT_IDLE));
    }

    #[test]
    fn the_command_reads_without_codyncs_path() {
        let npm = "'/Applications/Codync Dev.app/Contents/Resources/codync-host' npm install -g @deepseek-ai/dsh";
        assert_eq!(shown_command(npm), "npm install -g @deepseek-ai/dsh");
        assert_eq!(shown_command("/usr/local/bin/codync-host node"), "codync-host node");
        assert_eq!(
            shown_command("curl -fsSL https://claude.ai/install.sh | bash"),
            "curl -fsSL https://claude.ai/install.sh | bash"
        );
    }

    #[test]
    fn states_follow_the_exit() {
        assert_eq!(SetupState::of(None, false), SetupState::Running);
        assert_eq!(SetupState::of(None, true), SetupState::NeedsInput);
        assert_eq!(SetupState::of(Some(0), true), SetupState::Done);
        assert_eq!(SetupState::of(Some(1), false), SetupState::Failed);
    }
}
