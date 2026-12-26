//! When an agent's saved sign-in on this computer last changed, so one done outside Codync is told from the one a
//! prompt was refused on (#1635). Never what is saved: the files' times and sizes, and the Keychain item's date.

use super::sign_in::agent_checks_off;
use std::path::PathBuf;
use std::time::SystemTime;

/// A login's saved sign-in as it was at one moment; equal while nobody signed in, out or renewed it since.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct LoginStamp {
    files: Vec<Option<(SystemTime, u64)>>,
    keychain: Option<String>,
}

impl LoginStamp {
    /// Agent `id`'s own login now. A login profile (any other id) has none: nobody signs one in outside Codync.
    pub(super) fn of(id: &str) -> Self {
        if agent_checks_off() {
            return Self::default();
        }
        Self { files: times(&crate::footprint::credentials_of(id)), keychain: keychain_date(id) }
    }

    #[cfg(test)]
    pub(super) fn of_files(files: &[PathBuf]) -> Self {
        Self { files: times(files), keychain: None }
    }
}

fn times(files: &[PathBuf]) -> Vec<Option<(SystemTime, u64)>> {
    let time = |file: &PathBuf| {
        let meta = std::fs::metadata(file).ok()?;
        Some((meta.modified().ok()?, meta.len()))
    };
    files.iter().map(time).collect()
}

/// Claude Code keeps its login in the Keychain on a Mac. Asking for an item's attributes alone never reads the secret,
/// so macOS asks the user nothing.
#[cfg(all(target_os = "macos", not(test)))]
fn keychain_date(id: &str) -> Option<String> {
    if id != "claude" {
        return None;
    }
    let out = std::process::Command::new("/usr/bin/security")
        .args(["find-generic-password", "-s", "Claude Code-credentials"])
        .stdin(std::process::Stdio::null())
        .output()
        .ok()?;
    modified(&String::from_utf8_lossy(&out.stdout))
}

#[cfg(not(all(target_os = "macos", not(test))))]
fn keychain_date(_: &str) -> Option<String> {
    None
}

/// The modification date in what `security find-generic-password` prints.
#[cfg(target_os = "macos")]
fn modified(attributes: &str) -> Option<String> {
    attributes.lines().map(str::trim).find(|line| line.starts_with("\"mdat\"")).map(str::to_owned)
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    #[test]
    fn a_keychain_item_is_dated_by_its_last_change() {
        let printed = "keychain: \"login.keychain-db\"\nattributes:\n    \"cdat\"<timedate>=0x32 \"20260101000000Z\"\n    \"mdat\"<timedate>=0x33 \"20261227000000Z\"\n";
        assert_eq!(super::modified(printed).as_deref(), Some("\"mdat\"<timedate>=0x33 \"20261227000000Z\""));
        assert_eq!(super::modified("security: the item could not be found"), None);
    }
}
