//! Where this computer is: its key, its iroh endpoint, and the location it signs into the roster,
//! again whenever its addresses change.

use super::{Inner, locked};
use crate::roster::{Change, bounded_addr};
use crate::types::{AdvertiseAddr, Connector, prioritize_direct_addrs};
use crate::wire;
use anyhow::{Context, Result, anyhow};
use iroh::endpoint::{BindOpts, Builder, IdleTimeout, QuicTransportConfig, presets};
use iroh::{Endpoint, EndpointAddr, RelayMode, RelayUrl, SecretKey, TransportAddr, Watcher};
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::Path;
use std::sync::Weak;
use std::time::{Duration, Instant};

const KEY_FILE: &str = "secret.key";
/// The UDP port this computer listened on last time.
const PORT_FILE: &str = "port";
/// How long addresses get to settle after a change before this computer signs where it is.
const ADDR_SETTLE: Duration = Duration::from_secs(2);
const QUIC_KEEP_ALIVE: Duration = Duration::from_secs(10);
const QUIC_MAX_IDLE: Duration = Duration::from_mins(1);
/// Matches iroh 1.4.1's verified per-path heartbeat / idle caps so no clamp warning is emitted.
const QUIC_PATH_KEEP_ALIVE: Duration = Duration::from_secs(5);
const QUIC_PATH_MAX_IDLE: Duration = Duration::from_secs(15);

impl Inner {
    /// Filters unreachable virtual IPs (e.g. `198.18.0.0/15`, `172.17.0.0/16`, `169.254.0.0/16`,
    /// `fe80::/10`), merges configured `advertise_addrs`, prioritizes `100.64.0.0/10`, and bounds
    /// the address set for roster `Locate`.
    pub(super) fn sanitize_local_addr(&self, addr: EndpointAddr) -> EndpointAddr {
        let bound = self.endpoint.bound_sockets();
        sanitize_addr_with_advertise(addr, &self.options.advertise_addrs, &bound)
    }

    /// Writes where this computer is into the roster when it moved. Returns whether it did.
    pub(super) fn locate(&self, addr: EndpointAddr) -> Result<bool> {
        // As signed: a computer with more addresses than a location holds hasn't moved each time.
        let addr = self.sanitize_local_addr(addr);
        let mut guard = locked(&self.roster);
        let Some(roster) = guard.as_mut() else { return Ok(false) };
        if roster.members().get(&self.me()).is_none_or(|m| m.addr == addr) {
            return Ok(false);
        }
        roster.sign(self.endpoint.secret_key(), wire::now_ms(), Change::Locate { addr })?;
        self.save(roster)?;
        Ok(true)
    }
}

pub(super) fn sanitize_addr_with_advertise(
    addr: EndpointAddr,
    advertise: &[AdvertiseAddr],
    bound_sockets: &[SocketAddr],
) -> EndpointAddr {
    let mut relays = Vec::new();
    let mut ips = Vec::new();
    for t in addr.addrs {
        match t {
            TransportAddr::Ip(sock) => ips.push(sock),
            other => relays.push(other),
        }
    }
    let v4_port = bound_sockets.iter().find(|s| s.is_ipv4()).map(SocketAddr::port);
    let v6_port = bound_sockets.iter().find(|s| s.is_ipv6()).map(SocketAddr::port);
    for entry in advertise {
        match *entry {
            AdvertiseAddr::Socket(sock) => ips.push(sock),
            AdvertiseAddr::Ip(ip) => {
                let port = if ip.is_ipv4() { v4_port } else { v6_port.or(v4_port) };
                if let Some(port) = port {
                    ips.push(SocketAddr::new(ip, port));
                }
            }
        }
    }
    let prioritized = prioritize_direct_addrs(ips).into_iter().map(TransportAddr::Ip);
    bounded_addr(EndpointAddr::from_parts(addr.id, relays.into_iter().chain(prioritized)))
}

/// Signs where this computer is again whenever its addresses change (a laptop that moved to
/// another network) and tells the others, so they find it without a restart: with the `private`
/// connector, nothing else would. The roster keeps only each computer's newest location.
pub(super) async fn follow_addr(inner: Weak<Inner>, mut addr: impl Watcher<Value = EndpointAddr>) {
    while addr.updated().await.is_ok() {
        // Addresses change in bursts (an interface comes up, then the relay answers): sign once.
        tokio::time::sleep(ADDR_SETTLE).await;
        let Some(inner) = inner.upgrade() else { return };
        match inner.locate(addr.get()) {
            Ok(true) => {
                tracing::info!("this computer moved; telling the others");
                inner.notify_retry();
                inner.hello_all();
            }
            Ok(false) => {}
            Err(e) => tracing::warn!(error = format!("{e:#}"), "couldn't sign where this computer is"),
        }
    }
}

/// Binds on the UDP port this computer had last time when it is free, so the address the others
/// keep stays good across restarts: a computer whose firewall lets in only what it started finds
/// this one again by itself, even without a relay.
pub(super) async fn bind(dir: &Path, key: SecretKey, connector: &Connector) -> Result<Endpoint> {
    let file = dir.join(PORT_FILE);
    let last = std::fs::read_to_string(&file).ok().and_then(|p| p.trim().parse::<u16>().ok());
    let endpoint = match last {
        Some(port) => match on_port(builder(key.clone(), connector)?, port)?.bind().await {
            Ok(endpoint) => endpoint,
            Err(e) => {
                tracing::info!(port, error = format!("{e:#}"), "last time's port is taken; using another");
                builder(key, connector)?.bind().await?
            }
        },
        None => builder(key, connector)?.bind().await?,
    };
    let port = endpoint.bound_sockets().iter().find(|a| a.is_ipv4()).map(SocketAddr::port);
    if let Some(port) = port.filter(|p| Some(*p) != last)
        && let Err(e) = std::fs::write(&file, port.to_string())
    {
        tracing::warn!(error = format!("{e:#}"), "couldn't keep this computer's port for next time");
    }
    Ok(endpoint)
}

pub(super) fn quic_transport_config() -> Result<QuicTransportConfig> {
    let max_idle = IdleTimeout::try_from(QUIC_MAX_IDLE).map_err(|e| anyhow!("invalid max_idle_timeout: {e}"))?;
    Ok(QuicTransportConfig::builder()
        .keep_alive_interval(QUIC_KEEP_ALIVE)
        .max_idle_timeout(Some(max_idle))
        .default_path_keep_alive_interval(QUIC_PATH_KEEP_ALIVE)
        .default_path_max_idle_timeout(QUIC_PATH_MAX_IDLE)
        .build())
}

pub(super) fn builder(key: SecretKey, connector: &Connector) -> Result<Builder> {
    let builder = match connector {
        Connector::Public => Endpoint::builder(presets::N0),
        Connector::Relay(url) => {
            let url: RelayUrl = url.parse().context("not a relay URL")?;
            Endpoint::builder(presets::Minimal).relay_mode(RelayMode::custom([url]))
        }
        Connector::Private => Endpoint::builder(presets::Minimal).relay_mode(RelayMode::Disabled),
    };
    #[cfg(feature = "tls-aws-lc-rs")]
    let builder = builder.crypto_provider(std::sync::Arc::new(rustls::crypto::aws_lc_rs::default_provider()));
    Ok(builder.secret_key(key).transport_config(quic_transport_config()?))
}

/// iroh's own sockets: IPv4 on `port` (required), IPv6 on any port if it can, so a program
/// holding `port` on IPv6 doesn't cost this computer its IPv6 addresses.
fn on_port(builder: Builder, port: u16) -> Result<Builder> {
    let v6 = BindOpts::default().set_is_required(false);
    Ok(builder
        .clear_ip_transports()
        .bind_addr(SocketAddr::from((Ipv4Addr::UNSPECIFIED, port)))?
        .bind_addr_with_opts(SocketAddr::from((Ipv6Addr::UNSPECIFIED, 0)), v6)?)
}

/// Waits briefly until the endpoint knows its own addresses, so invites and the roster carry them.
pub(super) async fn settle(endpoint: &Endpoint, connector: &Connector) {
    if *connector != Connector::Private {
        let _ = tokio::time::timeout(Duration::from_secs(5), endpoint.online()).await;
    }
    let until = Instant::now() + Duration::from_secs(3);
    while endpoint.addr().ip_addrs().next().is_none() && Instant::now() < until {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

pub(super) fn load_key(dir: &Path) -> Result<SecretKey> {
    let path = dir.join(KEY_FILE);
    match std::fs::read(&path) {
        Ok(bytes) => {
            let bytes: [u8; 32] = bytes.try_into().map_err(|_| anyhow!("{} is damaged", path.display()))?;
            Ok(SecretKey::from_bytes(&bytes))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let key = SecretKey::generate();
            write_private(&path, &key.to_bytes())?;
            Ok(key)
        }
        Err(e) => Err(e).context("couldn't read this computer's key"),
    }
}

fn write_private(path: &Path, bytes: &[u8]) -> Result<()> {
    #[cfg(unix)]
    {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let mut file = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(path)?;
        file.write_all(bytes)?;
    }
    #[cfg(not(unix))]
    std::fs::write(path, bytes)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::Node;
    use super::super::testing::until;
    use super::*;
    use std::path::PathBuf;
    use std::sync::Arc;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("codync-network-unit-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[tokio::test]
    async fn a_computer_that_moves_tells_the_others_without_a_restart() {
        let (desk_dir, laptop_dir) = (temp_dir("desk"), temp_dir("laptop"));
        let (desk, _) = Node::start(&desk_dir, &Connector::Private).await.expect("desk starts");
        desk.create("desk").expect("a network");
        let (laptop, _) = Node::start(&laptop_dir, &Connector::Private).await.expect("laptop starts");
        laptop.join(&desk.invite().expect("an invite"), "laptop").await.expect("joined");

        // The laptop moves: an address it didn't have before.
        let moved = laptop.inner.endpoint.addr().with_ip_addr("192.0.2.7:4242".parse().expect("an address"));
        let expected = laptop.inner.sanitize_local_addr(moved.clone());
        let watched = n0_watcher::Watchable::new(laptop.inner.endpoint.addr());
        tokio::spawn(follow_addr(Arc::downgrade(&laptop.inner), watched.watch()));
        watched.set(moved).expect("watched");
        let desk_sees =
            || locked(&desk.inner.roster).as_ref().and_then(|r| r.members().get(&laptop.id()).map(|m| m.addr.clone()));
        until("the desk hears where the laptop is now", || desk_sees() == Some(expected.clone())).await;
        for dir in [desk_dir, laptop_dir] {
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    #[tokio::test]
    async fn a_computer_keeps_its_port_across_restarts() {
        let dir = temp_dir("port");
        std::fs::create_dir_all(&dir).expect("a folder");
        let port = |e: &Endpoint| e.bound_sockets().iter().find(|a| a.is_ipv4()).map(SocketAddr::port);
        let first = bind(&dir, SecretKey::generate(), &Connector::Private).await.expect("bound");
        let was = port(&first);
        first.close().await;
        drop(first);
        // A restart is a new process: the OS has let the port go. In this one, iroh's sockets close a
        // little after `close` returns (later still while other tests keep the machine busy).
        let free = |port: u16| std::net::UdpSocket::bind((Ipv4Addr::UNSPECIFIED, port)).is_ok();
        until("the closed endpoint lets its port go", || was.is_some_and(free)).await;
        let again = bind(&dir, SecretKey::generate(), &Connector::Private).await.expect("bound again");
        assert_eq!(port(&again), was, "the same port after a restart");
        // Taken meanwhile (here by the running one): another port, kept from then on.
        let other = bind(&dir, SecretKey::generate(), &Connector::Private).await.expect("bound elsewhere");
        assert_ne!(port(&other), was);
        assert_eq!(std::fs::read_to_string(dir.join(PORT_FILE)).ok(), port(&other).map(|p| p.to_string()));
        again.close().await;
        other.close().await;
        let _ = std::fs::remove_dir_all(dir);
    }

    #[cfg(feature = "tls-aws-lc-rs")]
    #[tokio::test]
    async fn computers_agree_on_ml_kem() {
        const ALPN: &[u8] = b"codync-network/pq-test";
        let group = |conn: &iroh::endpoint::Connection| {
            conn.handshake_data()
                .expect("an established connection")
                .downcast::<noq_proto::crypto::rustls::HandshakeData>()
                .expect("rustls handshake data")
                .negotiated_key_exchange_group
        };
        let server = builder(SecretKey::generate(), &Connector::Private)
            .expect("builder")
            .alpns(vec![ALPN.to_vec()])
            .bind()
            .await
            .expect("server endpoint");
        let client = builder(SecretKey::generate(), &Connector::Private)
            .expect("builder")
            .alpns(vec![ALPN.to_vec()])
            .bind()
            .await
            .expect("client endpoint");
        let addr = server.addr();
        let accept = tokio::spawn(async move {
            let conn = server.accept().await.expect("a connection").await.expect("a handshake");
            (group(&conn), server)
        });
        let conn = tokio::time::timeout(Duration::from_secs(10), client.connect(addr, ALPN))
            .await
            .expect("connects within 10 s")
            .expect("connects");
        let (accepted, server) = accept.await.expect("the accepting side");
        assert_eq!(group(&conn), Some(rustls::NamedGroup::X25519MLKEM768));
        assert_eq!(accepted, Some(rustls::NamedGroup::X25519MLKEM768));
        client.close().await;
        server.close().await;
    }

    #[test]
    fn sanitize_addr_filters_virtual_nics_and_merges_advertise_addrs() {
        let id = SecretKey::generate().public();
        let raw = EndpointAddr::new(id)
            .with_ip_addr("198.18.0.1:4242".parse().unwrap())
            .with_ip_addr("172.17.0.1:4242".parse().unwrap())
            .with_ip_addr("169.254.1.2:4242".parse().unwrap())
            .with_ip_addr("[fe80::1]:4242".parse().unwrap())
            .with_ip_addr("192.168.1.50:4242".parse().unwrap());
        let bound = vec!["0.0.0.0:51234".parse().unwrap()];
        let advertise = vec![
            AdvertiseAddr::Ip("100.101.205.25".parse().unwrap()),
            AdvertiseAddr::Socket("100.65.200.80:6000".parse().unwrap()),
            AdvertiseAddr::Ip("172.17.0.5".parse().unwrap()),
        ];
        let cleaned = sanitize_addr_with_advertise(raw, &advertise, &bound);
        let ips: Vec<SocketAddr> = cleaned.ip_addrs().copied().collect();
        assert!(!ips.iter().any(|s| s.ip().to_string().starts_with("198.18.")));
        assert!(!ips.iter().any(|s| s.ip().to_string().starts_with("169.254.")));
        assert!(!ips.iter().any(|s| s.ip().to_string().starts_with("fe80:")));
        assert!(ips.contains(&"172.17.0.1:4242".parse().unwrap()));
        assert!(ips.contains(&"172.17.0.5:51234".parse().unwrap()));
        assert!(ips.contains(&"192.168.1.50:4242".parse().unwrap()));
        assert!(ips.contains(&"100.101.205.25:51234".parse().unwrap()));
        assert!(ips.contains(&"100.65.200.80:6000".parse().unwrap()));

        assert!(quic_transport_config().is_ok());
    }
}
