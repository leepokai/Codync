//! Why a file couldn't be linked (a project's into a bot's folder, or the user's setup into an account's slot).

use serde::Serialize;

#[derive(Serialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum LinkFailure {
    /// The file system refused it (on Windows: links need Developer Mode).
    Permission,
    Other,
}

impl LinkFailure {
    pub fn of(error: &anyhow::Error) -> Self {
        /// Windows' "a required privilege is not held by the client": a link without Developer Mode.
        const PRIVILEGE_NOT_HELD: i32 = 1314;
        let refused = error.chain().filter_map(|e| e.downcast_ref::<std::io::Error>()).any(|io| {
            io.kind() == std::io::ErrorKind::PermissionDenied
                || (cfg!(windows) && io.raw_os_error() == Some(PRIVILEGE_NOT_HELD))
        });
        if refused { Self::Permission } else { Self::Other }
    }
}
