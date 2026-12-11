//! The values an app hands the network and gets back from it.

use crate::roster::Role;
use crate::rules::Access;
use crate::wire::{self, Agent, Envelope};
use anyhow::{Result, anyhow, bail};
use iroh::EndpointId;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;
use std::collections::HashMap;
use std::fmt;
use std::net::{IpAddr, SocketAddr};
use std::str::FromStr;

/// How computers reach each other when they can't connect directly. Written as `public`,
/// `private` or the relay's URL, also in JSON.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Connector {
    /// iroh's public relays and address lookup. Free, rate-limited, meant for trying things out.
    #[default]
    Public,
    /// Your own `iroh-relay`, and nothing of anyone else's.
    Relay(String),
    /// No relay at all: only computers reachable directly (same network, Tailscale, VPN).
    Private,
}

impl FromStr for Connector {
    type Err = anyhow::Error;

    fn from_str(s: &str) -> Result<Self> {
        match s {
            "public" => Ok(Self::Public),
            "private" => Ok(Self::Private),
            url if url.starts_with("https://") || url.starts_with("http://") => Ok(Self::Relay(url.into())),
            _ => bail!("connector is public, private or a relay URL"),
        }
    }
}

impl fmt::Display for Connector {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Public => f.write_str("public"),
            Self::Private => f.write_str("private"),
            Self::Relay(url) => f.write_str(url),
        }
    }
}

impl Serialize for Connector {
    fn serialize<S: Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Connector {
    fn deserialize<D: Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        String::deserialize(d)?.parse().map_err(serde::de::Error::custom)
    }
}

/// `agent@computer`, like ssh's `user@host`. A bare `agent` is looked up with
/// [`Node::resolve`](crate::Node::resolve).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Address {
    pub agent: String,
    pub computer: String,
}

impl FromStr for Address {
    type Err = anyhow::Error;

    fn from_str(s: &str) -> Result<Self> {
        let (agent, computer) = s.trim().rsplit_once('@').ok_or_else(|| anyhow!("an address is agent@computer"))?;
        if agent.is_empty() || computer.is_empty() {
            bail!("an address is agent@computer");
        }
        Ok(Self { agent: agent.into(), computer: computer.into() })
    }
}

impl fmt::Display for Address {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}@{}", self.agent, self.computer)
    }
}

/// A message on its way out. Ways of working together (requests and replies, rooms, task
/// boards…) are built on letters: `reply_to` links them, `meta` carries the app's own structure,
/// and the network never reads either.
#[derive(Clone, Debug)]
pub struct Letter {
    /// Made here, so the sender knows it before the letter goes (a reply names it in `reply_to`).
    pub id: String,
    /// The sending agent: one of this computer's.
    pub from: String,
    pub to: Address,
    pub body: String,
    /// `false` makes it a notice: it waits for the agent's next turn instead of starting one.
    pub wake: bool,
    pub reply_to: Option<String>,
    /// Handoffs so far in this chain; 0 when a person started it.
    pub hops: u8,
    pub meta: Option<Value>,
}

impl Letter {
    pub fn new(from: impl Into<String>, to: Address, body: impl Into<String>) -> Self {
        Self {
            id: wire::random_hex(12),
            from: from.into(),
            to,
            body: body.into(),
            wake: true,
            reply_to: None,
            hops: 0,
            meta: None,
        }
    }

    #[must_use]
    pub fn notice(mut self) -> Self {
        self.wake = false;
        self
    }

    #[must_use]
    pub fn reply_to(mut self, id: impl Into<String>) -> Self {
        self.reply_to = Some(id.into());
        self
    }

    #[must_use]
    pub fn hops(mut self, hops: u8) -> Self {
        self.hops = hops;
        self
    }

    #[must_use]
    pub fn meta(mut self, meta: Value) -> Self {
        self.meta = Some(meta);
        self
    }

    /// The letter as it goes on the wire: the receiving computer knows the sender by its key.
    pub(crate) fn seal(self, sent_at: u64) -> Envelope {
        let Self { id, from, to, body, wake, reply_to, hops, meta } = self;
        Envelope { id, from, to: to.agent, body, wake, reply_to, hops, meta, sent_at }
    }
}

/// A message that reached one of this computer's agents.
#[derive(Clone, Debug)]
pub struct Message {
    pub id: String,
    pub from: Address,
    pub to: String,
    pub body: String,
    pub wake: bool,
    pub reply_to: Option<String>,
    pub hops: u8,
    pub meta: Option<Value>,
    /// What this computer's rules say of its sender: the ceiling the agent works on the letter
    /// under, if any (never `Deny`: such a letter isn't taken).
    pub access: Access,
}

impl Envelope {
    /// The letter as the agent gets it, from the computer that sent it.
    pub(crate) fn open(self, computer: String, access: Access) -> Message {
        let Self { id, from, to, body, wake, reply_to, hops, meta, sent_at: _ } = self;
        Message { id, from: Address { agent: from, computer }, to, body, wake, reply_to, hops, meta, access }
    }
}

#[derive(Clone, Debug)]
pub struct Peer {
    pub id: EndpointId,
    pub name: String,
    pub role: Role,
    pub me: bool,
    /// It answered the last time this computer asked (or wrote).
    pub online: bool,
    pub agents: Vec<Agent>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sent {
    /// It reached the agent: the app took it, or the agent's own harness did.
    Delivered,
    /// The computer is away; it gets the letter when it's back (within a day).
    Queued,
}

/// Env var: comma-separated `peer=host[:port]` static direct address / Tailscale DNS overrides.
pub const ENV_PEER_ADDRS: &str = "CODYNC_NETWORK_PEER_ADDRS";
/// Env var: comma-separated `ip[:port]` extra direct addresses to advertise in `Locate`.
pub const ENV_ADVERTISE_ADDRS: &str = "CODYNC_NETWORK_ADVERTISE_ADDRS";

/// Returns `true` when `ip` is routable for peer-to-peer advertising/dialing.
/// Filters out virtual tunnel / unroutable ranges such as Shadowrocket Fake-IP
/// (`198.18.0.0/15`) and link-local (`169.254.0.0/16`, `fe80::/10`), while preserving private
/// RFC 1918 networks including `172.17.0.0/16`.
pub fn is_routable_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let [a, b, ..] = v4.octets();
            let fake_ip = a == 198 && (b == 18 || b == 19);
            !fake_ip && !v4.is_link_local() && !v4.is_unspecified() && !v4.is_multicast() && !v4.is_broadcast()
        }
        IpAddr::V6(v6) => {
            if let Some(mapped) = v6.to_ipv4_mapped() {
                return is_routable_ip(IpAddr::V4(mapped));
            }
            !v6.is_unspecified() && !v6.is_multicast() && !v6.is_unicast_link_local()
        }
    }
}

fn is_docker_bridge_v4(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let [a, b, ..] = v4.octets();
            a == 172 && b == 17
        }
        IpAddr::V6(v6) => v6.to_ipv4_mapped().is_some_and(|v4| is_docker_bridge_v4(IpAddr::V4(v4))),
    }
}

/// Returns `true` when `ip` falls inside Tailscale's CGNAT range (`100.64.0.0/10`).
pub fn is_tailscale_cgnat(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let [a, b, ..] = v4.octets();
            a == 100 && (b & 0xc0) == 64
        }
        IpAddr::V6(_) => false,
    }
}

/// Priority tier for direct socket addresses: Tailscale CGNAT (`100.64.0.0/10`) first,
/// then standard LAN/public IPv4, then `172.17.0.0/16`, then non-loopback IPv6, then loopback.
fn direct_addr_tier(ip: IpAddr) -> u8 {
    if is_tailscale_cgnat(ip) {
        0
    } else if ip.is_loopback() {
        4
    } else if is_docker_bridge_v4(ip) {
        2
    } else if ip.is_ipv4() {
        1
    } else {
        3
    }
}

/// Filters unreachable virtual/local IPs and sorts direct socket addresses with `100.64.0.0/10` first.
pub fn prioritize_direct_addrs(addrs: impl IntoIterator<Item = SocketAddr>) -> Vec<SocketAddr> {
    let mut out: Vec<SocketAddr> = addrs.into_iter().filter(|a| is_routable_ip(a.ip())).collect();
    out.sort_by_key(|a| direct_addr_tier(a.ip()));
    out.dedup();
    out
}

/// Static peer endpoint hint (`host` plus optional explicit UDP `port`).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct PeerAddrHint {
    pub host: String,
    pub port: Option<u16>,
}

/// Extra local socket or bare IP address to advertise in `Locate`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AdvertiseAddr {
    Socket(SocketAddr),
    Ip(IpAddr),
}

/// Optional endpoint/addressing configuration for [`Node::start_with_options`](crate::Node::start_with_options).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NodeOptions {
    /// Static peer direct IP / Tailscale DNS overrides keyed by peer name or endpoint ID.
    pub peer_addrs: HashMap<String, Vec<PeerAddrHint>>,
    /// Extra local direct addresses to advertise in `Locate`.
    pub advertise_addrs: Vec<AdvertiseAddr>,
}

impl NodeOptions {
    /// Reads overrides from `CODYNC_NETWORK_PEER_ADDRS` and `CODYNC_NETWORK_ADVERTISE_ADDRS`.
    pub fn from_env() -> Self {
        let mut opts = Self::default();
        if let Ok(raw) = std::env::var(ENV_PEER_ADDRS) {
            opts.peer_addrs = parse_peer_addrs(&raw);
        }
        if let Ok(raw) = std::env::var(ENV_ADVERTISE_ADDRS) {
            opts.advertise_addrs = parse_advertise_addrs(&raw);
        }
        opts
    }

    /// Merges configured `peer_addrs` strings (`host` or `host:port`) for `peer` without duplicates.
    pub fn add_peer_addr_strs(&mut self, peer: &str, values: &[String]) {
        let key = peer.trim();
        if key.is_empty() {
            return;
        }
        for raw in values {
            if let Some(hint) = parse_peer_hint(raw) {
                let entry = self.peer_addrs.entry(key.to_owned()).or_default();
                if !entry.contains(&hint) {
                    entry.push(hint);
                }
            } else {
                tracing::warn!(peer = key, entry = raw.as_str(), "ignoring invalid peer address override");
            }
        }
    }

    /// Merges configured `advertise_addrs` strings (`ip` or `ip:port`) without duplicates.
    pub fn add_advertise_addr_strs(&mut self, values: &[String]) {
        for raw in values {
            if let Some(addr) = parse_advertise_entry(raw) {
                if !self.advertise_addrs.contains(&addr) {
                    self.advertise_addrs.push(addr);
                }
            } else {
                tracing::warn!(entry = raw.as_str(), "ignoring invalid advertise address entry");
            }
        }
    }
}

/// Parses `CODYNC_NETWORK_PEER_ADDRS` (`peer=host[:port],...`) safely, skipping malformed entries.
pub fn parse_peer_addrs(raw: &str) -> HashMap<String, Vec<PeerAddrHint>> {
    let mut map: HashMap<String, Vec<PeerAddrHint>> = HashMap::new();
    for item in raw.split(',') {
        let item = item.trim();
        if item.is_empty() {
            continue;
        }
        let Some((peer, rhs)) = item.split_once('=') else {
            tracing::warn!(entry = item, "ignoring malformed CODYNC_NETWORK_PEER_ADDRS entry (missing '=')");
            continue;
        };
        let peer = peer.trim();
        if peer.is_empty() {
            tracing::warn!(entry = item, "ignoring CODYNC_NETWORK_PEER_ADDRS entry with empty peer");
            continue;
        }
        let Some(hint) = parse_peer_hint(rhs) else {
            tracing::warn!(peer, entry = rhs.trim(), "ignoring invalid peer address in CODYNC_NETWORK_PEER_ADDRS");
            continue;
        };
        let list = map.entry(peer.to_owned()).or_default();
        if !list.contains(&hint) {
            list.push(hint);
        }
    }
    map
}

/// Parses a single `host` or `host:port` hint.
pub fn parse_peer_hint(raw: &str) -> Option<PeerAddrHint> {
    let s = raw.trim();
    if s.is_empty() || s.contains(char::is_whitespace) || s.contains('=') {
        return None;
    }
    if let Ok(sock) = SocketAddr::from_str(s) {
        if sock.port() == 0 || !is_routable_ip(sock.ip()) {
            return None;
        }
        return Some(PeerAddrHint { host: sock.ip().to_string(), port: Some(sock.port()) });
    }
    if let Ok(ip) = IpAddr::from_str(s) {
        if !is_routable_ip(ip) {
            return None;
        }
        return Some(PeerAddrHint { host: ip.to_string(), port: None });
    }
    if let Some((host_part, port_part)) = s.rsplit_once(':')
        && !host_part.contains(':')
    {
        let port = port_part.parse::<u16>().ok().filter(|&p| p > 0)?;
        let host = host_part.trim_start_matches('[').trim_end_matches(']');
        if host.is_empty() {
            return None;
        }
        return Some(PeerAddrHint { host: host.to_owned(), port: Some(port) });
    }
    let host = s.trim_start_matches('[').trim_end_matches(']');
    if host.is_empty() || host.contains(':') {
        return None;
    }
    Some(PeerAddrHint { host: host.to_owned(), port: None })
}

/// Parses `CODYNC_NETWORK_ADVERTISE_ADDRS` (`ip[:port],...`) safely, skipping invalid entries.
pub fn parse_advertise_addrs(raw: &str) -> Vec<AdvertiseAddr> {
    let mut out = Vec::new();
    for item in raw.split(',') {
        let item = item.trim();
        if item.is_empty() {
            continue;
        }
        if let Some(addr) = parse_advertise_entry(item) {
            if !out.contains(&addr) {
                out.push(addr);
            }
        } else {
            tracing::warn!(entry = item, "ignoring invalid CODYNC_NETWORK_ADVERTISE_ADDRS entry");
        }
    }
    out
}

fn parse_advertise_entry(raw: &str) -> Option<AdvertiseAddr> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    if let Ok(sock) = SocketAddr::from_str(s) {
        return (sock.port() > 0 && is_routable_ip(sock.ip())).then_some(AdvertiseAddr::Socket(sock));
    }
    if let Ok(ip) = IpAddr::from_str(s) {
        return is_routable_ip(ip).then_some(AdvertiseAddr::Ip(ip));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn connectors_read_and_write_as_text() {
        for text in ["public", "private", "https://relay.example"] {
            let connector: Connector = serde_json::from_value(json!(text)).unwrap();
            assert_eq!(serde_json::to_value(&connector).unwrap(), text);
        }
        assert!(serde_json::from_value::<Connector>(json!("ftp://relay.example")).is_err());
    }

    #[test]
    fn unreachable_virtual_ips_are_filtered_and_tailscale_is_prioritized() {
        assert!(!is_routable_ip("198.18.0.1".parse().unwrap()));
        assert!(!is_routable_ip("198.19.255.254".parse().unwrap()));
        assert!(!is_routable_ip("169.254.10.20".parse().unwrap()));
        assert!(!is_routable_ip("fe80::1".parse().unwrap()));
        assert!(!is_routable_ip("0.0.0.0".parse().unwrap()));
        assert!(is_routable_ip("100.64.0.1".parse().unwrap()));
        assert!(is_routable_ip("100.101.205.25".parse().unwrap()));
        assert!(is_routable_ip("192.168.1.50".parse().unwrap()));
        assert!(is_routable_ip("172.17.0.1".parse().unwrap()));
        assert!(is_routable_ip("172.16.5.5".parse().unwrap()));
        assert!(is_routable_ip("127.0.0.1".parse().unwrap()));

        let sorted = prioritize_direct_addrs([
            "127.0.0.1:4242".parse().unwrap(),
            "198.18.0.1:4242".parse().unwrap(),
            "172.17.0.1:4242".parse().unwrap(),
            "169.254.1.2:4242".parse().unwrap(),
            "192.168.1.10:4242".parse().unwrap(),
            "[fd7a:115c:a1e0::1]:4242".parse().unwrap(),
            "100.101.205.25:4242".parse().unwrap(),
        ]);
        assert_eq!(
            sorted,
            vec![
                "100.101.205.25:4242".parse::<SocketAddr>().unwrap(),
                "192.168.1.10:4242".parse::<SocketAddr>().unwrap(),
                "172.17.0.1:4242".parse::<SocketAddr>().unwrap(),
                "[fd7a:115c:a1e0::1]:4242".parse::<SocketAddr>().unwrap(),
                "127.0.0.1:4242".parse::<SocketAddr>().unwrap(),
            ]
        );
    }

    #[test]
    fn parses_peer_and_advertise_addrs_safely() {
        let parsed = parse_peer_addrs(
            " mac-mini = 100.101.205.25:4242 , nas=nas.tailnet.ts.net , broken-no-eq , empty=, peer=198.18.0.1:4242 , mac-mini = mac.tailnet.ts.net:5555 , zero=100.65.1.1:0 ",
        );
        assert_eq!(
            parsed.get("mac-mini"),
            Some(&vec![
                PeerAddrHint { host: "100.101.205.25".into(), port: Some(4242) },
                PeerAddrHint { host: "mac.tailnet.ts.net".into(), port: Some(5555) },
            ])
        );
        assert_eq!(parsed.get("nas"), Some(&vec![PeerAddrHint { host: "nas.tailnet.ts.net".into(), port: None }]));
        assert!(!parsed.contains_key("peer"));
        assert!(!parsed.contains_key("zero"));

        let docker_override = parse_peer_addrs("box=172.17.0.5");
        assert_eq!(docker_override.get("box"), Some(&vec![PeerAddrHint { host: "172.17.0.5".into(), port: None }]));

        let adv =
            parse_advertise_addrs(" 100.101.205.25 , 100.65.200.80:4242 , 172.17.0.1 , 198.18.0.1:1234 , not-an-ip ");
        assert_eq!(
            adv,
            vec![
                AdvertiseAddr::Ip("100.101.205.25".parse().unwrap()),
                AdvertiseAddr::Socket("100.65.200.80:4242".parse().unwrap()),
                AdvertiseAddr::Ip("172.17.0.1".parse().unwrap()),
            ]
        );
    }
}
