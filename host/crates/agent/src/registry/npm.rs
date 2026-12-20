//! A registry build that is an npm package (`distribution.npx`): installed once with npm into its build folder
//! (`<data dir>/agents/<id>/<version>`) and started from there. `npx -y <package>` (`npm exec`) asked the npm registry
//! about the package on every start, cached or not: about 2 s of a Pi bot's 4.6 s start, and no start at all without
//! the registry (#762).

use super::{Failed, InstallError, Why as _, safe_component};
use crate::shell;
use anyhow::{Context as _, anyhow};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// How long one `npm install` may take: the first Codex download took minutes.
const INSTALL_AT_MOST: Duration = Duration::from_mins(20);

/// A registry `npx.package`, `[@scope/]name[@version]`, checked before it becomes an npm argument or a path: no flag,
/// URL, git, file or alias spec, and a name that is one folder (two with its scope) under `node_modules`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Spec<'a> {
    /// The package's name, its scope included.
    pub name: &'a str,
    /// What npm installs: the name and its version.
    pub spec: &'a str,
}

impl<'a> Spec<'a> {
    pub fn parse(spec: &'a str) -> Option<Self> {
        let unscoped = spec.strip_prefix('@').unwrap_or(spec);
        let name_len = spec.len() - unscoped.len() + unscoped.find('@').unwrap_or(unscoped.len());
        let (name, version) = spec.split_at(name_len);
        let name_ok = match name.strip_prefix('@') {
            Some(scoped) => scoped.split_once('/').is_some_and(|(scope, name)| word(scope) && word(name)),
            None => word(name),
        };
        // A version starting with a letter or digit, never `.` or `..`, which npm reads as a folder.
        let version_ok = version.strip_prefix('@').is_none_or(|v| {
            v.starts_with(|c: char| c.is_ascii_alphanumeric())
                && v.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '+'))
        });
        // npm reads a spec ending as a tarball does as that file in the folder it runs in.
        let lower = spec.to_ascii_lowercase();
        let tarball = [".tgz", ".tar", ".tar.gz"].iter().any(|end| lower.ends_with(end));
        (name_ok && version_ok && !tarball).then_some(Self { name, spec })
    }

    /// The name without its scope: the command npx picks among several.
    fn short_name(&self) -> &'a str {
        self.name.rsplit('/').next().unwrap_or(self.name)
    }
}

/// One part of an npm package name.
fn word(s: &str) -> bool {
    !s.is_empty()
        && !s.starts_with(['.', '_', '-'])
        && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '~'))
}

/// `npm install`s `spec` into the empty folder `dir`. The packages' install scripts run, as under `npx`: about half
/// the registry's npm agents need theirs (a postinstall that fetches the agent's own binary, or `node-pty`'s).
pub(super) async fn install(dir: &Path, spec: Spec<'_>) -> Result<(), Failed> {
    let install = tokio::process::Command::new(shell::program("npm"))
        .arg("install")
        .arg("--prefix")
        .arg(dir)
        .args(["--no-audit", "--no-fund", "--no-update-notifier", "--", spec.spec])
        .current_dir(dir)
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true)
        .output();
    let out = match tokio::time::timeout(INSTALL_AT_MOST, install).await {
        Ok(out) => out.context("running npm").why(InstallError::NpmMissing)?,
        Err(_) => return Err(Failed::new(InstallError::Timeout, anyhow!("npm install timed out"))),
    };
    if !out.status.success() {
        let error = npm_error(&String::from_utf8_lossy(&out.stderr)).to_owned();
        return Err(Failed::new(InstallError::Npm, anyhow!("npm install failed: {error}")));
    }
    bin(dir, spec)
        .await
        .map(drop)
        .ok_or_else(|| anyhow!("{} has no command to run", spec.name))
        .why(InstallError::NoBin)
}

/// The command npx would run for `spec` installed in `dir` (libnpmexec's `getBinFromManifest`): the package's only
/// one, else the one named after the package. Its npm launcher in `node_modules/.bin`, as npx runs it: a link to the
/// script on Unix (its `#!` line finds `node` on the agents' search path), a `.cmd` on Windows.
pub(super) async fn bin(dir: &Path, spec: Spec<'_>) -> Option<PathBuf> {
    let modules = dir.join("node_modules");
    let manifest = tokio::fs::read_to_string(modules.join(spec.name).join("package.json")).await.ok()?;
    let manifest: Value = serde_json::from_str(&manifest).ok()?;
    let name = safe_component(bin_name(&manifest["bin"], spec.short_name())?)?;
    let launcher = modules.join(".bin").join(if cfg!(windows) { format!("{name}.cmd") } else { name.to_owned() });
    tokio::fs::metadata(&launcher).await.is_ok_and(|m| m.is_file()).then_some(launcher)
}

/// Which of a manifest's `bin` npx runs: npm reads a lone path as the command named after the package.
fn bin_name<'a>(bin: &'a Value, short_name: &'a str) -> Option<&'a str> {
    match bin {
        Value::String(_) => Some(short_name),
        Value::Object(bins) => {
            let paths: std::collections::BTreeSet<_> = bins.values().filter_map(Value::as_str).collect();
            if paths.len() == 1 {
                // npx takes the first; every one runs the same script, so the map's order doesn't matter.
                bins.keys().next().map(String::as_str)
            } else {
                bins.contains_key(short_name).then_some(short_name)
            }
        }
        _ => None,
    }
}

/// The line of npm's stderr that says what went wrong: its own `npm notice` lines (a newer npm is out) come after the
/// error.
fn npm_error(stderr: &str) -> &str {
    stderr.lines().map(str::trim).rfind(|l| !l.is_empty() && !l.starts_with("npm notice")).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_registry_package_is_a_name_and_a_version_only() {
        let parsed = |s| Spec::parse(s).map(|p| p.name);
        assert_eq!(parsed("pi-acp@0.0.36"), Some("pi-acp"));
        assert_eq!(parsed("@agentclientprotocol/codex-acp@2.16.1"), Some("@agentclientprotocol/codex-acp"));
        assert_eq!(parsed("@google/gemini-cli"), Some("@google/gemini-cli"));
        assert_eq!(parsed("droid@1.38.0-beta.1+build"), Some("droid"));
        for bad in [
            "",
            "@",
            "@scope",
            "@scope/",
            "--prefix=/etc",
            "-g",
            "pi-acp@--ignore-scripts",
            "pi-acp@",
            "a/b",
            "@s/a/b@1",
            "../x@1",
            ".bin",
            "git+https://github.com/x/y.git",
            "github:x/y",
            "file:../x",
            "x@file:../y",
            "x@npm:y@1",
            "x@https://e.test/y.tgz",
            "x@..",
            "x@.",
            "x@a.tgz",
            "evil.tgz",
            "evil.TAR",
            "x@1.tar.gz",
            "x y@1",
            "x@1 --ignore-scripts",
        ] {
            assert_eq!(Spec::parse(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn npx_picks_the_only_command_else_the_one_named_after_the_package() {
        assert_eq!(bin_name(&json!("dist/index.js"), "pi-acp"), Some("pi-acp"));
        assert_eq!(bin_name(&json!({"pi-acp": "dist/index.js"}), "pi-acp"), Some("pi-acp"));
        assert_eq!(bin_name(&json!({"qodercli": "bin/q.js"}), "qodercli-x"), Some("qodercli"));
        assert_eq!(bin_name(&json!({"cbc": "bin/c.js", "codebuddy": "bin/c.js"}), "codebuddy-code"), Some("cbc"));
        assert_eq!(bin_name(&json!({"a": "a.js", "gemini": "g.js"}), "gemini"), Some("gemini"));
        assert_eq!(bin_name(&json!({"a": "a.js", "b": "b.js"}), "gemini"), None);
        assert_eq!(bin_name(&Value::Null, "x"), None);
    }

    #[test]
    fn npm_errors_skip_its_update_notice() {
        let stderr = "npm error 404 Not Found - GET https://registry.npmjs.org/nope\n\
                      npm notice New major version of npm available! 10.9.2 -> 11.6.2\n\
                      npm notice To update run: npm install -g npm@11.6.2\n";
        assert_eq!(npm_error(stderr), "npm error 404 Not Found - GET https://registry.npmjs.org/nope");
        assert_eq!(npm_error(""), "");
    }
}
