//! Codex's own app lists every session kept in its folder, a bot's among the user's own chats. A bot's new Codex
//! session is put in a "Codync" section there (`threadSection/*` of Codex's API), so that list tells them apart.
//! It goes there once, on the first reply or, for a silent turn, when it finishes, and stays where
//! the user moves it after that. A section the user removed comes back with the next new session.

use super::{Actor, Adapter};
use crate::agent::CODEX_CLIENT;
use crate::analytics::{self, Event};
use anyhow::Result;
use codync_agent::acp::Acp;
use codync_agent::backends;
use codync_agent::codex_app::{self, SectionStep};
use serde_json::json;
use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;
use tokio::time::error::Elapsed;

const SECTION: &str = "Codync";
const TIMEOUT: Duration = Duration::from_secs(20);
#[cfg(not(test))]
const RETRY_DELAYS: &[Duration] = &[Duration::from_secs(2), Duration::from_secs(5)];
#[cfg(test)]
const RETRY_DELAYS: &[Duration] = &[Duration::from_millis(10), Duration::from_millis(20)];
/// One at a time: two sessions filed at once would each make the section.
static FILING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// The new Codex sessions that aren't in the section yet.
#[derive(Default)]
pub(super) struct Unfiled(HashSet<String>);

impl Unfiled {
    /// Notes a session the agent just opened. Never one it loaded again: that one was noted when it was new, and
    /// is the user's to place since.
    pub(super) fn opened(&mut self, adapter: Adapter, session: &str) {
        if adapter == Adapter::Codex {
            self.0.insert(session.to_owned());
        }
    }

    /// The session to file when `turn_session` replies or finishes, whichever happens first.
    fn due(&mut self, turn_session: Option<&str>) -> Option<String> {
        self.0.take(turn_session?)
    }
}

impl Actor {
    /// Files a new Codex session in the background once its first prompt has reached the agent.
    pub(super) fn file_codex_session(&mut self) {
        let Some(thread) = self.unfiled.due(self.turn_session.as_deref()) else { return };
        if backends::agent_checks_off() {
            return;
        }
        let home = self.conn.as_ref().and_then(|conn| conn.codex_home.clone());
        let env: Vec<_> = home.into_iter().map(|home| ("CODEX_HOME".to_owned(), home)).collect();
        let hub = self.hub.clone();
        tokio::spawn(async move {
            use std::sync::atomic::{AtomicUsize, Ordering};

            let attempts = Arc::new(AtomicUsize::new(0));
            let count = attempts.clone();
            let outcome = file_with(
                move || {
                    count.fetch_add(1, Ordering::Relaxed);
                    codex_app::start(&env)
                },
                &thread,
                TIMEOUT,
            )
            .await;
            let mut properties = json!({"outcome": outcome.word(), "attempts": attempts.load(Ordering::Relaxed)});
            if let Outcome::Failed(step) = outcome {
                properties["error"] = step.word().into();
            }
            analytics::capture(&hub, Event::CodexSessionFiled, properties.as_object().cloned().unwrap_or_default());
        });
    }
}

/// How filing a session ended (`codex_session_filed`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Outcome {
    Filed,
    /// No Codex CLI on the computer, or one from before sections.
    Unsupported,
    Failed(Failure),
}

impl Outcome {
    fn word(self) -> &'static str {
        match self {
            Self::Filed => "filed",
            Self::Unsupported => "unsupported",
            Self::Failed(_) => "failed",
        }
    }
}

/// The step filing failed at (the event's `error`). A request's error carries its step as context.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Failure {
    /// Codex's API didn't start, or refused the handshake.
    Start,
    Timeout,
    Step(SectionStep),
}

impl Failure {
    fn word(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::Timeout => "timeout",
            Self::Step(step) => step.word(),
        }
    }

    /// The step `error` came from: the one it carries, else `codex_app::session`'s own.
    fn of(error: &anyhow::Error) -> Self {
        match error.downcast_ref::<SectionStep>() {
            Some(&step) => Self::Step(step),
            None if error.is::<Elapsed>() => Self::Timeout,
            None => Self::Start,
        }
    }
}

async fn file_with(
    start: impl Fn() -> Result<Option<Arc<Acp>>> + Clone + Send + 'static,
    thread: &str,
    timeout: Duration,
) -> Outcome {
    let mut attempts = 0;
    loop {
        attempts += 1;
        match file_once(start.clone(), thread, timeout).await {
            Ok(outcome) => return outcome,
            Err((step, error)) => {
                if let Some(&delay) = RETRY_DELAYS.get(attempts - 1) {
                    tracing::debug!(
                        attempt = attempts,
                        step = step.word(),
                        error,
                        "retrying Codex Codync section filing"
                    );
                    tokio::time::sleep(delay).await;
                    continue;
                }
                tracing::warn!(
                    attempts,
                    step = step.word(),
                    error,
                    "couldn't put the bot's session in Codex's Codync section"
                );
                return Outcome::Failed(step);
            }
        }
    }
}

async fn file_once(
    start: impl FnOnce() -> Result<Option<Arc<Acp>>> + Send + 'static,
    thread: &str,
    timeout: Duration,
) -> std::result::Result<Outcome, (Failure, String)> {
    let _one_at_a_time = FILING.lock().await;
    let filed = codex_app::session(start, CODEX_CLIENT, timeout, async |client| {
        codex_app::move_to_section(client, thread, SECTION).await
    })
    .await;
    match filed {
        Ok(Some(true)) => Ok(Outcome::Filed),
        Ok(Some(false) | None) => Ok(Outcome::Unsupported),
        Err(error) => {
            let step = Failure::of(&error);
            Err((step, format!("{error:#}")))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn script_path() -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/codex_sections.py")
    }

    async fn fixture(mode: &'static str, timeout: Duration) -> Outcome {
        let outcome = file_with(move || codex_app::fixture(&script_path(), mode)(), "thread-1", timeout).await;
        codync_agent::acp::stopped().await;
        outcome
    }

    async fn fixture_sequence(modes: &'static [&'static str], timeout: Duration) -> (Outcome, usize) {
        let calls = Arc::new(AtomicUsize::new(0));
        let seen = calls.clone();
        let outcome = file_with(
            move || {
                let idx = seen.fetch_add(1, Ordering::SeqCst);
                let mode = modes[idx.min(modes.len() - 1)];
                codex_app::fixture(&script_path(), mode)()
            },
            "thread-1",
            timeout,
        )
        .await;
        codync_agent::acp::stopped().await;
        (outcome, calls.load(Ordering::SeqCst))
    }

    const PATIENT: Duration = Duration::from_secs(10);

    #[test]
    fn a_new_codex_session_is_due_once_for_its_own_turn() {
        let mut unfiled = Unfiled::default();
        unfiled.opened(Adapter::Codex, "chat");
        unfiled.opened(Adapter::Codex, "routine");
        unfiled.opened(Adapter::Claude, "claude");
        assert_eq!(unfiled.due(None), None);
        assert_eq!(unfiled.due(Some("loaded-again")), None);
        assert_eq!(unfiled.due(Some("claude")), None);
        // A session opened meanwhile doesn't take the chat's place.
        assert_eq!(unfiled.due(Some("routine")).as_deref(), Some("routine"));
        assert_eq!(unfiled.due(Some("chat")).as_deref(), Some("chat"));
        assert_eq!(unfiled.due(Some("chat")), None);
    }

    #[test]
    fn a_forked_codex_session_is_filed_once_and_reopened_sessions_stay_put() {
        let mut unfiled = Unfiled::default();
        unfiled.opened(Adapter::Codex, "main-thread");
        unfiled.opened(Adapter::Codex, "fork-thread");
        assert_eq!(unfiled.due(Some("main-thread")).as_deref(), Some("main-thread"));
        assert_eq!(unfiled.due(Some("fork-thread")).as_deref(), Some("fork-thread"));
        // Subsequent turns and resumed sessions must not move a thread the user may have placed elsewhere.
        assert_eq!(unfiled.due(Some("main-thread")), None);
        assert_eq!(unfiled.due(Some("fork-thread")), None);
        assert_eq!(unfiled.due(Some("resumed-thread")), None);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_streaming_codex_reply_starts_filing_before_the_turn_ends() {
        use crate::agent::bot::test_support::{turbo_cfg, turbo_test_actor};
        use crate::chat::calls::context::tests::hub;
        use codync_agent::events::Event;
        use codync_network::Access;

        crate::agent::init_runtime();
        let dir = std::env::temp_dir().join(format!("codync-filing-{}", uuid::Uuid::new_v4()));
        let cfg = turbo_cfg("filing", &dir, None, false);
        let mut fixture = turbo_test_actor(hub(), cfg, &dir, Access::Allow, None).await;
        let actor = &mut fixture.actor;
        actor.turn = Some(1);
        actor.turn_session = Some("chat".into());
        actor.unfiled.opened(Adapter::Codex, "chat");
        actor.on_update(Event::Thought { text: "Working".into() });
        assert_eq!(actor.turn, Some(1));
        assert_eq!(actor.unfiled.due(Some("chat")), None, "the reply already scheduled filing");
        std::fs::remove_dir_all(dir).expect("remove the fixture folder");
    }

    #[tokio::test]
    async fn a_session_joins_the_section_codex_already_has() {
        assert_eq!(fixture("existing", PATIENT).await, Outcome::Filed);
    }

    #[tokio::test]
    async fn the_section_is_made_when_no_page_lists_it() {
        assert_eq!(fixture("missing", PATIENT).await, Outcome::Filed);
    }

    #[tokio::test]
    async fn a_codex_from_before_sections_is_left_alone() {
        assert_eq!(fixture("old", PATIENT).await, Outcome::Unsupported);
    }

    #[tokio::test]
    async fn no_codex_on_the_computer_is_not_a_failure() {
        assert_eq!(file_with(|| Ok(None), "thread-1", PATIENT).await, Outcome::Unsupported);
    }

    #[tokio::test]
    async fn a_transient_list_lock_recovers_on_retry() {
        let (outcome, calls) = fixture_sequence(&["busy", "existing"], PATIENT).await;
        assert_eq!(outcome, Outcome::Filed);
        assert_eq!(calls, 2);
    }

    #[tokio::test]
    async fn a_transient_unknown_thread_recovers_on_retry() {
        let (outcome, calls) = fixture_sequence(&["unknown-thread", "unknown-thread", "existing"], PATIENT).await;
        assert_eq!(outcome, Outcome::Filed);
        assert_eq!(calls, 3);
    }

    #[tokio::test]
    async fn an_unsupported_codex_is_not_retried() {
        let (outcome, calls) = fixture_sequence(&["old", "existing"], PATIENT).await;
        assert_eq!(outcome, Outcome::Unsupported);
        assert_eq!(calls, 1);
    }

    #[tokio::test]
    async fn a_failure_names_the_step_it_happened_at() {
        let denied = || Err(std::io::Error::new(std::io::ErrorKind::PermissionDenied, "denied").into());
        assert_eq!(file_with(denied, "thread-1", PATIENT).await, Outcome::Failed(Failure::Start));
        assert_eq!(fixture("hang", Duration::from_millis(100)).await, Outcome::Failed(Failure::Timeout));
        // Sections Codex has but couldn't list aren't an old Codex.
        assert_eq!(fixture("busy", PATIENT).await, Outcome::Failed(Failure::Step(SectionStep::List)));
        assert_eq!(fixture("unknown-thread", PATIENT).await, Outcome::Failed(Failure::Step(SectionStep::Move)));
    }
}
