//! Interleaving points for the pause-race tests.
//!
//! Production never sets `CODYNC_RACE_GATE_DIR`. [`wait`] then returns at once and does not
//! touch the disk. A test points the variable at a directory and creates `<name>.hold` before
//! the actor reaches that point. The actor writes `<name>.entered` and blocks until the hold
//! file is removed. An unarmed name (no hold file) also returns at once, so a test turns on
//! only the point it needs.
//!
//! The points are named for the ordering they hold still:
//! - `before_next_in_queue` — a turn just finished and the queued work has not been started.
//!   A pause and a resume can both be saved, with their `Reconfigure`s still unread.
//! - `workflow_step_queued` — a `Queued::WorkflowStep` sits behind a running turn.
//! - `before_workflow_step_stamp` — the step's send generation matched and it has not been queued.
//!   A pause and a resume can both be saved before the stamp.
//! - `before_refuse_paused` — a pause notification has cancelled the running turn and has not
//!   yet refused the queue. A resume and a fresh `runRoutine` can land first.
//! - `before_fallback` — a turn failed and `fall_back` has not looked at `stop_requested`.
//! - `after_inflight_marked` — `start_turn` has recorded `turn.inflight` and has not returned
//!   to the command loop, so a pause notification stays unread.
//! - `before_startup_pause_read` — a restarted actor has the pause snapshot from `spawn` and has not
//!   yet taken the paused or not-paused branch.
//! - `after_pause_changed` — a pause or resume notice has finished its effects. A test counts one
//!   entry per notice so it can look at the turn only after the whole backlog has been applied.
//! - `before_steer_write` — a spawned `_session/steering` write has not been sent. A pause can
//!   close admission in that gap. The wait is before any admission ticket, so the pause does not
//!   sit behind the write.
//! - `before_prompt_admission` — a turn's setup is done and its prompt is not yet admitted. A
//!   pause that lands in that gap is refused at admission, and the drain comes round again with
//!   the queue it must leave for the resume.
//! - `after_prepare_pause` — a pause has closed admission and its config is not saved yet. A message
//!   that arrives in that gap arrived before the bot was paused: a refused save must let it run.
//! - `before_cmd` — the actor has read a command and has not acted on it. A pause can close
//!   admission in that gap, so a click, an answer or a grant is read while the bot is paused.
//! - `after_request_begun` — a request's room turn has passed its admission (`chat::team::Requests::begin`)
//!   and its room command is not queued. A pause and a resume can both finish before the queue
//!   stamps the turn with the generation it was admitted under.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

/// How long an armed gate may hold the actor. A forgotten hold file must not block a pause forever.
const HOLD_LIMIT: Duration = Duration::from_secs(15);

fn dir() -> Option<&'static PathBuf> {
    static DIR: OnceLock<Option<PathBuf>> = OnceLock::new();
    DIR.get_or_init(|| std::env::var_os("CODYNC_RACE_GATE_DIR").map(PathBuf::from)).as_ref()
}

/// [`wait`]'s blocking form, for a caller that isn't async: the dispatcher's pass (`chat::work::dispatch::run`),
/// which marks a task working and has not posted its thread's brief yet. Same files and same limit; a sync caller has
/// no async worker to hand the file checks to, and the poll only runs while a test's hold file exists.
pub(crate) fn hold_blocking(name: &str) {
    #[cfg(debug_assertions)]
    hold_armed_blocking(name);
    #[cfg(not(debug_assertions))]
    let _ = name;
}

#[cfg(debug_assertions)]
fn hold_armed_blocking(name: &str) {
    let Some(dir) = dir() else { return };
    let hold = dir.join(format!("{name}.hold"));
    if std::fs::metadata(&hold).is_err() {
        return;
    }
    let _ = std::fs::write(dir.join(format!("{name}.entered")), "1");
    let deadline = Instant::now() + HOLD_LIMIT;
    while std::fs::metadata(&hold).is_ok() {
        if Instant::now() >= deadline {
            tracing::warn!(gate = name, "a pause race gate was still held; continuing");
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let _ = std::fs::remove_file(dir.join(format!("{name}.entered")));
}

/// Blocks while `<name>.hold` exists in the gate directory. No-op in a release build, when the
/// directory is unset, or when that file is absent. A hold that outlives [`HOLD_LIMIT`] is logged
/// and the actor continues.
pub(crate) async fn wait(name: &str) {
    #[cfg(debug_assertions)]
    wait_armed(name).await;
    #[cfg(not(debug_assertions))]
    let _ = name;
}

#[cfg(debug_assertions)]
async fn wait_armed(name: &str) {
    let Some(dir) = dir() else { return };
    wait_in(dir, name).await;
}

/// File checks run on tokio's blocking pool. `dir()` is read once per process, so tests pass their own directory.
#[cfg(any(debug_assertions, test))]
async fn wait_in(dir: &Path, name: &str) {
    let hold = dir.join(format!("{name}.hold"));
    if tokio::fs::metadata(&hold).await.is_err() {
        return;
    }
    let entered = dir.join(format!("{name}.entered"));
    let _ = tokio::fs::write(&entered, "1").await;
    let deadline = Instant::now() + HOLD_LIMIT;
    while tokio::fs::metadata(&hold).await.is_ok() {
        if Instant::now() >= deadline {
            tracing::warn!(gate = name, "a pause race gate was still held; continuing");
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let _ = tokio::fs::remove_file(&entered).await;
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

    fn scratch(tag: &str) -> PathBuf {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).expect("the clock is past the epoch").as_nanos();
        let dir = std::env::temp_dir().join(format!("codync-race-gate-{tag}-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("the scratch directory can be made");
        dir
    }

    #[tokio::test]
    async fn an_armed_gate_writes_entered_and_clears_it_when_the_hold_goes() {
        let dir = scratch("held");
        let hold = dir.join("sample.hold");
        let entered = dir.join("sample.entered");
        std::fs::write(&hold, "1").expect("the hold file can be written");
        let body = dir.clone();
        let gate = tokio::spawn(async move { wait_in(&body, "sample").await });
        let deadline = Instant::now() + Duration::from_secs(5);
        while !entered.exists() {
            assert!(Instant::now() < deadline, "the gate never wrote its entered file");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        std::fs::remove_file(&hold).expect("the hold file can be removed");
        tokio::time::timeout(Duration::from_secs(5), gate)
            .await
            .expect("the gate returned once the hold was gone")
            .expect("the gate task did not panic");
        assert!(!entered.exists(), "the gate left its entered file behind");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn an_unarmed_gate_returns_without_writing_entered() {
        let dir = scratch("free");
        wait_in(&dir, "sample").await;
        assert!(!dir.join("sample.entered").exists(), "a gate with no hold file wrote an entered file");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Blocking filesystem calls in the async gate fail this. The behavior tests above still pass if they come back.
    #[test]
    fn the_armed_gate_keeps_filesystem_work_off_the_async_worker() {
        let source = include_str!("race_gate.rs");
        let production = &source[..source.find("#[cfg(test)]").unwrap_or(source.len())];
        let gate = &production[production.find("fn wait").expect("the gate is still named wait")..];
        assert!(
            gate.contains("tokio::fs::") || gate.contains("spawn_blocking"),
            "the gate must hand its file checks to tokio::fs or spawn_blocking"
        );
        assert!(!gate.contains("std::fs::"), "the gate must not call std::fs from the async worker");
        assert!(!gate.contains(".exists()"), "the gate must not call Path::exists from the async worker");
    }
}
