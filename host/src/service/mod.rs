//! Platform glue: data dir, background service install (launchd / systemd /
//! the Windows Run key, in `unix.rs` and `windows.rs`),
//! keeping the machine awake during turns, pairing addresses, and the Claude
//! Code status line we route through the host.
//!
//! Everything here is blocking (`std::fs`, `std::process`): async callers go
//! through `spawn_blocking`.

use anyhow::{Context, Result};
use base64::{Engine as _, engine::general_purpose::STANDARD as B64};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

mod addresses;
pub use addresses::{addresses, interface_addresses, is_tailscale, public_addresses};
pub mod bind;

#[cfg(unix)]
mod unix;
#[cfg(unix)]
pub use unix::{install, installed, require_executable, set_login_start, start, started_by_service, stop, uninstall};
#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::{
    install, installed, require_executable, set_login_start, start, started_by_service, stop, uninstall,
};

static BINARY_IDENTITY: OnceLock<(String, String)> = OnceLock::new();

/// Snapshot before serving: reading the path again after an update would identify
/// the replacement on disk rather than this running process.
pub fn capture_binary_identity() -> Result<()> {
    let exe = current_exe()?;
    let mut hash = String::with_capacity(64);
    for byte in Sha256::digest(std::fs::read(&exe)?) {
        write!(hash, "{byte:02x}")?;
    }
    let _ = BINARY_IDENTITY.set((exe.to_string_lossy().into_owned(), hash));
    Ok(())
}

/// This binary's resolved path, in the form other programs print it: Windows'
/// `canonicalize` adds a `\\?\` prefix that the apps' paths and shells don't have.
pub fn current_exe() -> std::io::Result<PathBuf> {
    let exe = std::env::current_exe()?.canonicalize()?;
    Ok(match exe.to_str().and_then(|p| p.strip_prefix(r"\\?\")) {
        Some(plain) if cfg!(windows) => PathBuf::from(plain),
        _ => exe,
    })
}

/// Opens a link or file with this computer's default app for it (a web page: the browser). Whether it started.
pub fn open(target: &std::ffi::OsStr) -> bool {
    let mut command = if cfg!(windows) {
        let mut c = Command::new("rundll32");
        c.arg("url.dll,FileProtocolHandler");
        c
    } else {
        Command::new(if cfg!(target_os = "macos") { "open" } else { "xdg-open" })
    };
    let opener = command.arg(target).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
    // Waited for, so the host, which runs for days, keeps no exited opener around.
    opener.map(|mut opener| std::thread::spawn(move || opener.wait())).is_ok()
}

pub fn binary_identity() -> Option<&'static (String, String)> {
    BINARY_IDENTITY.get()
}

/// How long a stopping host may take: its bots get 5 s, then its agents and dev servers up to 10 s to end by themselves
/// and 15 s to end from their leaves up (`codync_agent::acp`, `codync_agent::process`), then its analytics are sent (3 s). launchd
/// waits as long before it kills the host (`ExitTimeOut`), which would leave its agents running.
const HOST_EXIT: Duration = Duration::from_secs(40);

/// Do not claim a restart succeeded while an old daemon still holds the data.
fn wait_for_host_exit() -> Result<()> {
    // A moment past launchd's kill.
    let deadline = Instant::now() + HOST_EXIT + Duration::from_secs(5);
    loop {
        match lock_host() {
            Ok(lock) => {
                drop(lock);
                return Ok(());
            }
            Err(error) if Instant::now() >= deadline => {
                return Err(error.context("old host did not exit; stop any manually started host before reinstalling"));
            }
            Err(_) => std::thread::sleep(Duration::from_millis(100)),
        }
    }
}

/// Once this host's own service has stopped, `port` must be free: another program on it (another
/// user's Codync host, say) leaves the new service failing to start while `install` said it was started.
/// Loopback is tried too: every local client dials it, and on macOS a wildcard bind succeeds beside a
/// listener on `127.0.0.1` alone.
fn ensure_port_free(port: u16) -> Result<()> {
    for addr in [bind::load()?, std::net::Ipv4Addr::LOCALHOST.into()] {
        std::net::TcpListener::bind((addr, port)).map_err(|e| {
            anyhow::anyhow!(
                "port {port} is taken by another program ({e}), such as another user's Codync host: install on a free port with `codync-host install --port <port>` and open it with `codync-host tui --port <port>`"
            )
        })?;
    }
    Ok(())
}

pub const DEFAULT_PORT: u16 = crate::environment::Environment::current().port();
/// Marker between our command and a wrapped user status line.
const STATUSLINE_MARK: &str = " statusline --";
/// What follows [`STATUSLINE_MARK`] in the current form (`--command=<one quoted word>`); without it the
/// rest is an older unquoted wrap. A host older than this form restores `command=…` verbatim on uninstall.
const STATUSLINE_COMMAND: &str = "command=";

/// The user's home. Codync can't do anything useful without one, so its absence is fatal.
pub(crate) fn home() -> PathBuf {
    dirs::home_dir().expect("HOME must be set: Codync keeps its data and agent settings there")
}

#[cfg(not(test))]
pub fn data_dir() -> PathBuf {
    std::env::var_os("CODYNC_HOME")
        .map_or_else(|| home().join(crate::environment::Environment::current().data_folder()), PathBuf::from)
}

/// Unit tests never see a real host's data, not even the folder `CODYNC_HOME` names (a bot's shell names its host's):
/// tests that start a hub run its start-up clean-up, which deletes files.
#[cfg(test)]
pub fn data_dir() -> PathBuf {
    std::env::temp_dir().join(format!("codync-unit-{}", std::process::id()))
}

fn create_parent(file: &Path) -> Result<()> {
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent).with_context(|| format!("creating {}", parent.display()))?;
    }
    Ok(())
}

/// Held by the daemon for its entire lifetime. OS advisory locks are released
/// after a crash, so a stale lock file never prevents recovery.
pub fn lock_host() -> Result<std::fs::File> {
    let path = data_dir().join("host.lock");
    create_parent(&path)?;
    let file = std::fs::OpenOptions::new().create(true).truncate(false).read(true).write(true).open(path)?;
    fs2::FileExt::try_lock_exclusive(&file)
        .context("another codync-host is already running for this data directory")?;
    Ok(file)
}

/// Holds a sleep inhibitor while any bot is working.
#[derive(Default)]
pub struct KeepAwake(Option<Child>);

impl KeepAwake {
    pub fn set(&mut self, on: bool) {
        match (on, self.0.is_some()) {
            (true, false) => {
                let pid = std::process::id().to_string();
                let child = if cfg!(target_os = "macos") {
                    Command::new("caffeinate").args(["-i", "-w", &pid]).stdout(Stdio::null()).spawn()
                } else if cfg!(windows) {
                    // The request lasts as long as the PowerShell holding it.
                    let script = format!(
                        "$k = Add-Type -Name P -Namespace W -PassThru -MemberDefinition '[DllImport(\"kernel32.dll\")] public static extern uint SetThreadExecutionState(uint f);'; $null = $k::SetThreadExecutionState(0x80000001); Wait-Process -Id {pid}"
                    );
                    let utf16: Vec<u8> = script.encode_utf16().flat_map(u16::to_le_bytes).collect();
                    Command::new("powershell")
                        .args(["-NoProfile", "-NonInteractive", "-EncodedCommand", &B64.encode(utf16)])
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .spawn()
                } else {
                    Command::new("systemd-inhibit")
                        .args([
                            "--what=sleep:idle",
                            "--who=Codync",
                            "--why=A bot is working or a routine is scheduled",
                            "--mode=block",
                            "sleep",
                            "infinity",
                        ])
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .spawn()
                };
                self.0 = child
                    .map_err(|error| tracing::warn!(error = format!("{error:#}"), "can't keep the machine awake"))
                    .ok();
            }
            (false, true) => {
                if let Some(mut c) = self.0.take() {
                    let _ = c.kill();
                    let _ = c.wait();
                }
            }
            _ => {}
        }
    }
}

pub fn host_name() -> String {
    let n = gethostname::gethostname().to_string_lossy().into_owned();
    n.trim_end_matches(".local").to_owned()
}

/// What the computer is, so phones can draw the right icon (Linux gets its penguin;
/// Windows counts as a desktop; a Codync Cloud computer, its cloud).
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Device {
    Laptop,
    MacMini,
    MacStudio,
    IMac,
    MacPro,
    Desktop,
    Linux,
    Cloud,
}

/// Detected once; on macOS from `system_profiler`'s model name.
pub fn device() -> Device {
    static DEVICE: OnceLock<Device> = OnceLock::new();
    *DEVICE.get_or_init(|| {
        if cfg!(windows) {
            return Device::Desktop;
        }
        if !cfg!(target_os = "macos") {
            return Device::Linux;
        }
        let out = Command::new("system_profiler").args(["SPHardwareDataType", "-json"]).output();
        let json: Value = out.ok().and_then(|o| serde_json::from_slice(&o.stdout).ok()).unwrap_or_default();
        mac_device(json["SPHardwareDataType"][0]["machine_name"].as_str().unwrap_or_default())
    })
}

fn mac_device(machine_name: &str) -> Device {
    match machine_name {
        n if n.starts_with("MacBook") => Device::Laptop,
        "Mac mini" => Device::MacMini,
        "Mac Studio" => Device::MacStudio,
        "iMac" | "iMac Pro" => Device::IMac,
        "Mac Pro" => Device::MacPro,
        _ => Device::Desktop,
    }
}

/// RFC 3986 percent-encoding of everything but unreserved characters.
fn pct(s: &str) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(b));
        } else {
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

/// What the pairing QR carries (spec §4.1): the signing key and a one-time code, no secrets
/// that outlive the code. The X-Wing box key (1.6 KB) comes over the channel instead.
pub struct PairingQr<'a> {
    pub name: &'a str,
    pub computer_id: &'a str,
    pub sign_key: &'a str,
    pub code: &'a str,
    pub urls: &'a [String],
    pub cloud: Option<&'a str>,
}

pub fn pairing_url(q: &PairingQr) -> String {
    let mut url = format!(
        "{}://pair?v=4&name={}&id={}&sk={}&code={}&urls={}",
        crate::environment::Environment::current().url_scheme(),
        pct(q.name),
        q.computer_id,
        q.sign_key,
        q.code,
        pct(&q.urls.join(","))
    );
    if let Some(cloud) = q.cloud {
        url.push_str("&cloud=");
        url.push_str(&pct(cloud));
    }
    url
}

fn read_settings(settings: &Path) -> Result<Option<Value>> {
    match std::fs::read_to_string(settings) {
        Ok(text) => Ok(Some(serde_json::from_str(&text).context("parsing Claude settings")?)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e).with_context(|| format!("reading {}", settings.display())),
    }
}

fn write_settings(settings: &Path, v: &Value) -> Result<()> {
    create_parent(settings)?;
    std::fs::write(settings, serde_json::to_string_pretty(v)? + "\n")
        .with_context(|| format!("writing {}", settings.display()))
}

/// Routes Claude Code's status line through `codync-host statusline` so usage
/// limits reach the host locally. An existing status line keeps working: it is
/// wrapped as one quoted word (`codync-host statusline --command='<original>'`), so
/// Claude Code's shell hands it over intact and the host runs it through a shell
/// once, and it is restored on uninstall.
pub fn ensure_statusline(settings: &Path) -> Result<bool> {
    let mut v = read_settings(settings)?.unwrap_or_else(|| json!({}));
    let current = v["statusLine"]["command"].as_str().map(str::to_owned);
    if v.get("statusLine").is_some() && current.is_none() {
        return Ok(false); // not a command status line; leave it alone
    }
    let exe = format!("'{}'", current_exe()?.to_string_lossy());
    let ours = format!("{exe} statusline");
    // Ours (maybe from a host binary that moved, or in the older unquoted form) gets re-pointed.
    let original = current.as_deref().map(|cmd| unwrap_statusline(cmd).unwrap_or_else(|| cmd.to_owned()));
    let command = match original.filter(|o| !o.trim().is_empty()) {
        Some(original) => {
            let word = shlex::try_quote(&original).context("the status line command holds a NUL")?;
            format!("{exe}{STATUSLINE_MARK}{STATUSLINE_COMMAND}{word}")
        }
        None => ours,
    };
    if current.as_deref() == Some(command.as_str()) {
        return Ok(false);
    }
    v["statusLine"] = json!({"type": "command", "command": command});
    write_settings(settings, &v)?;
    Ok(true)
}

/// [`ensure_statusline`] for a status line we already wrap (a host that moved, or an older form),
/// so an update picks up the current form; a status line the user took back stays theirs.
pub fn refresh_statusline(settings: &Path) -> Result<bool> {
    let ours = read_settings(settings)?
        .is_some_and(|v| v["statusLine"]["command"].as_str().is_some_and(|cmd| unwrap_statusline(cmd).is_some()));
    if ours { ensure_statusline(settings) } else { Ok(false) }
}

/// Undoes [`ensure_statusline`].
pub fn restore_statusline(settings: &Path) -> Result<()> {
    let Some(mut v) = read_settings(settings)? else { return Ok(()) };
    let Some(cmd) = v["statusLine"]["command"].as_str().map(str::to_owned) else { return Ok(()) };
    match unwrap_statusline(&cmd) {
        None => return Ok(()),
        Some(original) if original.is_empty() => {
            if let Some(root) = v.as_object_mut() {
                root.remove("statusLine");
            }
        }
        Some(original) => v["statusLine"]["command"] = original.into(),
    }
    write_settings(settings, &v)
}

/// The command our wrapper wraps (empty when it wraps nothing), or `None`
/// when `cmd` isn't ours.
fn unwrap_statusline(cmd: &str) -> Option<String> {
    // Ours always starts with the quoted host path followed by ` statusline`: this host, or one that moved.
    let (program, _) = cmd.strip_prefix('\'')?.split_once("' statusline")?;
    let program = Path::new(program);
    let named = program.file_name().is_some_and(|name| name == "codync-host" || name == "codync-host.exe");
    if !named && current_exe().ok().as_deref() != Some(program) {
        return None;
    }
    let Some((_, rest)) = cmd.split_once(STATUSLINE_MARK) else { return Some(String::new()) };
    Some(match rest.strip_prefix(STATUSLINE_COMMAND) {
        Some(word) => shlex::split(word).map_or_else(|| word.to_owned(), |words| words.join(" ")),
        // The older unquoted form holds the original verbatim.
        None => rest.trim().to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_settings(contents: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("codync-settings-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("settings.json");
        std::fs::write(&f, contents).unwrap();
        f
    }

    fn read(f: &Path) -> Value {
        serde_json::from_str(&std::fs::read_to_string(f).unwrap()).unwrap()
    }

    /// The test runners give tests an empty home of their own (`tools/temp-home.mjs`), so no test reads or writes the
    /// real `~/.codync`, the agents' logins or `~/.ssh`. Windows resolves the home without `HOME`, so it is checked
    /// on Unix (docs/guides/test-stack.md#tests-never-see-the-real-home).
    #[cfg(unix)]
    #[test]
    fn tests_run_in_a_temporary_home() {
        let temp = std::env::var_os("CODYNC_TEST_HOME").filter(|t| !t.is_empty());
        assert!(
            temp.is_some() && dirs::home_dir().map(PathBuf::into_os_string) == temp,
            "host tests ran in the real home folder ({:?}): run them through `node ../tools/temp-home.mjs cargo nextest run …`",
            dirs::home_dir()
        );
    }

    #[test]
    fn install_refuses_a_port_another_program_holds() {
        let held = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = held.local_addr().unwrap().port();
        assert!(ensure_port_free(port).unwrap_err().to_string().contains("--port"));
        drop(held);
        // Linux 7 frees a closed listener's port a moment after the close returns.
        let deadline = Instant::now() + Duration::from_secs(5);
        while let Err(e) = ensure_port_free(port) {
            assert!(Instant::now() < deadline, "{e:#}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn unit_tests_keep_out_of_the_real_data_folder() {
        assert!(!data_dir().starts_with(home()), "{}", data_dir().display());
    }

    /// A bot's shell names its host's data folder in `CODYNC_HOME`: unit tests run from there leave it alone.
    #[test]
    fn unit_tests_leave_the_folder_codync_home_names_alone() {
        let named = std::env::temp_dir().join(format!("codync-named-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&named).unwrap();
        let run = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "service::tests::writes_its_data_folder", "--ignored", "--test-threads=1"])
            .env("CODYNC_HOME", &named)
            .output()
            .unwrap();
        let out = String::from_utf8_lossy(&run.stdout);
        assert!(run.status.success() && out.contains("1 passed"), "{out}{}", String::from_utf8_lossy(&run.stderr));
        let touched: Vec<_> = std::fs::read_dir(&named).unwrap().map(|e| e.unwrap().file_name()).collect();
        std::fs::remove_dir_all(&named).unwrap();
        assert!(touched.is_empty(), "a unit test wrote {touched:?} into the folder CODYNC_HOME names");
    }

    #[test]
    #[ignore = "run by unit_tests_leave_the_folder_codync_home_names_alone"]
    fn writes_its_data_folder() {
        std::fs::create_dir_all(data_dir().join("bots")).unwrap();
    }

    #[test]
    fn mac_models_map_to_devices() {
        assert_eq!(mac_device("MacBook Pro"), Device::Laptop);
        assert_eq!(mac_device("MacBook Air"), Device::Laptop);
        assert_eq!(mac_device("Mac mini"), Device::MacMini);
        assert_eq!(mac_device("Mac Studio"), Device::MacStudio);
        assert_eq!(mac_device("iMac"), Device::IMac);
        assert_eq!(mac_device(""), Device::Desktop);
        assert_eq!(serde_json::to_value(Device::MacMini).unwrap(), "macmini");
    }

    #[test]
    fn pairing_url_is_escaped() {
        let urls = ["http://100.1.2.3:19222".to_owned(), "http://a:1".to_owned()];
        let mut q = PairingQr {
            name: "Kevin's Mac",
            computer_id: "cid",
            sign_key: "sk",
            code: "c0de",
            urls: &urls,
            cloud: None,
        };
        assert_eq!(
            pairing_url(&q),
            format!(
                "{}://pair?v=4&name=Kevin%27s%20Mac&id=cid&sk=sk&code=c0de&urls=http%3A%2F%2F100.1.2.3%3A19222%2Chttp%3A%2F%2Fa%3A1",
                crate::environment::Environment::current().url_scheme()
            )
        );
        q.cloud = Some("https://cloud.example");
        assert!(pairing_url(&q).ends_with("&cloud=https%3A%2F%2Fcloud.example"));
    }

    #[test]
    fn statusline_wraps_and_restores() {
        let f = temp_settings(r#"{"statusLine":{"type":"command","command":"sh ~/mine.sh"}}"#);
        assert!(ensure_statusline(&f).unwrap());
        assert!(!ensure_statusline(&f).unwrap(), "idempotent");
        assert!(read(&f)["statusLine"]["command"].as_str().unwrap().ends_with("statusline --command='sh ~/mine.sh'"));
        let stale = r#"{"statusLine":{"type":"command","command":"'/gone/codync-host' statusline -- sh ~/mine.sh"}}"#;
        std::fs::write(&f, stale).unwrap();
        assert!(ensure_statusline(&f).unwrap(), "re-points a moved host");
        let cmd = read(&f)["statusLine"]["command"].as_str().unwrap().to_owned();
        assert!(!cmd.contains("/gone/") && cmd.ends_with("statusline --command='sh ~/mine.sh'"));
        restore_statusline(&f).unwrap();
        assert_eq!(read(&f)["statusLine"]["command"], "sh ~/mine.sh");
    }

    #[test]
    fn an_unquoted_wrap_gets_quoted() {
        let ours = format!("'{}' statusline", current_exe().unwrap().to_string_lossy());
        let settings = |command: &str| json!({"statusLine": {"type": "command", "command": command}}).to_string();
        // An older wrap whose original is one quoted word keeps its quotes.
        for (original, quoted) in [("sh ~/mine.sh", "'sh ~/mine.sh'"), ("'/a b/s.sh'", r#""'/a b/s.sh'""#)] {
            let f = temp_settings(&settings(&format!("{ours} -- {original}")));
            assert!(refresh_statusline(&f).unwrap());
            assert_eq!(read(&f)["statusLine"]["command"], format!("{ours} --command={quoted}"));
            restore_statusline(&f).unwrap();
            assert_eq!(read(&f)["statusLine"]["command"], original);
        }
        let f = temp_settings(&settings(&ours));
        assert!(!ensure_statusline(&f).unwrap(), "wraps nothing");
        restore_statusline(&f).unwrap();
        assert!(read(&f).get("statusLine").is_none());
        let f = temp_settings(&settings("sh ~/mine.sh"));
        assert!(!refresh_statusline(&f).unwrap(), "the user's own line stays theirs");
        // Also one that only looks like ours: another program's `statusline`.
        let f = temp_settings(&settings("'/usr/local/bin/my-helper' statusline"));
        assert!(!refresh_statusline(&f).unwrap());
        restore_statusline(&f).unwrap();
        assert_eq!(read(&f)["statusLine"]["command"], "'/usr/local/bin/my-helper' statusline");
    }

    /// Runs the settings command the way Claude Code does (one shell), with the host
    /// replaced by `printf` to capture its argv, parsed and joined as `Sub::Statusline` does.
    #[cfg(unix)]
    fn run_statusline(cmd: &str) -> String {
        let exe = format!("'{}'", current_exe().unwrap().to_string_lossy());
        let args = cmd.strip_prefix(&exe).expect("our wrapper");
        let out = codync_agent::shell::line(&format!("printf '%s\\0' {args}")).std().output().unwrap();
        let printed = String::from_utf8(out.stdout).unwrap();
        let cli = <crate::Cli as clap::Parser>::try_parse_from(
            std::iter::once("codync-host").chain(printed.split_terminator('\0')),
        )
        .unwrap();
        let Some(crate::Sub::Statusline { command, wrapped, .. }) = cli.cmd else { panic!("not statusline") };
        let out = codync_agent::shell::line(&command.unwrap_or_else(|| wrapped.join(" "))).std().output().unwrap();
        String::from_utf8(out.stdout).unwrap()
    }

    #[cfg(unix)]
    #[test]
    fn a_wrapped_status_line_keeps_its_shell_quoting() {
        for original in ["printf '%s|' 'a b' c", r#"/bin/sh -c 'X="a  b"; printf "%s|" "$X"' && printf ok"#] {
            let expected = codync_agent::shell::line(original).std().output().unwrap();
            let f = temp_settings(&json!({"statusLine": {"type": "command", "command": original}}).to_string());
            ensure_statusline(&f).unwrap();
            let cmd = read(&f)["statusLine"]["command"].as_str().unwrap().to_owned();
            assert_eq!(run_statusline(&cmd), String::from_utf8(expected.stdout).unwrap(), "{cmd}");
            restore_statusline(&f).unwrap();
            assert_eq!(read(&f)["statusLine"]["command"], original);
        }
    }
}
