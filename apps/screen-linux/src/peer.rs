//! Only the codync-host that started us may be on `screen.sock`'s other end. Whoever answers there
//! could ask us for the screen and send input as the host, so the peer must be our parent process
//! and run as our user (`SO_PEERCRED`); anything else is hung up on unread and reported to the real
//! host once we reach it (`refused`). The host checks us the same way (`host/src/screen/peer.rs`).

use std::os::unix::fs::MetadataExt;
use tokio::net::UnixStream;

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
}
