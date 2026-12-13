//! Who may be on the other end of `screen.sock`. The helper there sees the screen, types (the
//! logins `type_login` types included) and on macOS acts with Codync Screen's Screen Recording and
//! Accessibility grants, so the host talks only to the helper Codync ships: on macOS a peer whose
//! code signature is Codync's team's Codync Screen (read from the kernel's audit token, so a
//! reused pid can't pass), on Linux the `codync-screen` this host started. The helpers check the
//! host the same way (`apps/screen-macos/PeerIdentity.swift`, `apps/screen-linux/src/peer.rs`).

use serde::{Deserialize, Serialize};

/// Why a peer was refused, as `screen_peer_refused` reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Refusal {
    /// The kernel couldn't say who the peer is (it may have quit already).
    Unidentified,
    /// macOS: not signed by Codync's team as the expected program.
    WrongSignature,
    /// Linux: another user's process, or not the helper this host started.
    NotOurs,
}

impl Refusal {
    /// The `reason` a helper sends in its `refused` notification, back as a refusal.
    pub(super) fn parse(reason: &str) -> Option<Self> {
        serde_json::from_value(serde_json::Value::String(reason.to_owned())).ok()
    }
}

/// The Apple team that signs every Codync build, development builds included (`DEVELOPMENT_TEAM`
/// in `apps/project.yml`, checked by a test below).
#[cfg(any(target_os = "macos", test))]
const TEAM_ID: &str = "7FUM8A8H72";

/// The code requirement Codync Screen meets: Apple's chain, Codync's team, this environment's
/// bundle identifier (`CODYNC_SCREEN_BUNDLE_ID` in `apps/project.yml`).
#[cfg(any(target_os = "macos", test))]
fn screen_requirement(environment: crate::environment::Environment) -> String {
    let identifier = match environment {
        crate::environment::Environment::Main => "com.pokai.Codync.screen",
        crate::environment::Environment::Dev => "com.pokai.Codync.dev.screen",
    };
    format!(r#"anchor apple generic and certificate leaf[subject.OU] = "{TEAM_ID}" and identifier "{identifier}""#)
}

/// Whether the connected `stream` is Codync Screen.
#[cfg(target_os = "macos")]
pub(super) fn check_helper(stream: &tokio::net::UnixStream, _spawned: Option<u32>) -> Result<(), Refusal> {
    use std::os::fd::AsRawFd;
    signed_as(stream.as_raw_fd(), &screen_requirement(crate::environment::Environment::current()))
}

/// Whether the connected `stream` is the `codync-screen` this host started (`spawned`), run by this user.
#[cfg(target_os = "linux")]
pub(super) fn check_helper(stream: &tokio::net::UnixStream, spawned: Option<u32>) -> Result<(), Refusal> {
    let cred = stream.peer_cred().map_err(|_| Refusal::Unidentified)?;
    let pid = cred.pid().and_then(|p| u32::try_from(p).ok()).ok_or(Refusal::Unidentified)?;
    // SAFETY: geteuid has no preconditions and can't fail.
    let me = unsafe { libc::geteuid() };
    if cred.uid() == me && spawned == Some(pid) { Ok(()) } else { Err(Refusal::NotOurs) }
}

/// Whether the process on the other end of `fd` meets the code `requirement`, identified by its
/// audit token (pid and pid version), not by a pid another process could take over.
#[cfg(target_os = "macos")]
fn signed_as(fd: std::os::fd::RawFd, requirement: &str) -> Result<(), Refusal> {
    use core_foundation::base::TCFType;
    use core_foundation::data::CFData;
    use security_framework::os::macos::code_signing::{Flags, GuestAttributes, SecCode, SecRequirement};

    let mut token = [0u8; 32];
    let mut len = libc::socklen_t::try_from(token.len()).expect("32 fits in socklen_t");
    // SAFETY: `token` is a writable buffer of `len` bytes, as LOCAL_PEERTOKEN's audit_token_t needs.
    let read = unsafe {
        libc::getsockopt(fd, libc::SOL_LOCAL, libc::LOCAL_PEERTOKEN, token.as_mut_ptr().cast(), &raw mut len)
    };
    if read != 0 || len as usize != token.len() {
        return Err(Refusal::Unidentified);
    }
    let token = CFData::from_buffer(&token);
    let mut attributes = GuestAttributes::new();
    attributes.set_audit_token(token.as_concrete_TypeRef());
    let code = SecCode::copy_guest_with_attribues(None, &attributes, Flags::NONE).map_err(|_| Refusal::Unidentified)?;
    let requirement: SecRequirement = requirement.parse().map_err(|_| Refusal::WrongSignature)?;
    code.check_validity(Flags::NONE, &requirement).map_err(|_| Refusal::WrongSignature)
}

/// e2e sandboxes put a stand-in helper on the socket (`apps/desktop/e2e/screen-helper-stand-in.mjs`):
/// development builds started with `CODYNC_SCREEN_HELPER_UNVERIFIED=1` take any helper. Production never does.
pub(super) fn unverified_allowed() -> bool {
    crate::environment::Environment::current() == crate::environment::Environment::Dev
        && std::env::var_os("CODYNC_SCREEN_HELPER_UNVERIFIED").is_some_and(|v| v == "1")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn team_id_matches_the_xcode_project() {
        let project = include_str!("../../../apps/project.yml");
        assert!(
            project.contains(&format!("DEVELOPMENT_TEAM: {TEAM_ID}")),
            "TEAM_ID must be apps/project.yml's DEVELOPMENT_TEAM"
        );
        for env in [crate::environment::Environment::Main, crate::environment::Environment::Dev] {
            let requirement = screen_requirement(env);
            let id = requirement.rsplit('"').nth(1).unwrap();
            assert!(
                project.contains(&format!("CODYNC_SCREEN_BUNDLE_ID: {id}")),
                "{id} must be a CODYNC_SCREEN_BUNDLE_ID"
            );
        }
    }

    /// The release job checks the signed Mac app against the requirements each side enforces.
    #[test]
    fn the_release_job_checks_both_requirements() {
        let release = include_str!("../../../.github/workflows/release-desktop.yml");
        let main = screen_requirement(crate::environment::Environment::Main);
        let screen = main.rsplit('"').nth(1).unwrap();
        for needed in [
            format!(r#"subject.OU] = "{TEAM_ID}""#),
            format!(r#"identifier \"{screen}\""#),
            r#"identifier \"codync-host\""#.to_owned(),
        ] {
            assert!(release.contains(&needed), "release-desktop.yml must verify {needed}");
        }
    }

    #[test]
    fn refusals_read_back_from_a_helper() {
        for r in [Refusal::Unidentified, Refusal::WrongSignature, Refusal::NotOurs] {
            let name = serde_json::to_value(r).unwrap();
            assert_eq!(Refusal::parse(name.as_str().unwrap()), Some(r));
        }
        assert_eq!(Refusal::parse("bogus"), None);
    }

    /// An unrelated process of the same user (here the test itself, on a socket pair) is refused.
    #[tokio::test]
    #[cfg(unix)]
    async fn an_unrelated_same_user_process_is_refused() {
        let (ours, _theirs) = tokio::net::UnixStream::pair().unwrap();
        assert!(check_helper(&ours, Some(1)).is_err());
        assert!(check_helper(&ours, None).is_err());
    }

    /// Linux: the helper this host started passes; the same user's other processes don't.
    #[tokio::test]
    #[cfg(target_os = "linux")]
    async fn linux_takes_only_the_helper_it_started() {
        let (ours, _theirs) = tokio::net::UnixStream::pair().unwrap();
        assert_eq!(check_helper(&ours, Some(std::process::id())), Ok(()));
        assert_eq!(check_helper(&ours, Some(std::process::id() + 1)), Err(Refusal::NotOurs));
    }

    /// macOS: the check reads the real peer's signature. `nc`, an Apple platform binary in another
    /// process, meets `anchor apple` and fails Codync Screen's requirement.
    #[tokio::test]
    #[cfg(target_os = "macos")]
    async fn macos_checks_the_peers_code_signature() {
        use std::os::fd::AsRawFd;
        // `/tmp`: the per-user temporary folder's path is too long for a socket.
        let path = std::path::PathBuf::from(format!("/tmp/codync-peer-{}.sock", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let listener = tokio::net::UnixListener::bind(&path).unwrap();
        let mut nc = std::process::Command::new("/usr/bin/nc")
            .arg("-U")
            .arg(&path)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let (stream, _) = listener.accept().await.unwrap();
        assert_eq!(signed_as(stream.as_raw_fd(), "anchor apple"), Ok(()));
        assert_eq!(check_helper(&stream, None), Err(Refusal::WrongSignature));
        let _ = nc.kill();
        let _ = nc.wait();
        let _ = std::fs::remove_file(&path);
    }
}
