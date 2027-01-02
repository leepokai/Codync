//! The addresses phones dial this host at, sent in the pairing link and every `hello`.

use crate::LockExt;
use serde_json::Value;
use std::net::IpAddr;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};
use tokio::process::Command;

/// The most addresses sent, best first: a phone keeps at most this many, and a longer list is cut to it.
const MAX_ADDRESSES: usize = 16;

/// Addresses the phone can try, best first: the ones set in `CODYNC_EXTERNAL_URL`, Tailscale, then LAN.
pub fn addresses(port: u16) -> Vec<String> {
    // Read once: every hello asks, and a bad entry warns once.
    static EXTERNAL: LazyLock<Vec<String>> =
        LazyLock::new(|| external_urls(&std::env::var("CODYNC_EXTERNAL_URL").unwrap_or_default()));
    let mut urls = Vec::new();
    for url in EXTERNAL.iter().cloned().chain(interface_addresses(port)) {
        if !urls.contains(&url) {
            urls.push(url);
            if urls.len() == MAX_ADDRESSES {
                break;
            }
        }
    }
    urls
}

/// A Tailscale address: its CGNAT range 100.64.0.0/10 or its ULA `fd7a:115c:a1e0::/48`.
pub fn is_tailscale(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let [a, b, ..] = v4.octets();
            a == 100 && (64..128).contains(&b)
        }
        IpAddr::V6(v6) => v6.segments()[..3] == [0xfd7a, 0x115c, 0xa1e0],
    }
}

/// Only cache the DNS name, not the port or the interfaces, which can change between calls.
/// All callers run on the blocking pool. Share one lookup, including a failed one, across concurrent hellos.
fn tailscale_url(port: u16) -> Option<String> {
    static DNS: Mutex<Option<(Instant, Option<String>)>> = Mutex::new(None);
    let mut cached = DNS.locked();
    if cached.as_ref().is_none_or(|(at, _)| at.elapsed() >= Duration::from_secs(30)) {
        let dns = tokio::runtime::Handle::current().block_on(tailscale_dns());
        *cached = Some((Instant::now(), dns));
    }
    let dns = cached.as_ref()?.1.as_ref()?;
    Some(format!("http://{dns}:{port}"))
}

async fn tailscale_dns() -> Option<String> {
    let output = Command::new("tailscale").args(["status", "--json"]).kill_on_drop(true).output();
    let out = tokio::time::timeout(Duration::from_secs(2), output).await.ok()?.ok()?;
    if !out.status.success() {
        return None;
    }
    let v = serde_json::from_slice::<Value>(&out.stdout).ok()?;
    let dns = v["Self"]["DNSName"].as_str()?.trim_end_matches('.');
    (!dns.is_empty()).then(|| dns.to_owned())
}

/// This computer's own addresses that other devices can reach, best first: Tailscale, then LAN.
pub fn interface_addresses(port: u16) -> Vec<String> {
    let mut tailscale = vec![];
    let mut lan = vec![];
    for iface in if_addrs::get_if_addrs().unwrap_or_default() {
        if iface.is_loopback() || is_container_bridge(&iface.name) {
            continue;
        }
        if let IpAddr::V4(ip) = iface.ip() {
            if is_tailscale(IpAddr::V4(ip)) {
                tailscale.push(format!("http://{ip}:{port}"));
            } else if ip.is_private() {
                lan.push(ip);
            }
        }
    }
    tailscale.extend(tailscale_url(port));
    tailscale.sort();
    tailscale.dedup();
    lan.sort_by_key(|ip| (lan_rank(*ip), *ip));
    lan.dedup();
    let lan = lan.into_iter().map(|ip| format!("http://{ip}:{port}"));
    tailscale.into_iter().chain(lan).collect()
}

/// This computer's other addresses, for a server with neither Tailscale nor a private network.
pub fn public_addresses(port: u16) -> Vec<String> {
    let mut public: Vec<std::net::Ipv4Addr> = if_addrs::get_if_addrs()
        .unwrap_or_default()
        .iter()
        .filter(|iface| !iface.is_loopback() && !is_container_bridge(&iface.name))
        .filter_map(|iface| match iface.ip() {
            IpAddr::V4(ip) if !ip.is_private() && !ip.is_link_local() => Some(ip),
            _ => None,
        })
        .collect();
    public.sort();
    public.dedup();
    public.into_iter().map(|ip| format!("http://{ip}:{port}")).collect()
}

/// Home networks first, then office ones, so the cap drops the private ranges container and VM networks favor.
// ponytail: guesses by range; ask the OS for the default route's interface if a LAN address still gets cut.
fn lan_rank(ip: std::net::Ipv4Addr) -> u8 {
    match ip.octets() {
        [192, 168, ..] => 0,
        [10, ..] => 1,
        _ => 2,
    }
}

/// A bridge that containers or VMs on this computer sit behind (Docker, Podman, Kubernetes, libvirt, LXD).
/// No phone reaches the host through one, and a server with many Docker networks has dozens.
fn is_container_bridge(name: &str) -> bool {
    const PREFIXES: [&str; 12] =
        ["docker", "br-", "veth", "virbr", "lxcbr", "lxdbr", "cni", "flannel", "cali", "weave", "podman", "kube"];
    PREFIXES.iter().any(|prefix| name.starts_with(prefix))
}

/// Where phones reach this host besides its own interfaces, such as an HTTPS reverse proxy that forwards
/// `/channel`: comma-separated `http(s)://` URLs at the root of a host (phones dial `<url>/channel`). The pairing
/// link and every `hello` carry them, so a phone keeps them when it refreshes its addresses.
fn external_urls(var: &str) -> Vec<String> {
    var.split(',')
        .map(str::trim)
        .filter(|u| !u.is_empty())
        .filter_map(|u| match reqwest::Url::parse(u) {
            Ok(url)
                if matches!(url.scheme(), "http" | "https")
                    && url.host().is_some()
                    && url.username().is_empty()
                    && url.password().is_none()
                    && url.path() == "/"
                    && url.query().is_none()
                    && url.fragment().is_none() =>
            {
                Some(url.as_str().trim_end_matches('/').to_owned())
            }
            _ => {
                tracing::warn!(
                    url = u,
                    "CODYNC_EXTERNAL_URL entry isn't an http(s) URL at the root of a host (no user or password); ignored"
                );
                None
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    // Isolate PATH, the external URLs and the process-wide cache from the other tests.
    #[cfg(unix)]
    #[test]
    fn repeated_hellos_share_one_lookup_and_keep_unique_urls_before_the_cap() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("codync-dns-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&dir).unwrap();
        let cli = dir.join("tailscale");
        std::fs::write(&cli, "#!/bin/sh\necho called >> calls\necho '{\"Self\":{\"DNSName\":\"host.example.\"}}'\n")
            .unwrap();
        std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o755)).unwrap();
        let run = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "service::addresses::tests::read_addresses", "--ignored"])
            .current_dir(&dir)
            .env("PATH", &dir)
            .env("CODYNC_EXTERNAL_URL", "http://host.example:8080,".repeat(MAX_ADDRESSES) + "https://proxy.example")
            .output()
            .unwrap();
        let calls = std::fs::read_to_string(dir.join("calls")).unwrap();
        std::fs::remove_dir_all(dir).unwrap();
        assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stdout));
        assert_eq!(calls.lines().count(), 1);
    }

    #[cfg(unix)]
    #[tokio::test]
    #[ignore = "run by repeated_hellos_share_one_lookup_and_keep_unique_urls_before_the_cap"]
    async fn read_addresses() {
        tokio::task::spawn_blocking(|| {
            let first = addresses(8080);
            let second = addresses(8081);
            assert_eq!(first[..2], ["http://host.example:8080", "https://proxy.example"]);
            assert!(!first[2..].contains(&first[0]));
            assert!(second.contains(&"http://host.example:8081".to_owned()));
        })
        .await
        .unwrap();
    }

    #[test]
    fn external_urls_keep_http_addresses_only() {
        assert_eq!(
            external_urls(
                " https://codync.example.com/ , ftp://x, nonsense,http://10.0.0.2:8080,https://x.com/codync,https://x.com/?a,https://u:p@x.com"
            ),
            ["https://codync.example.com", "http://10.0.0.2:8080"]
        );
        assert_eq!(external_urls(""), [] as [String; 0]);
    }

    #[test]
    fn home_networks_rank_before_the_cap() {
        let mut ips: Vec<std::net::Ipv4Addr> =
            ["172.20.0.1", "10.0.0.10", "192.168.1.20", "10.0.0.9"].iter().map(|s| s.parse().unwrap()).collect();
        ips.sort_by_key(|ip| (lan_rank(*ip), *ip));
        let sorted: Vec<String> = ips.iter().map(ToString::to_string).collect();
        assert_eq!(sorted, ["192.168.1.20", "10.0.0.9", "10.0.0.10", "172.20.0.1"]);
    }

    #[test]
    fn container_bridges_are_not_addresses() {
        for name in
            ["docker0", "docker_gwbridge", "br-3f2a9c1d7e4b", "veth12ab", "virbr0", "lxdbr0", "cni0", "flannel.1"]
        {
            assert!(is_container_bridge(name), "{name}");
        }
        for name in ["eth0", "enp0s3", "en0", "wlan0", "br0", "bridge0", "tailscale0", "ens3"] {
            assert!(!is_container_bridge(name), "{name}");
        }
    }
}
