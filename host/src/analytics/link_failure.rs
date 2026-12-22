//! Why a file couldn't be linked (a project's into a bot's folder, or the user's setup into an account's slot).

use serde::Serialize;

/// Windows' `ERROR_PRIVILEGE_NOT_HELD`.
const PRIVILEGE_NOT_HELD: i32 = 1314;

#[derive(Serialize, Clone, Copy, PartialEq, Eq, Hash)]
#[serde(rename_all = "lowercase")]
pub enum LinkFailure {
    /// The file system refused it (on Windows: links need Developer Mode).
    Permission,
    Other,
}

impl LinkFailure {
    pub fn of(error: &anyhow::Error) -> Self {
        let refused = error.chain().filter_map(|e| e.downcast_ref::<std::io::Error>()).any(|io| {
            io.kind() == std::io::ErrorKind::PermissionDenied
                || (cfg!(windows) && io.raw_os_error() == Some(PRIVILEGE_NOT_HELD))
        });
        if refused { Self::Permission } else { Self::Other }
    }

    /// Whether `error` is Windows' "a required privilege is not held by the client": a symlink without Developer Mode.
    pub fn privilege_not_held(error: &anyhow::Error) -> bool {
        error
            .chain()
            .filter_map(|e| e.downcast_ref::<std::io::Error>())
            .any(|io| io.raw_os_error() == Some(PRIVILEGE_NOT_HELD))
    }
}
