//! Which app a process is. The X server names the process that made the window in front, the accessibility bus the
//! process behind each app's connection.

/// A process, and the running Flatpak app it's in.
pub(super) struct Process {
    pub pid: u32,
    pub flatpak: Option<String>,
}

impl Process {
    /// `None` for 0, what the kernel says of a process it can't tell. Reads a file of the process's own root.
    pub(super) fn of(pid: u32) -> Option<Self> {
        if pid == 0 {
            return None;
        }
        let info = std::fs::read_to_string(format!("/proc/{pid}/root/.flatpak-info")).ok();
        Some(Self { pid, flatpak: info.as_deref().and_then(instance) })
    }

    /// Whether both are the same running app. Flatpak puts a proxy between its apps and the accessibility bus, which
    /// then knows the proxy's process instead; both are in the app's sandbox.
    pub(super) fn same_app(&self, other: &Self) -> bool {
        self.pid == other.pid || (self.flatpak.is_some() && self.flatpak == other.flatpak)
    }
}

/// The running app a sandbox belongs to, as its `.flatpak-info` says.
fn instance(info: &str) -> Option<String> {
    info.lines().find_map(|line| line.strip_prefix("instance-id=")).map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_flatpak_app_and_its_proxy_are_one_app() {
        let info = "[Application]\nname=org.chromium.Chromium\n\n[Instance]\ninstance-id=2811540163\napp-path=/x\n";
        let process = |pid, info: Option<&str>| Process { pid, flatpak: info.and_then(instance) };
        let browser = process(20, Some(info));
        assert!(browser.same_app(&process(31, Some(info))), "its proxy");
        assert!(browser.same_app(&process(20, None)), "itself");
        assert!(!browser.same_app(&process(31, Some("[Instance]\ninstance-id=7\n"))), "another running app");
        assert!(!process(20, None).same_app(&process(31, None)), "two apps outside Flatpak");
    }

    #[test]
    fn a_process_the_kernel_cant_tell_is_none() {
        assert!(Process::of(0).is_none());
        assert_eq!(Process::of(std::process::id()).map(|own| own.pid), Some(std::process::id()));
    }
}
