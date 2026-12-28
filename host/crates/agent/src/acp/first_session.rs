//! oh-my-pi 18.14.0 creates its settings database (`~/.omp/agent/agent.db`) as each `omp acp` process starts, before
//! `initialize`, by check-then-create: two of them starting at once where it never ran, and one exits ("table settings
//! already exists"). Until that database is there, its starts take turns: each holds [`turn`] from before its spawn
//! until its session request is answered ([`Acp::until_session`](super::Acp::until_session)).

use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock};
use tokio::sync::{Mutex, OwnedMutexGuard};

const OMP: &str = "omp";

/// `backend`'s turn to start, when it needs one: wait for it before spawning the agent.
pub async fn turn(backend: &str) -> Option<OwnedMutexGuard<()>> {
    static TURN: LazyLock<Arc<Mutex<()>>> = LazyLock::new(Arc::default);
    if backend != OMP {
        return None;
    }
    turn_until(&omp_database()?, &TURN).await
}

/// A turn of `turns` while `db` isn't there yet.
async fn turn_until(db: &Path, turns: &Arc<Mutex<()>>) -> Option<OwnedMutexGuard<()>> {
    if tokio::fs::try_exists(db).await.unwrap_or(true) {
        return None;
    }
    Some(turns.clone().lock_owned().await)
}

/// Whether `backend`'s agent quit losing that race, from the stderr it left.
pub(crate) fn lost_race(backend: &str, stderr_tail: &str) -> bool {
    backend == OMP && stderr_tail.contains("table settings already exists")
}

/// Where oh-my-pi keeps its settings database: `PI_CODING_AGENT_DIR`, else `~/.omp/agent`.
fn omp_database() -> Option<PathBuf> {
    let dir = std::env::var_os("PI_CODING_AGENT_DIR").map(PathBuf::from);
    Some(dir.or_else(|| dirs::home_dir().map(|home| home.join(".omp").join("agent")))?.join("agent.db"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[tokio::test]
    async fn starts_take_turns_only_until_the_database_is_there() {
        assert!(turn("claude").await.is_none(), "another agent waited for omp's turn");
        let dir = std::env::temp_dir().join(format!("codync-agent-first-session-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("agent.db");
        let turns = Arc::default();
        let first = turn_until(&db, &turns).await.expect("a turn while there is no database");
        let second = tokio::time::timeout(Duration::from_millis(100), turn_until(&db, &turns)).await;
        assert!(second.is_err(), "a second start went while the first held its turn");
        drop(first);
        std::fs::write(&db, "").unwrap();
        assert!(turn_until(&db, &turns).await.is_none(), "a start waited once the database was there");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn only_omps_settings_crash_is_the_race() {
        // omp 18.14.0's stderr when it lost it, from its error line on: the tail an exit keeps has to reach that line.
        let tail = r#"SQLiteError: Database "/home/me/.omp/agent/agent.db": table settings already exists
      errno: 1,
 byteOffset: 14,
       code: "SQLITE_ERROR"

      at run (bun:sqlite:318:19)
      at #p (/$bunfs/root/chunks/cli-z5wz5e8z.js:16262:18)
      at new xv (/$bunfs/root/chunks/cli-z5wz5e8z.js:16183:12)
      at <anonymous> (/$bunfs/root/chunks/cli-z5wz5e8z.js:16372:17)
      at sn (/$bunfs/root/chunks/cli-ch5rs0x4.js:3934:21)
      at Xle (/$bunfs/root/chunks/cli-ch5rs0x4.js:4053:20)
      at open (/$bunfs/root/chunks/cli-z5wz5e8z.js:16371:15)
      at #Re (/$bunfs/root/chunks/cli-z5wz5e8z.js:55053:28)
      at #Ie (/$bunfs/root/chunks/cli-z5wz5e8z.js:55039:25)
      at async run (/$bunfs/root/chunks/acp-ryecz80q.js:539:13)
      at async ken (/$bunfs/root/chunks/cli-8745fdg2.js:269:16)
      at async F (/$bunfs/root/omp-darwin-arm64:408:12)
"#;
        assert!(tail.lines().count() <= super::super::exit::STDERR_TAIL_LINES);
        assert!(lost_race("omp", tail));
        assert!(!lost_race("pi", tail));
        assert!(!lost_race("omp", "Error: not signed in"));
    }
}
