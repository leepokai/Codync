//! Windows: Microsoft's MXC `ProcessContainer` (native PSEC), modeled on Codex's `codex-rs/mxc-sandbox`
//! (`vendor/codex/UPSTREAM.md`). MXC starts the tree in-process and owns its job object (kill-on-close), so there is
//! no command line to prefix: a helper process calls [`crate::exec`], which starts the tree, waits and exits with
//! its code. The rules themselves are built in [`crate::mxc_rules`].

use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::OnceLock;

use mxc_sdk::mxc_common::cmdline::{CommandLineContext, cmdline_from_argv_for_context};
use mxc_sdk::v1;
use mxc_sdk::v1::configs::{ProcessContainerConfig, ProcessContainerUi, ProcessContainerUiIsolation};

use crate::{Error, Network, Policy, Support};

// As Codex: tracelogging 1.2.3 (pinned in Cargo.toml) leaves the import library of the ETW functions it calls, which
// are documented Advapi32 exports, to the application.
#[link(name = "advapi32")]
unsafe extern "system" {}

const TOO_OLD: &str =
    "Sandbox needs Windows 11 24H2 or 25H2 with the August 2026 update (build 26100.9278 / 26200.9278) or later";

/// What MXC can enforce here, asked once (no container is made).
pub(crate) fn probe() -> Support {
    static SUPPORT: OnceLock<Support> = OnceLock::new();
    SUPPORT
        .get_or_init(|| match v1::probe(None) {
            Ok(probe) if probe.error.is_some() || !probe.probes.base_container_api_present => {
                tracing::info!(error = probe.error.as_deref().unwrap_or(""), "MXC process containers unavailable");
                Support::Unsupported(TOO_OLD.into())
            }
            // Hidden paths and locked ones that don't exist yet are denied paths.
            Ok(probe) if !probe.probes.base_container_supports_deny_paths => {
                Support::Unsupported(format!("{TOO_OLD} (this one can't hide paths)"))
            }
            Ok(_) => {
                let mut gaps = vec![
                    "locked paths are put back after each turn, not refused, when a folder above them is renamed \
                     or doesn't exist yet"
                        .to_owned(),
                    "links (hard links, symlinks, junctions) can't be made, even inside writable folders".to_owned(),
                ];
                if in_session_zero() {
                    gaps.push(
                        "without a signed-in desktop (a service or SSH), programs that need one can't start \
                         sandboxed: PowerShell, and x64 programs on ARM64"
                            .to_owned(),
                    );
                }
                Support::Partial(gaps)
            }
            Err(e) => {
                tracing::info!(error = format!("{e:#}"), "MXC probe failed");
                Support::Unsupported(TOO_OLD.into())
            }
        })
        .clone()
}

/// Starts `argv` under `policy` with this process's stdio, environment (filtered) and folder, and waits for it.
pub(crate) fn run(policy: &Policy, argv: &[OsString]) -> Result<i32, Error> {
    if argv.is_empty() {
        return Err(Error::EmptyCommand);
    }
    if let Support::Unsupported(reason) = probe() {
        return Err(Error::Unsupported(reason));
    }
    let policy = policy.resolved()?;
    let request = request(&policy, argv)?;
    let mut options = v1::SpawnExtendedOptions::default();
    options.stdio = v1::SpawnStdio::Inherit;
    let started = std::time::Instant::now();
    let mut child = v1::spawn_with_extended_options(request, options).map_err(|e| Error::Mxc(e.to_string()))?;
    tracing::debug!(backend = "mxc", micros = started.elapsed().as_micros(), "sandbox started");
    match child.wait().map_err(|e| Error::Io(PathBuf::from(&argv[0]), e))? {
        v1::WaitResult::Exited(code) => Ok(code),
        v1::WaitResult::TimedOut => Err(Error::Mxc("the sandboxed command timed out".into())),
    }
}

fn request(policy: &Policy, argv: &[OsString]) -> Result<v1::ContainerRequest, Error> {
    let rules = crate::mxc_rules::rules(policy, &local_volumes())?;
    let argv = argv.iter().map(|arg| unicode(arg.clone(), "the command line")).collect::<Result<Vec<_>, _>>()?;
    let command = cmdline_from_argv_for_context(&argv, CommandLineContext::WindowsCreateProcess)
        .map_err(|e| Error::Unenforceable(e.to_string()))?;
    let environment = std::env::vars_os()
        .filter(|(name, _)| !policy.env.drops(name))
        .map(|(name, value)| {
            Ok((unicode(name, "an environment variable")?, unicode(value, "an environment variable")?))
        })
        .collect::<Result<Vec<_>, Error>>()?;
    let folder = std::env::current_dir().map_err(|e| Error::Io(PathBuf::from("."), e))?;
    let paths = |paths: Vec<PathBuf>| -> Result<Vec<String>, Error> {
        paths.into_iter().map(|p| unicode(p.into_os_string(), "a path")).collect()
    };
    let filesystem = v1::FilesystemPolicy {
        readwrite_paths: paths(rules.readwrite)?,
        readonly_paths: paths(rules.readonly)?,
        denied_paths: paths(rules.denied)?,
        ..Default::default()
    };
    let action = match policy.network {
        Network::On => v1::NetworkAction::Allow,
        Network::Off => v1::NetworkAction::Deny,
        Network::Ports(_) => return Err(Error::Unenforceable(crate::WINDOWS_PORTS.into())),
    };
    let network = v1::NetworkPolicy {
        egress: Some(v1::NetworkEgressPolicy { default: Some(action), ..Default::default() }),
        ingress: Some(v1::NetworkIngressPolicy { default: Some(action), host_loopback: Some(action) }),
        ..Default::default()
    };
    // As Codex: PowerShell needs Win32k and desktop handles to start; clipboard, input injection and system
    // controls stay blocked.
    let mut ui = ProcessContainerUi::default();
    ui.isolation = ProcessContainerUiIsolation::Desktop;
    let mut container = ProcessContainerConfig::default();
    container.capabilities = vec!["registryRead".to_owned()];
    container.ui = Some(ui);
    let mut request = v1::ContainerRequest::new(command);
    request.filesystem = Some(filesystem);
    request.network = Some(network);
    request.ui = Some(v1::UiPolicy { disable: false, ..Default::default() });
    request.containment = v1::Containment::ProcessContainer(container);
    request.working_directory = Some(unicode(folder.into_os_string(), "the working folder")?);
    request.environment = Some(environment);
    Ok(request)
}

/// The roots of the local drives (fixed, removable, RAM disks). Network drives aren't readable unless a rule names
/// them: probing a disconnected share would stall the start (Codex leaves them out too). A removable drive with
/// nothing in it (an empty card reader) is left out too, as Codex leaves out a volume it can't open: no rule is
/// made for a root that isn't there.
fn local_volumes() -> Vec<PathBuf> {
    use windows_sys::Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives};
    const REMOVABLE: u32 = 2;
    const FIXED: u32 = 3;
    const RAMDISK: u32 = 6;
    // SAFETY: no arguments; returns a bitmask of drive letters.
    let mask = unsafe { GetLogicalDrives() };
    (b'A'..=b'Z')
        .filter(|letter| mask & (1 << (letter - b'A')) != 0)
        .map(|letter| format!("{}:\\", char::from(letter)))
        .filter(|root| {
            let wide: Vec<u16> = root.encode_utf16().chain([0]).collect();
            // SAFETY: a NUL-terminated wide string that outlives the call.
            match unsafe { GetDriveTypeW(wide.as_ptr()) } {
                FIXED | RAMDISK => true,
                REMOVABLE => std::fs::metadata(root).is_ok(),
                _ => false,
            }
        })
        .map(PathBuf::from)
        .collect()
}

/// Whether this process runs in session 0 (services, SSH), which has no interactive desktop. Measured on Windows 11
/// 26H2 ARM64: there PowerShell and x64 programs fail to start in the container (`STATUS_DLL_INIT_FAILED`), while
/// `cmd.exe` and native tools run; from the signed-in user's session all of them do.
pub(crate) fn in_session_zero() -> bool {
    use windows_sys::Win32::System::RemoteDesktop::ProcessIdToSessionId;
    let mut session = u32::MAX;
    // SAFETY: a valid out pointer for the duration of the call.
    let ok = unsafe { ProcessIdToSessionId(std::process::id(), &raw mut session) };
    ok != 0 && session == 0
}

/// MXC takes Unicode strings; a lossy conversion would sandbox a different path or command.
fn unicode(value: OsString, what: &str) -> Result<String, Error> {
    value.into_string().map_err(|_| Error::Unenforceable(format!("{what} isn't valid Unicode")))
}
