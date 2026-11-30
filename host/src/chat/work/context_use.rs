//! How full a thread's context is, as its agent last reported it (ACP `usage_update`): the tokens in the context and
//! the window's size, kept per thread so its row carries it (`work[].context`) after its turn, its process and the host
//! end. The apps draw it as the ring in the thread's header; a thread whose agent never reports one has none. Only a
//! change of a whole percent (or of the window) is sent, so a turn that streams readings doesn't flood the apps.

use crate::hub::Hub;
use crate::store::Store;
use serde_json::{Value, json};

/// The kv key of `thread`'s reading; `Store::delete_bot` takes it out with the thread.
fn key(thread: &str) -> String {
    format!("thread.context.{thread}")
}

/// `thread`'s last reading: the tokens in its context and its window's size.
pub fn read(store: &Store, thread: &str) -> Option<(u64, u64)> {
    let value = store.kv_get(&key(thread))?;
    let (used, size) = value.split_once(' ')?;
    Some((used.parse().ok()?, size.parse().ok()?)).filter(|&(_, size)| size > 0)
}

/// The reading as a work row carries it.
pub fn wire(store: &Store, thread: &str) -> Option<Value> {
    read(store, thread).map(|(used, size)| json!({"used": used, "size": size}))
}

/// The thread's agent reported `used` tokens of a `size` window. A reading without a window, or a stream's provisional
/// zero, says nothing about it.
pub fn record(hub: &Hub, thread: &str, used: u64, size: u64) {
    if used == 0 || size == 0 {
        return;
    }
    let before = read(&hub.store, thread);
    if let Err(error) = hub.store.kv_set(&key(thread), &format!("{used} {size}")) {
        tracing::warn!(thread, error = format!("{error:#}"), "couldn't record a thread's context use");
        return;
    }
    if before.is_none_or(|before| shown(before) != shown((used, size))) {
        hub.emit_bot(thread);
    }
}

/// The thread starts a new conversation: what filled the old one doesn't fill it.
pub fn forget(hub: &Hub, thread: &str) {
    if read(&hub.store, thread).is_none() {
        return;
    }
    match hub.store.kv_delete(&key(thread)) {
        Ok(()) => hub.emit_bot(thread),
        Err(error) => tracing::warn!(thread, error = format!("{error:#}"), "couldn't forget a thread's context use"),
    }
}

/// Where the ring turns amber: the phones' `nearFull`, the desktop's `CONTEXT_NEAR_FULL`, the terminal's heading.
pub const NEAR_FULL: u64 = 80;

/// The whole percent of a `size` window that `used` tokens fill, 0 to 100.
pub fn percent(used: u64, size: u64) -> u64 {
    (used.saturating_mul(100) / size.max(1)).min(100)
}

/// What the apps show of a reading: its whole percent, and the window.
fn shown((used, size): (u64, u64)) -> (u64, u64) {
    (percent(used, size), size)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::calls::context::tests::hub;

    #[test]
    fn a_reading_is_kept_and_carried_on_the_row() {
        let hub = hub();
        assert_eq!(wire(&hub.store, "thread-1"), None, "nothing reported yet");
        record(&hub, "thread-1", 176_000, 200_000);
        assert_eq!(wire(&hub.store, "thread-1"), Some(json!({"used": 176_000, "size": 200_000})));
        forget(&hub, "thread-1");
        assert_eq!(read(&hub.store, "thread-1"), None, "a new conversation starts empty");
    }

    #[test]
    fn a_reading_without_a_window_or_with_nothing_used_is_skipped() {
        let hub = hub();
        record(&hub, "thread-1", 26_000, 200_000);
        record(&hub, "thread-1", 0, 200_000);
        record(&hub, "thread-1", 30_000, 0);
        assert_eq!(read(&hub.store, "thread-1"), Some((26_000, 200_000)));
    }

    #[test]
    fn only_a_whole_percent_or_a_new_window_is_news() {
        assert_eq!(shown((176_000, 200_000)), shown((176_900, 200_000)));
        assert_ne!(shown((176_000, 200_000)), shown((178_000, 200_000)));
        assert_ne!(shown((100_000, 200_000)), shown((500_000, 1_000_000)), "same share, another window");
    }
}
