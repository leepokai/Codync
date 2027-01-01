//! Whose program holds the other end of a connection on this computer. Several people may use one computer, each with a
//! host of their own, and a host may hear from a program another user runs: it asks the system before it answers
//! (`api::peer`).

#[cfg(target_os = "linux")]
#[path = "local_peer/linux.rs"]
mod system;
#[cfg(target_os = "macos")]
#[path = "local_peer/macos.rs"]
mod system;
#[cfg(windows)]
#[path = "local_peer/windows.rs"]
mod system;

use std::net::SocketAddr;
use std::time::{Duration, Instant};

/// Who holds the far end of a [`Link`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Holder {
    /// A program of this user.
    Ours,
    /// A program of root's, which may call or listen for any user here: an SSH server of its own, a container's port.
    #[cfg_attr(not(target_os = "linux"), expect(dead_code, reason = "elsewhere it can't be told from another user's"))]
    Root,
    /// Another user's program.
    Theirs,
    /// No program: none has taken the connection yet, or it is closed.
    Nobody,
    /// The system doesn't say: this program runs in a sandbox, or the kernel keeps it to itself.
    Untold,
}

/// A connection between two programs of this computer, as the one that asks sees it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Link {
    near: SocketAddr,
    far: SocketAddr,
}

impl Link {
    pub fn new(near: SocketAddr, far: SocketAddr) -> Self {
        Self { near: plain(near), far: plain(far) }
    }

    /// Who holds the far end now. It reads the system's tables, some milliseconds: never on an async thread.
    pub fn holder(self) -> Holder {
        system::holder(self, &accounts())
    }

    /// [`Link::holder`], asked again for up to `patience` while nobody holds it: a program takes a connection a moment
    /// after it was made.
    pub async fn settled(self, patience: Duration) -> Holder {
        let asked = Instant::now();
        let mut pause = Duration::from_millis(1);
        loop {
            let holder = tokio::task::spawn_blocking(move || self.holder()).await.unwrap_or(Holder::Nobody);
            if holder != Holder::Nobody || asked.elapsed() >= patience {
                return holder;
            }
            tokio::time::sleep(pause).await;
            pause = (pause * 2).min(Duration::from_millis(100));
        }
    }

    /// The far end's address, an IPv4 one always as such.
    pub fn far(self) -> SocketAddr {
        self.far
    }
}

/// `address` without what only says how the socket was made: IPv4 as IPv6 writes it, a flow, a scope.
fn plain(address: SocketAddr) -> SocketAddr {
    SocketAddr::new(address.ip().to_canonical(), address.port())
}

/// Whose programs are this user's, by id: their own, and for root those of the user the data folder belongs to (`sudo`
/// may keep it).
#[cfg(unix)]
fn accounts() -> Vec<u32> {
    use std::os::unix::fs::MetadataExt;
    // SAFETY: geteuid has no preconditions and can't fail.
    let me = unsafe { libc::geteuid() };
    let folder = if me == 0 { crate::service::data_dir().metadata().ok() } else { None };
    std::iter::once(me).chain(folder.map(|folder| folder.uid())).collect()
}

/// Whose programs are this user's: only their own. Any user may have the system itself listen for them (`http.sys`).
#[cfg(windows)]
fn accounts() -> Vec<system::Sid> {
    system::own_user().into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{TcpListener, TcpStream};

    /// A connection of this very process, taken by `accept` or left in the listener's queue.
    fn connection() -> (TcpListener, TcpStream, Link) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a free port");
        let stream = TcpStream::connect(listener.local_addr().expect("bound")).expect("connected");
        let link = Link::new(stream.local_addr().expect("connected"), stream.peer_addr().expect("connected"));
        (listener, stream, link)
    }

    #[test]
    fn a_connection_this_user_took_is_ours_from_both_ends() {
        let (listener, _stream, link) = connection();
        let (_taken, from) = listener.accept().expect("taken");
        assert_eq!(link.holder(), Holder::Ours);
        assert_eq!(Link::new(link.far, from).holder(), Holder::Ours, "as the program that took it sees the caller");
    }

    #[test]
    fn a_connection_another_user_took_is_theirs() {
        #[cfg(unix)]
        let other = accounts()[0] + 1;
        // The system itself, S-1-5-18.
        #[cfg(windows)]
        let other = vec![1, 1, 0, 0, 0, 0, 0, 5, 18, 0, 0, 0];
        let (listener, _stream, link) = connection();
        let _taken = listener.accept().expect("taken");
        assert_eq!(system::holder(link, &[other]), Holder::Theirs, "as that user's program sees it");
    }

    #[test]
    fn nobody_holds_what_was_closed() {
        let (listener, stream, link) = connection();
        let (taken, _) = listener.accept().expect("taken");
        drop((taken, stream));
        assert_ne!(link.holder(), Holder::Ours);
    }

    #[tokio::test]
    async fn a_connection_is_told_once_a_program_takes_it() {
        let (listener, _stream, link) = connection();
        let taking = tokio::task::spawn_blocking(move || listener.accept().expect("taken"));
        assert_eq!(link.settled(Duration::from_secs(20)).await, Holder::Ours);
        taking.await.expect("accepted");
    }
}
