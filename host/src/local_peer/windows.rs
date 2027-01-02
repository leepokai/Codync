//! A connection's far end on Windows: the system's tables of TCP connections name the process that made each socket, and
//! a process's token its user. A process's number goes to no other one while a socket it made is open.

use super::{Holder, Link, plain, told};
use std::io;
use std::net::{IpAddr, SocketAddr};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use windows_sys::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, ERROR_NOT_SUPPORTED, HANDLE, NO_ERROR, WIN32_ERROR};
use windows_sys::Win32::NetworkManagement::IpHelper::{GetExtendedTcpTable, TCP_TABLE_OWNER_PID_ALL};
use windows_sys::Win32::Networking::WinSock::{AF_INET, AF_INET6};
use windows_sys::Win32::Security::{
    GetLengthSid, GetTokenInformation, TOKEN_INFORMATION_CLASS, TOKEN_QUERY, TOKEN_USER, TokenIsAppContainer, TokenUser,
};
use windows_sys::Win32::System::RemoteDesktop::{WTS_CURRENT_SERVER_HANDLE, WTSEnumerateProcessesW, WTSFreeMemory};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
};

/// A user's security identifier.
pub(super) type Sid = Vec<u8>;

/// The session of the services, and of whoever signs in over SSH; those at the computer and over Remote Desktop have
/// others.
const SERVICES: u32 = 0;

/// The user this program runs as.
pub(super) fn own_user() -> io::Result<Sid> {
    user(&own_token()?)
}

pub(super) fn holder(link: Link, accounts: &[Sid]) -> Holder {
    let mut open = [u32::from(AF_INET), u32::from(AF_INET6)].into_iter().filter_map(connections).flatten().peekable();
    // Tables without a row say nothing.
    if open.peek().is_none() {
        return Holder::Untold;
    }
    let far = open.find(|connection| (connection.local, connection.remote) == (link.far, link.near));
    far.map_or(Holder::Nobody, |connection| of_process(connection.process, accounts))
}

struct Connection {
    local: SocketAddr,
    remote: SocketAddr,
    process: u32,
}

/// The connections over one version of IP; none when the system gives no table, as without IPv6.
fn connections(family: u32) -> Option<Vec<Connection>> {
    let failed =
        |code: WIN32_ERROR| told("for its table of connections", Err(io::Error::from_raw_os_error(code.cast_signed())));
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
            ERROR_NOT_SUPPORTED => return None,
            code => return failed(code),
        }
    }
    let (count, rows) = table.split_first().map_or((0, &[][..]), |(count, rows)| (*count as usize, rows));
    // `MIB_TCPROW_OWNER_PID` and `MIB_TCP6ROW_OWNER_PID` are words only.
    Some(if family == u32::from(AF_INET) {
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
    })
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
        // The system tells nobody of most other users' programs: that is an answer, no failure.
        Err(_) if confined() => Holder::Untold,
        // What an administrator runs over SSH is among the services, and keeps its user from what they run elsewhere.
        Err(_) if session(process) == Some(SERVICES) => Holder::System,
        Ok(_) | Err(_) => Holder::Theirs,
    }
}

fn user_of(process: u32) -> io::Result<Sid> {
    // SAFETY: OpenProcess takes any id, and hands over a handle of its own or none.
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, process) };
    user(&token_of(owned(handle)?.as_raw_handle())?)
}

/// This program's own token.
fn own_token() -> io::Result<OwnedHandle> {
    // SAFETY: GetCurrentProcess has no preconditions, and its handle is never closed.
    token_of(unsafe { GetCurrentProcess() })
}

/// The token of `process`, whose handle stays the caller's.
fn token_of(process: HANDLE) -> io::Result<OwnedHandle> {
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
    let read = own_token().and_then(|token| read(&token, TokenIsAppContainer, &mut value));
    told("whether this is an app container", read).is_some() && value[0] != 0
}

/// The sign-in session `process` runs in. Microsoft's page has only an administrator told of other sessions, but Windows
/// 11, Server 2022 and Server 2025 tell a standard account of them all too.
fn session(process: u32) -> Option<u32> {
    let (mut list, mut count) = (std::ptr::null_mut(), 0);
    // SAFETY: both are places for the answer.
    if unsafe { WTSEnumerateProcessesW(WTS_CURRENT_SERVER_HANDLE, 0, 1, &raw mut list, &raw mut count) } == 0 {
        return told("which session a program is in", Err(io::Error::last_os_error()));
    }
    // SAFETY: the system wrote `count` entries at `list`.
    let all = unsafe { std::slice::from_raw_parts(list, count as usize) };
    let session = all.iter().find(|one| one.ProcessId == process).map(|one| one.SessionId);
    // SAFETY: the system made the list for this call, and nothing uses it any more.
    unsafe { WTSFreeMemory(list.cast()) };
    session
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The number of the system's own process.
    const SYSTEM: u32 = 4;

    #[test]
    fn a_service_that_keeps_its_user_back_is_told_from_another_users_program() {
        let own = own_user().unwrap();
        assert!(user_of(SYSTEM).is_err());
        assert_eq!(of_process(SYSTEM, std::slice::from_ref(&own)), Holder::System);
        assert_eq!(of_process(std::process::id(), &[own]), Holder::Ours);
        assert_eq!(of_process(std::process::id(), &[]), Holder::Theirs);
    }
}
