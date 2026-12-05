//! Which shell commands a plan thread may run: only ones that read, from a short list, with none of the flags that
//! make them write or run something else. It fails closed: anything it doesn't fully understand is refused.

use serde::Serialize;

/// Why a command was refused (`plan_request_gated`'s `reason`).
#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Refusal {
    /// The command isn't on the read-only list.
    NotListed,
    /// It chains, redirects, substitutes or sets variables (`;`, `&&`, `>`, `$(`…), or it can't be parsed.
    Operator,
    /// A flag or subcommand that writes or runs something else.
    Flag,
    /// It names Codync's own data folder.
    DataFolder,
}

/// Commands that only read, whatever their arguments (but see [`refused_flag`]).
const LISTED: [&str; 31] = [
    "git", "rg", "grep", "egrep", "fgrep", "ls", "tree", "pwd", "cat", "head", "tail", "wc", "file", "stat", "du",
    "df", "which", "type", "realpath", "basename", "dirname", "sort", "uniq", "cut", "tr", "diff", "cmp", "jq", "echo",
    "find", "fd",
];

/// `git` subcommands that only read.
const GIT_READS: [&str; 17] = [
    "log",
    "show",
    "diff",
    "status",
    "blame",
    "grep",
    "ls-files",
    "ls-tree",
    "rev-parse",
    "describe",
    "shortlog",
    "cat-file",
    "branch",
    "tag",
    "remote",
    "reflog",
    "merge-base",
];

/// Whether `command` (a shell command line) only reads: `Ok` to run it, else why not.
pub fn readonly_command(command: &str) -> Result<(), Refusal> {
    let stages = split_pipes(command)?;
    for stage in stages {
        let words = shlex::split(&stage).ok_or(Refusal::Operator)?;
        check_stage(&words)?;
    }
    Ok(())
}

/// The stages of a pipeline, refusing every other operator: `;`, `&`, redirection, substitution, subshells, newlines,
/// `$` (variables, `$(`) and backticks outside single quotes, and `||`.
fn split_pipes(command: &str) -> Result<Vec<String>, Refusal> {
    let (mut stages, mut stage) = (Vec::new(), String::new());
    let (mut single, mut double) = (false, false);
    let mut chars = command.trim().chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\'' if !double => single = !single,
            '"' if !single => double = !double,
            '\\' if !single => {
                stage.push(c);
                if let Some(next) = chars.next() {
                    stage.push(next);
                }
                continue;
            }
            '$' | '`' if !single => return Err(Refusal::Operator),
            '\n' | '\r' => return Err(Refusal::Operator),
            ';' | '&' | '>' | '<' | '(' | ')' if !single && !double => return Err(Refusal::Operator),
            '|' if !single && !double => {
                if chars.peek() == Some(&'|') {
                    return Err(Refusal::Operator);
                }
                stages.push(std::mem::take(&mut stage));
                continue;
            }
            _ => {}
        }
        stage.push(c);
    }
    if single || double {
        return Err(Refusal::Operator);
    }
    stages.push(stage);
    if stages.iter().any(|s| s.trim().is_empty()) {
        return Err(Refusal::Operator);
    }
    Ok(stages)
}

/// One stage of a pipeline, split into words.
fn check_stage(words: &[String]) -> Result<(), Refusal> {
    let Some((name, args)) = words.split_first() else { return Err(Refusal::Operator) };
    // `FOO=1 cmd`, a path (`./x`, `/usr/bin/x`) or a glob as the command.
    if name.contains(['=', '/', '*', '?', '[']) {
        return Err(Refusal::Operator);
    }
    if !LISTED.contains(&name.as_str()) {
        return Err(Refusal::NotListed);
    }
    if words.iter().any(|w| may_name_data_folder(w)) || walks_above_data_folder(name, args) {
        return Err(Refusal::DataFolder);
    }
    if name == "git" {
        return check_git(args);
    }
    if refused_flag(name, args) || (name == "uniq" && positionals(args) > 1) {
        return Err(Refusal::Flag);
    }
    Ok(())
}

/// Whether `path` names Codync's own data folder (`~/.codync`, `~/.codync-dev`…), or may once the shell expands a
/// glob in a hidden component (`~/.cod*`, `~/.cody[n]c`; a glob never matches a leading dot) or a brace anywhere
/// (`~/{.cod,}ync`).
pub fn may_name_data_folder(path: &str) -> bool {
    let braces = |part: &str| part.contains('{') && (part.contains(',') || part.contains(".."));
    path.contains(".codync")
        || path.split('/').any(|part| (part.starts_with('.') && part.contains(['*', '?', '[', '{'])) || braces(part))
}

/// Whether recursive command `name` with `args` would walk a folder holding Codync's data folder (the home folder or
/// one above it), where it reaches the data folder with no word naming it (`grep -r --include=token '' ~`).
fn walks_above_data_folder(name: &str, args: &[String]) -> bool {
    let recursive = match name {
        "rg" | "find" | "fd" | "tree" | "du" => true,
        "grep" | "ls" => args.iter().any(|a| {
            a.starts_with("--recursive")
                || a.starts_with("--dereference-recursive")
                || (!a.starts_with("--") && a.strip_prefix('-').is_some_and(|c| c.contains(['r', 'R'])))
        }),
        _ => false,
    };
    recursive && args.iter().filter(|a| !a.starts_with('-')).any(|a| holds_data_folder(a))
}

/// Whether path word `word` is a folder that holds the data folder or the home folder it normally sits in (`/`,
/// `/Users`, `~`, `~/`, the home folder spelled out). `~` is that home path even where it does not start with `/`.
fn holds_data_folder(word: &str) -> bool {
    let home = crate::service::home();
    let path = expanded_home_word(word);
    // `/…`, `\…`, `~`, a drive letter, or on Windows the home folder `~` spells (`C:\Users\me`).
    (rooted_path(word) || path.is_absolute())
        && (path.as_os_str().is_empty() || home.starts_with(&path) || crate::service::data_dir().starts_with(&path))
}

/// `~` and `~/…` become the home path. A trailing slash is dropped, so `/` is the empty path above every folder.
fn expanded_home_word(word: &str) -> std::path::PathBuf {
    let trimmed = word.trim_end_matches(['/', '\\']);
    match trimmed.strip_prefix('~') {
        Some(rest) => {
            let rest = rest.trim_start_matches(['/', '\\']);
            if rest.is_empty() { crate::service::home() } else { crate::service::home().join(rest) }
        }
        None => std::path::PathBuf::from(trimmed),
    }
}

fn rooted_path(word: &str) -> bool {
    word.starts_with(['~', '/', '\\']) || (word.len() > 2 && word.as_bytes()[1] == b':')
}

/// Whether long option `--name` (or `--name=value`) is `refused` or an abbreviation of it, which getopt accepts.
fn abbreviates(arg: &str, refused: &str) -> bool {
    let name = arg.split('=').next().unwrap_or(arg);
    name.len() > 2 && refused.starts_with(name)
}

/// Whether `args` of command `name` hold a flag that writes, runs another program or never ends.
fn refused_flag(name: &str, args: &[String]) -> bool {
    let (long, short): (&[&str], &str) = match name {
        "rg" => (&["--pre", "--pre-glob", "--search-zip", "--hostname-bin"], "z"),
        "sort" => (&["--output", "--compress-program"], "o"),
        // `-R` reruns tree with `-o 00Tree.html` in every folder.
        "tree" => (&[], "oR"),
        "tail" => (&["--follow"], "fF"),
        "file" => (&["--compile"], "C"),
        "find" => {
            let refused = ["-delete", "-exec", "-execdir", "-ok", "-okdir", "-fprint", "-fprint0", "-fprintf", "-fls"];
            return args.iter().any(|a| refused.contains(&a.as_str()));
        }
        "fd" => (&["--exec", "--exec-batch"], "xX"),
        _ => return false,
    };
    args.iter().any(|arg| {
        if arg.starts_with("--") {
            long.iter().any(|l| abbreviates(arg, l))
        } else if let Some(cluster) = arg.strip_prefix('-') {
            cluster.chars().any(|c| short.contains(c))
        } else {
            false
        }
    })
}

/// How many of `args` aren't flags (`-`, standard input, counts: `uniq - out` writes `out`).
fn positionals(args: &[String]) -> usize {
    args.iter().filter(|a| *a == "-" || !a.starts_with('-')).count()
}

/// `git` with a subcommand that reads, and no option that writes or runs something.
fn check_git(args: &[String]) -> Result<(), Refusal> {
    // Options before the subcommand (`-c`, `-C`, `--exec-path`, `--git-dir`…) are refused: none is needed to read.
    let Some((sub, rest)) = args.split_first() else { return Err(Refusal::Flag) };
    if !GIT_READS.contains(&sub.as_str()) {
        return Err(if sub.starts_with('-') { Refusal::Flag } else { Refusal::NotListed });
    }
    let refused_prefix = ["--output", "--ext-diff", "--textconv", "--exec", "--open-files-in-pager", "--upload-pack"];
    // A refused option, its abbreviation (`--open`), or `-O` (`git grep`'s pager), alone or in a cluster (`-nO…`).
    let refuses = |a: &String| {
        refused_prefix.iter().any(|p| a.starts_with(p) || (a.starts_with("--") && abbreviates(a, p)))
            || a.starts_with("-O")
            || (sub == "grep" && !a.starts_with("--") && a.strip_prefix('-').is_some_and(|c| c.contains('O')))
    };
    if rest.iter().any(refuses) {
        return Err(Refusal::Flag);
    }
    let only = |allowed: &[&str]| rest.iter().all(|a| allowed.contains(&a.as_str()));
    let fine = match sub.as_str() {
        // Listing only: a name would create, `-d`/`-m`/`-c` delete, rename or copy.
        "branch" => {
            only(&["-a", "-r", "-v", "-vv", "--list", "--show-current", "--all", "--remotes", "--verbose"])
                || (rest.first().is_some_and(|a| a == "--contains") && rest.len() <= 2)
        }
        // Listing only (with a pattern).
        "tag" => rest.first().is_some_and(|a| a == "-l" || a == "--list") || rest.is_empty(),
        "remote" => only(&["-v", "--verbose"]),
        // `expire` and `delete` write: only flags, or `show`.
        "reflog" => rest.first().is_none_or(|a| a.starts_with('-') || a == "show"),
        _ => true,
    };
    if fine { Ok(()) } else { Err(Refusal::Flag) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_that_only_read_run() {
        for command in [
            "git log --oneline -20",
            "git status",
            "git diff HEAD~1 -- src/main.rs",
            "git branch -a",
            "git tag -l 'v2.*'",
            "git remote -v",
            "git log | head -5",
            "rg -n 'fn main' src",
            "grep -rn \"TODO\" .",
            "ls -la",
            "find . -name '*.rs' -type f",
            "fd -e rs",
            "cat README.md",
            "tail -n 20 log.txt",
            "wc -l src/*.rs",
            "jq .version package.json",
            "echo hi",
            "sort -u names.txt",
        ] {
            assert_eq!(readonly_command(command), Ok(()), "{command}");
        }
    }

    #[test]
    fn chains_redirection_and_substitution_are_refused() {
        for command in [
            "ls; rm -rf x",
            "ls && touch x",
            "ls || true",
            "ls & sleep 1",
            "echo hi > x",
            "cat < x",
            "echo $(rm x)",
            "echo `rm x`",
            "echo $HOME",
            "FOO=1 ls",
            "ls\nrm x",
            "(ls)",
            "echo 'unclosed",
            "ls |",
        ] {
            assert_eq!(readonly_command(command), Err(Refusal::Operator), "{command}");
        }
    }

    #[test]
    fn commands_off_the_list_and_paths_are_refused() {
        for command in ["rm x", "touch x", "npm test", "sed -i s/a/b/ x", "python -c 1", "curl x", "make", "xargs rm"] {
            assert_eq!(readonly_command(command), Err(Refusal::NotListed), "{command}");
        }
        assert_eq!(readonly_command("./script.sh"), Err(Refusal::Operator));
        assert_eq!(readonly_command("/bin/rm x"), Err(Refusal::Operator));
        assert_eq!(readonly_command("ls | rm x"), Err(Refusal::NotListed), "every stage passes alone");
    }

    #[test]
    fn flags_that_write_or_run_are_refused() {
        for command in [
            "git checkout main",
            "git -c core.pager=x log",
            "git -C /tmp log",
            "git diff --output=x",
            "git log --ext-diff",
            "git grep -O vim x",
            "git grep --open='touch pwned' hello a",
            "git grep -nO'touch pwned' hello a",
            "git diff --out=x",
            "sort --out=x in",
            "sort --o=x in",
            "sort --compress-program=true in",
            "file --comp",
            "tail --fol x",
            "git branch new-branch",
            "git branch -D old",
            "git tag v9",
            "git remote add x y",
            "git reflog expire --all",
            "find . -delete",
            "find . -exec rm {} +",
            "fd -x rm",
            "rg --pre cat x",
            "rg -z x",
            "sort -o out in",
            "sort --output=out in",
            "tail -f log",
            "tail -nF log",
            "tree -o out",
            "file -C",
            "uniq in out",
            "echo x | uniq - out",
            "rg --hostname-bin ./x --hyperlink-format 'file://{host}{path}' foo",
            "rg --hostname=./x foo",
            "tree -R",
        ] {
            let refused = readonly_command(command);
            assert!(matches!(refused, Err(Refusal::Flag | Refusal::NotListed)), "{command}: {refused:?}");
        }
        assert_eq!(readonly_command("git fetch"), Err(Refusal::NotListed));
    }

    #[test]
    fn codyncs_own_data_folder_is_never_read() {
        assert_eq!(readonly_command("cat ~/.codync/token"), Err(Refusal::DataFolder));
        assert_eq!(readonly_command("ls /Users/me/.codync-dev"), Err(Refusal::DataFolder));
        assert_eq!(readonly_command("cat ~/.cody[n]c/token"), Err(Refusal::DataFolder));
        assert_eq!(readonly_command("cat ~/.cod*/token"), Err(Refusal::DataFolder));
        assert_eq!(readonly_command("cat ~/.{codync,x}/token"), Err(Refusal::DataFolder));
        assert_eq!(readonly_command("cat ~/{.cod,}ync/token"), Err(Refusal::DataFolder));
        assert_eq!(readonly_command("grep -rh '' --include=token ~"), Err(Refusal::DataFolder));
        assert_eq!(readonly_command("grep -rh '' --include=token '~\\'"), Err(Refusal::DataFolder));
        assert_eq!(readonly_command("rg --hidden -g token '' ~/"), Err(Refusal::DataFolder));
        assert_eq!(readonly_command("find / -name token"), Err(Refusal::DataFolder));
        assert_eq!(readonly_command("find '\\' -name token"), Err(Refusal::DataFolder));
        assert_eq!(readonly_command("grep -rn TODO src"), Ok(()));
        assert_eq!(readonly_command("ls ~"), Ok(()));
    }

    #[test]
    fn tilde_backslash_and_drive_roots_hold_the_data_folder() {
        assert!(rooted_path("~"));
        assert!(rooted_path(r"\"));
        assert!(rooted_path(r"C:\Users"));
        assert!(rooted_path("C:/Users"));
        assert!(!rooted_path("C:"));
        assert!(!rooted_path("src"));
        assert!(expanded_home_word("/").as_os_str().is_empty());
        assert!(expanded_home_word(r"\").as_os_str().is_empty());
        assert_eq!(expanded_home_word(r"~\"), crate::service::home());
        assert_eq!(expanded_home_word("~/"), crate::service::home());
        assert_eq!(expanded_home_word(r"~\.codync"), crate::service::home().join(".codync"));
        assert!(holds_data_folder(r"\"));
        assert!(holds_data_folder("~"));
        assert!(holds_data_folder(r"~\"));
        assert!(!holds_data_folder("src"));
        let home = crate::service::home();
        if let Some(prefix) = home.to_str().filter(|text| text.len() > 2 && text.as_bytes()[1] == b':') {
            assert!(holds_data_folder(prefix), "{prefix}");
        }
    }
}
