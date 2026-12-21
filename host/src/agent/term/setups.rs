//! Installs that run on their own: an agent's install (or Codync's Node.js) belongs to the host, not to the sheet that
//! started it. Clients see where each one stands (`agentSetups` in `hello` and the stream's hello, then the
//! `agentSetups` event on every change), show it beside the agent, and attach to its terminal again whenever they
//! open it.

use super::{LoginMode, Step, Term, Terms};
use crate::LockExt;
use crate::hub::Hub;
use serde::Serialize;
use serde_json::json;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::broadcast;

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
}

/// One install, for the apps: `backend` is empty for Codync's Node.js, which belongs to the computer.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Setup {
    pub backend: String,
    pub step: Step,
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

/// How an install or a sign-in ended, for analytics (`agent_setup_finished`'s `outcome`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Done,
    Failed,
    /// The user stopped it (`termClose`).
    Stopped,
}

impl Outcome {
    fn as_str(self) -> &'static str {
        match self {
            Self::Done => "done",
            Self::Failed => "failed",
            Self::Stopped => "stopped",
        }
    }
}

/// An install or a sign-in that ended.
#[derive(Clone, Debug)]
pub struct Finished {
    backend: String,
    /// The login profile a sign-in was for (none: the computer's own login).
    profile: Option<String>,
    step: Step,
    /// An install's: the CLI the computer ran before it began.
    pub(super) cli_before: Option<PathBuf>,
    mode: LoginMode,
    pub(super) outcome: Outcome,
}

impl Term {
    /// Whether it runs on its own: an install, which keeps going without a client.
    pub(super) fn is_setup(&self) -> bool {
        matches!(self.key.step, Step::Install | Step::Node)
    }

    fn setup(&self, id: &str) -> Setup {
        let out = self.output.locked();
        Setup {
            backend: self.key.agent.clone(),
            step: self.key.step,
            term: id.to_owned(),
            command: self.banner.as_deref().map(shown_command).unwrap_or_default(),
            state: SetupState::of(out.exit, out.waiting),
            code: out.exit,
            elapsed: self.started.elapsed().as_secs(),
        }
    }
}

impl Terms {
    /// Every install running or recently ended, oldest first: what `agentSetups` carries.
    pub fn setups(&self) -> Vec<Setup> {
        let mut setups: Vec<(Instant, Setup)> =
            self.locked_open().iter().filter(|(_, t)| t.is_setup()).map(|(id, t)| (t.started, t.setup(id))).collect();
        setups.sort_by_key(|(started, _)| *started);
        setups.into_iter().map(|(_, setup)| setup).collect()
    }

    /// Tells every client where the installs stand.
    pub(super) fn emit_setups(&self) {
        let _ = self.events.send(json!({"type": "agentSetups", "setups": self.setups()}));
    }

    /// Install or sign-in `term` ended with `code`; `stopped`: the user stopped it.
    pub(super) fn setup_ended(&self, term: &Term, code: i32, stopped: bool) {
        let outcome = if stopped {
            Outcome::Stopped
        } else if code == 0 {
            Outcome::Done
        } else {
            Outcome::Failed
        };
        let (backend, step, mode) = (term.key.agent.clone(), term.key.step, term.key.mode);
        let _ = self.finished.send(Finished {
            backend,
            profile: term.key.profile.clone(),
            step,
            cli_before: term.cli_before.clone(),
            mode,
            outcome,
        });
        if term.is_setup() {
            self.emit_setups();
        }
    }
}

/// Follows each install as it ends, for as long as the host runs: an installer can add a folder to the PATH a login
/// shell gets, so the agents are found there whether or not an app was watching. A sign-in's end is followed too, for
/// `agent_setup_finished`.
pub fn start(hub: &Arc<Hub>) {
    let mut finished = hub.terms.finished.subscribe();
    let hub = hub.clone();
    tokio::spawn(async move {
        loop {
            match finished.recv().await {
                Ok(f) => {
                    if f.step != Step::Login
                        && f.outcome == Outcome::Done
                        && let Err(e) = crate::agent::refresh_search_path(&hub).await
                    {
                        tracing::warn!(error = format!("{e:#}"), "couldn't read the PATH again after an install");
                    }
                    // What the install left behind is now Codync's to uninstall for that agent.
                    if f.outcome == Outcome::Done && f.step == Step::Install && !f.backend.is_empty() {
                        crate::agent::agents::record_install(&hub.store, &f.backend, f.cli_before.as_deref());
                    }
                    if f.step == Step::Login && f.outcome == Outcome::Done {
                        crate::agent::fallback::given_keys(&hub, &f.backend, f.profile.as_deref());
                    }
                    let mut props = serde_json::Map::new();
                    props.insert("step".into(), json!(f.step));
                    props.insert("outcome".into(), f.outcome.as_str().into());
                    if f.step == Step::Login {
                        props.insert("loginMode".into(), json!(f.mode));
                    }
                    if !f.backend.is_empty() {
                        props.insert("agent".into(), f.backend.into());
                    }
                    crate::analytics::capture(&hub, crate::analytics::Event::AgentSetupFinished, props);
                }
                Err(broadcast::error::RecvError::Lagged(_)) => {}
                Err(broadcast::error::RecvError::Closed) => break,
            }
        }
    });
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
        || offers_answer(line)
        || (line.ends_with(['?', ':', '>', '›']) && !is_progress(line))
}

/// A question with its answer in brackets after it: npm's `Ok to proceed? (y)`, `Overwrite? [Y]`.
fn offers_answer(line: &str) -> bool {
    let Some((_, answer)) = line.rsplit_once('?') else { return false };
    let answer = answer.trim();
    let bracketed =
        (answer.starts_with('(') && answer.ends_with(')')) || (answer.starts_with('[') && answer.ends_with(']'));
    bracketed && answer.chars().count() <= 12
}

/// A line that reports progress, not a question: a percentage, a size, or a bar.
fn is_progress(line: &str) -> bool {
    let lower = line.to_lowercase();
    line.contains('%')
        || line.contains(['#', '█', '▓', '░', '='])
        || [" kb", " mb", " gb", "kb/s", "mb/s"].iter().any(|unit| lower.contains(unit))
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
        // Progress drawn without a newline, then a slow stretch.
        assert!(!asks(b"Downloading foo (45 MB)"));
        assert!(!asks(b"[#####     ]"));
        assert!(!asks(b"Fetching: 45% [=====>    ]"));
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
