//! Only the codync-host that started us may be on `screen.sock`'s other end. Whoever answers there
//! could ask us for the screen and send input as the host, so the peer must be our parent process
//! and run as our user (`SO_PEERCRED`); anything else is hung up on unread and reported to the real
//! host once we reach it (`refused`). The host checks us the same way (`host/src/screen/peer.rs`).

use std::collections::HashMap;
use std::os::unix::fs::MetadataExt;
use std::time::{Duration, Instant};
use tokio::net::UnixStream;

/// How often a refusal for the same reason is logged: a host that keeps failing the check is
/// retried every 2 s for as long as it runs.
const LOG_EVERY: Duration = Duration::from_secs(600);

/// Why the peer isn't our host, as `screen_peer_refused` reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Refusal {
    /// The kernel didn't say who it is.
    Unidentified,
    /// Another user's process, or not the host that started us.
    NotOurs,
}

impl Refusal {
    pub fn name(self) -> &'static str {
        match self {
            Self::Unidentified => "unidentified",
            Self::NotOurs => "not_ours",
        }
    }
}

/// Whether `sock`'s peer is `host` (our parent's pid) running as this user.
pub fn check_host(sock: &UnixStream, host: u32) -> Result<(), Refusal> {
    let cred = sock.peer_cred().map_err(|_| Refusal::Unidentified)?;
    let me = std::fs::metadata("/proc/self")
        .map_err(|_| Refusal::Unidentified)?
        .uid();
    let pid = cred
        .pid()
        .and_then(|p| u32::try_from(p).ok())
        .ok_or(Refusal::Unidentified)?;
    if cred.uid() == me && pid == host {
        Ok(())
    } else {
        Err(Refusal::NotOurs)
    }
}

/// When each refusal reason was last logged: the first is logged, then at most once per [`LOG_EVERY`].
#[derive(Default)]
pub struct RefusalLog(HashMap<Refusal, Instant>);

impl RefusalLog {
    /// Whether a refusal for `reason` at `now` should be logged (and, if so, remembers it was).
    pub fn should_log(&mut self, reason: Refusal, now: Instant) -> bool {
        if self
            .0
            .get(&reason)
            .is_some_and(|at| now.duration_since(*at) < LOG_EVERY)
        {
            return false;
        }
        self.0.insert(reason, now);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An unrelated process of this user (the test itself, on a socket pair) isn't our host.
    #[tokio::test]
    async fn only_the_parent_host_passes() {
        let (ours, _theirs) = UnixStream::pair().unwrap();
        assert_eq!(check_host(&ours, std::process::id()), Ok(()));
        assert_eq!(
            check_host(&ours, std::os::unix::process::parent_id()),
            Err(Refusal::NotOurs)
        );
    }

    /// A host refused every 2 s is logged once per interval, each reason on its own.
    #[test]
    fn repeated_refusals_are_logged_once_per_interval() {
        let mut log = RefusalLog::default();
        let start = Instant::now();
        assert!(log.should_log(Refusal::NotOurs, start));
        assert!(!log.should_log(Refusal::NotOurs, start + Duration::from_secs(2)));
        assert!(log.should_log(Refusal::Unidentified, start + Duration::from_secs(2)));
        assert!(log.should_log(Refusal::NotOurs, start + LOG_EVERY));
    }
}
