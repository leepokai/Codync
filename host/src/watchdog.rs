//! The host's own watchdog. A host whose runtime stops answering (every worker blocked, a lock that never comes
//! free) is aborted, so the service that runs it starts a fresh one (launchd's `KeepAlive`, systemd's
//! `Restart=always`, `codync-hostw` on Windows), which resumes the turns that were running. Only under the service:
//! nothing else would start the host again. `CODYNC_WATCHDOG_STALL_SECS` sets the stall, and turns it on outside the
//! service too (the end-to-end test).

use crate::hub::Hub;
use crate::store::now_ms;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex, TryLockError, Weak};
use std::time::Duration;
use tokio::time::{Instant, MissedTickBehavior};

/// How often the runtime says it is alive, and how often the watchdog looks at most.
const BEAT: Duration = Duration::from_secs(10);
const LOOK: Duration = Duration::from_secs(30);
/// How long the runtime may go without a beat before the host is restarted.
const STALL: Duration = Duration::from_mins(5);
/// A stall this soon after the watchdog's last restart only logs: a hang that comes back at start would otherwise
/// restart the host, and resume its turns, every few minutes.
const AGAIN: Duration = Duration::from_mins(30);
/// A beat that came this late is the host falling behind its bots (`host_fell_behind`): every app and every agent's
/// tool call waits as long, and `send_message` gives up soon after (#1117).
const BEHIND: Duration = Duration::from_secs(5);
/// How often a beat that found the emit lock held tries it again.
const RETRY: Duration = Duration::from_millis(50);
/// Written, with the time, just before the abort. The next start reports it (`host_restarted_stuck`) and keeps the
/// time as [`LAST`].
const MARK: &str = "watchdog.restart";
const LAST: &str = "watchdog.last";

static BEATEN: AtomicI64 = AtomicI64::new(0);

#[derive(Debug, PartialEq, Eq)]
enum Verdict {
    Fine,
    Restart,
    /// Stalled again soon after a restart: logged, left running.
    StuckAgain,
}

/// What a look decides, at `now`, from the last beat and the watchdog's last restart (all in ms).
fn verdict(now: i64, beaten: i64, restarted: Option<i64>, stall: Duration) -> Verdict {
    if now - beaten < ms(stall) {
        Verdict::Fine
    } else if restarted.is_some_and(|at| now - at < ms(AGAIN)) {
        Verdict::StuckAgain
    } else {
        Verdict::Restart
    }
}

/// Whether a nap of `look` from `before` to `now` (wall clock, ms) took the computer's sleep with it: the thread's
/// clock stops while the computer sleeps, the wall clock doesn't. A computer too busy to end the nap in time reads the
/// same, so this only ever starts a wait over, which is right for both; what sleep alone may cut off is for
/// `codync_network` to tell (its `node/sleep.rs`).
pub fn slept(before: i64, now: i64, look: Duration) -> bool {
    now - before > 2 * ms(look)
}

fn ms(d: Duration) -> i64 {
    i64::try_from(d.as_millis()).unwrap_or(i64::MAX)
}

/// Whether the last process was restarted by the watchdog: its mark becomes the last restart's time.
pub fn restarted(data: &Path) -> bool {
    let Ok(at) = std::fs::read_to_string(data.join(MARK)) else { return false };
    if let Err(error) = std::fs::write(data.join(LAST), at).and_then(|()| std::fs::remove_file(data.join(MARK))) {
        tracing::warn!(error = format!("{error:#}"), "couldn't keep the watchdog's restart");
    }
    true
}

/// Starts the watchdog where something starts the host again after an abort.
pub fn start(hub: &Arc<Hub>, data: PathBuf, service: bool) {
    let stall = std::env::var("CODYNC_WATCHDOG_STALL_SECS")
        .ok()
        .and_then(|s| s.parse().ok())
        .filter(|s| *s > 0)
        .map(Duration::from_secs);
    if !service && stall.is_none() {
        return;
    }
    let stall = stall.unwrap_or(STALL);
    BEATEN.store(now_ms(), Ordering::Relaxed);
    tokio::spawn(beat(Arc::downgrade(hub), stall));
    if let Err(error) = std::thread::Builder::new().name("watchdog".into()).spawn(move || watch(&data, stall)) {
        tracing::warn!(error = format!("{error:#}"), "couldn't start the watchdog");
    }
}

/// Beats for as long as the runtime and the hub's emit lock answer. The first beat over [`BEHIND`] late is counted,
/// once per host run: from when it was due, as blocked workers hold up the beat itself and not only the lock.
async fn beat(hub: Weak<Hub>, stall: Duration) {
    let mut beat = tokio::time::interval(BEAT.min(stall / 2));
    // One late beat per stall, not a burst of the ones it missed.
    beat.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut told = false;
    loop {
        let due = beat.tick().await;
        // ponytail: Windows' clock runs on while the computer sleeps, so there only the lock's wait counts, else each
        // short sleep would be a stall; `QueryUnbiasedInterruptTime` would tell them apart.
        let due = if cfg!(windows) { Instant::now() } else { due };
        let Some(hub) = hub.upgrade() else { return };
        // The lock every event leaves under: one that never comes free stops the beat too.
        free(&hub.emit_lock).await;
        if !told && let Some(seconds) = fell_behind(due.elapsed(), stall) {
            told = true;
            tracing::warn!(seconds, "the host fell behind its bots");
            let properties = serde_json::Map::from_iter([("seconds".into(), seconds.into())]);
            crate::analytics::capture(&hub, crate::analytics::Event::HostFellBehind, properties);
        }
        if !hangs_for_test() {
            BEATEN.store(now_ms(), Ordering::Relaxed);
        }
    }
}

/// Waits until `lock` is free, trying it rather than blocking on it: a beat that needed a blocking thread panicked
/// when the OS couldn't start one (Windows out of threads), and the stopped beat then had the watchdog restart a
/// host that was still answering. A poisoned lock is free.
async fn free(lock: &Mutex<()>) {
    while matches!(lock.try_lock(), Err(TryLockError::WouldBlock)) {
        tokio::time::sleep(RETRY).await;
    }
}

/// The seconds a beat this `late` kept everything else waiting, when the host fell behind. One as late as `stall` is a
/// hang, which the watchdog restarts, or on Windows the computer's sleep in the middle of it.
fn fell_behind(late: Duration, stall: Duration) -> Option<u64> {
    (late >= BEHIND && late < stall).then_some(late.as_secs())
}

/// The watchdog's own thread, outside the runtime: looks at the last beat until the host has to restart.
fn watch(data: &Path, stall: Duration) {
    let look = LOOK.min(stall / 2);
    let mut told = false;
    loop {
        let before = now_ms();
        std::thread::sleep(look);
        let now = now_ms();
        // The nap ran long by the wall clock: the computer slept, and the runtime with it. The wait starts over.
        if slept(before, now, look) {
            BEATEN.store(now, Ordering::Relaxed);
            continue;
        }
        let restarted = std::fs::read_to_string(data.join(LAST)).ok().and_then(|at| at.trim().parse().ok());
        let beaten = BEATEN.load(Ordering::Relaxed);
        match verdict(now, beaten, restarted, stall) {
            Verdict::Fine => told = false,
            Verdict::StuckAgain => {
                if !std::mem::replace(&mut told, true) {
                    tracing::error!(stalled_ms = now - beaten, "the host is stuck again soon after a restart");
                }
            }
            Verdict::Restart => restart(data, now, now - beaten),
        }
    }
}

/// Leaves the mark the next start reports, and aborts.
fn restart(data: &Path, now: i64, stalled_ms: i64) -> ! {
    tracing::error!(stalled_ms, "the host stopped answering: restarting it");
    if let Err(error) = std::fs::write(data.join(MARK), now.to_string()) {
        // Restarted all the same: the next start just won't report it, nor hold back a second stall soon after.
        tracing::error!(error = format!("{error:#}"), "couldn't leave the watchdog's mark");
    }
    #[cfg(target_os = "macos")]
    if hangs_for_test() {
        // Ends as suddenly as an abort, but macOS keeps no crash report of it, nor shows its "quit unexpectedly" window.
        // SAFETY: only sends a signal, to this process.
        unsafe { libc::kill(libc::getpid(), libc::SIGKILL) };
    }
    std::process::abort();
}

/// A debug build told to act hung (`CODYNC_WATCHDOG_TEST_HANG`), for the end-to-end tests: `1` from the start, or the
/// path of a file, once it exists.
fn hangs_for_test() -> bool {
    if !cfg!(debug_assertions) {
        return false;
    }
    std::env::var_os("CODYNC_WATCHDOG_TEST_HANG").is_some_and(|hang| hang == "1" || Path::new(&hang).exists())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The tests that run a beat take turns: they share [`BEATEN`].
    static BEATING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

    #[test]
    fn a_stalled_host_restarts_once_and_a_quick_second_stall_only_logs() {
        let (stall, minute) = (STALL, 60_000);
        let now = 100 * minute;
        assert_eq!(verdict(now, now - minute, None, stall), Verdict::Fine);
        assert_eq!(verdict(now, now - 5 * minute, None, stall), Verdict::Restart);
        assert_eq!(verdict(now, now - 5 * minute, Some(now - 10 * minute), stall), Verdict::StuckAgain);
        assert_eq!(verdict(now, now - 5 * minute, Some(now - 31 * minute), stall), Verdict::Restart);
    }

    /// Not on Windows, where only the lock's wait counts (`beat`).
    #[cfg(not(windows))]
    #[tokio::test]
    async fn a_runtime_that_comes_back_late_is_counted_once_and_a_hang_is_not() {
        let data = std::env::temp_dir().join(format!("codync-watchdog-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&data).expect("a folder");
        let store = crate::store::Store::open(Path::new(":memory:")).expect("a store");
        let identity = crate::remote::identity::Identity::load_or_create(&data).expect("an identity");
        let hub = Hub::new(store, "watchdog-unit".into(), identity, "test".into(), 0);
        let _turn = BEATING.lock().await;
        tokio::time::pause();
        let beats = tokio::spawn(beat(Arc::downgrade(&hub), STALL));
        // Three beats on time, a hang, then two late ones: the clock jumps as it does under blocked workers.
        tokio::time::sleep(Duration::from_secs(25)).await;
        for jump in [STALL + BEAT, Duration::from_secs(25), Duration::from_secs(40)] {
            tokio::time::advance(jump).await;
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
        beats.abort();
        let sent = crate::analytics::tests::drained(&hub);
        let late: Vec<_> = sent.iter().filter(|event| event["event"] == "host_fell_behind").collect();
        assert_eq!(late.len(), 1, "{sent:?}");
        // Due 9 s into the 25 s jump (10 s after the last beat, one of them slept).
        assert_eq!(late[0]["properties"]["seconds"], 16, "{sent:?}");
        let _ = std::fs::remove_dir_all(data);
    }

    /// A beat starts no thread: when the OS couldn't start one (Windows out of threads) the beat panicked, and the
    /// watchdog then restarted a host that still answered.
    #[test]
    fn a_beat_needs_no_blocking_thread() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .max_blocking_threads(1)
            .build()
            .expect("a runtime");
        let data = std::env::temp_dir().join(format!("codync-watchdog-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&data).expect("a folder");
        let (release, held) = std::sync::mpsc::channel::<()>();
        let beaten = runtime.block_on(async {
            // The one blocking thread stays busy, as none can start.
            let busy = tokio::task::spawn_blocking(move || held.recv());
            let store = crate::store::Store::open(Path::new(":memory:")).expect("a store");
            let identity = crate::remote::identity::Identity::load_or_create(&data).expect("an identity");
            let hub = Hub::new(store, "watchdog-unit".into(), identity, "test".into(), 0);
            let _turn = BEATING.lock().await;
            let before = now_ms();
            let beats = tokio::spawn(beat(Arc::downgrade(&hub), Duration::from_millis(200)));
            tokio::time::sleep(Duration::from_millis(500)).await;
            beats.abort();
            let _ = release.send(());
            let _ = busy.await;
            BEATEN.load(Ordering::Relaxed) >= before
        });
        let _ = std::fs::remove_dir_all(data);
        assert!(beaten, "the beat waited for a blocking thread");
    }

    #[test]
    fn a_computer_that_slept_is_not_a_hung_host() {
        assert!(!slept(0, 31_000, LOOK), "a nap a little late");
        assert!(slept(0, 8 * 60 * 60 * 1000, LOOK), "a night asleep");
    }

    #[test]
    fn the_next_start_reports_a_restart_once_and_keeps_its_time() {
        let data = std::env::temp_dir().join(format!("codync-watchdog-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&data).expect("a folder");
        assert!(!restarted(&data));
        std::fs::write(data.join(MARK), "42").expect("a mark");
        assert!(restarted(&data));
        assert!(!restarted(&data), "reported once");
        assert_eq!(std::fs::read_to_string(data.join(LAST)).ok().as_deref(), Some("42"));
        let _ = std::fs::remove_dir_all(data);
    }
}
