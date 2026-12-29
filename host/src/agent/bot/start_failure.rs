//! Why a turn failed before the agent took it, for the host's own failures that carry no agent error: each has its
//! category in `turn_finished`'s and `dream_failed`'s `error` (`analytics::turns::failure_kind`), never its message.

/// What kept a turn from starting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartKind {
    /// The bot's own agent lacks the bot's mode and any no freer than it (`mode_missing`). On a fallback step it is
    /// the agent's `FailureKind::ModeMissing` instead, which moves the turn on.
    ModeMissing,
    /// The agent opened a session without saying its id (`no_session`).
    NoSession,
    /// The agent's process was gone when its session was wanted (`not_running`).
    NotRunning,
    /// No way to start the agent was left to try (`none_started`).
    NoneStarted,
    /// The agent refused an option of the bot's model (an effort level it doesn't have) (`option_refused`).
    /// The chain skips this step without marking the model missing or resting the login.
    OptionRefused,
    /// The folder the agent was to start in does not exist (`missing_folder`).
    MissingFolder,
}

impl StartKind {
    /// Its category in analytics.
    pub fn category(self) -> &'static str {
        match self {
            Self::ModeMissing => "mode_missing",
            Self::NoSession => "no_session",
            Self::NotRunning => "not_running",
            Self::NoneStarted => "none_started",
            Self::OptionRefused => "option_refused",
            Self::MissingFolder => "missing_folder",
        }
    }
}

/// A turn that didn't start, as [`StartKind`] says, with what the chat shows.
#[derive(Debug)]
pub struct StartFailure {
    pub kind: StartKind,
    message: String,
}

impl StartFailure {
    pub fn error(kind: StartKind, message: impl Into<String>) -> anyhow::Error {
        Self { kind, message: message.into() }.into()
    }

    /// The agent's process is gone.
    pub fn not_running() -> anyhow::Error {
        Self::error(StartKind::NotRunning, "agent not running")
    }

    /// The agent's answer to `session/new` had no session id.
    pub fn no_session() -> anyhow::Error {
        Self::error(StartKind::NoSession, "agent returned no sessionId")
    }
}

impl std::fmt::Display for StartFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for StartFailure {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_start_failure_reads_as_its_message() {
        let e = StartFailure::error(StartKind::ModeMissing, "Codex doesn't have plan");
        assert_eq!(format!("{e:#}"), "Codex doesn't have plan");
        assert_eq!(e.downcast_ref::<StartFailure>().map(|f| f.kind), Some(StartKind::ModeMissing));
    }
}
