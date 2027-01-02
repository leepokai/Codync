//! Whose program holds the other end of a connection on this computer. Several people may use one computer, and a port
//! belongs to whoever's program took it first: a command may find another user's host on its port, and a host a caller
//! another user runs. So each end asks the system first: a command before it calls (`local_api`), the host before it
//! answers (`api::peer`). It asks about the one connection, not about who listens: a port changes hands between two
//! looks, a connection a program has taken doesn't.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod windows;

#[cfg(target_os = "linux")]
use linux as system;
#[cfg(target_os = "macos")]
use macos as system;
#[cfg(windows)]
use windows as system;

#[cfg(windows)]
pub(crate) use windows::show_user;

use socket2::{SockAddr, Socket};
use std::io;
use std::mem::MaybeUninit;
use std::net::SocketAddr;
use std::time::{Duration, Instant};
use tokio::net::TcpStream;

/// How long to look for a caller's end of its connection: it has been there since it called, unless it hung up.
const LOOK: Duration = Duration::from_millis(250);

/// Whether one of this user's programs made the connection `end` took, as far as the system tells: one of the system's
/// may call for them (an SSH server's far end). Not once it is gone, since another program may have its address by then.
pub(crate) async fn made_by_ours(end: &Socket) -> bool {
    // A connection that is gone has no addresses any more.
    let address = |address: io::Result<SockAddr>| address.ok().and_then(|address| address.as_socket());
    let (Some(near), Some(far)) = (address(end.local_addr()), address(end.peer_addr())) else { return false };
    let holder = Link::new(near, far).settled(LOOK).await;
    matches!(holder, Holder::Ours | Holder::System | Holder::Untold) && is_open(end)
}

/// Whether the connection of `end`, which doesn't block, is still there.
fn is_open(end: &Socket) -> bool {
    // On Windows only reading tells; elsewhere what came before the end can still be read.
    let read = end.peek(&mut [MaybeUninit::uninit()]);
    end.peer_addr().is_ok() && !read.is_err_and(|error| error.kind() != io::ErrorKind::WouldBlock)
}

/// Ends when the program at the other end of `stream` closes it; what it sends before that is left to read.
pub(crate) async fn gone(stream: &TcpStream) {
    let mut byte = [0];
    if let Ok(1..) = stream.peek(&mut byte).await {
        std::future::pending::<()>().await;
    }
}

/// Who holds the far end of a [`Link`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Holder {
    /// A program of this user.
    Ours,
    /// A program of the system's, which may call or listen for any user here: root's on Linux (an SSH server of its own,
    /// a container's port), one among the services on Windows.
    #[cfg_attr(target_os = "macos", expect(dead_code, reason = "there it can't be told from another user's"))]
    System,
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
            let asking = tokio::task::spawn_blocking(move || self.holder()).await;
            let holder = told("who holds it", asking.map_err(io::Error::other)).unwrap_or(Holder::Nobody);
            if holder != Holder::Nobody || asked.elapsed() >= patience {
                return holder;
            }
            tokio::time::sleep(pause).await;
            pause = (pause * 2).min(Duration::from_millis(100));
        }
    }

    /// The port at the far end.
    pub fn port(self) -> u16 {
        self.far.port()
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
    let folder = (me == 0).then(|| crate::service::data_dir().metadata());
    std::iter::once(me)
        .chain(folder.and_then(|folder| told("whose the data folder is", folder)).map(|folder| folder.uid()))
        .collect()
}

/// Whose programs are this user's: only their own. Any user may have the system itself listen for them (`http.sys`).
#[cfg(windows)]
fn accounts() -> Vec<system::Sid> {
    told("which user this is", system::own_user()).into_iter().collect()
}

/// What the system answered when it was asked `what`. Without an answer this user's own program may be taken for another's,
/// so the log says why there is none.
fn told<T>(what: &str, answer: io::Result<T>) -> Option<T> {
    let log = |e: &io::Error| tracing::warn!(what, error = format!("{e:#}"), "couldn't ask whose program it is");
    answer.inspect_err(log).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use socket2::{Domain, Type};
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
    async fn a_caller_that_hung_up_is_not_the_next_one_at_its_address() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a free port");
        let here = listener.local_addr().expect("bound");
        let call = |from: SocketAddr| {
            let caller = Socket::new(Domain::IPV4, Type::STREAM, None).expect("a socket");
            caller.bind(&from.into()).expect("its address is free");
            caller.connect(&here.into()).expect("connected");
            let (end, from) = listener.accept().expect("taken");
            end.set_nonblocking(true).expect("set");
            (caller, Socket::from(end), from)
        };
        let (caller, end, from) = call(SocketAddr::from(([127, 0, 0, 1], 0)));
        assert!(made_by_ours(&end).await);
        // It ends at once, with something of it left to read.
        caller.send(b"call").expect("sent");
        caller.set_linger(Some(Duration::ZERO)).expect("set");
        drop(caller);
        let (_next, its_end, _) = call(from);
        assert_eq!(Link::new(here, from).holder(), Holder::Ours, "the next caller's end");
        assert!(!is_open(&end) && !made_by_ours(&end).await);
        assert!(made_by_ours(&its_end).await);
    }

    #[tokio::test]
    async fn a_connection_is_told_once_a_program_takes_it() {
        let (listener, _stream, link) = connection();
        let taking = tokio::task::spawn_blocking(move || listener.accept().expect("taken"));
        assert_eq!(link.settled(Duration::from_secs(20)).await, Holder::Ours);
        taking.await.expect("accepted");
    }
}
