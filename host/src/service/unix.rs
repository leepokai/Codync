//! The background service on macOS (a launchd agent) and Linux (a systemd user unit).

use super::{create_parent, current_exe, data_dir, ensure_port_free, home, wait_for_host_exit};
use anyhow::{Context, Result, bail};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const LABEL: &str = crate::environment::Environment::current().service_label();
const UNIT: &str = crate::environment::Environment::current().systemd_unit();

/// Stops the installed job, preserving its configuration for a later start.
/// A manually started daemon is never mistaken for the service we own.
pub fn stop() -> Result<()> {
    if cfg!(target_os = "macos") {
        let _ = Command::new("launchctl")
            .args(["bootout", &format!("gui/{}/{LABEL}", current_uid())])
            .stderr(Stdio::null())
            .status()?;
    } else if installed() {
        run("systemctl", &["--user", "stop", UNIT])?;
    }
    wait_for_host_exit()
}

pub fn start() -> Result<()> {
    if cfg!(target_os = "macos") {
        run("launchctl", &["bootstrap", &format!("gui/{}", current_uid()), &launchd_plist().to_string_lossy()])
    } else {
        run("systemctl", &["--user", "start", UNIT])
    }
}

/// Whether launchd or systemd started this process as the installed service, not a terminal or
/// the desktop app's development run.
pub fn started_by_service() -> bool {
    if cfg!(target_os = "macos") {
        // launchd names the job; a process started from a terminal or an app has another name.
        std::env::var("XPC_SERVICE_NAME").is_ok_and(|name| name == LABEL)
    } else {
        // systemd (248+) names the service's main process; a shell inherits its terminal's.
        std::env::var("SYSTEMD_EXEC_PID").is_ok_and(|pid| pid == std::process::id().to_string())
    }
}

/// Refuse to replace one installation while restarting a service owned by another.
pub fn require_executable(expected: &Path) -> Result<()> {
    let configured = if cfg!(target_os = "macos") {
        PathBuf::from(
            plist_value(&launchd_plist(), "ProgramArguments.0").context("reading the installed host service")?,
        )
    } else {
        let unit = std::fs::read_to_string(systemd_unit())?;
        let command =
            unit.lines().find_map(|line| line.strip_prefix("ExecStart=")).context("service has no ExecStart")?;
        let args = shlex::split(command).context("invalid service ExecStart")?;
        let exe = args.first().context("service has no executable")?;
        PathBuf::from(exe.replace("%%", "%").replace("$$", "$"))
    };
    if configured.canonicalize()? != expected.canonicalize()? {
        bail!("the installed service runs another host binary; run that binary's update command");
    }
    Ok(())
}

fn launchd_plist() -> PathBuf {
    home().join(format!("Library/LaunchAgents/{LABEL}.plist"))
}

fn systemd_unit() -> PathBuf {
    dirs::config_dir().unwrap_or_else(|| home().join(".config")).join("systemd/user").join(UNIT)
}

/// The app whose bundle holds this binary (the Mac app ships it in `Contents/Resources`). launchd
/// names it in `AssociatedBundleIdentifiers` so macOS charges the host's Local Network access to that
/// app, which declares `NSLocalNetworkUsageDescription`; without it the request is denied unprompted.
fn app_bundle_id(exe: &Path) -> Option<String> {
    let app = exe.ancestors().find(|dir| dir.extension().is_some_and(|ext| ext == "app"))?;
    match plist_value(&app.join("Contents/Info.plist"), "CFBundleIdentifier") {
        Ok(id) if !id.is_empty() => Some(id),
        Ok(_) => None,
        Err(e) => {
            tracing::warn!(app = %app.display(), error = format!("{e:#}"), "no bundle id for AssociatedBundleIdentifiers");
            None
        }
    }
}

/// One value from a property list, read with `plutil`.
fn plist_value(file: &Path, key: &str) -> Result<String> {
    let output = Command::new("/usr/bin/plutil").args(["-extract", key, "raw", "-o", "-"]).arg(file).output()?;
    if !output.status.success() {
        bail!("{} has no {key}", file.display());
    }
    Ok(String::from_utf8(output.stdout)?.trim().to_owned())
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// One quoted systemd word: a PATH with spaces (WSL's `Program Files`) stays whole, and `%`
/// is never read as a specifier. `ExecStart` also expands `$`, so it is doubled there.
fn systemd_quote(s: &str, exec: bool) -> String {
    let s = s.replace('\\', "\\\\").replace('"', "\\\"").replace('%', "%%");
    format!("\"{}\"", if exec { s.replace('$', "$$") } else { s })
}

/// Installs and starts the host as a per-user background service. The current
/// PATH is captured so the service finds `npx`, `claude`, `codex`, …
pub fn install(port: u16) -> Result<()> {
    let exe = current_exe().context("locating the codync-host binary")?;
    let associated = app_bundle_id(&exe).map_or_else(String::new, |id| {
        format!("\n  <key>AssociatedBundleIdentifiers</key><array><string>{}</string></array>", xml_escape(&id))
    });
    let exe = exe.to_string_lossy();
    let path = std::env::var("PATH").unwrap_or_default();
    let log = data_dir().join("host.log");
    std::fs::create_dir_all(data_dir()).context("creating the data directory")?;
    if cfg!(target_os = "macos") {
        let plist = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>{LABEL}</string>{associated}
  <key>ProgramArguments</key><array><string>{exe}</string><string>serve</string><string>--port</string><string>{port}</string></array>
  <key>EnvironmentVariables</key><dict><key>PATH</key><string>{path}</string><key>CODYNC_HOME</key><string>{data}</string></dict>
  <key>RunAtLoad</key><true/>
  <key>KeepAlive</key><true/>
  <key>ExitTimeOut</key><integer>{exit}</integer>
  <key>ProcessType</key><string>Interactive</string>
  <key>StandardOutPath</key><string>{log}</string>
  <key>StandardErrorPath</key><string>{log}</string>
</dict>
</plist>
"#,
            exe = xml_escape(&exe),
            path = xml_escape(&path),
            data = xml_escape(&data_dir().to_string_lossy()),
            log = xml_escape(&log.to_string_lossy()),
            exit = super::HOST_EXIT.as_secs(),
        );
        let file = launchd_plist();
        create_parent(&file)?;
        let uid = current_uid();
        // Not loaded yet is the normal case here.
        let _ =
            Command::new("launchctl").args(["bootout", &format!("gui/{uid}/{LABEL}")]).stderr(Stdio::null()).status();
        wait_for_host_exit()?;
        if let Err(e) = ensure_port_free(port) {
            // The refused install leaves the host that ran before running again.
            if file.exists() {
                let _ = run("launchctl", &["bootstrap", &format!("gui/{uid}"), &file.to_string_lossy()]);
            }
            return Err(e);
        }
        std::fs::write(&file, plist).with_context(|| format!("writing {}", file.display()))?;
        run("launchctl", &["bootstrap", &format!("gui/{uid}"), &file.to_string_lossy()])?;
    } else {
        let unit = format!(
            "[Unit]\nDescription=Codync host\nAfter=network-online.target\n\n[Service]\nExecStart={exe} serve --port {port}\nEnvironment={path}\nEnvironment={data}\nRestart=always\nRestartSec=3\n\n[Install]\nWantedBy=default.target\n",
            exe = systemd_quote(&exe, true),
            path = systemd_quote(&format!("PATH={path}"), false),
            data = systemd_quote(&format!("CODYNC_HOME={}", data_dir().display()), false),
        );
        let file = systemd_unit();
        create_parent(&file)?;
        // Not installed yet is the normal case here; the unit is written only once the port is ours.
        let _ = Command::new("systemctl").args(["--user", "stop", UNIT]).stderr(Stdio::null()).status();
        wait_for_host_exit()?;
        if let Err(e) = ensure_port_free(port) {
            // The refused install leaves the host that ran before running again.
            if file.exists() {
                let _ = run("systemctl", &["--user", "start", UNIT]);
            }
            return Err(e);
        }
        std::fs::write(&file, unit).with_context(|| format!("writing {}", file.display()))?;
        run("systemctl", &["--user", "daemon-reload"])?;
        run("systemctl", &["--user", "enable", "--now", UNIT])?;
        println!("Tip: `loginctl enable-linger $USER` keeps the host running while you're logged out.");
    }
    Ok(())
}

/// Best effort: every step tolerates "already gone".
pub fn uninstall() {
    if cfg!(target_os = "macos") {
        let _ = Command::new("launchctl")
            .args(["bootout", &format!("gui/{}/{LABEL}", current_uid())])
            .stderr(Stdio::null())
            .status();
        let _ = std::fs::remove_file(launchd_plist());
    } else {
        let _ = run("systemctl", &["--user", "disable", "--now", UNIT]);
        let _ = std::fs::remove_file(systemd_unit());
        let _ = run("systemctl", &["--user", "daemon-reload"]);
    }
}

pub fn installed() -> bool {
    if cfg!(target_os = "macos") { launchd_plist().exists() } else { systemd_unit().exists() }
}

fn current_uid() -> String {
    Command::new("id")
        .arg("-u")
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map_or_else(|| "501".into(), |s| s.trim().to_owned())
}

fn run(cmd: &str, args: &[&str]) -> Result<()> {
    let ok = Command::new(cmd).args(args).status().with_context(|| format!("running {cmd}"))?.success();
    if !ok {
        bail!("{cmd} {} failed", args.join(" "));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::systemd_quote;

    #[cfg(target_os = "macos")]
    #[test]
    fn host_in_an_app_names_that_app() {
        let dir = std::env::temp_dir().join(format!("codync-service-{}", uuid::Uuid::new_v4()));
        let app = dir.join("X.app");
        std::fs::create_dir_all(app.join("Contents/Resources")).unwrap();
        std::fs::write(
            app.join("Contents/Info.plist"),
            r#"<?xml version="1.0" encoding="UTF-8"?><plist version="1.0"><dict><key>CFBundleIdentifier</key><string>com.example.test</string></dict></plist>"#,
        )
        .unwrap();
        let exe = app.join("Contents/Resources/codync-host");
        assert_eq!(super::app_bundle_id(&exe).as_deref(), Some("com.example.test"));
        assert_eq!(super::app_bundle_id(&dir.join("bin/codync-host")), None);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn unit_values_stay_one_word() {
        let path = r#"/usr/bin:/mnt/c/Program Files/a"b\c:/x%y"#;
        assert_eq!(
            systemd_quote(&format!("PATH={path}"), false),
            r#""PATH=/usr/bin:/mnt/c/Program Files/a\"b\\c:/x%%y""#
        );
        let exe = systemd_quote("/home/me/My $bin/codync-host", true);
        assert_eq!(exe, r#""/home/me/My $$bin/codync-host""#);
        let parsed = shlex::split(&format!("{exe} serve")).unwrap();
        assert_eq!(parsed[0].replace("%%", "%").replace("$$", "$"), "/home/me/My $bin/codync-host");
    }
}
