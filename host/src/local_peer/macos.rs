//! A connection's far end on macOS, found as `lsof` finds it: among the sockets each program has open. Only root is shown
//! another user's, so an end none of this user's programs has open is another user's.

use super::{Holder, Link, plain, told};
use libc::{c_int, pid_t, proc_fdinfo};
use std::io;
use std::mem::MaybeUninit;
use std::net::{IpAddr, SocketAddr};

// `<sys/proc_info.h>`, as far as `libc` lacks it.
const PROC_UID_ONLY: u32 = 4;
const PROC_PIDFDSOCKETINFO: c_int = 3;
const SOCKINFO_TCP: c_int = 2;
const INI_IPV4: u8 = 1;
const TSI_S_LISTEN: c_int = 1;

pub(super) fn holder(link: Link, accounts: &[u32]) -> Holder {
    let programs = |&account: &u32| {
        let found = processes(account);
        // A sandbox that hides them gives no answer as a rule.
        if found.is_err() && confined() { None } else { told("which programs this user runs", found) }
    };
    among(accounts.iter().filter_map(programs).flatten(), link)
}

fn among(processes: impl Iterator<Item = pid_t>, link: Link) -> Holder {
    let mut listened = false;
    let mut open = Vec::with_capacity(1024);
    for process in processes {
        descriptors(process, &mut open);
        for socket in open.iter().filter_map(|open| tcp_socket(process, open)) {
            if (socket.local, socket.remote) == (link.far, link.near) {
                return Holder::Ours;
            }
            listened |= socket.listens_at(link.far);
        }
    }
    match (confined(), listened) {
        (true, _) => Holder::Untold,
        // Its own user's program listens there, and hasn't taken the connection yet.
        (false, true) => Holder::Nobody,
        (false, false) => Holder::Theirs,
    }
}

/// Whether this program is in a sandbox that hides the programs outside it: elsewhere the system tells anyone about
/// `launchd` (1). One program it tells nothing of is no sign, since any may become another user's at any time (`ps`).
fn confined() -> bool {
    let mut info = [0_u64; 8];
    // SAFETY: `info` is a writable buffer of 64 bytes, the size of a `proc_bsdshortinfo`.
    unsafe { libc::proc_pidinfo(1, libc::PROC_PIDT_SHORTBSDINFO, 0, info.as_mut_ptr().cast(), 64) <= 0 }
}

/// The programs `account` runs; an error inside a sandbox that hides them.
fn processes(account: u32) -> io::Result<Vec<pid_t>> {
    // SAFETY: without a buffer it only says how large one must be, with room to spare.
    let size = unsafe { libc::proc_listpids(PROC_UID_ONLY, account, std::ptr::null_mut(), 0) };
    if size <= 0 {
        return Err(io::Error::last_os_error());
    }
    let mut ids: Vec<pid_t> = vec![0; written::<pid_t>(size)];
    // SAFETY: `ids` is a writable buffer of `size` bytes.
    let size = unsafe { libc::proc_listpids(PROC_UID_ONLY, account, ids.as_mut_ptr().cast(), size) };
    // Nothing now is an account that runs no program.
    ids.truncate(written::<pid_t>(size));
    Ok(ids)
}

/// What `process` has open, into `open`: nothing once it has ended or become another user's, which happens all the time
/// and is no failure.
fn descriptors(process: pid_t, open: &mut Vec<proc_fdinfo>) {
    loop {
        open.clear();
        let room = c_int::try_from(open.capacity() * size_of::<proc_fdinfo>()).unwrap_or(c_int::MAX);
        // SAFETY: `open` owns a buffer of `room` bytes.
        let size = unsafe { libc::proc_pidinfo(process, libc::PROC_PIDLISTFDS, 0, open.as_mut_ptr().cast(), room) };
        // SAFETY: the system wrote this many entries.
        unsafe { open.set_len(written::<proc_fdinfo>(size)) };
        if open.len() < open.capacity() {
            return;
        }
        // Full: it may have more open.
        open.reserve(open.len() * 2);
    }
}

/// How many `T` the system's answer of `size` bytes is.
fn written<T>(size: c_int) -> usize {
    usize::try_from(size).unwrap_or(0) / size_of::<T>()
}

struct Socket {
    local: SocketAddr,
    remote: SocketAddr,
    listening: bool,
}

impl Socket {
    fn listens_at(&self, address: SocketAddr) -> bool {
        let (ip, port) = (self.local.ip(), self.local.port());
        self.listening && port == address.port() && (ip == address.ip() || ip.is_unspecified())
    }
}

/// What `open` of `process` is, when it is a TCP socket; none for one closed meanwhile.
fn tcp_socket(process: pid_t, open: &proc_fdinfo) -> Option<Socket> {
    const SIZE: c_int = 792;
    const _: () = assert!(size_of::<SocketInfo>() == SIZE as usize);
    if open.proc_fdtype != libc::PROX_FDTYPE_SOCKET as u32 {
        return None;
    }
    let mut info = MaybeUninit::<SocketInfo>::uninit();
    // SAFETY: `info` is a writable buffer of `SIZE` bytes.
    let size =
        unsafe { libc::proc_pidfdinfo(process, open.proc_fd, PROC_PIDFDSOCKETINFO, info.as_mut_ptr().cast(), SIZE) };
    if size != SIZE {
        return None;
    }
    // SAFETY: the system wrote all of it, and whatever it wrote is a `SocketInfo`: numbers only.
    let info = unsafe { info.assume_init() };
    (info.kind == SOCKINFO_TCP).then(|| Socket {
        local: info.address(info.local, info.local_port),
        remote: info.address(info.remote, info.remote_port),
        listening: info.state == TSI_S_LISTEN,
    })
}

/// `struct socket_fdinfo` for a TCP socket, as far as it is read here.
#[repr(C)]
struct SocketInfo {
    _file_and_socket: [u64; 32],
    kind: c_int,
    _reserved: u32,
    remote_port: [u8; 4],
    local_port: [u8; 4],
    _generation_and_flags: [u64; 2],
    version: u8,
    _lifetime: [u8; 7],
    remote: [u8; 16],
    local: [u8; 16],
    _by_version: [u32; 4],
    state: c_int,
    _timers_and_more: [u32; 111],
}

impl SocketInfo {
    /// An IPv4 address lies in the last four of `ip`'s bytes, a port in network order in the first two of its own.
    fn address(&self, ip: [u8; 16], port: [u8; 4]) -> SocketAddr {
        let [.., a, b, c, d] = ip;
        let ip = if self.version & INI_IPV4 == 0 { IpAddr::from(ip) } else { IpAddr::from([a, b, c, d]) };
        plain(SocketAddr::new(ip, u16::from_be_bytes([port[0], port[1]])))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_that_became_another_users_hides_nothing() {
        let link = Link::new("127.0.0.1:1".parse().expect("valid"), "127.0.0.1:2".parse().expect("valid"));
        // `launchd` is root's, as `ps` is from a moment after it was started.
        assert_eq!(among([1].into_iter(), link), Holder::Theirs);
    }

    #[test]
    fn an_account_without_programs_is_no_failure() {
        assert_eq!(processes(u32::MAX - 7).expect("an answer"), Vec::<pid_t>::new());
        // SAFETY: geteuid has no preconditions and can't fail.
        let own = processes(unsafe { libc::geteuid() }).expect("an answer");
        assert!(own.contains(&std::process::id().cast_signed()));
    }
}
