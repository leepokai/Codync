//! Which environment variables a sandboxed tree doesn't inherit.

use std::ffi::{OsStr, OsString};
use std::process::Command;

/// Drops variables by name pattern, except the ones kept by exact name.
///
/// A pattern is matched against the upper-cased name: `PREFIX_*`, `*_SUFFIX`, `*PART*` or an exact name.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct EnvFilter {
    pub drop: Vec<String>,
    pub keep: Vec<String>,
}

/// Names that look like credentials. The app keeps the ones its process needs (an agent's own API key).
const SECRET_PATTERNS: &[&str] = &[
    "*TOKEN*",
    "*SECRET*",
    "*PASSWORD*",
    "*PASSWD*",
    "*CREDENTIAL*",
    "*_API_KEY",
    "*_ACCESS_KEY*",
    "*PRIVATE_KEY*",
    "*_AUTH",
    "AWS_*",
    "AZURE_*",
    "GOOGLE_APPLICATION_CREDENTIALS",
    "SSH_AUTH_SOCK",
    "GPG_AGENT_INFO",
    "NPM_CONFIG__AUTH*",
    "DOCKER_HOST",
    "KUBECONFIG",
];

impl EnvFilter {
    /// The default secret-looking names.
    pub fn secrets() -> Self {
        Self { drop: SECRET_PATTERNS.iter().map(|p| (*p).to_string()).collect(), keep: Vec::new() }
    }

    /// Keeps `name` even when a pattern matches it.
    #[must_use]
    pub fn keeping<I, S>(mut self, names: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.keep.extend(names.into_iter().map(Into::into));
        self
    }

    /// Whether a variable named `name` is dropped.
    pub fn drops(&self, name: &OsStr) -> bool {
        let Some(name) = name.to_str() else { return false };
        let upper = name.to_ascii_uppercase();
        if self.keep.iter().any(|pattern| matches(&pattern.to_ascii_uppercase(), &upper)) {
            return false;
        }
        self.drop.iter().any(|pattern| matches(&pattern.to_ascii_uppercase(), &upper))
    }

    /// Removes every dropped variable `command` would pass on, inherited or set on it.
    pub fn apply(&self, command: &mut Command) {
        let set: Vec<OsString> =
            command.get_envs().filter(|(_, value)| value.is_some()).map(|(k, _)| k.to_owned()).collect();
        let names = std::env::vars_os().map(|(k, _)| k).chain(set);
        for name in names.filter(|name| self.drops(name)).collect::<Vec<_>>() {
            command.env_remove(name);
        }
    }
}

fn matches(pattern: &str, name: &str) -> bool {
    match (pattern.strip_prefix('*'), pattern.strip_suffix('*')) {
        (Some(rest), Some(_)) => name.contains(rest.trim_end_matches('*')),
        (Some(suffix), None) => name.ends_with(suffix),
        (None, Some(prefix)) => name.starts_with(prefix),
        (None, None) => name == pattern,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secret_names_are_dropped_and_kept_names_survive() {
        let filter = EnvFilter::secrets().keeping(["ANTHROPIC_API_KEY"]);
        for name in ["GITHUB_TOKEN", "gh_token", "AWS_PROFILE", "OPENAI_API_KEY", "SSH_AUTH_SOCK", "NPM_TOKEN"] {
            assert!(filter.drops(OsStr::new(name)), "{name}");
        }
        for name in ["ANTHROPIC_API_KEY", "PATH", "HOME", "TERM", "KEYCHAIN_PATH", "LANG"] {
            assert!(!filter.drops(OsStr::new(name)), "{name}");
        }
    }

    #[test]
    fn a_kept_pattern_keeps_every_name_it_matches() {
        let filter = EnvFilter::secrets().keeping(["OPENAI_*"]);
        assert!(!filter.drops(OsStr::new("OPENAI_API_KEY")));
        assert!(filter.drops(OsStr::new("GITHUB_TOKEN")));
    }

    #[test]
    fn apply_removes_inherited_and_explicit_secrets() {
        let mut command = Command::new("true");
        command.env("MY_SECRET_THING", "x").env("KEEP_ME", "y");
        EnvFilter::secrets().apply(&mut command);
        let envs: Vec<_> = command.get_envs().map(|(k, v)| (k.to_owned(), v.map(ToOwned::to_owned))).collect();
        assert!(envs.contains(&(OsString::from("MY_SECRET_THING"), None)));
        assert!(envs.contains(&(OsString::from("KEEP_ME"), Some(OsString::from("y")))));
    }
}
