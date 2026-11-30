//! How a reading of an agent ends, and one reading at a time of those that start the agent.

use crate::LockExt;
use serde::Serialize;
use std::collections::BTreeSet;
use std::future::Future;
use std::sync::Mutex;

use super::{App, Window};

/// Where reading an agent's usage stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Stage {
    /// The agent didn't start.
    Start,
    /// It wouldn't open or resume a session.
    Session,
    /// The session doesn't offer the command, so it was never sent.
    NoCommand,
    /// The agent refused the request or closed on it.
    Prompt,
    /// It didn't finish in time (a signed-out agent waits here).
    Timeout,
    /// Its report wasn't one this crate can read: the agent's format changed.
    Parse,
}

type Key = (String, Option<String>);

/// Agent logins being read: a second reading of the same login meanwhile doesn't start a second copy.
static READING: Mutex<BTreeSet<Key>> = Mutex::new(BTreeSet::new());

fn key(agent: &str, account: Option<&str>) -> Key {
    (agent.to_owned(), account.map(str::to_owned))
}

struct Reading(Key);

impl Reading {
    fn start(agent: &str, account: Option<&str>) -> Option<Self> {
        let key = key(agent, account);
        if READING.locked().insert(key.clone()) { Some(Self(key)) } else { None }
    }
}

impl Drop for Reading {
    fn drop(&mut self) {
        READING.locked().remove(&self.0);
    }
}

/// Whether `agent` on `account` (none: the computer's own login) is being read now, by a reader that starts it: a
/// failure meanwhile is that reading's to tell.
pub fn busy(agent: &str, account: Option<&str>) -> bool {
    READING.locked().contains(&key(agent, account))
}

/// What a reader brings back.
#[derive(Debug, PartialEq)]
pub enum Outcome {
    Read(Vec<Window>),
    /// Skipped on purpose (already being read, or Copilot between its reads): what it last read stands.
    Skipped,
    /// It couldn't tell.
    Failed,
}

impl From<Option<Vec<Window>>> for Outcome {
    fn from(windows: Option<Vec<Window>>) -> Self {
        windows.map_or(Self::Failed, Self::Read)
    }
}

/// What `reading` finds, unless `agent` on `account` is being read already ([`Outcome::Skipped`]).
pub(super) async fn guarded(
    app: &dyn App,
    agent: &str,
    account: Option<&str>,
    reading: impl Future<Output = Result<Vec<Window>, Stage>>,
) -> Outcome {
    let Some(_reading) = Reading::start(agent, account) else {
        return Outcome::Skipped;
    };
    let outcome = reading.await;
    report(app, agent, account, &outcome);
    outcome.ok().into()
}

/// Tells the app how a check ended.
pub(super) fn report<T>(app: &dyn App, agent: &str, account: Option<&str>, reading: &Result<T, Stage>) {
    app.report(agent, account, reading.as_ref().map(|_| ()).map_err(|stage| *stage));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::usage::Started;
    use futures::future::BoxFuture;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct CountingApp(AtomicUsize);

    impl App for CountingApp {
        fn start<'a>(
            &'a self,
            _: &'a str,
            _: Option<&'a str>,
            _: &'a [(&'a str, &'a str)],
        ) -> BoxFuture<'a, anyhow::Result<Started>> {
            Box::pin(async { anyhow::bail!("unused") })
        }

        fn kept_session(&self, _: &str, _: Option<&str>) -> Option<String> {
            None
        }

        fn keep_session(&self, _: &str, _: Option<&str>, _: &str) -> anyhow::Result<()> {
            Ok(())
        }

        fn report(&self, _: &str, _: Option<&str>, _: Result<(), Stage>) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    #[test]
    fn a_second_reading_of_the_same_agent_waits_for_the_first() {
        let first = Reading::start("test-agent", None).expect("nothing is reading it");
        assert!(Reading::start("test-agent", None).is_none());
        assert!(Reading::start("another-test-agent", None).is_some(), "other agents read meanwhile");
        drop(first);
        assert!(Reading::start("test-agent", None).is_some());
    }

    #[test]
    fn readings_of_different_accounts_do_not_block_each_other() {
        let default = Reading::start("test-multi-agent", None).expect("default login starts");
        let first = Reading::start("test-multi-agent", Some("p1")).expect("first profile starts beside default");
        let second = Reading::start("test-multi-agent", Some("p2")).expect("second profile starts beside first");

        assert!(busy("test-multi-agent", None));
        assert!(busy("test-multi-agent", Some("p1")));
        assert!(busy("test-multi-agent", Some("p2")));
        assert!(!busy("test-multi-agent", Some("p3")));
        assert!(Reading::start("test-multi-agent", Some("p1")).is_none(), "same profile waits");

        drop(first);
        assert!(!busy("test-multi-agent", Some("p1")));
        assert!(busy("test-multi-agent", None));
        assert!(busy("test-multi-agent", Some("p2")));
        assert!(Reading::start("test-multi-agent", Some("p1")).is_some(), "freed profile can read again");
        drop((default, second));
    }

    #[tokio::test]
    async fn overlapping_guarded_reading_is_skipped_not_failed() {
        let app = CountingApp(AtomicUsize::new(0));
        let active = Reading::start("test-overlap-agent", Some("p1")).expect("first reading holds the lock");
        let overlapping =
            guarded(&app, "test-overlap-agent", Some("p1"), async { Ok(vec![Window::new("w", "W", 50.0, None)]) })
                .await;
        drop(active);
        assert_eq!(overlapping, Outcome::Skipped, "contention skips instead of racing with busy() as Failed");
        assert_eq!(app.0.load(Ordering::SeqCst), 0, "a skipped overlap reports no failure");
    }
}
