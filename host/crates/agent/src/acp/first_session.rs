//! oh-my-pi makes its settings database (`~/.omp/agent/agent.db`) on its first session by check-then-create: two of
//! its processes opening a session at once where it never ran, and one exits ("table settings already exists").
//! Until that database is there, its starts take turns: each holds [`turn`] until its session request is answered
//! ([`Acp::until_session`](super::Acp::until_session)).

use std::path::PathBuf;
use std::sync::{Arc, LazyLock};
use tokio::sync::{Mutex, OwnedMutexGuard};

/// `backend`'s turn to open its first session, when it needs one: wait for it before spawning the agent.
pub async fn turn(backend: &str) -> Option<OwnedMutexGuard<()>> {
    static TURN: LazyLock<Arc<Mutex<()>>> = LazyLock::new(Arc::default);
    let db = omp_database().filter(|_| backend == "omp")?;
    if tokio::fs::try_exists(&db).await.unwrap_or(true) {
        return None;
    }
    Some(TURN.clone().lock_owned().await)
}

/// Where oh-my-pi keeps its settings database: `PI_CODING_AGENT_DIR`, else `~/.omp/agent`.
fn omp_database() -> Option<PathBuf> {
    let dir = std::env::var_os("PI_CODING_AGENT_DIR").map(PathBuf::from);
    Some(dir.or_else(|| dirs::home_dir().map(|home| home.join(".omp").join("agent")))?.join("agent.db"))
}
