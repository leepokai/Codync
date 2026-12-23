//! A project's Claude Code hooks (`.claude/settings.json`) for a session that starts in another folder. Claude Code
//! runs a hook from the folder its session started in and names that folder in `CLAUDE_PROJECT_DIR`, whatever the
//! environment or the settings say, so a hook that runs the project's own script finds nothing there.
//! [`in_project`] gives the settings with each command run in the project instead, as in a session started there.

use serde_json::{Map, Value, json};
use std::path::Path;

/// What Claude Code replaces with the starting folder in a hook that runs without a shell.
const PLACEHOLDER: &str = "${CLAUDE_PROJECT_DIR}";

/// The shell a hook's command is written for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shell {
    /// `sh`, or Git Bash on Windows.
    Sh,
    PowerShell,
}

/// `settings` (a Claude Code settings file) with every command hook run in `project`: `CLAUDE_PROJECT_DIR` is the
/// project, and a hook that starts in the session's starting folder starts in the project. None when no hook needs
/// it, or the file isn't one Claude Code reads. Hooks of other types (a prompt, a request) name no folder and stay.
///
/// On Windows a hook with `args` gets the project's path in them but keeps the starting folder: there is no shell to
/// change it.
pub fn in_project(settings: &str, project: &Path) -> Option<String> {
    let project = project.to_str()?;
    let mut settings: Value = serde_json::from_str(settings).ok()?;
    let mut found = false;
    for group in settings.get_mut("hooks")?.as_object_mut()?.values_mut().filter_map(Value::as_array_mut).flatten() {
        for hook in group.get_mut("hooks").and_then(Value::as_array_mut).into_iter().flatten() {
            found |= hook["type"] == "command" && run_in(hook, project).is_some();
        }
    }
    found.then(|| serde_json::to_string_pretty(&settings).ok())?
}

/// The `hooks` of `settings`, none when it has none. An error when it isn't a JSON object.
pub fn hooks(settings: &[u8]) -> serde_json::Result<Option<Value>> {
    Ok(serde_json::from_slice::<Map<String, Value>>(settings)?.remove("hooks"))
}

/// `settings` with `hooks` in place of its own (none: without them). None when it isn't a JSON object.
pub fn with_hooks(settings: &[u8], hooks: Option<Value>) -> Option<String> {
    let mut settings: Value = serde_json::from_slice(settings).ok()?;
    let map = settings.as_object_mut()?;
    match hooks {
        Some(hooks) => drop(map.insert("hooks".to_owned(), hooks)),
        None => drop(map.remove("hooks")),
    }
    serde_json::to_string_pretty(&settings).ok()
}

/// Rewrites one command hook to run in `project`. None for a hook without a command, left as it is.
fn run_in(hook: &mut Value, project: &str) -> Option<()> {
    let command = hook["command"].as_str()?.to_owned();
    if let Some(args) = hook["args"].as_array() {
        let filled = |text: &str| text.replace(PLACEHOLDER, project);
        let args: Vec<Value> =
            args.iter().map(|arg| arg.as_str().map_or_else(|| arg.clone(), |a| filled(a).into())).collect();
        let command = filled(&command);
        if cfg!(windows) {
            hook["command"] = command.into();
            hook["args"] = args.into();
        } else {
            let script = format!("{} exec \"$@\"", enter(Shell::Sh, project));
            let mut run = vec![json!("-c"), script.into(), json!("sh"), command.into()];
            run.extend(args);
            hook["command"] = json!("/bin/sh");
            hook["args"] = run.into();
        }
        return Some(());
    }
    let shell = match hook["shell"].as_str() {
        Some("powershell") => Shell::PowerShell,
        Some(_) => Shell::Sh,
        None => default_shell(),
    };
    if cfg!(windows) && hook["shell"].is_null() {
        // Said outright: the words before the command are this shell's.
        hook["shell"] = json!(if shell == Shell::Sh { "bash" } else { "powershell" });
    }
    hook["command"] = format!("{} {command}", enter(shell, project)).into();
    Some(())
}

/// What goes before a command so it runs in `project`. A session that moved to another folder keeps running its hooks
/// there, as Claude Code does; only the starting folder stands for the project.
fn enter(shell: Shell, project: &str) -> String {
    match shell {
        Shell::Sh => {
            // Git Bash reads `C:/code/app` as cmd's programs do.
            let project = if cfg!(windows) { project.replace('\\', "/") } else { project.to_owned() };
            let project = format!("'{}'", project.replace('\'', "'\\''"));
            format!(
                "if [ . -ef \"$CLAUDE_PROJECT_DIR\" ]; then cd {project} || exit 1; fi; export CLAUDE_PROJECT_DIR={project};"
            )
        }
        Shell::PowerShell => {
            let project = format!("'{}'", project.replace('\'', "''"));
            format!(
                "if ((Get-Location).Path -eq (Resolve-Path -LiteralPath $env:CLAUDE_PROJECT_DIR).Path) {{ Set-Location -LiteralPath {project} }}; $env:CLAUDE_PROJECT_DIR = {project};"
            )
        }
    }
}

/// The shell Claude Code runs a hook in that names none: `sh`; on Windows Git Bash, or PowerShell without it.
fn default_shell() -> Shell {
    if cfg!(windows) && !has_git_bash() { Shell::PowerShell } else { Shell::Sh }
}

/// Whether Claude Code finds Git Bash: at `CLAUDE_CODE_GIT_BASH_PATH`, beside the `git` on the search path, or where
/// Git for Windows installs itself.
fn has_git_bash() -> bool {
    let set = std::env::var_os("CLAUDE_CODE_GIT_BASH_PATH").map(std::path::PathBuf::from);
    let beside = crate::backends::which("git")
        .and_then(|git| git.parent().and_then(Path::parent).map(|root| root.join("bin").join("bash.exe")));
    let installed = ["ProgramFiles", "ProgramFiles(x86)"]
        .into_iter()
        .filter_map(std::env::var_os)
        .map(|dir| Path::new(&dir).join("Git").join("bin").join("bash.exe"));
    set.into_iter().chain(beside).chain(installed).any(|bash| bash.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hook(settings: &str, at: usize) -> Value {
        serde_json::from_str::<Value>(settings).expect("JSON")["hooks"]["Stop"][0]["hooks"][at].clone()
    }

    #[test]
    fn only_command_hooks_change_and_everything_else_stays() {
        let settings = json!({
            "env": {"A": "b"},
            "hooks": {"Stop": [{"matcher": "x", "hooks": [
                {"type": "command", "command": "./check", "timeout": 5, "shell": "bash"},
                {"type": "prompt", "prompt": "done?"},
            ]}]},
        });
        let made = in_project(&settings.to_string(), Path::new("/code/it's")).expect("rewritten");
        let run = hook(&made, 0);
        let command = run["command"].as_str().expect("a command");
        assert!(command.ends_with("export CLAUDE_PROJECT_DIR='/code/it'\\''s'; ./check"), "{command}");
        assert_eq!((&run["timeout"], &run["shell"]), (&json!(5), &json!("bash")));
        assert_eq!(hook(&made, 1), json!({"type": "prompt", "prompt": "done?"}));
        let made: Value = serde_json::from_str(&made).expect("JSON");
        assert_eq!((&made["env"], &made["hooks"]["Stop"][0]["matcher"]), (&json!({"A": "b"}), &json!("x")));
    }

    #[test]
    fn a_powershell_hook_is_entered_in_powershell() {
        let settings =
            json!({"hooks": {"Stop": [{"hooks": [{"type": "command", "command": "./c.ps1", "shell": "powershell"}]}]}});
        let made = in_project(&settings.to_string(), Path::new("/code/it's")).expect("rewritten");
        let command = hook(&made, 0)["command"].as_str().expect("a command").to_owned();
        assert!(command.ends_with("$env:CLAUDE_PROJECT_DIR = '/code/it''s'; ./c.ps1"), "{command}");
    }

    #[test]
    fn settings_without_command_hooks_stay_as_they_are() {
        for settings in [
            json!({"permissions": {}}),
            json!({"hooks": {}}),
            json!({"hooks": "odd"}),
            json!({"hooks": {"Stop": [{"hooks": [{"type": "command"}, {"type": "http", "url": "https://x"}]}]}}),
        ] {
            assert_eq!(in_project(&settings.to_string(), Path::new("/code")), None, "{settings}");
        }
        assert_eq!(in_project("not json", Path::new("/code")), None);
    }

    #[test]
    fn hooks_are_swapped_and_taken_out_beside_the_rest() {
        let settings = json!({"hooks": {"Stop": []}, "model": "opus"}).to_string();
        assert_eq!(hooks(settings.as_bytes()).expect("JSON"), Some(json!({"Stop": []})));
        let without = with_hooks(settings.as_bytes(), None).expect("JSON");
        assert_eq!(serde_json::from_str::<Value>(&without).expect("JSON"), json!({"model": "opus"}));
        let with = with_hooks(without.as_bytes(), Some(json!({"Start": []}))).expect("JSON");
        assert_eq!(hooks(with.as_bytes()).expect("JSON"), Some(json!({"Start": []})));
        assert_eq!(hooks(without.as_bytes()).expect("JSON"), None);
        assert!(hooks(b"[]").is_err() && hooks(b"{\"hooks\": {").is_err(), "not settings: not the same as none");
        assert_eq!(with_hooks(b"[]", None), None);
    }
}
