//! A connection's far end on Windows: the system's tables of TCP connections name the process of each, and a process's
//! token its user.

use super::{Holder, Link, plain};
use std::io;
use std::net::{IpAddr, SocketAddr};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use windows_sys::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, HANDLE, NO_ERROR};
use windows_sys::Win32::NetworkManagement::IpHelper::{GetExtendedTcpTable, TCP_TABLE_OWNER_PID_ALL};
use windows_sys::Win32::Networking::WinSock::{AF_INET, AF_INET6};
use windows_sys::Win32::Security::{
    GetLengthSid, GetTokenInformation, TOKEN_INFORMATION_CLASS, TOKEN_QUERY, TOKEN_USER, TokenIsAppContainer, TokenUser,
};
use windows_sys::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
};

/// A user's security identifier.
pub(super) type Sid = Vec<u8>;

/// The user this program runs as.
pub(super) fn own_user() -> io::Result<Sid> {
    // SAFETY: GetCurrentProcess has no preconditions, and its handle is never closed.
    user(&own_token(unsafe { GetCurrentProcess() })?)
}

pub(super) fn holder(link: Link, accounts: &[Sid]) -> Holder {
    let mut shown = false;
    for connection in [u32::from(AF_INET), u32::from(AF_INET6)].into_iter().flat_map(connections) {
        if (connection.local, connection.remote) == (link.far, link.near) {
            return of_process(connection.process, accounts);
        }
        shown |= (connection.local, connection.remote) == (link.near, link.far);
    }
    // Tables that lack the near end too say nothing.
    if shown { Holder::Nobody } else { Holder::Untold }
}

struct Connection {
    local: SocketAddr,
    remote: SocketAddr,
    process: u32,
}

/// The connections over one version of IP; none when the system gives no table.
fn connections(family: u32) -> Vec<Connection> {
    let mut table: Vec<u32> = Vec::new();
    loop {
        let mut size = u32::try_from(table.len() * size_of::<u32>()).unwrap_or(u32::MAX);
        // SAFETY: `table` is a writable buffer of `size` bytes, aligned as the tables are; an empty one only asks for it.
        let answer = unsafe {
            GetExtendedTcpTable(table.as_mut_ptr().cast(), &raw mut size, 0, family, TCP_TABLE_OWNER_PID_ALL, 0)
        };
        match answer {
            NO_ERROR => break,
            // Connections are made meanwhile: with some room, the next try fits.
            ERROR_INSUFFICIENT_BUFFER => table.resize(size as usize / size_of::<u32>() + 256, 0),
            _ => return Vec::new(),
        }
    }
    let (count, rows) = table.split_first().map_or((0, &[][..]), |(count, rows)| (*count as usize, rows));
    // `MIB_TCPROW_OWNER_PID` and `MIB_TCP6ROW_OWNER_PID` are words only.
    if family == u32::from(AF_INET) {
        let row = |&[_state, local, local_port, remote, remote_port, process]: &[u32; 6]| Connection {
            local: address(local.to_ne_bytes(), local_port),
            remote: address(remote.to_ne_bytes(), remote_port),
            process,
        };
        rows.as_chunks().0.iter().take(count).map(row).collect()
    } else {
        let row = |&[a, b, c, d, _, local_port, e, f, g, h, _, remote_port, _state, process]: &[u32; 14]| Connection {
            local: address(words([a, b, c, d]), local_port),
            remote: address(words([e, f, g, h]), remote_port),
            process,
        };
        rows.as_chunks().0.iter().take(count).map(row).collect()
    }
}

fn words(words: [u32; 4]) -> [u8; 16] {
    let mut bytes = [0; 16];
    for (place, word) in bytes.as_chunks_mut().0.iter_mut().zip(words) {
        *place = word.to_ne_bytes();
    }
    bytes
}

/// A port stands in network order in the first two bytes of its word.
fn address(ip: impl Into<IpAddr>, port: u32) -> SocketAddr {
    let [high, low, ..] = port.to_ne_bytes();
    plain(SocketAddr::new(ip.into(), u16::from_be_bytes([high, low])))
}

fn of_process(process: u32, accounts: &[Sid]) -> Holder {
    // A connection no process has any more.
    if process == 0 {
        return Holder::Nobody;
    }
    match user_of(process) {
        Ok(user) if accounts.contains(&user) => Holder::Ours,
        Err(_) if confined() => Holder::Untold,
        // A program this user runs as administrator keeps its token from their other ones. It is in their sign-in
        // session, where no other user's program is; session 0 is everyone's services.
        Err(_) if session(process).is_some_and(|id| id != 0 && session(std::process::id()) == Some(id)) => Holder::Ours,
        Ok(_) | Err(_) => Holder::Theirs,
    }
}

fn user_of(process: u32) -> io::Result<Sid> {
    // SAFETY: OpenProcess takes any id, and hands over a handle of its own or none.
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, process) };
    user(&own_token(owned(handle)?.as_raw_handle())?)
}

/// The token of `process`, whose handle stays the caller's.
fn own_token(process: HANDLE) -> io::Result<OwnedHandle> {
    let mut token = std::ptr::null_mut();
    // SAFETY: `process` is an open handle, `token` a place for the new one.
    unsafe { OpenProcessToken(process, TOKEN_QUERY, &raw mut token) };
    owned(token)
}

/// `handle`, closed when dropped; the last error when it is none.
fn owned(handle: HANDLE) -> io::Result<OwnedHandle> {
    if handle.is_null() {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the system has just handed over this handle, to nobody else.
    Ok(unsafe { OwnedHandle::from_raw_handle(handle) })
}

/// Reads what `token` says about `what` into `value`.
fn read(token: &OwnedHandle, what: TOKEN_INFORMATION_CLASS, value: &mut [u64; 16]) -> io::Result<()> {
    let mut length = 0;
    // SAFETY: `token` is open for queries, and `value` a writable buffer of 128 bytes, aligned for a pointer.
    let done =
        unsafe { GetTokenInformation(token.as_raw_handle(), what, value.as_mut_ptr().cast(), 128, &raw mut length) };
    if done == 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
}

/// The user `token` stands for.
fn user(token: &OwnedHandle) -> io::Result<Sid> {
    // The longest SID has 68 bytes, after the 16 of the `TOKEN_USER` that points at it.
    let mut value = [0; 16];
    read(token, TokenUser, &mut value)?;
    // SAFETY: the system wrote a `TOKEN_USER` at the start of `value`, whose SID lies behind it in there.
    Ok(unsafe {
        let sid = (*value.as_ptr().cast::<TOKEN_USER>()).User.Sid;
        std::slice::from_raw_parts(sid.cast::<u8>(), GetLengthSid(sid) as usize).to_vec()
    })
}

/// Whether this program is in an app container, which hides the processes outside it.
fn confined() -> bool {
    let mut value = [0; 16];
    // SAFETY: GetCurrentProcess has no preconditions, and its handle is never closed.
    let token = own_token(unsafe { GetCurrentProcess() });
    token.and_then(|token| read(&token, TokenIsAppContainer, &mut value)).is_ok() && value[0] != 0
}

/// The sign-in session `process` runs in.
fn session(process: u32) -> Option<u32> {
    let mut session = 0;
    // SAFETY: `session` is a place for the answer.
    (unsafe { ProcessIdToSessionId(process, &raw mut session) } != 0).then_some(session)
}
