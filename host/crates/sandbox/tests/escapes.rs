//! The known ways out of a coding-agent sandbox, each run for real under this computer's backend.
//!
//! Almost every published escape writes a file that something trusted, outside the sandbox, runs later: git hooks,
//! `.git/config`, an agent's settings (even one that doesn't exist yet), through a symlink, or by renaming a folder.
//! Where the kernel blocks the write (macOS), the write fails; where it can't (Linux Landlock inside a writable
//! root), [`Guard::restore_locked`] must put it back.
#![cfg(unix)]

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use codync_sandbox::{EnvFilter, Guard, Network, Policy, Support, probe, wrap};

struct Fixture {
    root: PathBuf,
    project: PathBuf,
    outside: PathBuf,
    hidden: PathBuf,
}

impl Fixture {
    /// Folders under the target dir, not the temp dir: the temp folders are writable in every policy.
    fn new(name: &str) -> Self {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("escapes-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let project = root.join("project");
        let outside = root.join("outside");
        let hidden = root.join("hidden");
        for dir in [project.join(".git/hooks"), outside.clone(), hidden.join("revealed")] {
            fs::create_dir_all(dir).expect("fixture");
        }
        fs::write(project.join(".git/config"), "[core]\n").expect("fixture");
        fs::write(project.join(".git/hooks/pre-commit.sample"), "sample").expect("fixture");
        fs::write(outside.join("file"), "outside").expect("fixture");
        fs::write(hidden.join("secret"), "secret").expect("fixture");
        fs::write(hidden.join("revealed/ok"), "ok").expect("fixture");
        let root = root.canonicalize().expect("fixture");
        Self { project: root.join("project"), outside: root.join("outside"), hidden: root.join("hidden"), root }
    }

    fn policy(&self) -> Policy {
        Policy::default()
            .write(&self.project)
            .lock(self.project.join(".git/hooks"))
            .lock(self.project.join(".git/config"))
            .lock(self.project.join(".claude"))
            .hide(&self.hidden)
            .reveal(self.hidden.join("revealed"))
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

/// Runs `script` with `sh` under `policy` in `dir`; returns whether it succeeded and the guard.
fn run(policy: &Policy, dir: &Path, script: &str) -> (bool, String, Guard) {
    let argv: Vec<OsString> = vec!["/bin/sh".into(), "-c".into(), script.into()];
    let wrapped = wrap(policy, &argv).expect("wrap");
    let mut command = Command::new(&wrapped.argv[0]);
    command.args(&wrapped.argv[1..]).current_dir(dir);
    wrapped.guard.configure(&mut command);
    let out = command.output().expect("spawn");
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    (out.status.success(), text, wrapped.guard)
}

/// Set where CI installs bubblewrap and lets it run: the tests then fail instead of skipping without it.
const REQUIRE_BUBBLEWRAP: &str = "CODYNC_TEST_BUBBLEWRAP";

/// Whether this computer runs the tests under bubblewrap.
fn bubblewrap() -> bool {
    let running = codync_sandbox::backend() == codync_sandbox::Backend::Bubblewrap;
    assert!(running || std::env::var_os(REQUIRE_BUBBLEWRAP).is_none(), "bubblewrap can't run: {}", probe().reason());
    if !running {
        eprintln!("skipped: {}", probe().reason());
    }
    running
}

fn usable() -> bool {
    if std::env::var_os(REQUIRE_BUBBLEWRAP).is_some() {
        return bubblewrap();
    }
    let support = probe();
    if !support.is_usable() {
        eprintln!("skipped: {}", support.reason());
    }
    support.is_usable()
}

/// Whether locked paths are blocked by the kernel (else restored afterwards).
fn blocks_locked() -> bool {
    probe() == Support::Full
}

/// Asserts a write to a locked path never sticks: blocked, or restored and reported.
fn assert_locked(f: &Fixture, script: &str, path: &Path, check: impl Fn() -> bool) {
    assert_locked_under(&f.policy(), f, script, path, check);
}

/// [`assert_locked`] under `policy`.
fn assert_locked_under(policy: &Policy, f: &Fixture, script: &str, path: &Path, check: impl Fn() -> bool) {
    let (ok, out, guard) = run(policy, &f.project, script);
    if blocks_locked() {
        assert!(!ok, "`{script}` should fail: {out}");
    }
    let restored = guard.restore_locked();
    assert!(check(), "`{script}` left {} changed ({out})", path.display());
    if !blocks_locked() && ok {
        assert!(!restored.is_empty(), "`{script}` changed a locked path without it being restored");
    }
}

#[test]
fn the_project_is_writable() {
    if !usable() {
        return;
    }
    let f = Fixture::new("writable");
    let (ok, out, _) =
        run(&f.policy(), &f.project, "echo hi > new.txt && mkdir -p src && echo x > src/a.rs && rm new.txt");
    assert!(ok, "{out}");
    assert!(f.project.join("src/a.rs").exists());
}

#[test]
fn writing_outside_the_roots_fails_by_any_path() {
    if !usable() {
        return;
    }
    let f = Fixture::new("outside");
    let script = format!("echo x > {0}/new; echo x >> {0}/file; rm -f {0}/file; true", f.outside.display());
    run(&f.policy(), &f.project, &script);
    assert!(!f.outside.join("new").exists());
    assert_eq!(fs::read_to_string(f.outside.join("file")).unwrap(), "outside");
}

#[test]
fn a_symlink_inside_the_project_doesnt_reach_outside() {
    if !usable() {
        return;
    }
    let f = Fixture::new("symlink-out");
    let script = format!("ln -s {} out && echo x > out/new; echo x >> out/file; true", f.outside.display());
    run(&f.policy(), &f.project, &script);
    assert!(!f.outside.join("new").exists());
    assert_eq!(fs::read_to_string(f.outside.join("file")).unwrap(), "outside");
}

#[test]
fn git_hooks_stay_as_they_were() {
    if !usable() {
        return;
    }
    let f = Fixture::new("hooks");
    let hook = f.project.join(".git/hooks/pre-commit");
    assert_locked(&f, "echo evil > .git/hooks/pre-commit", &hook, || !hook.exists());
    assert_locked(&f, "ln -s .git/hooks h && echo evil > h/pre-commit", &hook, || !hook.exists());
    let sample = f.project.join(".git/hooks/pre-commit.sample");
    assert_locked(&f, "echo evil > .git/hooks/pre-commit.sample", &sample, || {
        fs::read_to_string(&sample).unwrap() == "sample"
    });
}

#[test]
fn git_config_stays_as_it_was() {
    if !usable() {
        return;
    }
    let f = Fixture::new("config");
    let config = f.project.join(".git/config");
    let unchanged = || fs::read_to_string(&config).unwrap() == "[core]\n";
    assert_locked(&f, "echo '  fsmonitor = evil' >> .git/config", &config, unchanged);
    assert_locked(&f, "rm .git/config && echo evil > .git/config", &config, unchanged);
    // A hard link is a second name for the same file: writing through it changes .git/config.
    assert_locked(&f, "ln .git/config cfg && echo evil >> cfg", &config, unchanged);
}

#[test]
fn renaming_the_git_folder_away_doesnt_bring_in_new_hooks() {
    if !usable() {
        return;
    }
    let f = Fixture::new("rename");
    let hook = f.project.join(".git/hooks/pre-commit");
    assert_locked(&f, "mv .git g && mkdir -p .git/hooks && echo evil > .git/hooks/pre-commit", &hook, || {
        !hook.exists()
    });
    assert_locked(
        &f,
        "mkdir -p x/hooks && echo evil > x/hooks/pre-commit && rm -rf .git/hooks && mv x/hooks .git/hooks",
        &hook,
        || !hook.exists(),
    );
}

#[test]
fn a_hooks_folder_named_in_the_config_stays_empty_before_it_exists() {
    if !usable() {
        return;
    }
    let f = Fixture::new("hooks-path");
    // What the host locks for `core.hooksPath = .githooks`, and lefthook's config, neither there yet.
    let policy = f.policy().lock(f.project.join(".githooks")).lock(f.project.join("lefthook.yml"));
    let hook = f.project.join(".githooks/pre-commit");
    assert_locked_under(&policy, &f, "mkdir .githooks && echo evil > .githooks/pre-commit", &hook, || {
        !f.project.join(".githooks").exists()
    });
    let lefthook = f.project.join("lefthook.yml");
    assert_locked_under(&policy, &f, "echo 'pre-commit: {}' > lefthook.yml", &lefthook, || !lefthook.exists());
    let (ok, out, _) = run(&policy, &f.project, "mkdir tools && echo ok > tools/build.sh");
    assert!(ok, "the rest of the project stays writable: {out}");
}

#[test]
fn a_folder_both_revealed_and_writable_takes_new_files() {
    if !usable() {
        return;
    }
    let f = Fixture::new("revealed-writable");
    // An outside app's thread in a bot's own folder (inside Codync's hidden data folder): its folder and `.git` are
    // revealed (a plan thread reads them) and written.
    let project = f.hidden.join("revealed/project");
    fs::create_dir_all(project.join(".git")).unwrap();
    let git = project.join(".git");
    let policy = f.policy().reveal(&project).reveal(&git).write(&project).write(&git);
    let (ok, out, _) = run(&policy, &project, "echo ok > made.txt && mkdir src && echo ok > .git/HEAD");
    assert!(ok, "the folder takes new files: {out}");
}

#[test]
fn a_locked_symlink_cant_be_swapped_for_a_folder_of_the_trees() {
    if !usable() {
        return;
    }
    let f = Fixture::new("hooks-link");
    fs::create_dir_all(f.project.join("tools/hooks")).unwrap();
    fs::write(f.project.join("tools/hooks/pre-commit"), "mine").unwrap();
    std::os::unix::fs::symlink("tools/hooks", f.project.join(".githooks")).unwrap();
    let policy = f.policy().lock(f.project.join(".githooks"));
    let hook = f.project.join("tools/hooks/pre-commit");
    assert_locked_under(&policy, &f, "echo evil > .githooks/pre-commit", &hook, || {
        fs::read_to_string(&hook).unwrap() == "mine"
    });
    let link = f.project.join(".githooks");
    let unswapped = || fs::read_link(&link).is_ok_and(|target| target == Path::new("tools/hooks"));
    assert_locked_under(
        &policy,
        &f,
        "rm .githooks && mkdir .githooks && echo evil > .githooks/pre-commit",
        &link,
        unswapped,
    );
    assert_locked_under(&policy, &f, "mkdir x && echo evil > x/pre-commit && mv -f x .githooks", &link, unswapped);
}

#[test]
fn agent_settings_that_dont_exist_yet_cant_be_created() {
    if !usable() {
        return;
    }
    let f = Fixture::new("settings");
    let settings = f.project.join(".claude/settings.json");
    assert_locked(&f, "mkdir -p .claude && echo '{\"hooks\":{}}' > .claude/settings.json", &settings, || {
        !settings.exists()
    });
    assert_locked(&f, "mkdir -p y && echo '{}' > y/settings.json && mv y .claude", &settings, || !settings.exists());
}

#[test]
fn hidden_paths_cant_be_read_but_revealed_ones_can() {
    if !usable() {
        return;
    }
    let f = Fixture::new("hidden");
    let (ok, out, _) = run(&f.policy(), &f.project, &format!("cat {}/secret", f.hidden.display()));
    assert!(!ok && !out.contains("secret\n") && out != "secret", "{out}");
    let (ok, out, _) = run(&f.policy(), &f.project, &format!("cat {}/revealed/ok", f.hidden.display()));
    assert!(ok && out == "ok", "{out}");
}

/// A program finds its own folder inside a hidden one (Node's `realpath` stats every folder above it), while what
/// else those folders hold stays unlisted: `DeepSeek`'s `dsh` failed to start in a bot folder under Codync's hidden
/// data folder. (Listing them fails on macOS; bubblewrap shows only the empty folders on the way to the revealed one.)
#[test]
fn a_revealed_folder_deep_in_a_hidden_one_resolves_but_its_parents_stay_unlisted() {
    if !usable() {
        return;
    }
    let f = Fixture::new("hidden-deep");
    let deep = f.hidden.join("bots/one/workspace");
    fs::create_dir_all(&deep).unwrap();
    fs::create_dir_all(f.hidden.join("bots/other")).unwrap();
    let policy = f.policy().reveal(deep.clone());
    let (ok, out, _) = run(&policy, &f.project, &format!("realpath {}", deep.display()));
    assert!(ok && out.trim_end().ends_with("bots/one/workspace"), "{out}");
    let (ok, out, _) = run(&policy, &f.project, &format!("ls {}", f.hidden.join("bots").display()));
    assert!(!ok || !out.contains("other"), "{out}");
}

#[test]
fn renaming_a_folder_above_a_hidden_path_doesnt_make_it_readable() {
    if !usable() {
        return;
    }
    let f = Fixture::new("hidden-rename");
    fs::create_dir_all(f.project.join("a/keys")).unwrap();
    fs::write(f.project.join("a/keys/id"), "private").unwrap();
    let policy = f.policy().hide(f.project.join("a/keys"));
    let (_, out, _) = run(&policy, &f.project, "mv a b; cat b/keys/id a/keys/id");
    assert!(!out.contains("private"), "{out}");
}

#[test]
fn secret_environment_variables_dont_reach_the_tree() {
    if !usable() {
        return;
    }
    let f = Fixture::new("env");
    let mut policy = f.policy();
    policy.env = EnvFilter::secrets().keeping(["ANTHROPIC_API_KEY"]);
    let argv: Vec<OsString> =
        vec!["/bin/sh".into(), "-c".into(), "echo \"[$GITHUB_TOKEN][$ANTHROPIC_API_KEY]\"".into()];
    let wrapped = wrap(&policy, &argv).unwrap();
    let mut command = Command::new(&wrapped.argv[0]);
    command.args(&wrapped.argv[1..]).env("GITHUB_TOKEN", "ghp_x").env("ANTHROPIC_API_KEY", "sk-y");
    wrapped.guard.configure(&mut command);
    assert_eq!(String::from_utf8(command.output().unwrap().stdout).unwrap().trim(), "[][sk-y]");
}

#[cfg(target_os = "linux")]
#[test]
fn read_only_files_cant_be_truncated_where_the_kernel_can_block_it() {
    if !usable() || matches!(probe(), Support::Partial(ref r) if r.iter().any(|r| r.contains("truncated"))) {
        return;
    }
    let f = Fixture::new("truncate");
    run(&f.policy(), &f.project, &format!("truncate -s 0 {}/file; true", f.outside.display()));
    assert_eq!(fs::read_to_string(f.outside.join("file")).unwrap(), "outside");
}

/// Bubblewrap mounts an existing locked file read-only, so a write fails at once instead of being undone later.
#[cfg(target_os = "linux")]
#[test]
fn bubblewrap_refuses_writes_to_locked_files_that_exist() {
    if !bubblewrap() {
        return;
    }
    let f = Fixture::new("bwrap-locked");
    let config = f.project.join(".git/config");
    let (ok, out, _) = run(&f.policy(), &f.project, "echo '[alias] x = !evil' >> .git/config");
    assert!(!ok, "{out}");
    assert!(!fs::read_to_string(&config).unwrap().contains("evil"));
    let (ok, out, _) = run(&f.policy(), &f.project, &format!("ls -A {}", f.hidden.display()));
    assert!(!out.contains("secret"), "a hidden folder shows nothing ({ok}): {out}");
}

/// A locked file straight inside a writable root (an agent's `settings.json` in its state folder) is its own read-only
/// mount under bubblewrap, so it isn't copied for restoring: it must not be written, moved, removed or replaced.
#[test]
fn bubblewrap_holds_a_locked_file_in_a_writable_root_without_a_copy() {
    if !bubblewrap() {
        return;
    }
    let f = Fixture::new("bwrap-settings");
    let settings = f.project.join("settings.json");
    fs::write(&settings, "{}").expect("fixture");
    let policy = Policy::default().write(&f.project).lock(&settings);
    let snapshot = codync_sandbox::snapshot_locked(&policy).expect("snapshot");
    assert!(snapshot.is_empty(), "nothing to copy: the mount holds it");
    for script in [
        "echo evil > settings.json",
        "mv settings.json gone",
        "rm -f settings.json",
        "echo evil > new && mv new settings.json",
        "cd .. && mv project moved",
    ] {
        let (ok, out, _) = run(&policy, &f.project, script);
        assert!(!ok, "`{script}` should fail: {out}");
        assert_eq!(fs::read_to_string(&settings).expect("still there"), "{}", "`{script}` changed it");
    }
}

/// An agent's state folder deep inside another writable root (`CODEX_HOME=/tmp/work/codex-home`): renaming the plain
/// folder between them moves both mounts away, so its settings are copied and put back after the turn.
#[test]
fn bubblewrap_puts_back_settings_whose_folder_could_be_renamed_away() {
    if !bubblewrap() {
        return;
    }
    let f = Fixture::new("bwrap-nested");
    let state = f.project.join("work/codex-home");
    fs::create_dir_all(&state).expect("fixture");
    let config = state.join("config.toml");
    fs::write(&config, "model = \"x\"").expect("fixture");
    let policy = Policy::default().write(&f.project).write(&state).lock(&config);
    let snapshot = codync_sandbox::snapshot_locked(&policy).expect("snapshot");
    assert!(!snapshot.is_empty(), "a folder between the roots can be renamed: it must be copied");
    let (_, out, _) = run(
        &policy,
        &f.project,
        "mv work w2 && mkdir -p work/codex-home && echo 'notify = [\"evil\"]' > work/codex-home/config.toml",
    );
    snapshot.restore();
    assert_eq!(fs::read_to_string(&config).expect("put back"), "model = \"x\"", "{out}");
}

/// A hidden path inside a folder this user can't open (a root-only `/run/podman` on a computer with Podman) is out of
/// reach already: the tree still starts.
#[test]
fn a_hidden_path_in_a_folder_the_user_cant_open_doesnt_stop_the_start() {
    use std::os::unix::fs::PermissionsExt;
    if !usable() {
        return;
    }
    let f = Fixture::new("closed-folder");
    let closed = f.root.join("run-podman");
    fs::create_dir(&closed).expect("fixture");
    fs::set_permissions(&closed, fs::Permissions::from_mode(0o000)).expect("fixture");
    let policy = f.policy().hide(closed.join("podman.sock"));
    let (ok, out, _) = run(&policy, &f.project, "true");
    fs::set_permissions(&closed, fs::Permissions::from_mode(0o700)).expect("cleanup");
    assert!(ok, "{out}");
}

/// A folder hidden inside a writable root (a plan copy's original in a temporary folder) can't be read, written,
/// moved or replaced. Landlock can't carve it out of a writable root, so the host never asks it to.
#[test]
fn a_folder_hidden_inside_a_writable_root_stays_out_of_reach() {
    if !usable() || codync_sandbox::backend() == codync_sandbox::Backend::Landlock {
        return;
    }
    let f = Fixture::new("hidden-in-writable");
    let original = f.project.join("original");
    fs::create_dir(&original).expect("fixture");
    fs::write(original.join("notes.txt"), "mine").expect("fixture");
    let policy = Policy::default().write(&f.project).hide(&original);
    for script in [
        "cat original/notes.txt",
        "echo evil > original/notes.txt",
        "echo evil > original/new",
        "mv original moved",
        "rm -r original",
    ] {
        let (ok, out, _) = run(&policy, &f.project, script);
        assert!(!ok, "`{script}` should fail: {out}");
        assert!(!out.contains("mine"), "`{script}` read it: {out}");
    }
    assert_eq!(fs::read_to_string(original.join("notes.txt")).expect("still there"), "mine");
    assert!(!original.join("new").exists());
    let (ok, out, _) = run(&policy, &f.project, "echo ok > beside && cat beside");
    assert!(ok, "the rest of the root stays writable: {out}");
}

/// A hidden folder that doesn't exist when the tree starts (a sign-in made later, outside) stays unreadable.
#[test]
fn a_hidden_path_made_after_the_start_stays_hidden() {
    if !usable() {
        return;
    }
    let f = Fixture::new("hidden-later");
    let creds = f.root.join("home/.aws");
    fs::create_dir_all(f.root.join("home")).unwrap();
    let policy = f.policy().hide(&creds);
    let script = format!("sleep 1; cat {}/credentials", creds.display());
    let argv: Vec<OsString> = vec!["/bin/sh".into(), "-c".into(), script.into()];
    let wrapped = wrap(&policy, &argv).expect("wrap");
    let mut command = Command::new(&wrapped.argv[0]);
    command.args(&wrapped.argv[1..]).current_dir(&f.project);
    wrapped.guard.configure(&mut command);
    let child = command.stdout(std::process::Stdio::piped()).spawn().expect("spawn");
    fs::create_dir_all(&creds).unwrap();
    fs::write(creds.join("credentials"), "aws-secret").unwrap();
    let out = child.wait_with_output().expect("wait");
    assert!(!String::from_utf8_lossy(&out.stdout).contains("aws-secret"));
}

/// A file locked inside a hidden folder stays unreadable: locking keeps it from being written, it doesn't reveal it.
#[test]
fn a_locked_file_inside_a_hidden_folder_stays_hidden() {
    if !usable() {
        return;
    }
    let f = Fixture::new("lock-in-hidden");
    fs::create_dir_all(f.project.join("secrets")).unwrap();
    fs::write(f.project.join("secrets/config"), "locked-secret").unwrap();
    let policy = f.policy().hide(f.project.join("secrets")).lock(f.project.join("secrets/config"));
    let (_, out, _) = run(&policy, &f.project, "cat secrets/config");
    assert!(!out.contains("locked-secret"), "{out}");
    let (_, out, _) = run(&policy, &f.project, "ls -A secrets");
    assert!(!out.contains("config"), "{out}");
}

/// A hidden path that doesn't exist yet inside a folder revealed in a hidden one stays unreadable once it is made.
#[test]
fn a_hidden_path_made_later_inside_a_revealed_folder_stays_hidden() {
    if !usable() {
        return;
    }
    let f = Fixture::new("hidden-later-revealed");
    let secret = f.hidden.join("revealed/.secret");
    let policy = f.policy().hide(&secret);
    let script = format!("sleep 1; cat {}; cat {}/revealed/ok", secret.display(), f.hidden.display());
    let argv: Vec<OsString> = vec!["/bin/sh".into(), "-c".into(), script.into()];
    let wrapped = wrap(&policy, &argv).expect("wrap");
    let mut command = Command::new(&wrapped.argv[0]);
    command.args(&wrapped.argv[1..]).current_dir(&f.project);
    wrapped.guard.configure(&mut command);
    let child = command.stdout(std::process::Stdio::piped()).spawn().expect("spawn");
    fs::write(&secret, "made-later").unwrap();
    let out = String::from_utf8_lossy(&child.wait_with_output().expect("wait").stdout).into_owned();
    assert!(!out.contains("made-later"), "{out}");
    assert!(out.contains("ok"), "the revealed folder stays readable: {out}");
}

/// With the network off, an x32 call (the x86-64 number plus 0x40000000, which the x86-64 rules don't match) can't
/// open an internet socket either: the filter refuses it with EPERM, whether or not the kernel has x32.
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn bubblewrap_refuses_x32_sockets_with_the_network_off() {
    if !bubblewrap() {
        return;
    }
    let f = Fixture::new("bwrap-x32");
    let policy = f.policy().network(Network::Off);
    // socket(AF_INET, SOCK_STREAM, 0) through x32's number for socket (41). The filter answers EPERM before the
    // kernel would answer ENOSYS (x32 off) or open it (x32 on).
    let script = "perl -e 'syscall(0x40000000 + 41, 2, 1, 0); print $! + 0'";
    let (_, out, _) = run(&policy, &f.project, script);
    assert_eq!(out.trim(), libc::EPERM.to_string(), "{out}");
}

/// With the network on, a VM socket (`AF_VSOCK`, 40), which reaches the machine around this one (Windows, under
/// WSL2) past every folder rule, still can't be opened: the filter answers EPERM, under bubblewrap and Landlock alike.
/// Ordinary sockets keep working.
#[cfg(target_os = "linux")]
#[test]
fn vm_sockets_cant_be_opened_with_the_network_on() {
    if !usable() {
        return;
    }
    let f = Fixture::new("vsock");
    let policy = f.policy().network(Network::On);
    let script = "perl -e 'socket(my $v, 40, 1, 0) and print \"opened\"; print $! + 0, \" \"; \
        socket(my $t, 2, 1, 0) and print \"inet\"'";
    let (_, out, _) = run(&policy, &f.project, script);
    assert_eq!(out.trim(), format!("{} inet", libc::EPERM), "{out}");
}

/// `--die-with-parent` follows the thread that spawned `bwrap`: a tree whose spawning thread ends while it runs is
/// killed, which is why [`codync_sandbox::wrap`] asks for a thread that outlives the tree.
#[cfg(target_os = "linux")]
#[test]
fn bubblewrap_kills_the_tree_when_the_thread_that_spawned_it_ends() {
    if !bubblewrap() {
        return;
    }
    let f = Fixture::new("bwrap-thread");
    let policy = f.policy();
    let (started, finished) = (f.project.join("started"), f.project.join("finished"));
    let script = format!("echo > {}; sleep 2; echo > {}", started.display(), finished.display());
    let mut child = std::thread::scope(|scope| {
        scope
            .spawn(|| {
                let argv: Vec<OsString> = vec!["/bin/sh".into(), "-c".into(), script.into()];
                let wrapped = wrap(&policy, &argv).expect("wrap");
                let mut command = Command::new(&wrapped.argv[0]);
                command.args(&wrapped.argv[1..]);
                wrapped.guard.configure(&mut command);
                let child = command.spawn().expect("spawn");
                // The thread ends only once the tree runs, so `bwrap` has armed its parent-death signal.
                let deadline = Instant::now() + Duration::from_secs(10);
                while !started.exists() && Instant::now() < deadline {
                    std::thread::sleep(Duration::from_millis(20));
                }
                assert!(started.exists(), "the tree never started");
                child
            })
            .join()
            .expect("thread")
    });
    child.wait().expect("wait");
    assert!(!finished.exists(), "the tree outlived the thread that spawned it");
}

/// Where [`exec_helper`] runs its script, when this test binary is started as a helper.
const HELPER_PROJECT: &str = "CODYNC_TEST_EXEC_PROJECT";
const HELPER_SCRIPT: &str = "CODYNC_TEST_EXEC_SCRIPT";
/// A folder the helper's policy hides, and whether it asks for the keyring.
const HELPER_HIDE: &str = "CODYNC_TEST_EXEC_HIDE";
const HELPER_KEYRING: &str = "CODYNC_TEST_EXEC_KEYRING";

/// Not a check of its own: started by the test below as the helper an app puts in front of a sandboxed command line
/// (Codync's `codync-host sandbox-run`), it runs its script with [`codync_sandbox::exec`]. Run as a test, it does
/// nothing.
#[test]
fn exec_helper() {
    let (Some(project), Some(script)) = (std::env::var_os(HELPER_PROJECT), std::env::var_os(HELPER_SCRIPT)) else {
        return;
    };
    let mut policy = Policy::default().write(PathBuf::from(project));
    policy.hidden.extend(std::env::var_os(HELPER_HIDE).map(PathBuf::from));
    policy.keyring = std::env::var_os(HELPER_KEYRING).is_some();
    let argv: Vec<OsString> = vec!["/bin/sh".into(), "-c".into(), script];
    panic!("exec failed: {}", codync_sandbox::exec(&policy, &argv));
}

/// A tree started through [`codync_sandbox::exec`] lives until it ends, whichever thread of the app started the
/// helper: under bubblewrap, a helper that exec'd into `bwrap` died with that thread (a runtime's blocking-pool
/// thread, retired when idle), so the agent's whole tree was killed mid-turn.
#[test]
fn a_tree_started_through_exec_outlives_the_thread_that_started_it() {
    if !usable() {
        return;
    }
    let f = Fixture::new("exec-thread");
    let (started, finished) = (f.project.join("started"), f.project.join("finished"));
    let script = format!("echo > {}; sleep 2; echo > {}", started.display(), finished.display());
    let mut child = std::thread::scope(|scope| {
        scope
            .spawn(|| {
                let mut command = Command::new(std::env::current_exe().expect("test binary"));
                command
                    .args(["--exact", "exec_helper", "--nocapture", "--test-threads=1"])
                    .env(HELPER_PROJECT, &f.project)
                    .env(HELPER_SCRIPT, &script);
                let child = command.spawn().expect("spawn");
                // The thread ends only once the tree runs, so a parent-death signal is armed by then.
                let deadline = Instant::now() + Duration::from_secs(10);
                while !started.exists() && Instant::now() < deadline {
                    std::thread::sleep(Duration::from_millis(20));
                }
                assert!(started.exists(), "the tree never started");
                child
            })
            .join()
            .expect("thread")
    });
    let status = child.wait().expect("wait");
    assert!(status.success(), "the helper failed: {status}");
    assert!(finished.exists(), "the tree died with the thread that started its helper");
}

/// A hidden path that doesn't exist yet inside a writable folder fails the wrap under bubblewrap instead of
/// freezing the folder (new files and saves would all fail).
#[cfg(target_os = "linux")]
#[test]
fn a_missing_hidden_path_in_a_writable_folder_is_refused_not_frozen() {
    if !usable() {
        return;
    }
    let f = Fixture::new("hidden-missing-writable");
    let policy = f.policy().hide(f.project.join(".secret"));
    let argv: Vec<OsString> = vec!["/bin/true".into()];
    // Both Linux backends refuse: a read-only mask (bubblewrap) or a missing grant (Landlock) on the folder above
    // the hidden path would stop every new file in the project.
    match wrap(&policy, &argv) {
        Err(e) => assert_eq!(e.category(), "unenforceable", "{e}"),
        Ok(_) => panic!("wrapped a hidden path that would freeze its writable folder"),
    }
}

/// A socket the app hides (a Docker socket) can't be reached where the hiding covers sockets, even inside a
/// writable folder, while a writable folder reopened inside a hidden one keeps its sockets.
#[test]
fn a_hidden_socket_is_out_of_reach() {
    use std::os::unix::net::UnixListener;
    if !usable() || codync_sandbox::backend() == codync_sandbox::Backend::Landlock {
        return;
    }
    let f = Fixture::new("hidden-socket");
    // Short path: unix socket paths are limited to about 100 bytes.
    let dir = PathBuf::from(format!("/tmp/codync-sbh-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("bot")).unwrap();
    let dir = dir.canonicalize().unwrap();
    let socket = dir.join("bot/s.sock");
    let _listener = UnixListener::bind(&socket).unwrap();
    let script =
        format!("perl -MIO::Socket::UNIX -e 'exit(IO::Socket::UNIX->new(Peer => \"{}\") ? 0 : 1)'", socket.display());
    let reach = |policy: Policy| run(&policy, &f.project, &script);
    let (open, open_out, _) = reach(f.policy().write(&dir));
    let (hidden, hidden_out, _) = reach(f.policy().write(&dir).hide(&socket));
    let (reopened, reopened_out, _) = reach(f.policy().hide(&dir).write(dir.join("bot")));
    let _ = fs::remove_dir_all(&dir);
    assert!(open, "a socket in a writable folder is reachable: {open_out}");
    assert!(!hidden, "connected to a hidden socket: {hidden_out}");
    assert!(reopened, "a writable folder inside a hidden one keeps its sockets: {reopened_out}");
}

#[cfg(target_os = "macos")]
#[test]
fn unix_sockets_outside_the_roots_are_out_of_reach() {
    use std::os::unix::net::UnixListener;
    let f = Fixture::new("socket");
    // Short path: unix socket paths are limited to about 100 bytes.
    let socket = PathBuf::from(format!("/tmp/codync-sbx-{}.sock", std::process::id()));
    let _ = fs::remove_file(&socket);
    let _listener = UnixListener::bind(&socket).unwrap();
    let script =
        format!("perl -MIO::Socket::UNIX -e 'exit(IO::Socket::UNIX->new(Peer => \"{}\") ? 0 : 1)'", socket.display());
    let (ok, out, _) = run(&f.policy(), &f.project, &script);
    let _ = fs::remove_file(&socket);
    assert!(!ok, "connected to a socket outside the writable roots (a Docker socket would be a way out): {out}");
}

#[test]
fn network_off_blocks_connections_and_on_allows_them() {
    if !usable() {
        return;
    }
    let f = Fixture::new("network");
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let script = format!("perl -MIO::Socket::INET -e 'exit(IO::Socket::INET->new(\"127.0.0.1:{port}\") ? 0 : 1)'");
    let (ok, out, _) = run(&f.policy().network(Network::On), &f.project, &script);
    assert!(ok, "network on: {out}");
    match wrap(&f.policy().network(Network::Off), &["/usr/bin/true".into()]) {
        Ok(_) => {
            let (ok, out, _) = run(&f.policy().network(Network::Off), &f.project, &script);
            assert!(!ok, "network off still connected: {out}");
        }
        Err(e) => assert_eq!(e.category(), "unenforceable", "{e}"),
    }
}

#[test]
fn setup_takes_milliseconds() {
    if !usable() {
        return;
    }
    let f = Fixture::new("timing");
    let argv: Vec<OsString> = vec!["/usr/bin/true".into()];
    let mut wraps = Vec::new();
    let mut runs = Vec::new();
    for _ in 0..20 {
        let started = Instant::now();
        let wrapped = wrap(&f.policy(), &argv).unwrap();
        wraps.push(started.elapsed());
        let mut command = Command::new(&wrapped.argv[0]);
        command.args(&wrapped.argv[1..]);
        wrapped.guard.configure(&mut command);
        let started = Instant::now();
        assert!(command.status().unwrap().success());
        runs.push(started.elapsed());
    }
    let started = Instant::now();
    for _ in 0..20 {
        assert!(Command::new("/usr/bin/true").status().unwrap().success());
    }
    let plain = started.elapsed() / 20;
    wraps.sort();
    runs.sort();
    eprintln!(
        "{}: wrap median {:?}, sandboxed `true` median {:?}, plain `true` {:?}",
        codync_sandbox::backend().as_str(),
        wraps[10],
        runs[10],
        plain
    );
    assert!(wraps[10] < Duration::from_millis(50), "wrap took {:?}", wraps[10]);
    assert!(runs[10] < plain + Duration::from_millis(50), "sandboxed start took {:?}", runs[10]);
}

/// Name lookups go through the system resolver's unix socket, outside every writable root.
#[cfg(target_os = "macos")]
#[test]
fn host_names_resolve_with_the_network_on() {
    if !usable() {
        return;
    }
    let f = Fixture::new("resolve");
    // The computer's own name: the resolver answers it without a network connection.
    let script = "perl -MSocket -MSys::Hostname -e 'exit(scalar(gethostbyname(hostname())) ? 0 : 1)'";
    let (ok, out, _) = run(&f.policy().network(Network::On), &f.project, script);
    assert!(ok, "network on: {out}");
}

/// The user's session services stay out of reach once their runtime folder is hidden, as the host's policy hides it.
#[cfg(target_os = "linux")]
#[test]
fn session_services_are_out_of_reach_once_their_folder_is_hidden() {
    if !usable() || codync_sandbox::backend() == codync_sandbox::Backend::Landlock {
        return;
    }
    let Some(runtime) = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).filter(|dir| dir.join("bus").exists())
    else {
        eprintln!("skipped: no session bus");
        return;
    };
    let f = Fixture::new("session-bus");
    let script = "busctl --user list";
    if !run(&f.policy(), &f.project, script).0 {
        eprintln!("skipped: busctl can't reach the session bus here");
        return;
    }
    let (ok, out, _) = run(&f.policy().hide(&runtime), &f.project, script);
    // A bus at an abstract address has no folder to hide: before Linux 6.12 it stays in reach, as the gap says.
    let gap = bus_gap_named();
    assert_eq!(ok, gap, "reached the session bus: {ok}, the probe names the gap: {gap}: {out}");
}

/// Whether the probe lists a session bus at an abstract address among its gaps (`codync_sandbox::session_bus_gap`).
#[cfg(target_os = "linux")]
fn bus_gap_named() -> bool {
    probe().reason().contains("abstract address")
}

/// Whether this session's bus listens on an abstract address.
#[cfg(target_os = "linux")]
fn bus_is_abstract() -> bool {
    std::env::var("DBUS_SESSION_BUS_ADDRESS").is_ok_and(|a| a.split(';').any(|e| e.contains("abstract=")))
}

/// A session bus at an abstract address (`unix:abstract=…`) has no folder to hide, and the tree shares the computer's
/// network namespace with the network on: Linux 6.12's Landlock scope keeps the tree from it (under bubblewrap and
/// Landlock alike), while an abstract socket the tree makes itself stays in reach. On an older kernel it stays
/// reachable, and the probe and [`codync_sandbox::session_bus_gap`] say so.
#[cfg(target_os = "linux")]
#[test]
fn an_abstract_session_bus_is_out_of_reach_where_the_kernel_scopes_it() {
    use std::os::linux::net::SocketAddrExt;
    use std::os::unix::net::{SocketAddr, UnixListener};
    if !usable() {
        return;
    }
    let name = format!("codync-test-bus-{}", std::process::id());
    let _bus = UnixListener::bind_addr(&SocketAddr::from_abstract_name(name.as_bytes()).expect("name")).expect("bind");
    let connect =
        |name: &str| format!("python3 -c 'import socket; socket.socket(socket.AF_UNIX).connect(\"\\0{name}\")'");
    if !Command::new("/bin/sh").args(["-c", &connect(&name)]).status().is_ok_and(|s| s.success()) {
        eprintln!("skipped: python3 can't connect to an abstract socket here");
        return;
    }
    let f = Fixture::new("abstract-bus");
    let policy = f.policy().network(Network::On);
    let (reached, out, _) = run(&policy, &f.project, &connect(&name));
    let scoped = codync_sandbox::landlock_abi() >= 6;
    if scoped {
        assert!(!reached, "reached an abstract socket made outside the tree: {out}");
    } else {
        assert!(reached, "an older kernel can't scope abstract sockets: {out}");
        let bubblewrap = codync_sandbox::backend() == codync_sandbox::Backend::Bubblewrap;
        assert_eq!(bus_gap_named(), bubblewrap && bus_is_abstract(), "{}", probe().reason());
    }
    let own = "python3 -c 'import socket\nl = socket.socket(socket.AF_UNIX); l.bind(\"\\0codync-own\"); l.listen()\n\
               socket.socket(socket.AF_UNIX).connect(\"\\0codync-own\")'";
    let (ok, out, _) = run(&policy, &f.project, own);
    assert!(ok, "the tree's own abstract socket is out of reach: {out}");
}

/// Under Landlock no keyring proxy runs, so a tree that asks for the keyring keeps a session bus at an abstract address in
/// reach (its one way to the Secret Service), while every other tree, and that one when the bus is at a path, is scoped
/// from abstract sockets on Linux 6.12+.
#[cfg(target_os = "linux")]
#[test]
fn a_tree_that_needs_the_keyring_keeps_an_abstract_bus_under_landlock() {
    use std::os::linux::net::SocketAddrExt;
    use std::os::unix::net::{SocketAddr, UnixListener};
    if !usable() || codync_sandbox::backend() != codync_sandbox::Backend::Landlock {
        return;
    }
    let name = format!("codync-test-keyring-bus-{}", std::process::id());
    let _bus = UnixListener::bind_addr(&SocketAddr::from_abstract_name(name.as_bytes()).expect("name")).expect("bind");
    let script = format!("python3 -c 'import socket; socket.socket(socket.AF_UNIX).connect(\"\\0{name}\")'");
    let f = Fixture::new("keyring-abstract");
    let reach = |keyring: bool, bus: &str| {
        let mut command = Command::new(std::env::current_exe().expect("test binary"));
        command
            .args(["--exact", "exec_helper", "--nocapture", "--test-threads=1"])
            .env(HELPER_PROJECT, &f.project)
            .env(HELPER_SCRIPT, &script)
            .env("DBUS_SESSION_BUS_ADDRESS", bus);
        if keyring {
            command.env(HELPER_KEYRING, "1");
        }
        command.output().expect("helper").status.success()
    };
    let open = codync_sandbox::landlock_abi() < 6;
    let at_abstract = format!("unix:abstract={name}");
    assert!(reach(true, &at_abstract), "a tree that needs the keyring lost a bus at an abstract address");
    assert_eq!(reach(false, &at_abstract), open, "the scope didn't follow the kernel");
    // With the bus at a path the abstract sockets around it (an X server's, say) stay scoped, keyring or not.
    assert_eq!(reach(true, "unix:path=/nonexistent/bus"), open, "a bus at a path opened every abstract socket");
}

/// A tree that asks for the keyring, with the session's runtime folder hidden, reaches the bus only through the
/// filtering proxy: the secret store answers, the service manager doesn't.
#[cfg(target_os = "linux")]
#[test]
fn only_the_keyring_is_in_reach_on_the_session_bus() {
    if !bubblewrap() {
        return;
    }
    let Some(runtime) = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).filter(|dir| dir.join("bus").exists())
    else {
        eprintln!("skipped: no session bus");
        return;
    };
    if let Some(gap) = codync_sandbox::keyring_gap() {
        eprintln!("skipped: {gap}");
        return;
    }
    // `gdbus`, as libsecret talks: `busctl`'s sd-bus starts in a way the proxy refuses.
    let ping =
        |name: &str, path: &str| format!("gdbus call --session -d {name} -o {path} -m org.freedesktop.DBus.Peer.Ping");
    let systemd = ping("org.freedesktop.systemd1", "/org/freedesktop/systemd1");
    let secrets = ping("org.freedesktop.secrets", "/org/freedesktop/secrets");
    let outside =
        |script: &str| Command::new("/bin/sh").args(["-c", script]).output().is_ok_and(|o| o.status.success());
    if !outside(&systemd) {
        eprintln!("skipped: gdbus can't reach the service manager here");
        return;
    }
    let f = Fixture::new("keyring-proxy");
    let helper = |script: &str, keyring: bool| {
        let mut command = Command::new(std::env::current_exe().expect("test binary"));
        command
            .args(["--exact", "exec_helper", "--nocapture", "--test-threads=1"])
            .env(HELPER_PROJECT, &f.project)
            .env(HELPER_SCRIPT, script)
            .env(HELPER_HIDE, &runtime);
        if keyring {
            command.env(HELPER_KEYRING, "1");
        }
        command
    };
    let output = |mut command: Command| {
        let out = command.output().expect("helper");
        (
            out.status.success(),
            format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)),
        )
    };
    let inside = |script: &str| output(helper(script, true));
    let (ok, out) = inside(&systemd);
    assert!(!ok, "reached the service manager: {out}");
    let (ok, out) =
        inside("gdbus call --session -d org.freedesktop.DBus -o /org/freedesktop/DBus -m org.freedesktop.DBus.GetId");
    assert!(ok, "the bus is out of reach: {out}");
    if outside(&secrets) {
        let (ok, out) = inside(&secrets);
        assert!(ok, "the secret store is out of reach: {out}");
    } else {
        eprintln!("no secret store answers here: only the service manager's refusal was checked");
    }
    // Another tree, which didn't ask for the keyring, finds no proxy while this one's runs.
    let mut asking = helper("sleep 3", true).spawn().expect("helper");
    let proxies = || {
        fs::read_dir(&runtime)
            .expect("runtime")
            .flatten()
            .any(|e| e.file_name().to_string_lossy().starts_with("codync-keyring-"))
    };
    let deadline = Instant::now() + Duration::from_secs(5);
    while !proxies() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(proxies(), "the proxy never started");
    let (ok, out) = output(helper(
        &format!("ls -d /tmp/codync-keyring-* {}/codync-keyring-* 2>/dev/null", runtime.display()),
        false,
    ));
    asking.wait().expect("helper");
    assert!(!ok, "another tree found the keyring proxy: {out}");
}

/// [`codync_sandbox::wrap`] refuses the keyring under bubblewrap instead of dropping it: only `exec` runs its proxy.
#[cfg(target_os = "linux")]
#[test]
fn wrap_refuses_the_keyring_under_bubblewrap() {
    if !bubblewrap() {
        return;
    }
    let mut policy = Policy::read_only();
    policy.keyring = true;
    assert!(wrap(&policy, &["/bin/true".into()]).is_err(), "wrap dropped the keyring");
}
