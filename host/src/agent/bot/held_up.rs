//! What a bot waits for around its agent's work. Meanwhile it takes no message and reports nothing, so a wait long enough
//! to notice is in the log while it lasts, and is counted (`bot_held_up`).

use crate::analytics::{self, HeldUpBy};
use crate::hub::Hub;
use std::time::Duration;
use tokio::time::Instant;

/// How long a bot waits before that counts as held up.
const LONG: Duration = Duration::from_secs(5);

/// What `work` gives, which `bot` waits for (`by`).
pub(super) async fn watched<T>(hub: &Hub, bot: &str, by: HeldUpBy, work: impl Future<Output = T>) -> T {
    let since = Instant::now();
    let mut work = std::pin::pin!(work);
    if let Ok(done) = tokio::time::timeout(LONG, work.as_mut()).await {
        return done;
    }
    tracing::warn!(bot, ?by, "a bot is held up");
    let done = work.await;
    let seconds = since.elapsed().as_secs();
    tracing::warn!(bot, ?by, seconds, "a bot that was held up goes on");
    analytics::bot_held_up(hub, by, seconds);
    done
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn a_bot_that_waits_long_is_counted_with_what_for() {
        let hub = crate::chat::calls::context::tests::hub();
        for seconds in [4, 36] {
            let work = tokio::time::sleep(Duration::from_secs(seconds));
            watched(&hub, "b", HeldUpBy::Programs, work).await;
        }
        let sent = analytics::tests::drained(&hub);
        let held: Vec<_> = sent.iter().filter(|event| event["event"] == "bot_held_up").collect();
        assert_eq!(held.len(), 1, "only the long one: {sent:?}");
        let properties = &held[0]["properties"];
        assert_eq!((properties["by"].as_str(), properties["seconds"].as_u64()), (Some("programs"), Some(36)));
    }
}
