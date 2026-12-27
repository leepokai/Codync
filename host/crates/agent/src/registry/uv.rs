//! A registry build that is a Python package (`distribution.uvx`): installed once with `uv tool install` into its build
//! folder (`<data dir>/agents/<id>/<version>`: the tool's environment in `tool`, its commands in `bin`) and started from
//! there. `uvx <package>` resolved the package again on every start, and whether uv's cache had it couldn't be told.

use super::{Cmd, Failed, InstallError, Why as _, installed_cmd, run_installer};
use crate::shell;
use std::path::{Path, PathBuf};

/// A registry `uvx.package`, `name`, `name==version` or `name@version`, checked before it becomes a uv argument or a
/// path: no flag, URL, path, extra or range, and a name that is one plain file name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Spec<'a> {
    /// The package's name: the command uvx runs.
    pub name: &'a str,
    version: Option<&'a str>,
}

impl<'a> Spec<'a> {
    pub fn parse(spec: &'a str) -> Option<Self> {
        let (name, version) = match spec.split_once("==").or_else(|| spec.split_once('@')) {
            Some((name, version)) => (name, Some(version)),
            None => (spec, None),
        };
        let name_ok = name.starts_with(|c: char| c.is_ascii_alphanumeric())
            && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
        let version_ok = version.is_none_or(|v| {
            v.starts_with(|c: char| c.is_ascii_alphanumeric())
                && v.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '+' | '!'))
        });
        (name_ok && version_ok).then_some(Self { name, version })
    }

    // Both wheels publish the same console script. The wrapper wheel omits fast_agent_acp, so run
    // the implementation's entry point in the installed tool environment (also for cached builds).
    fn needs_fast_agent_entry_point(self) -> bool {
        self.name == "fast-agent-acp" && self.version == Some("0.10.66")
    }

    pub(super) fn command(self, entry: &serde_json::Value, bin: &Path) -> Cmd {
        let mut cmd = installed_cmd(entry, bin);
        if self.needs_fast_agent_entry_point() {
            // Isolate the import from the project directory and PYTHONPATH.
            let main = shell::quote("from fast_agent.cli.commands.acp import main; main()");
            cmd.program = format!("{} -I -c {main}", cmd.program);
        }
        cmd
    }

    /// What uv installs.
    fn requirement(&self) -> String {
        self.version.map_or_else(|| self.name.to_owned(), |v| format!("{}=={v}", self.name))
    }
}

/// `uv tool install`s `spec` into the empty folder `dir`, as uvx would run it: on the Python uv picks (downloading one
/// when the computer has none it can use), its modules compiled.
pub(super) async fn install(dir: &Path, spec: Spec<'_>) -> Result<(), Failed> {
    let mut install = tokio::process::Command::new(shell::program("uv"));
    install
        // Compiled now, not on the first start: without it the first start compiled every module (fast-agent: 3.6 s
        // to its ACP answer, against 1.9 s through uvx, whose cache had them).
        .args(["tool", "install", "--compile-bytecode", "--", &spec.requirement()])
        .env("UV_TOOL_DIR", dir.join("tool"))
        .env("UV_TOOL_BIN_DIR", dir.join("bin"));
    run_installer(install, dir, "uv tool install", uv_error, (InstallError::UvMissing, InstallError::Uv)).await?;
    bin(dir, spec)
        .await
        .ok_or_else(|| anyhow::anyhow!("{} has no `{}` command to run", spec.name, spec.name))
        .why(InstallError::NoBin)
        .map(drop)
}

/// The executable the installed command needs, checked on installation and reuse.
pub(super) async fn bin(dir: &Path, spec: Spec<'_>) -> Option<PathBuf> {
    let command = if spec.needs_fast_agent_entry_point() {
        dir.join("tool").join(spec.name).join(if cfg!(windows) { "Scripts/python.exe" } else { "bin/python" })
    } else {
        let file = if cfg!(windows) { format!("{}.exe", spec.name) } else { spec.name.to_owned() };
        dir.join("bin").join(file)
    };
    tokio::fs::metadata(&command).await.is_ok_and(|m| m.is_file()).then_some(command)
}

/// The broken fast-agent-acp console script failed to import its wrapper during the ACP handshake.
pub fn fast_agent_entry_missing(error: &anyhow::Error) -> bool {
    error.chain().any(|cause| cause.to_string().contains("ModuleNotFoundError: No module named 'fast_agent_acp'"))
}

/// The line of uv's stderr that says what went wrong: its first `error:` line (hints follow it), else its last.
fn uv_error(stderr: &str) -> &str {
    let lines = || stderr.lines().map(str::trim).filter(|l| !l.is_empty());
    lines().find(|l| l.starts_with("error:")).or_else(|| lines().next_back()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_registry_python_package_is_a_name_and_a_version_only() {
        let parsed = |s| Spec::parse(s).map(|p| (p.name, p.requirement()));
        assert_eq!(parsed("fast-agent-acp==0.10.66"), Some(("fast-agent-acp", "fast-agent-acp==0.10.66".to_owned())));
        assert_eq!(parsed("minion-code@0.1.44"), Some(("minion-code", "minion-code==0.1.44".to_owned())));
        assert_eq!(parsed("mistral_vibe"), Some(("mistral_vibe", "mistral_vibe".to_owned())));
        assert_eq!(parsed("a==1!2.0rc1+local"), Some(("a", "a==1!2.0rc1+local".to_owned())));
        for bad in [
            "",
            "-e",
            "--with=evil",
            "a==--index-url=x",
            "a==",
            "a@",
            "a>=1",
            "a[extra]==1",
            "a b==1",
            "../a==1",
            "./a",
            "a/b",
            "git+https://github.com/x/y",
            "a @ https://e.test/a.whl",
            "a==1;python_version<'3'",
        ] {
            assert_eq!(Spec::parse(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn uv_errors_name_the_error_not_its_hints() {
        let stderr = "  × No solution found when resolving dependencies:\n\
                      error: Failed to fetch: `https://pypi.org/simple/nope/`\n  \
                      hint: check your network\n";
        assert_eq!(uv_error(stderr), "error: Failed to fetch: `https://pypi.org/simple/nope/`");
        assert_eq!(uv_error("something else\n"), "something else");
        assert_eq!(uv_error(""), "");
    }
}
