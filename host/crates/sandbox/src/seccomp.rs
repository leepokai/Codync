//! Linux: the seccomp filter every tree runs under, bubblewrap's and Landlock's, ported from Codex (`seccomp.rs` in
//! `codex-rs/linux-sandbox`, `vendor/codex/UPSTREAM.md`). With the network off it refuses every socket but a Unix one
//! and the calls that use them; with it on, VM sockets (`AF_VSOCK`), which reach services of the machine around this
//! one (under WSL2, Windows itself) that no folder rule holds. No agent needs them.

use std::collections::BTreeMap;
use std::process::Command;

use seccompiler::{SeccompAction, SeccompCmpArgLen, SeccompCmpOp, SeccompCondition, SeccompFilter, SeccompRule};

use crate::Error;
use crate::policy::{Network, Policy};

/// The filter for `policy`.
pub(crate) fn filter(policy: &Policy) -> Result<seccompiler::BpfProgram, Error> {
    let program = match policy.network {
        Network::Off => network_off(),
        // With only some ports the network namespace holds it.
        Network::On | Network::Ports(_) => vm_sockets_off(),
    };
    program.map_err(|e| Error::Unenforceable(format!("seccomp: {e}")))
}

/// `io_uring` can open a socket without the `socket` call, so it goes wherever a socket family is refused.
const IO_URING: [i64; 3] = [libc::SYS_io_uring_setup, libc::SYS_io_uring_enter, libc::SYS_io_uring_register];

/// Codex's `NetworkSeccompMode::Restricted`: no socket but a Unix one, none of the calls that use one, and no
/// `ptrace`, `process_vm_*`, `request_key` or `io_uring`.
fn network_off() -> Result<seccompiler::BpfProgram, seccompiler::Error> {
    let mut rules: BTreeMap<i64, Vec<SeccompRule>> = BTreeMap::new();
    for nr in [
        libc::SYS_ptrace,
        libc::SYS_process_vm_readv,
        libc::SYS_process_vm_writev,
        libc::SYS_request_key,
        libc::SYS_connect,
        libc::SYS_accept,
        libc::SYS_accept4,
        libc::SYS_bind,
        libc::SYS_listen,
        libc::SYS_getpeername,
        libc::SYS_getsockname,
        libc::SYS_shutdown,
        libc::SYS_sendto,
        libc::SYS_sendmmsg,
        libc::SYS_recvmmsg,
        libc::SYS_getsockopt,
        libc::SYS_setsockopt,
    ]
    .into_iter()
    .chain(IO_URING)
    {
        rules.insert(nr, vec![]);
    }
    refuse_sockets(&mut rules, &SeccompCmpOp::Ne, libc::AF_UNIX as u64)?;
    program(rules)
}

/// Codex's `NetworkSeccompMode::VmSocketRestricted`, for a tree with the network on: no VM socket, no `io_uring`.
fn vm_sockets_off() -> Result<seccompiler::BpfProgram, seccompiler::Error> {
    let mut rules: BTreeMap<i64, Vec<SeccompRule>> = IO_URING.into_iter().map(|nr| (nr, vec![])).collect();
    refuse_sockets(&mut rules, &SeccompCmpOp::Eq, libc::AF_VSOCK as u64)?;
    program(rules)
}

/// Refuses `socket` and `socketpair` where the family (their first argument) compares to `family` by `op`.
fn refuse_sockets(
    rules: &mut BTreeMap<i64, Vec<SeccompRule>>,
    op: &SeccompCmpOp,
    family: u64,
) -> Result<(), seccompiler::Error> {
    for nr in [libc::SYS_socket, libc::SYS_socketpair] {
        let condition = SeccompCondition::new(0, SeccompCmpArgLen::Dword, op.clone(), family)?;
        rules.insert(nr, vec![SeccompRule::new(vec![condition])?]);
    }
    Ok(())
}

/// `rules` refused with EPERM, everything else allowed. On x86-64 no x32 call either: their numbers carry `X32_BIT`
/// under the same arch, so the rules (exact x86-64 numbers) would miss them.
fn program(rules: BTreeMap<i64, Vec<SeccompRule>>) -> Result<seccompiler::BpfProgram, seccompiler::Error> {
    let arch = if cfg!(target_arch = "x86_64") {
        seccompiler::TargetArch::x86_64
    } else if cfg!(target_arch = "aarch64") {
        seccompiler::TargetArch::aarch64
    } else {
        return Err(seccompiler::Error::Backend(seccompiler::BackendError::InvalidTargetArch(
            std::env::consts::ARCH.into(),
        )));
    };
    let filter = SeccompFilter::new(rules, SeccompAction::Allow, SeccompAction::Errno(libc::EPERM as u32), arch)?;
    let program: seccompiler::BpfProgram = filter.try_into().map_err(seccompiler::Error::Backend)?;
    if cfg!(target_arch = "x86_64") {
        return Ok(no_x32().into_iter().chain(program).collect());
    }
    Ok(program)
}

/// The x32 ABI's syscall numbers are the x86-64 ones plus this bit.
const X32_BIT: u32 = 0x4000_0000;

/// Refuses every x32 call, then falls through to the program after it (which loads the arch again).
fn no_x32() -> [seccompiler::sock_filter; 3] {
    use seccompiler::sock_filter;
    // BPF_LD | BPF_W | BPF_ABS, BPF_JMP | BPF_JGE | BPF_K and BPF_RET | BPF_K (linux/filter.h).
    const LOAD_WORD: u16 = 0x20;
    const JUMP_IF_AT_LEAST: u16 = 0x35;
    const RETURN: u16 = 0x06;
    [
        // The syscall number is `seccomp_data`'s first field.
        sock_filter { code: LOAD_WORD, jt: 0, jf: 0, k: 0 },
        sock_filter { code: JUMP_IF_AT_LEAST, jt: 0, jf: 1, k: X32_BIT },
        sock_filter { code: RETURN, jt: 0, jf: 0, k: libc::SECCOMP_RET_ERRNO | libc::EPERM as u32 },
    ]
}

/// Installs `filter` in the child, after `fork` and before `exec` (`prctl` and `seccomp` only).
pub(crate) fn install_in_child(command: &mut Command, filter: &seccompiler::BpfProgram) {
    use std::os::unix::process::CommandExt;
    let filter = filter.clone();
    // SAFETY: the closure only makes the `prctl` and `seccomp` system calls on memory prepared before the fork.
    unsafe {
        command.pre_exec(move || {
            if libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            seccompiler::apply_filter(&filter).map_err(|e| std::io::Error::other(e.to_string()))
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_filters_build() {
        assert!(network_off().is_ok() && vm_sockets_off().is_ok());
    }

    #[cfg(target_arch = "x86_64")]
    #[test]
    fn both_filters_refuse_x32_calls_first() {
        for program in [network_off().unwrap(), vm_sockets_off().unwrap()] {
            assert_eq!(program[..3], no_x32(), "x32 numbers would slip past the x86-64 rules");
        }
    }
}
