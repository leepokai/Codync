//! Why an MCP server's command that never answered failed: how it ended and the end of what it wrote to stderr
//! (`codync-host mcp local` for a connector, `codync-host mcp project` for a project's server).

use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt as _, AsyncWriteExt as _};
use tokio::task::JoinHandle;

/// How much of the end of stderr is kept: a chat notice shows the first 600 bytes of a reason, which starts with how
/// the command ended, so the stderr's last line still fits.
pub const KEPT: usize = 500;

/// How long a command that ended may take to close its stderr (a child of its own could keep it open).
const CLOSE_WAIT: Duration = Duration::from_secs(2);

/// Reads `from` until it closes, passing it on to this process's stderr when `pass_on`; gives its last [`KEPT`] bytes.
pub async fn tail(mut from: impl AsyncRead + Unpin, pass_on: bool) -> String {
    let mut kept = Vec::new();
    let mut to = tokio::io::stderr();
    let mut buf = vec![0; 8 * 1024];
    // A read error ends it like a close: what came before is still the reason.
    while let Ok(n @ 1..) = from.read(&mut buf).await {
        if pass_on {
            // Passing it on is only for the agent's log: one that can't be written doesn't change the reason.
            let _ = to.write_all(&buf[..n]).await;
        }
        kept.extend_from_slice(&buf[..n]);
        kept.drain(..kept.len().saturating_sub(KEPT));
    }
    String::from_utf8_lossy(&kept).trim().to_owned()
}

/// What `reader` (a [`tail`]) kept, once the command ended; empty when its stderr doesn't close in time.
pub async fn finish(reader: JoinHandle<String>) -> String {
    tokio::time::timeout(CLOSE_WAIT, reader).await.ok().and_then(Result::ok).unwrap_or_default()
}

/// `how` the command ended, followed by its stderr's `tail` when it wrote any.
pub fn reason(how: String, tail: &str) -> String {
    if tail.is_empty() { how } else { format!("{how}: {tail}") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn the_end_of_a_long_stderr_is_kept() {
        let long = format!("{}\nCannot connect to the Docker daemon\n", "pulling layers\n".repeat(200));
        let tail = tail(long.as_bytes(), false).await;
        assert!(tail.len() <= KEPT, "{}", tail.len());
        assert!(tail.ends_with("Cannot connect to the Docker daemon"), "{tail}");
    }

    #[test]
    fn a_reason_names_stderr_only_when_there_is_some() {
        assert_eq!(reason("it exited with code 1".into(), ""), "it exited with code 1");
        assert_eq!(reason("it exited with code 1".into(), "boom"), "it exited with code 1: boom");
    }
}
