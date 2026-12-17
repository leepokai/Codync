//! Reading the Windows `WinINet` system proxy from the per-user registry key.

use super::SystemProxy;

/// The `WinINet` registry key Windows Settings and proxy tools (Clash, `v2rayN`, Mihomo) write to.
#[cfg(windows)]
const INTERNET_SETTINGS: &str = r"Software\Microsoft\Windows\CurrentVersion\Internet Settings";

/// The system proxy, or `None` when disabled, unset, or unreadable.
#[cfg(windows)]
pub(super) fn system() -> Option<SystemProxy> {
    let key = windows_registry::CURRENT_USER.open(INTERNET_SETTINGS).ok()?;
    let enabled = key.get_u32("ProxyEnable").ok()?;
    let server = key.get_string("ProxyServer").ok();
    let bypass = key.get_string("ProxyOverride").ok();
    parse(enabled != 0, server.as_deref(), bypass.as_deref())
}

/// Parses `WinINet`'s `ProxyEnable`, `ProxyServer` and `ProxyOverride` values as a [`SystemProxy`].
///
/// `ProxyServer` is either one address for all web schemes (`127.0.0.1:7890`) or a semicolon/space-separated
/// list of `scheme=address` pairs (`http=127.0.0.1:7890;https=127.0.0.1:7891;socks=127.0.0.1:7892`).
/// `ProxyOverride` is a semicolon-separated bypass list; `WinINet` tokens such as `<local>` are dropped so they
/// never leak into `no_proxy`.
fn parse(enabled: bool, server: Option<&str>, bypass: Option<&str>) -> Option<SystemProxy> {
    if !enabled {
        return None;
    }
    let server = server.map(str::trim).filter(|s| !s.is_empty())?;
    let mut out = SystemProxy::default();
    if server.contains('=') {
        for entry in split_scheme_entries(server) {
            let Some((scheme, addr)) = entry.split_once('=') else { continue };
            let scheme = scheme.trim();
            let addr = addr.trim();
            match scheme.to_ascii_lowercase().as_str() {
                "http" if out.http.is_none() => out.http = parse_http_proxy(addr),
                "https" if out.https.is_none() => out.https = parse_http_proxy(addr),
                s if is_socks_scheme(s) && has_valid_socks_proxy(addr) => out.socks = true,
                _ => {}
            }
        }
    } else if is_socks_url(server) {
        out.socks = has_valid_socks_proxy(server);
    } else if let Some(addr) = parse_http_proxy(server) {
        out.http = Some(addr.clone());
        out.https = Some(addr);
    }
    if !out.is_on() {
        return None;
    }
    out.exceptions = parse_exceptions(bypass);
    Some(out)
}

/// Splits a per-scheme `ProxyServer` value on `;`, and also on whitespace when a segment carries more than one `=`.
fn split_scheme_entries(server: &str) -> Vec<&str> {
    let mut out = vec![];
    for part in server.split(';') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        if part.matches('=').count() > 1 {
            out.extend(part.split_whitespace());
        } else {
            out.push(part);
        }
    }
    out
}

fn is_socks_scheme(scheme: &str) -> bool {
    ["socks", "socks4", "socks4a", "socks5", "socks5h"].iter().any(|s| scheme.eq_ignore_ascii_case(s))
}

fn is_socks_url(raw: &str) -> bool {
    raw.split_once("://").is_some_and(|(scheme, _)| is_socks_scheme(scheme))
}

/// Normalizes one HTTP/HTTPS proxy entry (`127.0.0.1:7890`, `http://127.0.0.1:7890/`, `[::1]:7890`) to `host:port`.
/// Bare hosts default to their scheme's port; malformed entries, credentials, paths and other schemes return `None`.
fn parse_http_proxy(raw: &str) -> Option<String> {
    let raw = raw.trim();
    if raw.is_empty() || raw.contains(char::is_whitespace) || raw.trim_end_matches('/').ends_with(':') {
        return None;
    }
    let parsed = if let Some((scheme, _)) = raw.split_once("://") {
        if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
            return None;
        }
        url::Url::parse(raw).ok()?
    } else {
        url::Url::parse(&format!("http://{raw}")).ok()?
    };
    if !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.path() != "/"
        || parsed.query().is_some()
        || parsed.fragment().is_some()
    {
        return None;
    }
    let host = parsed.host_str()?;
    let port = parsed.port_or_known_default().filter(|&p| p != 0)?;
    Some(format!("{host}:{port}"))
}

fn has_valid_socks_proxy(raw: &str) -> bool {
    let raw = raw.trim();
    let target = match raw.split_once("://") {
        Some((scheme, rest)) if is_socks_scheme(scheme) && !rest.contains("://") => rest,
        Some(_) => return false,
        None => raw,
    };
    parse_http_proxy(target).is_some()
}

/// Splits `ProxyOverride` on `;` (and `,`), dropping empty entries and `WinINet` sentinels such as `<local>`.
fn parse_exceptions(bypass: Option<&str>) -> Vec<String> {
    let is_sentinel = |entry: &str| entry.starts_with('<') && entry.ends_with('>');
    bypass
        .unwrap_or_default()
        .split([';', ','])
        .map(str::trim)
        .filter(|entry| !entry.is_empty() && !is_sentinel(entry))
        .map(str::to_owned)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proxy::{NO_PROXY, system_vars};

    fn env(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
        pairs.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect()
    }

    fn no_proxy(value: &str) -> Vec<(String, String)> {
        NO_PROXY.iter().map(|name| ((*name).to_owned(), value.to_owned())).collect()
    }

    #[test]
    fn disabled_proxy_returns_none_even_with_stale_server() {
        assert_eq!(parse(false, Some("127.0.0.1:7890"), Some("localhost;<local>")), None);
    }

    #[test]
    fn single_server_applies_to_http_and_https_and_strips_local_sentinel() {
        let proxy =
            parse(true, Some("127.0.0.1:7890"), Some("localhost;127.*;10.*;*.local;<local>;192.168.0.0/16")).unwrap();
        assert_eq!(
            proxy,
            SystemProxy {
                http: Some("127.0.0.1:7890".into()),
                https: Some("127.0.0.1:7890".into()),
                socks: false,
                exceptions: vec![
                    "localhost".into(),
                    "127.*".into(),
                    "10.*".into(),
                    "*.local".into(),
                    "192.168.0.0/16".into(),
                ],
            }
        );

        let vars = system_vars(&[], &proxy);
        let mut expected = env(&[
            ("http_proxy", "http://127.0.0.1:7890"),
            ("HTTP_PROXY", "http://127.0.0.1:7890"),
            ("https_proxy", "http://127.0.0.1:7890"),
            ("HTTPS_PROXY", "http://127.0.0.1:7890"),
        ]);
        expected.extend(no_proxy("localhost,.local,192.168.0.0/16,127.0.0.1,::1"));
        assert_eq!(vars, expected);
    }

    #[test]
    fn per_scheme_server_parses_http_https_and_socks_without_exporting_socks() {
        let proxy = parse(
            true,
            Some("http=127.0.0.1:7890;https=127.0.0.1:7891;socks=127.0.0.1:7892;ftp=127.0.0.1:21"),
            Some("*.corp.example;<LOCAL>;<-loopback>"),
        )
        .unwrap();
        assert_eq!(
            proxy,
            SystemProxy {
                http: Some("127.0.0.1:7890".into()),
                https: Some("127.0.0.1:7891".into()),
                socks: true,
                exceptions: vec!["*.corp.example".into()],
            }
        );

        let vars = system_vars(&[], &proxy);
        let mut expected = env(&[
            ("http_proxy", "http://127.0.0.1:7890"),
            ("HTTP_PROXY", "http://127.0.0.1:7890"),
            ("https_proxy", "http://127.0.0.1:7891"),
            ("HTTPS_PROXY", "http://127.0.0.1:7891"),
        ]);
        expected.extend(no_proxy(".corp.example,localhost,127.0.0.1,::1"));
        assert_eq!(vars, expected);
        assert!(
            !vars.iter().any(|(k, _)| k.eq_ignore_ascii_case("all_proxy") || k.eq_ignore_ascii_case("socks_proxy"))
        );

        let space_separated = parse(true, Some("http=127.0.0.1:7890 https=127.0.0.1:7891"), None).unwrap();
        assert_eq!(space_separated.http.as_deref(), Some("127.0.0.1:7890"));
        assert_eq!(space_separated.https.as_deref(), Some("127.0.0.1:7891"));

        let first_wins = parse(true, Some("http=127.0.0.1:7890;http=127.0.0.1:9999"), None).unwrap();
        assert_eq!(first_wins.http.as_deref(), Some("127.0.0.1:7890"));
        assert_eq!(first_wins.https, None);
    }

    #[test]
    fn socks_only_server_sets_socks_flag_and_still_bypasses_loopback() {
        for raw in ["socks=127.0.0.1:1080", "socks5://127.0.0.1:1080", "socks=socks5://[::1]:1080"] {
            let proxy = parse(true, Some(raw), Some("<local>")).unwrap();
            assert_eq!(proxy, SystemProxy { http: None, https: None, socks: true, exceptions: vec![] }, "{raw}");
            assert_eq!(system_vars(&[], &proxy), no_proxy("localhost,127.0.0.1,::1"), "{raw}");
        }
    }

    #[test]
    fn normalizes_scheme_prefixes_ipv6_and_ignores_malformed_entries() {
        let with_scheme = parse(true, Some("http://127.0.0.1:7890/"), None).unwrap();
        assert_eq!(with_scheme.http.as_deref(), Some("127.0.0.1:7890"));
        assert_eq!(with_scheme.https.as_deref(), Some("127.0.0.1:7890"));

        let ipv6 = parse(true, Some("[::1]:7890"), None).unwrap();
        assert_eq!(ipv6.http.as_deref(), Some("[::1]:7890"));
        assert_eq!(ipv6.https.as_deref(), Some("[::1]:7890"));

        let bare_host = parse(true, Some("proxy.corp.example"), None).unwrap();
        assert_eq!(bare_host.http.as_deref(), Some("proxy.corp.example:80"));
        assert_eq!(bare_host.https.as_deref(), Some("proxy.corp.example:80"));

        let per_scheme_urls =
            parse(true, Some("http=http://127.0.0.1:7890/;https=https://proxy.corp.example:8443"), None).unwrap();
        assert_eq!(per_scheme_urls.http.as_deref(), Some("127.0.0.1:7890"));
        assert_eq!(per_scheme_urls.https.as_deref(), Some("proxy.corp.example:8443"));

        for invalid in [
            "",
            "   ",
            ":7890",
            "127.0.0.1:",
            "127.0.0.1:0",
            "127.0.0.1:99999",
            "127.0.0.1:abc",
            "bad host:7890",
            "ftp=127.0.0.1:21",
            "ftp://127.0.0.1:21",
            "http=socks5://127.0.0.1:1080",
            "http://user:pw@127.0.0.1:7890",
            "http://127.0.0.1:7890/pac.js",
            "socks5://",
            "socks=socks5://http://127.0.0.1:1080",
        ] {
            assert_eq!(parse(true, Some(invalid), None), None, "expected None for {invalid:?}");
        }
        assert_eq!(parse(true, None, Some("localhost")), None);
    }

    #[test]
    fn bypass_entries_merge_with_existing_no_proxy_and_strip_sentinels() {
        let proxy = parse(true, Some("127.0.0.1:7890"), Some("*.internal, 10.0.0.0/8 ; <local> ; ")).unwrap();
        let vars = system_vars(&env(&[("no_proxy", "corp.example")]), &proxy);
        let mut expected = env(&[
            ("http_proxy", "http://127.0.0.1:7890"),
            ("HTTP_PROXY", "http://127.0.0.1:7890"),
            ("https_proxy", "http://127.0.0.1:7890"),
            ("HTTPS_PROXY", "http://127.0.0.1:7890"),
        ]);
        expected.extend(no_proxy("corp.example,.internal,10.0.0.0/8,localhost,127.0.0.1,::1"));
        assert_eq!(vars, expected);
    }

    /// The Windows registry read runs without panicking, and when a system proxy is on, `apply` forwards it with
    /// loopback bypassed and `<local>` stripped (and `addresses` reports the same HTTP/HTTPS proxies when no
    /// `*_proxy` variable is set in the process environment).
    #[cfg(windows)]
    #[test]
    fn the_windows_system_proxy_reads_and_applies() {
        let mut cmd = std::process::Command::new("agent");
        for (k, _) in std::env::vars_os() {
            if let Some(name) = k.to_str()
                && crate::proxy::has_proxy(&[(name.to_owned(), "x".to_owned())])
            {
                cmd.env_remove(name);
            }
        }
        crate::proxy::apply(&mut cmd);
        let applied: Vec<(String, String)> =
            cmd.get_envs().filter_map(|(k, v)| Some((k.to_str()?.to_owned(), v?.to_str()?.to_owned()))).collect();

        if let Some(sys) = system() {
            assert!(sys.is_on(), "{sys:?}");
            assert!(sys.exceptions.iter().all(|e| !e.is_empty() && !e.eq_ignore_ascii_case("<local>")), "{sys:?}");
            if let Some(http) = &sys.http {
                assert_eq!(
                    crate::proxy::get(&applied, "http_proxy"),
                    Some(format!("http://{http}").as_str()),
                    "{applied:?}"
                );
            }
            if let Some(https) = &sys.https {
                assert_eq!(
                    crate::proxy::get(&applied, "https_proxy"),
                    Some(format!("http://{https}").as_str()),
                    "{applied:?}"
                );
            }
            let no_proxy = crate::proxy::get(&applied, "no_proxy").unwrap();
            assert!(no_proxy.contains("localhost") && no_proxy.contains("127.0.0.1") && no_proxy.contains("::1"));
            assert!(!no_proxy.to_ascii_lowercase().contains("<local>"), "{no_proxy}");
            if !crate::proxy::has_proxy(&crate::proxy::own_environment()) {
                let expected: Vec<String> = sys.http.into_iter().chain(sys.https).collect();
                assert_eq!(crate::proxy::addresses(), expected);
            }
        } else {
            assert_eq!(crate::proxy::get(&applied, "http_proxy"), None);
            assert_eq!(crate::proxy::get(&applied, "https_proxy"), None);
        }
    }
}
