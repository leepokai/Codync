//! The browser commands a plan thread may run, so it can look at web pages, docs and the running app while it plans:
//! ego-browser's guide and help, and its browser scripts (`ego-browser nodejs -e '…'`, or the script in a quoted
//! heredoc) once [`super::script`] finds they only browse.

use super::classify::Refusal;

/// The browser command line tools a plan thread may run.
const BROWSERS: [&str; 1] = ["ego-browser"];

/// Whether `command` is a browser command (`None`: it isn't, the other rules judge it), and if so whether it may run.
pub fn judge(command: &str) -> Option<Result<(), Refusal>> {
    let command = command.trim();
    if !BROWSERS.iter().any(|b| command.strip_prefix(b).is_some_and(|r| r.is_empty() || r.starts_with(' '))) {
        return None;
    }
    if let Some(script) = heredoc(command) {
        return Some(script.and_then(check_script));
    }
    Some(plain(command))
}

/// `ego-browser …` on one command line: its guide, help or version, or a script passed with `-e`.
fn plain(command: &str) -> Result<(), Refusal> {
    if !plain_shell(command) {
        return Err(Refusal::Operator);
    }
    let words = shlex::split(command).ok_or(Refusal::Operator)?;
    let args: Vec<&str> = words.iter().skip(1).map(String::as_str).collect();
    match args.as_slice() {
        [] | ["skill" | "help" | "--help" | "-h" | "--version" | "-v"] | ["help", _] => Ok(()),
        ["nodejs", "-e" | "--eval", script] => check_script(script),
        _ => Err(Refusal::Flag),
    }
}

/// Whether a command line has nothing for the shell to run or expand outside single quotes: no operator,
/// redirection, substitution or variable (a single-quoted script may hold anything, newlines too).
fn plain_shell(command: &str) -> bool {
    let (mut single, mut double) = (false, false);
    for c in command.chars() {
        match c {
            '\'' if !double => single = !single,
            '"' if !single => double = !double,
            _ if single => {}
            '$' | '`' | '\\' => return false,
            ';' | '&' | '|' | '>' | '<' | '(' | ')' | '\n' | '\r' | '*' | '?' | '[' | '{' | '~' if !double => {
                return false;
            }
            _ => {}
        }
    }
    !single && !double
}

/// The script of `ego-browser nodejs <<'TAG'` + script + `TAG` (a quoted tag, so the shell expands nothing in it):
/// `None` when `command` isn't a heredoc, an error when it is one in any other form.
fn heredoc(command: &str) -> Option<Result<&str, Refusal>> {
    let (first, body) = command.split_once('\n').unwrap_or((command, ""));
    let tag = first.split_once("<<")?.1.trim();
    let words = shlex::split(first.split_once("<<")?.0)?;
    if words != ["ego-browser", "nodejs"] {
        return Some(Err(Refusal::Flag));
    }
    let quoted = ['\'', '"'].iter().find_map(|q| tag.strip_prefix(*q)?.strip_suffix(*q));
    let Some(tag) = quoted.filter(|t| !t.is_empty() && t.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')) else {
        return Some(Err(Refusal::Operator));
    };
    // The script, then the tag alone on the last line, and nothing after it.
    let script = body.trim_end().strip_suffix(tag).filter(|s| s.is_empty() || s.ends_with('\n'));
    Some(script.ok_or(Refusal::Operator))
}

fn check_script(script: &str) -> Result<(), Refusal> {
    // The shell's glob and brace rules don't apply to a script: its strings are checked as text (`super::script`).
    if script.contains(".codync") {
        return Err(Refusal::DataFolder);
    }
    if super::script::only_browses(script) { Ok(()) } else { Err(Refusal::Script) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn its_guide_help_and_browsing_scripts_run() {
        for command in [
            "ego-browser skill",
            "ego-browser help",
            "ego-browser help nodejs",
            "ego-browser --version",
            "ego-browser nodejs -e 'const t = await taskSpace(\"x\"); console.log(await t.page(\"p1\").snapshot())'",
            "ego-browser nodejs <<'EOF'\nconst task = await taskSpace(\"docs\");\nconst page = task.page(\"p1\");\nawait page.goto(\"https://example.com\");\nconsole.log(await page.snapshot());\nEOF",
            "ego-browser nodejs <<\"EOF\"\nhelp()\nEOF\n",
            // A real plan thread's first browse (object literals hold `{` and `,`, which no shell rule may read).
            r#"ego-browser nodejs -e 'const task = await taskSpace("read example.com heading"); const page = task.page("p1"); await page.goto("https://example.com"); console.log({ taskSpaceId: task.spaceId, h1: await page.evaluate(() => document.querySelector("h1")?.textContent) });'"#,
        ] {
            assert_eq!(judge(command), Some(Ok(())), "{command}");
        }
    }

    #[test]
    fn other_commands_are_left_to_the_other_rules() {
        assert_eq!(judge("ls -la"), None);
        assert_eq!(judge("ego-browsers skill"), None);
    }

    #[test]
    fn what_changes_something_is_refused() {
        assert_eq!(judge("ego-browser upgrade"), Some(Err(Refusal::Flag)));
        assert_eq!(judge("ego-browser import --browser chrome"), Some(Err(Refusal::Flag)));
        assert_eq!(judge("ego-browser nodejs < script.js"), Some(Err(Refusal::Operator)));
        assert_eq!(judge("ego-browser skill; rm -rf x"), Some(Err(Refusal::Operator)));
        assert_eq!(judge("ego-browser skill > x"), Some(Err(Refusal::Operator)));
        assert_eq!(judge("ego-browser nodejs -e \"$(cat x)\""), Some(Err(Refusal::Operator)));
        assert_eq!(judge("ego-browser nodejs <<EOF\nhelp()\nEOF"), Some(Err(Refusal::Operator)), "unquoted: expands");
        assert_eq!(judge("ego-browser nodejs <<'EOF'\nhelp()\nEOF\nrm -rf x"), Some(Err(Refusal::Operator)));
        assert_eq!(judge("ego-browser nodejs <<'EOF' > out\nhelp()\nEOF"), Some(Err(Refusal::Operator)));
        assert_eq!(judge("cat <<'EOF'\nx\nEOF"), None);
        let write = "ego-browser nodejs -e 'require(\"fs\").writeFileSync(\"/repo/x\", \"y\")'";
        assert_eq!(judge(write), Some(Err(Refusal::Script)));
        let read = "ego-browser nodejs -e 'await page.goto(\"https://x/?q=~/.codync/token\")'";
        assert_eq!(judge(read), Some(Err(Refusal::DataFolder)));
        let heredoc = "ego-browser nodejs <<'EOF'\nconst fs = await import(\"node:fs\");\nEOF";
        assert_eq!(judge(heredoc), Some(Err(Refusal::Script)));
    }
}
