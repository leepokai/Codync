//! Linux under bubblewrap: the few localhost ports a tree with [`crate::Network::Ports`] reaches. The tree has a
//! network namespace of its own, with nothing in it but its own loopback, so it gets a listener for each port there,
//! whose connections this helper, outside, passes on to the same port of the computer.
//!
//! The listeners have to be made inside: `bwrap` first runs the app's own program again with [`ARG`] ([`enter`]),
//! which opens them, hands them out over a socket it inherited (`SCM_RIGHTS`) and becomes the tree's program. A socket
//! stays in the namespace it was made in whoever holds it, so nothing of the relay runs inside.

use std::ffi::OsString;
use std::io;
use std::net::{Ipv4Addr, Shutdown, TcpListener, TcpStream};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;

use crate::Error;

/// The first argument an app's program is run with inside the sandbox; it hands the ones after it to [`enter`].
pub const ARG: &str = "codync-sandbox-relay";

/// Ports one tree may reach at most: they go out in one message.
pub(crate) const MAX_PORTS: usize = 64;

/// The outer end of a tree's relay, before the tree starts.
pub(crate) struct Relay {
    ours: UnixStream,
    theirs: UnixStream,
    ports: Vec<u16>,
}

impl Relay {
    pub(crate) fn new(ports: &[u16]) -> Result<Self, Error> {
        if ports.len() > MAX_PORTS {
            return Err(Error::Unenforceable(format!("a tree reaches {MAX_PORTS} localhost ports at most")));
        }
        let (ours, theirs) = UnixStream::pair().map_err(|e| Error::Io("the port relay".into(), e))?;
        Ok(Self { ours, theirs, ports: ports.to_vec() })
    }

    /// The command line `argv` is run through inside: the app's program `exe`, opening the listeners first.
    pub(crate) fn argv(&self, exe: &std::path::Path, argv: &[OsString]) -> Vec<OsString> {
        let ports = self.ports.iter().map(u16::to_string).collect::<Vec<_>>().join(",");
        let first = [exe.into(), ARG.into(), self.theirs.as_raw_fd().to_string().into(), ports.into(), "--".into()];
        first.into_iter().chain(argv.iter().cloned()).collect()
    }

    /// Lets the spawned `command` keep the inner end.
    pub(crate) fn configure(&self, command: &mut Command) {
        let fd = self.theirs.as_raw_fd();
        // SAFETY: the closure makes one `fcntl` call on an fd open since before the fork.
        unsafe {
            command.pre_exec(move || {
                if libc::fcntl(fd, libc::F_SETFD, 0) < 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
            });
        }
    }

    /// Passes the tree's connections on, once it has opened its listeners, until this process ends.
    pub(crate) fn run(self) {
        let Self { ours, theirs, ports } = self;
        // Only the tree holds the other end now: if it dies first, the wait below ends.
        drop(theirs);
        std::thread::spawn(move || match receive(&ours, ports.len()) {
            Ok(listeners) => {
                for (listener, port) in listeners.into_iter().zip(ports) {
                    std::thread::spawn(move || serve(&listener, port));
                }
            }
            Err(e) => tracing::warn!(error = format!("{e:#}"), "the sandbox opened no ports"),
        });
    }
}

fn serve(listener: &TcpListener, port: u16) {
    while let Ok((inside, _)) = listener.accept() {
        std::thread::spawn(move || {
            // Nothing listens there: the connection closes, as a refused one would.
            let Ok(outside) = TcpStream::connect((Ipv4Addr::LOCALHOST, port)) else { return };
            let (Ok(inside_read), Ok(outside_read)) = (inside.try_clone(), outside.try_clone()) else { return };
            std::thread::spawn(move || pass(inside_read, outside));
            pass(outside_read, inside);
        });
    }
}

/// Copies `from` to `to` until it ends, then says so to `to`.
fn pass(mut from: TcpStream, mut to: TcpStream) {
    // An error is a side that went away, which the other is told of as the end it is.
    let _ = io::copy(&mut from, &mut to);
    let _ = to.shutdown(Shutdown::Write);
    let _ = from.shutdown(Shutdown::Read);
}

/// Inside the sandbox: `<fd> <ports> -- <program> <args…>`, what follows [`ARG`]. Opens a listener on each port of
/// the tree's own loopback, hands them out and becomes the program. Returns only on failure.
pub fn enter(args: &[OsString]) -> Error {
    let [fd, ports, dashes, argv @ ..] = args else { return Error::EmptyCommand };
    let (Some(fd), Some(ports)) = (number(fd), ports.to_str()) else { return Error::EmptyCommand };
    let [program, rest @ ..] = argv else { return Error::EmptyCommand };
    if dashes != "--" {
        return Error::EmptyCommand;
    }
    // SAFETY: `Relay::argv` names the fd this process inherited for exactly this, which nothing else here owns.
    let out = unsafe { UnixStream::from_raw_fd(fd) };
    let opened = ports
        .split(',')
        .filter_map(|port| port.parse().ok())
        .map(|port: u16| TcpListener::bind((Ipv4Addr::LOCALHOST, port)))
        .collect::<io::Result<Vec<_>>>()
        .and_then(|listeners| send(&out, &listeners));
    if let Err(e) = opened {
        return Error::Io(PathBuf::from("the sandbox's ports"), e);
    }
    drop(out);
    Error::Io(PathBuf::from(program), Command::new(program).args(rest).exec())
}

fn number(text: &OsString) -> Option<RawFd> {
    text.to_str()?.parse().ok()
}

/// Room for the fds of [`MAX_PORTS`] in a control message, aligned for its header.
#[repr(C, align(8))]
struct Control([u8; 512]);

/// One message of one byte that carries `fds`.
fn message(byte: &mut libc::iovec, control: &mut Control, length: usize) -> libc::msghdr {
    // SAFETY: an all-zero `msghdr` is a valid empty one.
    let mut header: libc::msghdr = unsafe { std::mem::zeroed() };
    header.msg_iov = byte;
    header.msg_iovlen = 1;
    header.msg_control = control.0.as_mut_ptr().cast();
    header.msg_controllen = length as _;
    header
}

fn fds_size(count: usize) -> u32 {
    u32::try_from(count * size_of::<RawFd>()).expect("MAX_PORTS fds fit")
}

fn send(to: &UnixStream, listeners: &[TcpListener]) -> io::Result<()> {
    let fds: Vec<RawFd> = listeners.iter().map(AsRawFd::as_raw_fd).collect();
    let (mut data, mut control) = ([0u8; 1], Control([0; 512]));
    let mut byte = libc::iovec { iov_base: data.as_mut_ptr().cast(), iov_len: 1 };
    // SAFETY: `CMSG_*` only compute sizes and addresses inside `control`, which has room for `MAX_PORTS` fds.
    let sent = unsafe {
        let header = message(&mut byte, &mut control, libc::CMSG_SPACE(fds_size(fds.len())) as usize);
        let first = libc::CMSG_FIRSTHDR(&raw const header);
        (*first).cmsg_level = libc::SOL_SOCKET;
        (*first).cmsg_type = libc::SCM_RIGHTS;
        (*first).cmsg_len = libc::CMSG_LEN(fds_size(fds.len())) as _;
        std::ptr::copy_nonoverlapping(fds.as_ptr(), libc::CMSG_DATA(first).cast(), fds.len());
        libc::sendmsg(to.as_raw_fd(), &raw const header, libc::MSG_NOSIGNAL)
    };
    if sent == 1 { Ok(()) } else { Err(io::Error::last_os_error()) }
}

fn receive(from: &UnixStream, count: usize) -> io::Result<Vec<TcpListener>> {
    let (mut data, mut control) = ([0u8; 1], Control([0; 512]));
    let mut byte = libc::iovec { iov_base: data.as_mut_ptr().cast(), iov_len: 1 };
    let mut listeners = Vec::with_capacity(count);
    // SAFETY: `control` outlives the header that points into it; the kernel fills it with fds that are this
    // process's own from then on, each taken once.
    unsafe {
        let mut header = message(&mut byte, &mut control, 512);
        let got = loop {
            let got = libc::recvmsg(from.as_raw_fd(), &raw mut header, libc::MSG_CMSG_CLOEXEC);
            if got >= 0 || io::Error::last_os_error().kind() != io::ErrorKind::Interrupted {
                break got;
            }
        };
        if got < 0 {
            return Err(io::Error::last_os_error());
        }
        let first = libc::CMSG_FIRSTHDR(&raw const header);
        if !first.is_null() && (*first).cmsg_level == libc::SOL_SOCKET && (*first).cmsg_type == libc::SCM_RIGHTS {
            let bytes = (*first).cmsg_len as usize - libc::CMSG_LEN(0) as usize;
            let fds = libc::CMSG_DATA(first).cast::<RawFd>();
            for i in 0..bytes / size_of::<RawFd>() {
                listeners.push(TcpListener::from(OwnedFd::from_raw_fd(fds.add(i).read_unaligned())));
            }
        }
    }
    if listeners.len() == count { Ok(listeners) } else { Err(io::ErrorKind::UnexpectedEof.into()) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    #[test]
    fn listeners_handed_over_still_take_connections() {
        let (a, b) = UnixStream::pair().unwrap();
        let listeners: Vec<_> = (0..3).map(|_| TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap()).collect();
        let ports: Vec<_> = listeners.iter().map(|l| l.local_addr().unwrap().port()).collect();
        send(&a, &listeners).unwrap();
        drop(listeners);
        let got = receive(&b, 3).unwrap();
        assert_eq!(got.iter().map(|l| l.local_addr().unwrap().port()).collect::<Vec<_>>(), ports);
        assert!(TcpStream::connect((Ipv4Addr::LOCALHOST, ports[1])).is_ok());
    }

    #[test]
    fn a_tree_that_dies_first_ends_the_wait() {
        let (a, b) = UnixStream::pair().unwrap();
        drop(a);
        assert!(receive(&b, 1).is_err());
    }

    #[test]
    fn a_connection_is_passed_on_both_ways_to_its_end() {
        let outside = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = outside.local_addr().unwrap().port();
        let inside = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let reached = inside.local_addr().unwrap();
        std::thread::spawn(move || serve(&inside, port));
        std::thread::spawn(move || {
            let (mut peer, _) = outside.accept().unwrap();
            let mut said = String::new();
            peer.read_to_string(&mut said).unwrap();
            peer.write_all(format!("heard {said}").as_bytes()).unwrap();
        });
        let mut tree = TcpStream::connect(reached).unwrap();
        tree.write_all(b"hello").unwrap();
        tree.shutdown(Shutdown::Write).unwrap();
        let mut answer = String::new();
        tree.read_to_string(&mut answer).unwrap();
        assert_eq!(answer, "heard hello");
    }
}
