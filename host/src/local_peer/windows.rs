//! A connection's far end on Windows: the system's tables of TCP connections name the process that made each socket, and
//! a process's token its user. A process's number goes to no other one while a socket it made is open.

use super::{Holder, Link, plain, told};
use std::ffi::c_void;
use std::io;
use std::net::{IpAddr, SocketAddr};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use windows_sys::Win32::Foundation::{
    ERROR_INSUFFICIENT_BUFFER, ERROR_NOT_SUPPORTED, HANDLE, LocalFree, NO_ERROR, WIN32_ERROR,
};
use windows_sys::Win32::NetworkManagement::IpHelper::{GetExtendedTcpTable, TCP_TABLE_OWNER_PID_ALL};
use windows_sys::Win32::Networking::WinSock::{AF_INET, AF_INET6};
use windows_sys::Win32::Security::Authorization::{
    BuildTrusteeWithSidW, EXPLICIT_ACCESS_W, GRANT_ACCESS, GetSecurityInfo, SE_KERNEL_OBJECT, SetEntriesInAclW,
    SetSecurityInfo,
};
use windows_sys::Win32::Security::{
    DACL_SECURITY_INFORMATION, GetLengthSid, GetTokenInformation, TOKEN_ACCESS_MASK, TOKEN_INFORMATION_CLASS,
    TOKEN_QUERY, TOKEN_USER, TokenIsAppContainer, TokenUser,
};
use windows_sys::Win32::Storage::FileSystem::{READ_CONTROL, WRITE_DAC};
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
    user(&own_token(TOKEN_QUERY)?)
}

/// Lets all of its user's programs see whose this one is: what an administrator runs over SSH keeps that from those they
/// run at the computer.
pub(crate) fn show_user() -> io::Result<()> {
    let token = own_token(TOKEN_QUERY | READ_CONTROL | WRITE_DAC)?;
    let user = user(&token)?;
    // SAFETY: GetCurrentProcess has no preconditions, and its handle is never closed.
    allow(&user, PROCESS_QUERY_LIMITED_INFORMATION, unsafe { GetCurrentProcess() })?;
    allow(&user, TOKEN_QUERY, token.as_raw_handle())
}

/// Lets `user` do `what` with `object`, beside whoever may do something with it already.
fn allow(user: &Sid, what: u32, object: HANDLE) -> io::Result<()> {
    let (mut rights, mut description) = (std::ptr::null_mut(), std::ptr::null_mut());
    // SAFETY: `object` is open for reading its rights, and the two pointers are places for the answer.
    done(unsafe {
        let none = std::ptr::null_mut();
        let (rights, description) = (&raw mut rights, &raw mut description);
        GetSecurityInfo(
            object,
            SE_KERNEL_OBJECT,
            DACL_SECURITY_INFORMATION,
            none,
            none.cast(),
            rights,
            none.cast(),
            description,
        )
    })?;
    let _description = Allocated(description);
    if rights.is_null() {
        // Without a list everyone may do everything with it.
        return Ok(());
    }
    let mut more = EXPLICIT_ACCESS_W { grfAccessPermissions: what, grfAccessMode: GRANT_ACCESS, ..Default::default() };
    // SAFETY: `user` holds a whole SID for as long as `more` is used.
    unsafe { BuildTrusteeWithSidW(&raw mut more.Trustee, user.as_ptr().cast_mut().cast()) };
    let mut all = std::ptr::null_mut();
    // SAFETY: `more` is one entry, `rights` lies in the description, and `all` is a place for the answer.
    done(unsafe { SetEntriesInAclW(1, &raw const more, rights, &raw mut all) })?;
    let _all = Allocated(all.cast());
    let none = std::ptr::null_mut();
    // SAFETY: `object` is open for changing its rights, and `all` is a whole list of them.
    done(unsafe {
        SetSecurityInfo(object, SE_KERNEL_OBJECT, DACL_SECURITY_INFORMATION, none, none, all, std::ptr::null())
    })
}

fn done(answer: WIN32_ERROR) -> io::Result<()> {
    if answer == NO_ERROR { Ok(()) } else { Err(io::Error::from_raw_os_error(answer.cast_signed())) }
}

/// Memory the system handed over, freed when dropped.
struct Allocated(*mut c_void);

impl Drop for Allocated {
    fn drop(&mut self) {
        // SAFETY: nothing else frees it, and nothing uses it any more.
        unsafe { LocalFree(self.0) };
    }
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
    user(&token_of(owned(handle)?.as_raw_handle(), TOKEN_QUERY)?)
}

/// This program's own token, open for `access`.
fn own_token(access: TOKEN_ACCESS_MASK) -> io::Result<OwnedHandle> {
    // SAFETY: GetCurrentProcess has no preconditions, and its handle is never closed.
    token_of(unsafe { GetCurrentProcess() }, access)
}

/// The token of `process`, whose handle stays the caller's.
fn token_of(process: HANDLE, access: TOKEN_ACCESS_MASK) -> io::Result<OwnedHandle> {
    let mut token = std::ptr::null_mut();
    // SAFETY: `process` is an open handle, `token` a place for the new one.
    unsafe { OpenProcessToken(process, access, &raw mut token) };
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
    let read = own_token(TOKEN_QUERY).and_then(|token| read(&token, TokenIsAppContainer, &mut value));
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
    use windows_sys::Win32::Security::{ACL, AdjustTokenPrivileges, TOKEN_ADJUST_PRIVILEGES};
    use windows_sys::Win32::System::Threading::PROCESS_TERMINATE;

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

    #[test]
    fn a_program_that_kept_its_user_back_can_show_it() {
        let own = own_user().unwrap();
        // An administrator's shell hands down the right to open every program.
        let token = own_token(TOKEN_ADJUST_PRIVILEGES).unwrap();
        // SAFETY: the token is open for it, and each pointer may be none.
        unsafe {
            AdjustTokenPrivileges(
                token.as_raw_handle(),
                1,
                std::ptr::null(),
                0,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        let mut ping = std::process::Command::new("ping");
        let mut program = ping.args(["-n", "60", "127.0.0.1"]).stdout(std::process::Stdio::null()).spawn().unwrap();
        let handle = program.as_raw_handle();
        let keep_to = |list: *const ACL| {
            let none = std::ptr::null_mut();
            // SAFETY: the handle is open for everything, and `list` is a whole one or none.
            done(unsafe {
                SetSecurityInfo(handle, SE_KERNEL_OBJECT, DACL_SECURITY_INFORMATION, none, none, list, none.cast())
            })
            .unwrap();
        };
        // An empty list: nobody may do anything with it, like an administrator's over SSH from elsewhere.
        let nobody = ACL { AclRevision: 2, AclSize: 8, ..Default::default() };
        keep_to(&raw const nobody);
        assert!(user_of(program.id()).is_err());
        allow(&own, PROCESS_QUERY_LIMITED_INFORMATION, handle).unwrap();
        assert_eq!(user_of(program.id()).unwrap(), own);
        // No list: everyone may do everything, and goes on to.
        keep_to(std::ptr::null());
        allow(&own, PROCESS_QUERY_LIMITED_INFORMATION, handle).unwrap();
        // SAFETY: OpenProcess takes any id, and hands over a handle of its own or none.
        owned(unsafe { OpenProcess(PROCESS_TERMINATE, 0, program.id()) }).unwrap();
        program.kill().unwrap();
        show_user().unwrap();
    }
}
