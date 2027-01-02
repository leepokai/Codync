//! What a tool server tells the host in the background, as it goes on with its agent's messages.

use crate::LockExt;
use crate::local_api::Key;
use serde_json::Value;
use std::sync::{LazyLock, Mutex};
use std::time::Duration;
use tokio::task::JoinSet;

/// How long a server whose agent left stays for the notes under way.
const LAST_NOTES: Duration = Duration::from_secs(2);

static UNDER_WAY: LazyLock<Mutex<JoinSet<()>>> = LazyLock::new(Mutex::default);

/// Calls the host's `method` with `body` in the background. A server that ends waits for it first ([`sent`]).
pub(super) fn send(port: u16, key: &Key, method: &'static str, body: Value) {
    let key = key.clone();
    UNDER_WAY.locked().spawn(async move {
        if let Err(error) = super::host_call(port, &key, method, &body, Duration::from_secs(10)).await {
            tracing::warn!(method, error = format!("{error:#}"), "couldn't tell the host");
        }
    });
}

/// Waits, for a moment, until the notes under way have reached the host: a server calls it before it ends.
pub(crate) async fn sent() {
    let mut under_way = std::mem::take(&mut *UNDER_WAY.locked());
    if tokio::time::timeout(LAST_NOTES, async { while under_way.join_next().await.is_some() {} }).await.is_err() {
        tracing::warn!("ended before the host heard everything");
    }
}
