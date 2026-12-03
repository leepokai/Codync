//! Whether a local connector's command can run on this computer: a registry package needs its runtime (`docker`,
//! `npx`, `uvx`, `dnx`), a custom connector its own program. Install options say what's missing, sessions leave such
//! a connector out, and both use the search `codync-host mcp local` starts it with.

use serde::Serialize;

/// The command named `command` isn't on this computer: neither found on the search path, nor (an absolute path) a
/// file there. A relative path is judged where it runs, the bot's folder, so it's left to `codync-host mcp local`.
pub fn missing(command: &str) -> bool {
    if command.contains('/') || (cfg!(windows) && command.contains('\\')) {
        let path = std::path::Path::new(command);
        return path.is_absolute() && !path.is_file();
    }
    !codync_agent::shell::program(command).is_absolute()
}

/// The runtime a connector's command is: the registry runtimes, anything else `custom` (in analytics: a custom
/// command could name a private path). Its lowercase name is the command for the registry ones.
#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Runtime {
    Docker,
    Npx,
    Uvx,
    Dnx,
    Custom,
}

impl Runtime {
    const REGISTRY: [Self; 4] = [Self::Docker, Self::Npx, Self::Uvx, Self::Dnx];

    /// The registry runtime that runs a package of `registry_type` (the MCP Registry's `registryType`).
    pub fn for_package(registry_type: &str) -> Option<Self> {
        match registry_type {
            "npm" => Some(Self::Npx),
            "pypi" => Some(Self::Uvx),
            "oci" => Some(Self::Docker),
            "nuget" => Some(Self::Dnx),
            _ => None,
        }
    }

    /// The command that starts it (`custom` has none of its own).
    pub const fn command(self) -> &'static str {
        match self {
            Self::Docker => "docker",
            Self::Npx => "npx",
            Self::Uvx => "uvx",
            Self::Dnx => "dnx",
            Self::Custom => "",
        }
    }

    pub fn of(command: &str) -> Self {
        Self::REGISTRY.into_iter().find(|r| r.command() == command).unwrap_or(Self::Custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_is_missing_unless_the_search_path_or_its_path_has_it() {
        let dir = std::env::temp_dir().join(format!("codync-runtime-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let name = if cfg!(windows) { "runner.exe" } else { "runner" };
        let file = dir.join(name);
        std::fs::write(&file, "#!/bin/sh\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        {
            let _path = codync_agent::backends::TestSearchPath::set(dir.clone());
            assert!(!missing("runner"));
            assert!(missing("docker"), "not in the only search dir");
        }
        assert!(!missing(file.to_str().unwrap()), "a path to a file is there");
        assert!(missing(dir.join("gone").to_str().unwrap()));
        assert!(!missing("./server.sh"), "a relative path runs in the bot's folder, not here");
        assert!(!missing(".venv/bin/python"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn analytics_names_only_the_registry_runtimes() {
        assert_eq!(Runtime::of("docker"), Runtime::Docker);
        assert_eq!(Runtime::of(Runtime::for_package("pypi").unwrap().command()), Runtime::Uvx);
        assert_eq!(Runtime::of("/Users/me/bin/server"), Runtime::Custom);
    }
}
