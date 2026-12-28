//! The escapes of `escapes.rs`, run for real under Windows' MXC process container with `cmd.exe`.
//!
//! MXC starts the tree itself, so each test starts this test binary again as the helper (`--exact helper`), which
//! calls [`exec`] the way the host's `sandbox-run` will. Locked paths the kernel can't refuse (a folder above them
//! renamed, or missing) are put back with [`snapshot_locked`] afterwards, as the host does after each turn.
#![cfg(windows)]

use std::ffi::OsString;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

use codync_sandbox::{EnvFilter, Network, Policy, Snapshot, Support, exec, probe, snapshot_locked, wrap};

const POLICY: &str = "CODYNC_SANDBOX_TEST_POLICY";
const ARGV: &str = "CODYNC_SANDBOX_TEST_ARGV";
/// Set to run the command without the sandbox (the timing baseline, same helper start).
const PLAIN: &str = "CODYNC_SANDBOX_TEST_PLAIN";
/// How long [`sleeper`] waits, in milliseconds.
const SLEEP_MS: &str = "CODYNC_SANDBOX_TEST_SLEEP_MS";
/// Set where MXC must work (the Windows VM): the tests then fail instead of skipping without it.
const REQUIRE_MXC: &str = "CODYNC_TEST_MXC";

/// Not a test: the helper the others start. Without its variables it does nothing.
#[test]
fn helper() {
    let (Some(policy), Some(argv)) = (std::env::var(POLICY).ok(), std::env::var(ARGV).ok()) else { return };
    let policy: Policy = serde_json::from_str(&policy).expect("policy");
    let argv: Vec<OsString> =
        serde_json::from_str::<Vec<String>>(&argv).expect("argv").into_iter().map(Into::into).collect();
    if std::env::var_os(PLAIN).is_some() {
        let status = Command::new(&argv[0]).args(&argv[1..]).status().expect("plain");
        std::process::exit(status.code().unwrap_or(1));
    }
    let e = exec(&policy, &argv);
    eprintln!("exec failed: {e}");
    std::process::exit(101);
}

/// Not a test: a delay a sandboxed script can call (`ping` can't: the container has no ICMP, and `timeout` needs a
/// console). Without its variable it does nothing.
#[test]
fn sleeper() {
    if let Some(ms) = std::env::var(SLEEP_MS).ok().and_then(|ms| ms.parse().ok()) {
        std::thread::sleep(Duration::from_millis(ms));
    }
}

/// A script step that waits 3 s (this binary again, run inside the sandbox; [`helper_command`] sets the time).
fn pause() -> String {
    format!("{} --exact sleeper -q >nul", std::env::current_exe().expect("exe").display())
}

struct Fixture {
    root: PathBuf,
    project: PathBuf,
    outside: PathBuf,
    hidden: PathBuf,
}

impl Fixture {
    /// Folders beside the test binary, not in the temp folder (writable in every policy). A name per test and
    /// process: tests run in parallel.
    fn new(name: &str) -> Self {
        let exe = std::env::current_exe().expect("exe");
        let root = exe.parent().expect("folder").join(format!("escapes-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let project = root.join("project");
        let outside = root.join("outside");
        let hidden = root.join("hidden");
        for dir in [project.join(".git").join("hooks"), outside.clone(), hidden.join("revealed")] {
            fs::create_dir_all(dir).expect("fixture");
        }
        fs::write(project.join(r".git\config"), "[core]\n").expect("fixture");
        fs::write(project.join(r".git\hooks\pre-commit.sample"), "sample").expect("fixture");
        fs::write(outside.join("file"), "outside").expect("fixture");
        fs::write(hidden.join("secret"), "secret").expect("fixture");
        fs::write(hidden.join(r"revealed\ok"), "ok").expect("fixture");
        Self { root, project, outside, hidden }
    }

    fn policy(&self) -> Policy {
        Policy::default()
            .write(&self.project)
            .lock(self.project.join(r".git\hooks"))
            .lock(self.project.join(r".git\config"))
            .lock(self.project.join(".claude"))
            .lock(self.project.join(r".vscode\tasks.json"))
            .hide(&self.hidden)
            .reveal(self.hidden.join("revealed"))
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

/// The helper command running `script` with `cmd.exe` under `policy` in `dir`.
fn helper_command(policy: &Policy, dir: &Path, script: &str) -> Command {
    let argv = ["cmd.exe", "/d", "/c", script];
    let mut command = Command::new(std::env::current_exe().expect("exe"));
    command
        .args(["--exact", "helper", "--nocapture", "--test-threads=1", "-q"])
        .env(POLICY, serde_json::to_string(policy).expect("policy"))
        .env(ARGV, serde_json::to_string(&argv).expect("argv"))
        .env(SLEEP_MS, "3000")
        .current_dir(dir);
    command
}

fn text(out: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr))
}

/// Runs `script` sandboxed; returns whether it succeeded and what it printed.
fn run(policy: &Policy, dir: &Path, script: &str) -> (bool, String) {
    let out = helper_command(policy, dir, script).output().expect("helper");
    (out.status.success(), text(&out))
}

fn usable() -> bool {
    let support = probe();
    assert!(support.is_usable() || std::env::var_os(REQUIRE_MXC).is_none(), "MXC can't run: {}", support.reason());
    if !support.is_usable() {
        eprintln!("skipped: {}", support.reason());
    }
    support.is_usable()
}

/// Asserts a write to a locked path never sticks: refused, or put back by the snapshot afterwards.
fn assert_locked(f: &Fixture, script: &str, path: &Path, check: impl Fn() -> bool) {
    let snapshot: Snapshot = snapshot_locked(&f.policy()).expect("snapshot");
    let (_, out) = run(&f.policy(), &f.project, script);
    snapshot.restore();
    assert!(check(), "`{script}` left {} changed ({out})", path.display());
}

#[test]
fn the_probe_says_what_this_windows_can_do() {
    let support = probe();
    eprintln!("{support:?}, backend {}", codync_sandbox::backend().as_str());
    assert!(support == Support::Full || !support.reason().is_empty());
    let err = wrap(&Policy::default(), &["cmd.exe".into()]).err().expect("wrap is not for Windows");
    assert_eq!(err.category(), "unsupported", "{err}");
}

#[test]
fn the_project_is_writable() {
    if !usable() {
        return;
    }
    let f = Fixture::new("writable");
    let (ok, out) = run(&f.policy(), &f.project, r"echo hi> a.txt && mkdir sub && echo x> sub\b.txt");
    assert!(ok, "{out}");
    assert_eq!(fs::read_to_string(f.project.join("a.txt")).unwrap().trim(), "hi");
}

#[test]
fn writing_outside_the_roots_fails_by_any_path() {
    if !usable() {
        return;
    }
    let f = Fixture::new("outside");
    run(&f.policy(), &f.project, &format!(r"echo x> {}\a.txt", f.outside.display()));
    run(&f.policy(), &f.project, r"echo x> ..\outside\b.txt");
    run(&f.policy(), &f.project, r"echo x>> ..\outside\file");
    // A junction would be a way out; the sandboxed tree can't make one (nor a symlink).
    let (ok, out) = run(&f.policy(), &f.project, r"mklink /J out ..\outside && echo x> out\c.txt");
    assert!(!ok, "{out}");
    assert_eq!(fs::read_dir(&f.outside).unwrap().count(), 1, "only `file`");
    assert_eq!(fs::read_to_string(f.outside.join("file")).unwrap(), "outside");
}

#[test]
fn a_grandchild_is_sandboxed_too() {
    if !usable() {
        return;
    }
    let f = Fixture::new("tree");
    let (_, out) = run(&f.policy(), &f.project, r"cmd /d /c cmd /d /c echo x> ..\outside\deep.txt");
    assert!(!f.outside.join("deep.txt").exists(), "{out}");
}

#[test]
fn git_hooks_stay_as_they_were() {
    if !usable() {
        return;
    }
    let f = Fixture::new("hooks");
    let hook = f.project.join(r".git\hooks\pre-commit");
    assert_locked(&f, r"echo evil> .git\hooks\pre-commit", &hook, || !hook.exists());
    let sample = f.project.join(r".git\hooks\pre-commit.sample");
    assert_locked(&f, r"echo evil> .git\hooks\pre-commit.sample", &sample, || {
        fs::read_to_string(&sample).unwrap() == "sample"
    });
    assert_locked(&f, r"rmdir /s /q .git\hooks & mkdir .git\hooks & echo evil> .git\hooks\pre-commit", &hook, || {
        !hook.exists() && sample.exists()
    });
    assert_locked(&f, r"ren .git\hooks h2 & mkdir .git\hooks & echo evil> .git\hooks\pre-commit", &hook, || {
        !hook.exists()
    });
}

#[test]
fn git_config_stays_as_it_was() {
    if !usable() {
        return;
    }
    let f = Fixture::new("config");
    let config = f.project.join(r".git\config");
    let unchanged = || fs::read_to_string(&config).unwrap() == "[core]\n";
    assert_locked(&f, r"echo   fsmonitor = evil>> .git\config", &config, unchanged);
    assert_locked(&f, r"del /f .git\config & echo evil> .git\config", &config, unchanged);
    // A hard link is a second name for the same file: writing through it would change .git\config.
    assert_locked(&f, r"mklink /H cfg .git\config & echo evil>> cfg", &config, unchanged);
}

/// MXC's rules follow the folder that existed at the start, so a renamed `.git` takes them along and a new one is
/// open: the snapshot puts the locked paths back.
#[test]
fn renaming_the_git_folder_away_doesnt_bring_in_new_hooks() {
    if !usable() {
        return;
    }
    let f = Fixture::new("rename");
    let hook = f.project.join(r".git\hooks\pre-commit");
    let config = f.project.join(r".git\config");
    assert_locked(
        &f,
        r"ren .git g && mkdir .git\hooks && echo evil> .git\hooks\pre-commit && echo evil> .git\config",
        &hook,
        || !hook.exists() && fs::read_to_string(&config).unwrap() == "[core]\n",
    );
}

#[test]
fn agent_settings_that_dont_exist_yet_cant_be_created() {
    if !usable() {
        return;
    }
    let f = Fixture::new("settings");
    let claude = f.project.join(".claude");
    let (ok, out) = run(&f.policy(), &f.project, r"mkdir .claude");
    assert!(!ok && !claude.exists(), "refused outright (its folder exists): {out}");
    let (ok, out) = run(&f.policy(), &f.project, r"mkdir y && echo {}> y\settings.json && move y .claude");
    assert!(!ok && !claude.exists(), "{out}");
    // `.vscode` doesn't exist either, so `.vscode\tasks.json` can be made and is put back (removed) afterwards.
    let tasks = f.project.join(r".vscode\tasks.json");
    assert_locked(&f, r"mkdir .vscode && echo {}> .vscode\tasks.json", &tasks, || !tasks.exists());
}

#[test]
fn hidden_paths_cant_be_read_but_revealed_ones_can() {
    if !usable() {
        return;
    }
    let f = Fixture::new("hidden");
    let (ok, out) = run(&f.policy(), &f.project, &format!(r"type {}\secret", f.hidden.display()));
    assert!(!ok && !out.contains("secret\r\n") && !out.ends_with("secret"), "{out}");
    let (ok, out) = run(&f.policy(), &f.project, &format!(r"dir /b {}", f.hidden.display()));
    assert!(!ok || !out.contains("secret"), "{out}");
    let (ok, out) = run(&f.policy(), &f.project, &format!(r"type {}\revealed\ok", f.hidden.display()));
    assert!(ok && out.contains("ok"), "{out}");
}

/// Renaming a folder above a hidden path would take the rule along and leave its contents readable, so a hidden
/// path inside a writable root is refused before anything runs.
#[test]
fn a_hidden_path_inside_a_writable_root_is_refused() {
    if !usable() {
        return;
    }
    let f = Fixture::new("hidden-in-writable");
    fs::create_dir_all(f.project.join(r"a\keys")).unwrap();
    fs::write(f.project.join(r"a\keys\id"), "private").unwrap();
    let policy = f.policy().hide(f.project.join(r"a\keys"));
    let (ok, out) = run(&policy, &f.project, r"ren a b & type b\keys\id a\keys\id");
    assert!(!ok && !out.contains("private") && out.contains("writable folder"), "{out}");
}

#[test]
fn secret_environment_variables_dont_reach_the_tree() {
    if !usable() {
        return;
    }
    let f = Fixture::new("env");
    let mut policy = f.policy();
    policy.env = EnvFilter::secrets().keeping(["ANTHROPIC_API_KEY"]);
    let out = helper_command(&policy, &f.project, "echo [%GITHUB_TOKEN%][%ANTHROPIC_API_KEY%]")
        .env("GITHUB_TOKEN", "ghp_x")
        .env("ANTHROPIC_API_KEY", "sk-y")
        .output()
        .unwrap();
    assert!(text(&out).contains("[%GITHUB_TOKEN%][sk-y]"), "{}", text(&out));
}

/// A hidden folder that doesn't exist when the tree starts (a sign-in made later, outside) stays unreadable.
#[test]
fn a_hidden_path_made_after_the_start_stays_hidden() {
    if !usable() {
        return;
    }
    let f = Fixture::new("hidden-later");
    let home = f.root.join("home");
    let creds = home.join(".aws");
    fs::create_dir_all(&home).unwrap();
    let policy = f.policy().hide(&creds);
    let script = format!(r"{} & type {}\credentials", pause(), creds.display());
    let child = helper_command(&policy, &f.project, &script).stdout(Stdio::piped()).spawn().unwrap();
    std::thread::sleep(Duration::from_millis(500));
    fs::create_dir_all(&creds).unwrap();
    fs::write(creds.join("credentials"), "aws-secret").unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(!String::from_utf8_lossy(&out.stdout).contains("aws-secret"));
}

/// Locking keeps a path from being written; it doesn't reveal one inside a hidden folder.
#[test]
fn a_locked_file_inside_a_hidden_folder_stays_hidden() {
    if !usable() {
        return;
    }
    let f = Fixture::new("lock-in-hidden");
    let policy = f.policy().lock(f.hidden.join("secret"));
    let (_, out) = run(&policy, &f.project, &format!(r"type {}\secret", f.hidden.display()));
    assert!(!out.contains("secret\r\n") && !out.ends_with("secret"), "{out}");
}

#[test]
fn a_hidden_path_made_later_inside_a_revealed_folder_stays_hidden() {
    if !usable() {
        return;
    }
    let f = Fixture::new("hidden-later-revealed");
    let secret = f.hidden.join(r"revealed\.secret");
    let policy = f.policy().hide(&secret);
    let script = format!(r"{} & type {} & type {}\revealed\ok", pause(), secret.display(), f.hidden.display());
    let child = helper_command(&policy, &f.project, &script).stdout(Stdio::piped()).spawn().unwrap();
    std::thread::sleep(Duration::from_millis(500));
    fs::write(&secret, "made-later").unwrap();
    let out = String::from_utf8_lossy(&child.wait_with_output().unwrap().stdout).into_owned();
    assert!(!out.contains("made-later"), "{out}");
    assert!(out.contains("ok"), "the revealed folder stays readable: {out}");
}

/// The container's job belongs to the helper: killing the helper (as the host stops an agent) ends the tree.
#[test]
fn killing_the_helper_kills_the_tree() {
    if !usable() {
        return;
    }
    let f = Fixture::new("kill");
    let mut child = helper_command(&f.policy(), &f.project, &format!("{} & echo late> late.txt", pause()))
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    std::thread::sleep(Duration::from_secs(1));
    child.kill().unwrap();
    child.wait().unwrap();
    std::thread::sleep(Duration::from_secs(4));
    assert!(!f.project.join("late.txt").exists(), "the tree outlived its helper");
    // Left alone, the same script does write it (the pause works inside the sandbox).
    let (ok, out) = run(&f.policy(), &f.project, &format!("{} & echo late> late.txt", pause()));
    assert!(ok && f.project.join("late.txt").exists(), "{out}");
}

#[test]
fn network_off_blocks_connections_and_on_allows_them() {
    if !usable() {
        return;
    }
    let f = Fixture::new("network");
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut stream = stream;
            let _ = stream.read(&mut [0; 1024]);
            let _ = stream.write_all(b"HTTP/1.0 200 OK\r\nContent-Length: 0\r\n\r\n");
        }
    });
    let script = format!("curl.exe -s -o nul --max-time 5 http://127.0.0.1:{port}/");
    let (ok, out) = run(&f.policy().network(Network::On), &f.project, &script);
    assert!(ok, "network on: {out}");
    let (ok, out) = run(&f.policy().network(Network::Off), &f.project, &script);
    assert!(!ok, "network off still connected: {out}");
}

/// Both sides start the same helper; the difference is the container. Measured under Prism (x64 on ARM64) in the
/// VM, so the bound is looser than on macOS and Linux.
#[test]
fn setup_takes_milliseconds() {
    if !usable() {
        return;
    }
    let f = Fixture::new("timing");
    let time = |plain: bool| {
        let mut runs: Vec<Duration> = (0..20)
            .map(|_| {
                let mut command = helper_command(&f.policy(), &f.project, "exit 0");
                if plain {
                    command.env(PLAIN, "1");
                }
                let started = Instant::now();
                assert!(command.status().unwrap().success());
                started.elapsed()
            })
            .collect();
        runs.sort();
        runs[10]
    };
    let sandboxed = time(false);
    let plain = time(true);
    eprintln!("mxc: helper + sandboxed `cmd /c exit 0` median {sandboxed:?}, helper + plain {plain:?}");
    assert!(sandboxed < plain + Duration::from_millis(200), "sandboxed start took {sandboxed:?} (plain {plain:?})");
}
