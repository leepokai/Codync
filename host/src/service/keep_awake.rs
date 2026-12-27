//! Keeping the machine awake while a bot works or a routine is scheduled.

/// What the system shows as the reason it stays awake (macOS shows none).
const REASON: &str = "A bot is working or a routine is scheduled";

/// Holds a sleep inhibitor while any bot is working.
#[derive(Default)]
pub struct KeepAwake(Option<Inhibitor>);

impl KeepAwake {
    pub fn set(&mut self, on: bool) {
        if !on {
            self.0 = None;
        } else if self.0.is_none() {
            self.0 = Inhibitor::start()
                .map_err(|error| tracing::warn!(error = format!("{error:#}"), "can't keep the machine awake"))
                .ok();
        }
    }
}

/// The system's own tool, which holds the request until it is stopped.
#[cfg(unix)]
struct Inhibitor(std::process::Child);

#[cfg(unix)]
impl Inhibitor {
    fn start() -> std::io::Result<Self> {
        use std::process::{Command, Stdio};
        let mut command;
        if cfg!(target_os = "macos") {
            command = Command::new("caffeinate");
            command.args(["-i", "-w", &std::process::id().to_string()]);
        } else {
            command = Command::new("systemd-inhibit");
            command.args([
                "--what=sleep:idle",
                "--who=Codync",
                &format!("--why={REASON}"),
                "--mode=block",
                "sleep",
                "infinity",
            ]);
            command.stderr(Stdio::null());
        }
        command.stdout(Stdio::null()).spawn().map(Self)
    }
}

#[cfg(unix)]
impl Drop for Inhibitor {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// A power request of this process (`powercfg /requests` lists it): Windows ends it when the handle closes, so also
/// when the host dies. Asked for here, not through a PowerShell that holds it: antivirus software can take a program
/// that starts one with an encoded command for malware (#264).
#[cfg(windows)]
struct Inhibitor {
    _request: std::os::windows::io::OwnedHandle,
}

#[cfg(windows)]
impl Inhibitor {
    fn start() -> std::io::Result<Self> {
        use std::os::windows::io::{AsRawHandle as _, FromRawHandle as _, OwnedHandle};
        use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
        use windows_sys::Win32::System::Power::{PowerCreateRequest, PowerRequestSystemRequired, PowerSetRequest};
        use windows_sys::Win32::System::Threading::{
            POWER_REQUEST_CONTEXT_SIMPLE_STRING, REASON_CONTEXT, REASON_CONTEXT_0,
        };
        let mut reason: Vec<u16> = REASON.encode_utf16().chain([0]).collect();
        let context = REASON_CONTEXT {
            // POWER_REQUEST_CONTEXT_VERSION
            Version: 0,
            Flags: POWER_REQUEST_CONTEXT_SIMPLE_STRING,
            Reason: REASON_CONTEXT_0 { SimpleReasonString: reason.as_mut_ptr() },
        };
        // SAFETY: `context` and the null-terminated text it points to outlive the call, which copies both.
        let handle = unsafe { PowerCreateRequest(&raw const context) };
        if handle.is_null() || handle == INVALID_HANDLE_VALUE {
            return Err(std::io::Error::last_os_error());
        }
        // SAFETY: a valid handle that nothing else owns.
        let request = unsafe { OwnedHandle::from_raw_handle(handle) };
        // SAFETY: the handle is open for as long as `request` lives.
        if unsafe { PowerSetRequest(request.as_raw_handle(), PowerRequestSystemRequired) } == 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(Self { _request: request })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asks_once_and_lets_go() {
        let mut awake = KeepAwake::default();
        awake.set(false);
        assert!(awake.0.is_none());
        awake.set(true);
        // CI's Linux containers may have no systemd to ask.
        assert!(awake.0.is_some() || cfg!(target_os = "linux"));
        awake.set(true);
        awake.set(false);
        assert!(awake.0.is_none());
    }
}
