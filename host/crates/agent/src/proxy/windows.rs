//! Reading Windows' system proxy: the user's Internet Settings, where Windows Settings and proxy tools (Clash,
//! `v2rayN`) keep it. Browsers and `WinINet` programs follow it; agents built on Node.js, Rust or Go read only the
//! `*_proxy` variables, so it reaches them as those.

use super::SystemProxy;

#[cfg(windows)]
const INTERNET_SETTINGS: &str = r"Software\Microsoft\Windows\CurrentVersion\Internet Settings";

/// The system proxy, or `None` when it is off or can't be read. A setup script (`AutoConfigURL`) isn't run.
#[cfg(windows)]
pub(super) fn system() -> Option<SystemProxy> {
    read(INTERNET_SETTINGS)
}

/// The proxy that the settings under the user's registry key `path` describe.
#[cfg(windows)]
fn read(path: &str) -> Option<SystemProxy> {
    let key = windows_registry::CURRENT_USER.open(path).ok()?;
    // Turning the proxy off leaves the other two values as they were.
    if key.get_u32("ProxyEnable").ok()? == 0 {
        return None;
    }
    Some(parse(&key.get_string("ProxyServer").ok()?, &key.get_string("ProxyOverride").unwrap_or_default()))
}

/// `ProxyServer` (one `host:port` for every protocol, or `http=host:port;https=host:port;socks=host:port`) and
/// `ProxyOverride` (hosts that go direct, split by `;`) as a [`SystemProxy`].
fn parse(server: &str, overrides: &str) -> SystemProxy {
    let mut proxy = SystemProxy::default();
    for entry in server.split([';', ' ']).filter(|e| !e.is_empty()) {
        match entry.split_once('=') {
            None if entry.starts_with("socks") => proxy.socks = true,
            None => {
                proxy.http = address(entry);
                proxy.https.clone_from(&proxy.http);
            }
            Some((protocol, at)) => match protocol.to_ascii_lowercase().as_str() {
                "http" => proxy.http = address(at),
                "https" => proxy.https = address(at),
                "socks" => proxy.socks = true,
                _ => {}
            },
        }
    }
    // `<local>` (every name without a dot) can't be said in `no_proxy`; loopback is added to it anyway.
    let hosts = overrides.split(';').map(str::trim).filter(|e| !e.is_empty() && !e.starts_with('<'));
    proxy.exceptions = hosts.map(|host| address_range(host).unwrap_or_else(|| host.to_owned())).collect();
    proxy
}

/// An entry's `host:port`, whether or not it is written as a URL. Port 80 when it names none, as `WinINet` takes it.
fn address(entry: &str) -> Option<String> {
    let url = if entry.contains("://") { entry.to_owned() } else { format!("http://{entry}") };
    super::proxy_host(&url)
}

/// An address wildcard (`192.168.*`, as proxy tools write private networks) as the CIDR range `no_proxy` takes.
fn address_range(host: &str) -> Option<String> {
    let octets: Vec<&str> = host.strip_suffix(".*")?.split('.').filter(|o| *o != "*").collect();
    let numbers = octets.len() < 4 && octets.iter().all(|o| o.parse::<u8>().is_ok());
    numbers.then(|| format!("{}{}/{}", octets.join("."), ".0".repeat(4 - octets.len()), octets.len() * 8))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn both(address: &str) -> SystemProxy {
        SystemProxy { http: Some(address.into()), https: Some(address.into()), ..SystemProxy::default() }
    }

    #[test]
    fn one_address_is_the_proxy_of_http_and_https() {
        assert_eq!(parse("127.0.0.1:7890", ""), both("127.0.0.1:7890"));
        assert_eq!(parse("http://proxy.lan:3128/", ""), both("proxy.lan:3128"));
        assert_eq!(parse("proxy.lan", ""), both("proxy.lan:80"));
        assert_eq!(parse("[::1]:7890", ""), both("[::1]:7890"));
    }

    #[test]
    fn each_protocol_keeps_its_own_proxy_and_socks_is_only_noted() {
        let proxy = parse("http=127.0.0.1:7890;https=127.0.0.1:7891;ftp=127.0.0.1:21;socks=127.0.0.1:7892", "");
        let expected = SystemProxy {
            http: Some("127.0.0.1:7890".into()),
            https: Some("127.0.0.1:7891".into()),
            socks: true,
            exceptions: vec![],
        };
        assert_eq!(proxy, expected);
        for socks in ["socks=127.0.0.1:1080", "socks5://127.0.0.1:1080"] {
            assert_eq!(parse(socks, ""), SystemProxy { socks: true, ..SystemProxy::default() }, "{socks}");
        }
    }

    #[test]
    fn an_entry_with_no_address_is_no_proxy() {
        assert!(!parse("", "").is_on());
        assert!(!parse("https=;http=:", "").is_on());
    }

    /// Clash's bypass list on Windows.
    #[test]
    fn private_networks_in_the_bypass_list_become_ranges() {
        let proxy =
            parse("127.0.0.1:7890", "localhost;127.*;192.168.*;10.*;172.16.*;*.corp.example; build.lan ;<local>");
        assert_eq!(
            proxy.exceptions,
            [
                "localhost",
                "127.0.0.0/8",
                "192.168.0.0/16",
                "10.0.0.0/8",
                "172.16.0.0/16",
                "*.corp.example",
                "build.lan"
            ]
        );
        assert_eq!(address_range("10.1.*.*").as_deref(), Some("10.1.0.0/16"));
        for host in ["*", "intranet.*", "*.local", "10.0.0.1"] {
            assert_eq!(address_range(host), None, "{host}");
        }
    }

    /// The registry as Windows Settings writes it, under a key of the test's own.
    #[cfg(windows)]
    #[test]
    fn the_settings_are_read_while_the_proxy_is_on() {
        let path = format!(r"Software\CodyncTest\proxy-{}", std::process::id());
        let key = windows_registry::CURRENT_USER.create(&path).expect("a key of the test's own");
        assert_eq!(read(&path), None, "never set");
        key.set_string("ProxyServer", "127.0.0.1:7890").expect("set");
        key.set_u32("ProxyEnable", 1).expect("set");
        assert_eq!(read(&path), Some(both("127.0.0.1:7890")), "no bypass list");
        key.set_string("ProxyOverride", "*.corp.example;<local>").expect("set");
        assert_eq!(read(&path).map(|p| p.exceptions), Some(vec!["*.corp.example".to_owned()]));
        key.set_u32("ProxyEnable", 0).expect("set");
        assert_eq!(read(&path), None, "turned off, its address left behind");
        windows_registry::CURRENT_USER.remove_tree(&path).expect("removed");
    }
}
