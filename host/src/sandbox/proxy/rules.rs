//! Which hosts a sandboxed agent may connect to: the patterns the user lists, and what they match.

use anyhow::{Result, bail};
use std::net::IpAddr;
use url::Host;

/// A domain the user lists, as it is saved: `example.com` (that host alone), `*.example.com` (its subdomains),
/// `**.example.com` (both), or an IP address. A pasted address (`https://example.com/a`) gives its host.
pub(crate) fn checked(text: &str) -> Result<String> {
    let text = text.trim();
    let text = text.split_once("://").map_or(text, |(_, rest)| rest);
    let text = text.split(['/', '?', '#']).next().unwrap_or_default();
    let (stars, name) =
        ["**.", "*."].iter().find_map(|stars| Some((*stars, text.strip_prefix(stars)?))).unwrap_or(("", text));
    // A port is dropped: a listed domain is open on every port.
    let name = match name.rsplit_once(':') {
        Some((host, port)) if !host.contains(':') && port.parse::<u16>().is_ok() => host,
        _ => name,
    };
    let Some(host) = host(name) else { bail!("“{text}” isn't a domain") };
    match host.parse::<IpAddr>() {
        Ok(ip) if ip.is_loopback() || ip.is_unspecified() => {
            bail!("{ip} is this computer: add the port under local ports instead")
        }
        Ok(_) if !stars.is_empty() => bail!("“{text}” isn't a domain"),
        Ok(_) => return Ok(host),
        Err(_) => {}
    }
    if is_localhost(&host) {
        bail!("localhost is this computer: add the port under local ports instead");
    }
    let letters = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.');
    if !host.contains('.') || !host.chars().all(letters) || host.split('.').any(str::is_empty) {
        bail!("“{text}” isn't a domain (one like registry.npmjs.org or *.example.com)");
    }
    Ok(format!("{stars}{host}"))
}

/// `name` as it is compared: lowercase, international names in their `xn--` form, an IP address however it is written
/// (`0x7f.1`) in its usual one without brackets, no dot at the end.
pub(super) fn host(name: &str) -> Option<String> {
    let name = name.strip_suffix('.').unwrap_or(name);
    let bare = name.strip_prefix('[').and_then(|n| n.strip_suffix(']')).unwrap_or(name);
    if let Ok(ip) = bare.parse::<IpAddr>() {
        return Some(ip.to_string());
    }
    match Host::parse(name).ok()? {
        Host::Domain(name) => Some(name).filter(|name| !name.is_empty()),
        Host::Ipv4(ip) => Some(ip.to_string()),
        Host::Ipv6(ip) => Some(ip.to_string()),
    }
}

/// Whether `host` (from [`host`]) names this computer.
pub(super) fn is_localhost(host: &str) -> bool {
    host == "localhost" || host.ends_with(".localhost")
}

/// Whether `host` (from [`host`]) is one `pattern` names: [`checked`]'s, or one of an agent's own
/// (`codync_agent::network`), where a star may also stand for the start of a name (`*-x.example.com`)
/// and `<region>` for an AWS region.
pub(super) fn matches(pattern: &str, host: &str) -> bool {
    if let Some(domain) = pattern.strip_prefix("**.") {
        return host == domain || under(host, domain);
    }
    if let Some(domain) = pattern.strip_prefix("*.") {
        return under(host, domain);
    }
    let between = |start: &str, end: &str| host.strip_prefix(start).and_then(|rest| rest.strip_suffix(end));
    if let Some((start, end)) = pattern.split_once("<region>") {
        return between(start, end).is_some_and(is_aws_region);
    }
    match pattern.split_once('*') {
        Some((start, end)) => between(start, end).is_some_and(|part| !part.is_empty() && !part.contains('.')),
        None => host == pattern,
    }
}

/// `us-east-1`, `us-gov-west-1`: words of letters, then a number. `s3` and `s3-us-west-2`, where a bucket of anyone's
/// has any name, aren't.
fn is_aws_region(name: &str) -> bool {
    let letters = |word: &str| !word.is_empty() && word.bytes().all(|b| b.is_ascii_lowercase());
    name.rsplit_once('-').is_some_and(|(words, number)| {
        words.contains('-')
            && words.split('-').all(letters)
            && !number.is_empty()
            && number.bytes().all(|b| b.is_ascii_digit())
    })
}

fn under(host: &str, domain: &str) -> bool {
    host.strip_suffix(domain).is_some_and(|start| start.len() > 1 && start.ends_with('.'))
        && host.parse::<IpAddr>().is_err()
}

/// Whether `ip` is on the internet, not this computer, the local network, a tailnet or a cloud's metadata service.
/// 198.18.0.0/15 counts as the internet: Clash's and Surge's fake-IP mode answers every name with one, which their
/// own network interface then takes out.
pub(super) fn is_public(ip: IpAddr) -> bool {
    let ip = ip.to_canonical();
    let fake = matches!(ip, IpAddr::V4(v4) if matches!(v4.octets(), [198, 18 | 19, ..]));
    fake || crate::icons::public_ip(ip)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_domain_is_saved_the_way_it_is_compared() {
        let ok = |text: &str| checked(text).unwrap();
        assert_eq!(ok(" Registry.NPMJS.org. "), "registry.npmjs.org");
        assert_eq!(ok("https://registry.npmjs.org/left-pad?x"), "registry.npmjs.org");
        assert_eq!(ok("example.com:8443"), "example.com");
        assert_eq!(ok("*.GitHub.com"), "*.github.com");
        assert_eq!(ok("**.example.com"), "**.example.com");
        assert_eq!(ok("bücher.example"), "xn--bcher-kva.example");
        assert_eq!(ok("192.168.1.5"), "192.168.1.5");
        assert_eq!(ok("[fd00::1]"), "fd00::1");
        for bad in [
            "",
            "*",
            "*.",
            "*.com",
            "com",
            "a b.com",
            "*.1.2.3.4",
            "a*.example.com",
            "a..b",
            "localhost",
            "127.0.0.1",
            "http://localhost:3000",
            "0.0.0.0",
            "::1",
            "0x7f.1",
        ] {
            assert!(checked(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_pattern_matches_whole_labels_only() {
        assert!(matches("example.com", "example.com") && !matches("example.com", "a.example.com"));
        assert!(matches("*.example.com", "a.b.example.com") && !matches("*.example.com", "example.com"));
        assert!(matches("**.example.com", "example.com") && matches("**.example.com", "a.example.com"));
        for evil in ["evilexample.com", "example.com.evil.net", ".example.com"] {
            assert!(!matches("*.example.com", evil) && !matches("**.example.com", evil), "{evil}");
        }
        assert!(matches("*-pa.googleapis.com", "eu-pa.googleapis.com"));
        assert!(!matches("*-pa.googleapis.com", "evil.x-pa.googleapis.com"));
        assert!(!matches("*-pa.googleapis.com", "-pa.googleapis.com"));
        let bedrock = "bedrock-runtime.<region>.amazonaws.com";
        for region in ["us-east-1", "us-gov-west-1", "ap-southeast-2"] {
            assert!(matches(bedrock, &format!("bedrock-runtime.{region}.amazonaws.com")), "{region}");
        }
        for anyones in
            ["s3", "s3-us-west-2", "s3-accelerate", "s3-website-us-east-1", "evil.us-east-1", "", "us-east-", "x-1"]
        {
            assert!(!matches(bedrock, &format!("bedrock-runtime.{anyones}.amazonaws.com")), "{anyones}");
        }
    }

    #[test]
    fn an_address_is_the_same_however_it_is_written() {
        for text in ["0x7f000001", "2130706433", "127.1", "127.0.0.1."] {
            assert_eq!(host(text).as_deref(), Some("127.0.0.1"), "{text}");
        }
        assert_eq!(host("[::1]").as_deref(), Some("::1"));
        assert_eq!(host("a b"), None);
    }

    #[test]
    fn the_local_network_and_the_metadata_service_arent_public() {
        let public = |ip: &str| is_public(ip.parse().unwrap());
        for ip in [
            "127.0.0.1",
            "10.0.0.1",
            "192.168.1.1",
            "169.254.169.254",
            "100.100.1.1",
            "0.0.0.0",
            "::1",
            "fd00::1",
            "fe80::1",
            "::ffff:127.0.0.1",
            "::ffff:10.0.0.1",
            "224.0.0.1",
            "64:ff9b::a00:1",
        ] {
            assert!(!public(ip), "{ip}");
        }
        for ip in ["1.1.1.1", "104.16.0.1", "2606:4700::1111", "198.18.0.5"] {
            assert!(public(ip), "{ip}");
        }
    }
}
