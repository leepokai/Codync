//! Whether this computer reaches the internet, asked when an agent fails: with the network down every agent fails the
//! same way, so the chain doesn't move on and the turn waits for the network instead (`fallback::resend`). A TCP
//! connection to any of a few well-known hosts, or to the proxy the agents go through (`codync_agent::proxy`), counts
//! as online. `CODYNC_NET_PROBE` (`host:port,…`) replaces them, for tests.

use std::time::Duration;
use tokio::net::TcpStream;
use tokio::task::JoinSet;

/// Each probe's limit: a reachable host answers well within it.
const PROBE: Duration = Duration::from_secs(3);
/// How often a turn waiting for the network looks again.
pub const POLL: Duration = Duration::from_secs(5);
/// What the agents talk to, and a DNS-free address, so DNS failing alone counts as offline only when all fail.
const HOSTS: [&str; 3] = ["api.anthropic.com:443", "chatgpt.com:443", "1.1.1.1:443"];

/// Whether any probe host takes a TCP connection.
pub async fn online() -> bool {
    let mut probes = JoinSet::new();
    for host in hosts().await {
        probes.spawn(async move { matches!(tokio::time::timeout(PROBE, TcpStream::connect(host)).await, Ok(Ok(_))) });
    }
    while let Some(reached) = probes.join_next().await {
        if reached.unwrap_or(false) {
            return true;
        }
    }
    false
}

/// Returns once the computer is online again.
pub async fn back_online() {
    while !online().await {
        tokio::time::sleep(POLL).await;
    }
}

async fn hosts() -> Vec<String> {
    if let Ok(list) = std::env::var("CODYNC_NET_PROBE") {
        return list.split(',').map(str::trim).filter(|h| !h.is_empty()).map(str::to_owned).collect();
    }
    // Behind a proxy only the proxy itself may be reachable, so it counts too.
    // ponytail: a local proxy (127.0.0.1) answers with the internet down, so offline isn't found behind one and the
    // chain moves on as before; probe through it with a CONNECT if that matters.
    let proxies = tokio::task::spawn_blocking(codync_agent::proxy::addresses).await.unwrap_or_default();
    HOSTS.iter().map(|h| (*h).to_owned()).chain(proxies).collect()
}
