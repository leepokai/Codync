//! macOS: a deny-default Seatbelt profile run through `/usr/bin/sandbox-exec`.
//!
//! The base rules are Codex's (`vendor/codex`, Apache-2.0); the file rules are built here. Seatbelt applies the
//! last matching rule, so rules go from the least to the most specific path, and the locked paths go last.
//! Paths reach the profile as `-D` parameters, never spliced into its text.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use crate::Support;
use crate::policy::{Network, Policy};

pub(crate) const SANDBOX_EXEC: &str = "/usr/bin/sandbox-exec";

const BASE: &str = include_str!("../vendor/codex/seatbelt_base_policy.sbpl");
const NETWORK: &str = include_str!("../vendor/codex/seatbelt_network_policy.sbpl");
const PREFERENCES: &str = include_str!("../vendor/codex/seatbelt_preferences_policy.sbpl");
const TLS_TRUST: &str = "(allow mach-lookup (global-name \"com.apple.TrustEvaluationAgent\"))";

/// The system resolver's socket: every name lookup (`getaddrinfo`) goes through it.
const DNS: &str = "(allow network-outbound (remote unix-socket (path-literal \"/private/var/run/mDNSResponder\")))";

/// Terminal and null devices every shell writes.
const DEVICES: &str = r#"(allow file-read* file-write-data file-ioctl
  (literal "/dev/null") (literal "/dev/zero") (literal "/dev/tty") (literal "/dev/dtracehelper"))"#;

/// No XPC service (an app's own helpers, launched for the caller by launchd): Codex's rule, from its code rather than
/// its `.sbpl` files. Global services the rules above allow (the keychain's among them) are looked up by name, not
/// as XPC services, so they stay in reach.
const XPC: &str = "(deny mach-lookup (xpc-service-name-prefix \"\"))";

/// `F_MAKECOMPRESSED` and `F_TRANSFEREXTENTS` change a file through a read-only descriptor.
const FCNTL: &str = "(deny system-fcntl (fcntl-command 80 110))";

#[derive(Clone, Copy)]
enum Rule {
    Read,
    Write,
    Hide,
}

/// The `sandbox-exec` command line that runs `argv` under `policy` (already resolved).
pub(crate) fn argv(policy: &Policy, argv: &[OsString]) -> Vec<OsString> {
    let (profile, params) = profile(policy);
    let mut out: Vec<OsString> = vec![SANDBOX_EXEC.into(), "-p".into(), profile.into()];
    out.extend(params.into_iter().map(|(key, path)| {
        let mut define = OsString::from(format!("-D{key}="));
        define.push(path.as_os_str());
        define
    }));
    out.push("--".into());
    out.extend(argv.iter().cloned());
    out
}

/// The profile text and its path parameters.
pub(crate) fn profile(policy: &Policy) -> (String, Vec<(String, PathBuf)>) {
    let mut params: Vec<(String, PathBuf)> = Vec::new();
    let mut param = |prefix: &str, path: &Path| {
        let key = format!("{prefix}_{}", params.len());
        params.push((key.clone(), path.to_path_buf()));
        key
    };
    let mut sections = vec![BASE.to_string(), "(allow file-read*)".to_string(), PREFERENCES.to_string()];
    sections.push(DEVICES.to_string());
    if policy.network == Network::On {
        sections.push("(allow network-outbound)\n(allow network-inbound)".to_string());
        sections.push(NETWORK.to_string());
        sections.push(TLS_TRUST.to_string());
        // Unix sockets only inside the writable roots: a socket elsewhere (Docker's) is a process outside.
        sections.push("(allow system-socket (socket-domain AF_UNIX))".to_string());
        sections.push("(deny network-outbound (remote unix-socket))".to_string());
        sections.push(DNS.to_string());
    }
    if let Network::Ports(ports) = &policy.network {
        sections.push(NETWORK.to_string());
        sections.push(TLS_TRUST.to_string());
        sections.push("(allow system-socket (socket-domain AF_UNIX))".to_string());
        // It may listen for itself; it connects only to the listed ports, over TCP. No resolver: what a name lookup
        // asks leaves the computer.
        sections.push(
            "(allow network-bind (local tcp \"localhost:*\"))\n(allow network-inbound (local tcp \"localhost:*\"))"
                .to_string(),
        );
        sections.extend(ports.iter().map(|port| format!("(allow network-outbound (remote tcp \"localhost:{port}\"))")));
    }
    let sockets = policy.network != Network::Off;

    let mut rules: Vec<(&Path, Rule)> = policy
        .readable
        .iter()
        .map(|p| (p.as_path(), Rule::Read))
        .chain(policy.hidden.iter().map(|p| (p.as_path(), Rule::Hide)))
        .chain(policy.writable.iter().map(|p| (p.as_path(), Rule::Write)))
        .collect();
    // Shallow to deep, so a deeper rule (a folder revealed inside a hidden one) comes later and wins.
    rules.sort_by_key(|(path, _)| path.components().count());
    for (path, rule) in rules {
        let key = param("PATH", path);
        sections.push(match rule {
            Rule::Read => format!("(allow file-read* (subpath (param \"{key}\")))"),
            // Its sockets go with it, in the same order, so a writable folder inside a hidden one keeps them.
            Rule::Write if sockets => format!(
                "(allow file-read* file-write* (subpath (param \"{key}\")))\n\
                 (allow network-outbound (remote unix-socket (subpath (param \"{key}\"))))"
            ),
            Rule::Write => format!("(allow file-read* file-write* (subpath (param \"{key}\")))"),
            // A hidden socket can't be connected to either (a Docker socket inside a writable folder).
            Rule::Hide => format!(
                "(deny file-read* file-write* (subpath (param \"{key}\")))\n\
                 (deny network-outbound (remote unix-socket (subpath (param \"{key}\"))))"
            ),
        });
    }
    // The folders between a hidden path and a path revealed inside it can be looked up (stat, realpath), never listed
    // or read: a program resolving its own folder walks them (Node's realpath fails on the first it can't stat).
    let revealed = policy.readable.iter().chain(&policy.writable);
    for (hidden, inside) in policy.hidden.iter().flat_map(|h| revealed.clone().map(move |p| (h, p))) {
        if inside == hidden || !inside.starts_with(hidden) {
            continue;
        }
        for ancestor in inside.ancestors().skip(1).take_while(|a| a.starts_with(hidden)) {
            let key = param("ABOVE", ancestor);
            sections.push(format!("(allow file-read-metadata (literal (param \"{key}\")))"));
        }
    }
    for root in &policy.writable {
        // A writable root can't be renamed away and replaced while the next sandbox is built from its path.
        let key = param("ROOT", root);
        sections
            .push(format!("(deny file-write-unlink (require-all (literal (param \"{key}\")) (vnode-type DIRECTORY)))"));
    }
    for locked in &policy.locked {
        let key = param("LOCKED", locked);
        sections.push(format!("(deny file-write* (subpath (param \"{key}\")))"));
        // The folders above a locked path, inside a writable root, can't be renamed away (taking the locked path
        // with them) nor be created or replaced by another folder (bringing a new one in).
        for ancestor in ancestors_in_roots(policy, locked) {
            let key = param("ANCESTOR", ancestor);
            sections.push(format!("(deny file-write-unlink file-write-create (literal (param \"{key}\")))"));
        }
    }
    for hidden in &policy.hidden {
        // Nor can the folders above a hidden path: under its new name the hidden path would be readable.
        for ancestor in ancestors_in_roots(policy, hidden) {
            let key = param("ANCESTOR", ancestor);
            sections.push(format!("(deny file-write-unlink (literal (param \"{key}\")))"));
        }
    }
    sections.push(XPC.to_string());
    sections.push(FCNTL.to_string());
    // Typing into the terminal the sandboxed tree shares with its parent.
    sections.push(format!("(deny file-ioctl (ioctl-command {}))", libc::TIOCSTI));
    (sections.join("\n"), params)
}

/// The folders above `path` that lie inside a writable root (the root itself has its own rule).
fn ancestors_in_roots<'a>(policy: &'a Policy, path: &'a Path) -> impl Iterator<Item = &'a Path> {
    path.ancestors()
        .skip(1)
        .take_while(|ancestor| policy.writable.iter().any(|root| ancestor.starts_with(root) && *ancestor != root))
}

pub(crate) fn probe() -> Support {
    static SUPPORT: OnceLock<Support> = OnceLock::new();
    SUPPORT
        .get_or_init(|| {
            if !Path::new(SANDBOX_EXEC).exists() {
                return Support::Unsupported(format!("{SANDBOX_EXEC} is missing"));
            }
            // Seatbelt can't be applied inside another Seatbelt sandbox.
            match std::process::Command::new(SANDBOX_EXEC)
                .args(["-p", "(version 1)(allow default)", "/usr/bin/true"])
                .stderr(std::process::Stdio::null())
                .status()
            {
                Ok(status) if status.success() => Support::Full,
                Ok(_) => Support::Unsupported("Codync is itself running in a sandbox".into()),
                Err(e) => Support::Unsupported(format!("{SANDBOX_EXEC} can't start: {e}")),
            }
        })
        .clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deeper_rules_come_later_and_locks_come_last() {
        let policy = Policy::default()
            .hide("/Users/me/.codync")
            .write("/Users/me/.codync/bots/a")
            .write("/Users/me/project")
            .lock("/Users/me/project/.git/hooks");
        let (profile, params) = profile(&policy);
        let key_of =
            |path: &str| params.iter().find(|(k, p)| k.starts_with("PATH") && p == Path::new(path)).unwrap().0.clone();
        let position = |needle: &str| profile.find(needle).unwrap();
        let hide =
            position(&format!("(deny file-read* file-write* (subpath (param \"{}\")))", key_of("/Users/me/.codync")));
        let bot = position(&format!("(subpath (param \"{}\"))", key_of("/Users/me/.codync/bots/a")));
        assert!(hide < bot, "the bot folder inside the hidden one must be reopened after it");
        let lock = profile.find("(deny file-write* (subpath (param \"LOCKED").unwrap();
        assert!(lock > bot && lock > position(&key_of("/Users/me/project")));
        assert!(params.iter().any(|(k, p)| k.starts_with("ANCESTOR") && p == Path::new("/Users/me/project/.git")));
        assert!(!params.iter().any(|(k, p)| k.starts_with("ANCESTOR") && p == Path::new("/Users/me/project")));
        assert!(profile.starts_with("(version 1)") && profile.contains("(deny default)"));
    }

    #[test]
    fn a_writable_folder_inside_a_hidden_one_keeps_its_sockets() {
        let policy = Policy::default().hide("/data").write("/data/bot");
        let (profile, params) = profile(&policy);
        let key_of = |path: &str| params.iter().find(|(_, p)| p == Path::new(path)).unwrap().0.clone();
        let deny = profile
            .find(&format!("(deny network-outbound (remote unix-socket (subpath (param \"{}\"))))", key_of("/data")))
            .unwrap();
        let allow = profile
            .find(&format!(
                "(allow network-outbound (remote unix-socket (subpath (param \"{}\"))))",
                key_of("/data/bot")
            ))
            .unwrap();
        assert!(allow > deny);
    }

    #[test]
    fn xpc_services_are_denied_after_every_lookup_allowed() {
        for network in [Network::On, Network::Off] {
            let (profile, _) = profile(&Policy::default().network(network));
            let deny = profile.find(XPC).expect("the XPC rule");
            assert!(profile.rfind("(allow mach-lookup").is_some_and(|allow| allow < deny));
        }
    }

    #[test]
    fn network_off_leaves_out_every_network_rule() {
        let (profile, _) = profile(&Policy::default().network(Network::Off));
        assert!(!profile.contains("network-outbound") && !profile.contains("com.apple.SecurityServer"));
    }

    #[test]
    fn listed_ports_are_all_that_is_open() {
        let (profile, _) = profile(&Policy::default().network(Network::Ports(vec![4000, 11434])));
        assert!(!profile.contains("(allow network-outbound)") && !profile.contains("mDNSResponder"));
        let out: Vec<_> = profile.lines().filter(|l| l.contains("network-outbound")).collect();
        assert_eq!(
            out,
            [4000, 11434].map(|port| format!("(allow network-outbound (remote tcp \"localhost:{port}\"))"))
        );
    }

    #[test]
    fn the_resolver_socket_is_reopened_after_unix_sockets_are_denied() {
        let (profile, _) = profile(&Policy::default());
        let deny = profile.find("(deny network-outbound (remote unix-socket))").unwrap();
        assert!(profile.find("/private/var/run/mDNSResponder").unwrap() > deny);
    }

    #[test]
    fn paths_are_parameters_not_profile_text() {
        let (profile, params) = profile(&Policy::default().write("/tmp/a\") (allow default) (\""));
        assert!(!profile.contains("allow default"));
        assert_eq!(params.len(), 2);
    }
}
