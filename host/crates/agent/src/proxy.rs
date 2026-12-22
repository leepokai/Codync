//! The proxy variables an agent starts with: its connections to this computer go direct, its connections out go
//! through the user's proxy.
//!
//! Agents reach helpers of their own on loopback (Antigravity's Python server talks to its harness over
//! `ws://localhost:<port>/`). Python's `urllib`, which `websockets` and `httpx` defer to, proxies loopback unless
//! `no_proxy` lists it, and on macOS it reads the system proxy when no `*_proxy` variable is set. A host started by
//! launchd has none, so a system SOCKS proxy (Clash, Surge, `V2rayU`) sent that local connection to SOCKS, which fails
//! without the `python-socks` package: "connecting through a SOCKS proxy requires python-socks" on every session.
//!
//! On Windows, Node.js, Rust and Go agents don't follow the system proxy by themselves, so behind one that is the only
//! way out they couldn't reach their provider (#1093).
//!
//! So: with a proxy in the environment, loopback is added to `no_proxy`. With none, the system proxy of macOS or
//! Windows is passed on as variables (its HTTP and HTTPS proxies, its bypass list plus loopback), so the agent's
//! traffic out still goes through it and loopback doesn't. It is read when the agent starts: an agent keeps the proxy
//! it started with until its process is started again (a new session keeps the process; restarting the host starts it
//! again).

use std::ffi::OsStr;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(any(windows, test))]
mod windows;

/// Hosts that are always this computer.
const LOOPBACK: [&str; 3] = ["localhost", "127.0.0.1", "::1"];
/// The `no_proxy` spellings `urllib` reads. Windows' variable names ignore case, so there they are one variable.
#[cfg(not(windows))]
const NO_PROXY: &[&str] = &["no_proxy", "NO_PROXY"];
#[cfg(windows)]
const NO_PROXY: &[&str] = &["no_proxy"];

/// The computer's own proxy settings (macOS System Settings → Network → Proxies, Windows Settings →
/// Network & internet → Proxy).
#[derive(Debug, Default, PartialEq, Eq)]
struct SystemProxy {
    /// `host:port` of the web (HTTP) proxy, when on.
    http: Option<String>,
    /// `host:port` of the secure web (HTTPS) proxy, when on. It is an HTTP proxy that tunnels TLS.
    https: Option<String>,
    /// The SOCKS proxy is on. It isn't passed on (`ALL_PROXY` would make Python clients need a SOCKS package), but
    /// it is what Python would use for loopback.
    socks: bool,
    /// "Bypass proxy settings for these hosts", as the system lists them (`*.local`, `169.254/16`).
    exceptions: Vec<String>,
}

impl SystemProxy {
    fn is_on(&self) -> bool {
        self.http.is_some() || self.https.is_some() || self.socks
    }
}

/// `host:port` of the proxies an agent started now would reach the internet through, as `apply` gives them: the
/// environment's HTTPS and catch-all ones, or with no proxy there, the system's HTTP and HTTPS proxies (macOS and
/// Windows). For a caller that checks the agent's way out. An agent's own command or login profile may set others.
pub fn addresses() -> Vec<String> {
    let environment = own_environment();
    if has_proxy(&environment) {
        let out = |name: &str| matches!(name.to_ascii_lowercase().as_str(), "https_proxy" | "all_proxy");
        return environment.iter().filter(|(n, _)| out(n)).filter_map(|(_, v)| proxy_host(v)).collect();
    }
    system().map(|s| s.http.into_iter().chain(s.https).collect()).unwrap_or_default()
}

/// The HTTP proxy an agent started with `env` would reach the internet through, for a caller that stands between the
/// two: its launch's, else this process's, else the system's (macOS). None with no proxy, or only a SOCKS one.
pub fn upstream(env: &[(String, String)]) -> Option<url::Url> {
    let mut environment = own_environment();
    environment.retain(|(name, _)| !env.iter().any(|(n, _)| same_name(n, name)));
    environment.extend(env.iter().cloned());
    if has_proxy(&environment) {
        let named = ["https_proxy", "HTTPS_PROXY", "all_proxy", "ALL_PROXY", "http_proxy", "HTTP_PROXY"];
        return named.iter().filter_map(|name| get(&environment, name)).find_map(http_proxy);
    }
    let system = system()?;
    http_proxy(&format!("http://{}", system.https.or(system.http)?))
}

/// `proxy` when it is the URL of an HTTP proxy spoken to in the clear; a bare `host:port` is one.
fn http_proxy(proxy: &str) -> Option<url::Url> {
    let url = if proxy.contains("://") { proxy.to_owned() } else { format!("http://{proxy}") };
    url::Url::parse(&url).ok().filter(|url| url.scheme() == "http" && url.host_str().is_some())
}

/// `host:port` of a proxy URL, its scheme's port when it names none (`http://user@proxy.lan/` → `proxy.lan:80`).
fn proxy_host(proxy: &str) -> Option<String> {
    let url = url::Url::parse(proxy).ok()?;
    Some(format!("{}:{}", url.host_str()?, url.port_or_known_default()?))
}

/// Sets the proxy variables on `command`, from the environment it would start with.
pub(crate) fn apply(command: &mut std::process::Command) {
    let environment = environment(command);
    let vars = if has_proxy(&environment) {
        loopback_bypass(&environment)
    } else {
        system().filter(SystemProxy::is_on).map_or_else(Vec::new, |system| system_vars(&environment, &system))
    };
    command.envs(vars);
}

/// This process's environment with `command`'s own variables over it. A variable that isn't Unicode is left out: it
/// can't be a proxy setting anyone reads.
fn environment(command: &std::process::Command) -> Vec<(String, String)> {
    let mut environment = own_environment();
    for (name, value) in command.get_envs() {
        let Some(name) = name.to_str() else { continue };
        environment.retain(|(n, _)| !same_name(n, name));
        if let Some(value) = value.and_then(OsStr::to_str) {
            environment.push((name.to_owned(), value.to_owned()));
        }
    }
    environment
}

/// This process's environment, but for variables that aren't Unicode.
fn own_environment() -> Vec<(String, String)> {
    std::env::vars_os()
        .filter_map(|(name, value)| Some((name.into_string().ok()?, value.into_string().ok()?)))
        .collect()
}

/// Variable names match exactly, except on Windows, where case doesn't count.
fn same_name(a: &str, b: &str) -> bool {
    if cfg!(windows) { a.eq_ignore_ascii_case(b) } else { a == b }
}

fn get<'a>(environment: &'a [(String, String)], name: &str) -> Option<&'a str> {
    environment.iter().find(|(n, _)| same_name(n, name)).map(|(_, v)| v.as_str())
}

/// With a proxy in the environment: loopback added to its `no_proxy`. `urllib` prefers the lowercase spelling when
/// both exist, so whichever are set are updated, both when neither is.
fn loopback_bypass(environment: &[(String, String)]) -> Vec<(String, String)> {
    let set: Vec<&str> = NO_PROXY.iter().copied().filter(|name| get(environment, name).is_some()).collect();
    let targets = if set.is_empty() { NO_PROXY.to_vec() } else { set };
    targets
        .into_iter()
        .filter_map(|name| {
            let current = get(environment, name);
            let entries = with_loopback(split(current.unwrap_or_default()));
            (Some(entries.as_str()) != current).then(|| (name.to_owned(), entries))
        })
        .collect()
}

/// With no proxy in the environment: the system's HTTP and HTTPS proxies, and its bypass list plus loopback added to
/// the environment's `no_proxy`.
fn system_vars(environment: &[(String, String)], system: &SystemProxy) -> Vec<(String, String)> {
    let mut out = vec![];
    for (proxy, names) in
        [(&system.http, ["http_proxy", "HTTP_PROXY"]), (&system.https, ["https_proxy", "HTTPS_PROXY"])]
    {
        if let Some(address) = proxy {
            out.extend(names.map(|name| (name.to_owned(), format!("http://{address}"))));
        }
    }
    let mut entries: Vec<String> = NO_PROXY.iter().filter_map(|name| get(environment, name)).flat_map(split).collect();
    entries.extend(system.exceptions.iter().filter_map(|e| exception(e)));
    let no_proxy = with_loopback(entries);
    out.extend(NO_PROXY.iter().map(|name| ((*name).to_owned(), no_proxy.clone())));
    out
}

/// A `<scheme>_proxy` variable with a value (the ones `urllib.request.getproxies` reads), `no_proxy` and Node.js's
/// switch that only says whether to read them aside.
fn has_proxy(environment: &[(String, String)]) -> bool {
    environment.iter().any(|(name, value)| {
        let name = name.to_ascii_lowercase();
        !value.is_empty() && name.ends_with("_proxy") && !matches!(name.as_str(), "no_proxy" | "node_use_env_proxy")
    })
}

fn split(list: &str) -> Vec<String> {
    list.split(',').map(str::trim).filter(|e| !e.is_empty()).map(str::to_owned).collect()
}

/// `entries` and then the loopback hosts, each once, as one list. `*` (bypass everything) stays `*` alone: `urllib`
/// reads it only as the whole value.
fn with_loopback(entries: Vec<String>) -> String {
    if entries.iter().any(|e| e == "*") {
        return "*".to_owned();
    }
    let mut list: Vec<String> = vec![];
    for entry in entries.into_iter().chain(LOOPBACK.map(str::to_owned)) {
        if !list.contains(&entry) {
            list.push(entry);
        }
    }
    list.join(",")
}

/// A system bypass entry as `no_proxy` writes it: `*.local` is `.local`; hosts, addresses and full CIDR ranges stay;
/// what `no_proxy` can't say (`169.254/16`, other wildcards) is left out. Go, curl and Node clients honor a CIDR
/// range; Python's `urllib` matches `no_proxy` by name suffix only, so a Python agent sends an address in such a range
/// to the proxy (which reaches it as a direct request would; Clash and Surge route private ranges direct). Before,
/// that agent didn't start at all.
fn exception(entry: &str) -> Option<String> {
    let entry = entry.trim();
    let entry = entry.strip_prefix('*').unwrap_or(entry);
    if entry.is_empty() || entry.contains('*') || entry.contains(char::is_whitespace) {
        return None;
    }
    match entry.split_once('/') {
        Some((net, bits)) => {
            let full = net.parse::<std::net::IpAddr>().is_ok() && bits.parse::<u8>().is_ok();
            full.then(|| entry.to_owned())
        }
        None => Some(entry.to_owned()),
    }
}

#[cfg(target_os = "macos")]
use macos::system;
#[cfg(windows)]
use windows::system;

/// Linux has no one system proxy: programs there read the environment.
#[cfg(not(any(target_os = "macos", windows)))]
fn system() -> Option<SystemProxy> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
        pairs.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect()
    }

    #[test]
    fn a_proxy_url_gives_its_host_and_port() {
        assert_eq!(proxy_host("http://user:pw@proxy.lan:3128/").as_deref(), Some("proxy.lan:3128"));
        assert_eq!(proxy_host("socks5://10.0.0.1:1080").as_deref(), Some("10.0.0.1:1080"));
        assert_eq!(proxy_host("http://proxy.lan").as_deref(), Some("proxy.lan:80"), "the scheme's own port");
    }

    #[test]
    fn the_proxy_in_front_is_the_launchs_http_one() {
        let of = |pairs: &[(&str, &str)]| upstream(&env(pairs)).map(|url| url.to_string());
        let socks = [("https_proxy", "http://127.0.0.1:7890"), ("ALL_PROXY", "socks5://127.0.0.1:7891")];
        assert_eq!(of(&socks).as_deref(), Some("http://127.0.0.1:7890/"));
        assert_eq!(http_proxy("proxy.lan:3128").map(|url| url.to_string()).as_deref(), Some("http://proxy.lan:3128/"));
        assert_eq!(http_proxy("socks5://127.0.0.1:1080"), None, "not spoken here");
    }

    /// Every `no_proxy` spelling set to `value`.
    fn no_proxy(value: &str) -> Vec<(String, String)> {
        NO_PROXY.iter().map(|name| ((*name).to_owned(), value.to_owned())).collect()
    }

    /// Clash's "set as system proxy": HTTP, HTTPS and SOCKS on one port.
    fn clash() -> SystemProxy {
        SystemProxy {
            http: Some("127.0.0.1:7893".into()),
            https: Some("127.0.0.1:7893".into()),
            socks: true,
            exceptions: vec!["*.local".into(), "169.254/16".into(), "192.168.0.0/16".into(), "localhost".into()],
        }
    }

    #[test]
    fn a_proxy_in_the_environment_gets_loopback_added_to_no_proxy() {
        let out = loopback_bypass(&env(&[("ALL_PROXY", "socks5://127.0.0.1:7890")]));
        assert_eq!(out, no_proxy("localhost,127.0.0.1,::1"));
    }

    #[test]
    fn an_existing_no_proxy_keeps_its_entries_and_only_its_spelling_changes() {
        let out = loopback_bypass(&env(&[("socks_proxy", "socks5://h:1"), ("no_proxy", "corp.example, localhost")]));
        assert_eq!(out, env(&[("no_proxy", "corp.example,localhost,127.0.0.1,::1")]));
    }

    /// Windows' variable names ignore case: `No_Proxy` is the `no_proxy` there, and gets extended.
    #[cfg(windows)]
    #[test]
    fn a_no_proxy_in_another_case_is_extended_on_windows() {
        let out = loopback_bypass(&env(&[("HTTPS_PROXY", "http://h:1"), ("No_Proxy", "corp.example")]));
        assert_eq!(out, env(&[("no_proxy", "corp.example,localhost,127.0.0.1,::1")]));
    }

    #[test]
    fn a_no_proxy_that_already_lists_loopback_is_left_alone() {
        let out = loopback_bypass(&env(&[("https_proxy", "http://h:1"), ("no_proxy", "localhost,127.0.0.1,::1")]));
        assert_eq!(out, vec![]);
    }

    #[test]
    fn a_bypass_everything_no_proxy_stays_as_it_is() {
        let out = loopback_bypass(&env(&[("https_proxy", "http://h:1"), ("no_proxy", "*")]));
        assert!(out.iter().all(|(_, v)| v == "*"), "{out:?}");
        assert!(!out.iter().any(|(n, _)| n == "no_proxy"), "an unchanged value isn't set again: {out:?}");
    }

    #[test]
    fn the_system_proxy_is_passed_on_with_loopback_bypassed() {
        let out = system_vars(&env(&[("PATH", "/bin")]), &clash());
        let bypass = ".local,192.168.0.0/16,localhost,127.0.0.1,::1";
        let mut expected = env(&[
            ("http_proxy", "http://127.0.0.1:7893"),
            ("HTTP_PROXY", "http://127.0.0.1:7893"),
            ("https_proxy", "http://127.0.0.1:7893"),
            ("HTTPS_PROXY", "http://127.0.0.1:7893"),
        ]);
        expected.extend(no_proxy(bypass));
        assert_eq!(out, expected);
    }

    #[test]
    fn a_socks_only_system_proxy_still_gets_loopback_bypassed() {
        let socks = SystemProxy { socks: true, ..SystemProxy::default() };
        assert_eq!(system_vars(&[], &socks), no_proxy("localhost,127.0.0.1,::1"));
    }

    #[test]
    fn a_command_s_own_variables_count_over_the_process_s() {
        let mut command = std::process::Command::new("agent");
        command.env("CODYNC_PROXY_T", "1").env_remove("PATH");
        let environment = environment(&command);
        assert_eq!(get(&environment, "CODYNC_PROXY_T"), Some("1"));
        assert_eq!(get(&environment, "PATH"), None);
    }

    /// The System Configuration read runs (and on a Mac with a system proxy, finds it).
    #[cfg(target_os = "macos")]
    #[test]
    fn the_system_proxy_reads() {
        let system = system().expect("the dynamic store answers");
        assert!(system.exceptions.iter().all(|e| !e.is_empty()), "{system:?}");
    }

    #[test]
    fn an_empty_proxy_variable_is_no_proxy() {
        assert!(!has_proxy(&env(&[("HTTPS_PROXY", ""), ("no_proxy", "x")])));
    }

    #[test]
    fn node_s_switch_to_read_the_variables_is_no_proxy() {
        assert!(!has_proxy(&env(&[("NODE_USE_ENV_PROXY", "1")])));
        assert!(has_proxy(&env(&[("NODE_USE_ENV_PROXY", "1"), ("HTTPS_PROXY", "http://h:1")])));
    }
}
