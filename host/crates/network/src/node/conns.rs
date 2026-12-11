//! Connections to the other computers: one kept open per computer, whichever side opened it, and
//! used for every call. A computer behind a firewall that lets in only what it started (Windows by
//! default) stays reachable over the connection it opened.

use super::{Inner, inbound, locked};
use crate::roster::Roster;
use crate::types::{is_routable_ip, prioritize_direct_addrs};
use crate::wire::{self, ALPN, Request, Response};
use anyhow::Result;
use iroh::endpoint::Connection;
use iroh::{Endpoint, EndpointAddr, EndpointId, TransportAddr};
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::time::{Duration, Instant};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// Long enough for the other computer to knock on its agent's harness.
const CALL_TIMEOUT: Duration = Duration::from_secs(20);
/// Short probe timeout for stale reused connections so silent half-open links fail fast instead of
/// hanging a full `CALL_TIMEOUT`.
const PROBE_TIMEOUT: Duration = Duration::from_secs(4);
/// Idle period after which a reused connection is probed before sending non-probe requests.
const STALE_CONN_IDLE: Duration = Duration::from_secs(20);
/// Bound for async hostname resolution (`*.ts.net`, etc.) in `CODYNC_NETWORK_PEER_ADDRS`.
const DNS_TIMEOUT: Duration = Duration::from_secs(2);

fn transport_summary(addr: &TransportAddr) -> String {
    match addr {
        TransportAddr::Ip(sock) => sock.to_string(),
        TransportAddr::Relay(url) => url.host_str().unwrap_or("relay").to_owned(),
        _ => "other".to_owned(),
    }
}

fn conn_path_summary(conn: &Connection) -> (&'static str, String) {
    let paths = conn.paths();
    let chosen = paths
        .iter()
        .find(iroh::endpoint::Path::is_selected)
        .or_else(|| paths.iter().find(iroh::endpoint::Path::is_ip))
        .or_else(|| paths.iter().next());
    let Some(path) = chosen else {
        return ("none", String::new());
    };
    let kind = if path.is_ip() {
        "direct"
    } else if path.is_relay() {
        "relay"
    } else {
        "other"
    };
    (kind, transport_summary(path.remote_addr()))
}

impl Inner {
    pub(super) fn peer_label(&self, id: EndpointId) -> String {
        locked(&self.roster).as_ref().map_or_else(|| id.fmt_short().to_string(), |r| r.name(&id))
    }

    pub(super) fn is_member(&self, id: EndpointId) -> bool {
        locked(&self.roster).as_ref().is_some_and(|r| r.is_member(&id))
    }

    pub(super) fn touch_conn(&self, conn: &Connection) {
        let id = conn.remote_id();
        if self.is_member(id) {
            locked(&self.conn_activity).insert(id, (conn.stable_id(), Instant::now()));
        }
    }

    pub(super) fn forget_activity(&self, conn: &Connection) {
        let id = conn.remote_id();
        let mut activity = locked(&self.conn_activity);
        if activity.get(&id).is_some_and(|(sid, _)| *sid == conn.stable_id()) {
            activity.remove(&id);
        }
    }

    fn is_conn_stale(&self, id: EndpointId, stable_id: usize, stale_after: Duration) -> bool {
        locked(&self.conn_activity).get(&id).is_some_and(|(sid, at)| *sid == stable_id && at.elapsed() >= stale_after)
    }

    /// Asks `id` over the open connection, or over a new one when there is none or the open one
    /// stopped answering (the other computer restarted or moved).
    pub(super) async fn call(self: &Arc<Self>, id: EndpointId, request: &Request) -> Result<Response> {
        self.call_with_timeout(id, request, CALL_TIMEOUT).await
    }

    pub(super) async fn call_with_timeout(
        self: &Arc<Self>,
        id: EndpointId,
        request: &Request,
        timeout: Duration,
    ) -> Result<Response> {
        self.call_with_policy(id, request, timeout, STALE_CONN_IDLE, PROBE_TIMEOUT).await
    }

    async fn call_with_policy(
        self: &Arc<Self>,
        id: EndpointId,
        request: &Request,
        timeout: Duration,
        stale_after: Duration,
        probe_timeout: Duration,
    ) -> Result<Response> {
        if let Some(conn) = self.open(id) {
            let stale = self.is_conn_stale(id, conn.stable_id(), stale_after);
            if stale
                && !matches!(request, Request::Hello { .. })
                && let Ok(roster) = self.roster()
            {
                let probe = Request::Hello { roster, agents: self.offered() };
                match ask_with_timeout(&conn, &probe, probe_timeout).await {
                    Ok(Response::Hello { roster, agents }) => {
                        self.touch_conn(&conn);
                        self.backoff_reset(id);
                        let _ = self.merge(&roster);
                        self.saw(id, Some(agents));
                    }
                    Ok(_) => {
                        tracing::warn!(peer = %id.fmt_short(), name = %self.peer_label(id), "stale p2p connection probe refused; evicting and redialing");
                        self.forget(&conn);
                    }
                    Err(e) => {
                        tracing::warn!(peer = %id.fmt_short(), name = %self.peer_label(id), error = format!("{e:#}"), "stale p2p connection probe failed; evicting and redialing");
                        self.forget(&conn);
                    }
                }
            }

            if self.open(id).is_some_and(|c| c.stable_id() == conn.stable_id()) {
                let first_timeout = if stale && matches!(request, Request::Hello { .. }) {
                    probe_timeout.min(timeout)
                } else {
                    timeout
                };
                match ask_with_timeout(&conn, request, first_timeout).await {
                    Ok(answer) => {
                        self.touch_conn(&conn);
                        self.backoff_reset(id);
                        return Ok(self.answered(&conn, request, answer));
                    }
                    Err(e) => {
                        tracing::warn!(peer = %id.fmt_short(), name = %self.peer_label(id), error = format!("{e:#}"), "open p2p connection stopped answering; evicting and redialing");
                        self.forget(&conn);
                    }
                }
            }
        }
        let conn = self.connect(id).await?;
        let answer = match ask_with_timeout(&conn, request, timeout).await {
            Ok(answer) => answer,
            Err(e) => {
                self.forget(&conn);
                self.backoff_record_failure(id);
                return Err(e);
            }
        };
        self.touch_conn(&conn);
        self.backoff_reset(id);
        Ok(self.answered(&conn, request, answer))
    }

    /// A computer that refuses a hello doesn't count this one in (yet), so it didn't keep the
    /// connection either: dropped, so the next retry dials again once it may.
    fn answered(&self, conn: &Connection, request: &Request, answer: Response) -> Response {
        if matches!((request, &answer), (Request::Hello { .. }, Response::Refused { .. })) {
            self.forget(conn);
        }
        answer
    }

    /// Keeps a connection another member opened, for this computer's calls to it: it just proved
    /// that computer is there, and its firewall may let in nothing else. Anyone else's is only
    /// answered (a computer joining, or one removed that learns so).
    pub(super) fn accepted(&self, conn: &Connection) {
        let id = conn.remote_id();
        let member = locked(&self.roster).as_ref().is_some_and(|r| r.is_member(&id));
        let (path_kind, remote) = conn_path_summary(conn);
        if member {
            let prev = locked(&self.conns).insert(id, conn.clone());
            self.touch_conn(conn);
            self.backoff_reset(id);
            if prev.is_none_or(|c| c.stable_id() != conn.stable_id()) {
                tracing::info!(
                    peer = %id.fmt_short(),
                    name = %self.peer_label(id),
                    path_kind,
                    remote = %remote,
                    "p2p connected (inbound)"
                );
            }
        } else {
            tracing::info!(
                peer = %id.fmt_short(),
                path_kind,
                remote = %remote,
                "p2p accepted non-member connection"
            );
        }
    }

    /// Closes the kept connections to computers that are no longer members.
    pub(super) fn close_outsiders(&self, roster: &Roster) {
        locked(&self.conns).retain(|id, conn| {
            let member = roster.is_member(id);
            if !member {
                conn.close(0u32.into(), b"removed");
            }
            member
        });
        locked(&self.conn_activity).retain(|id, _| roster.is_member(id));
        locked(&self.peer_backoff).retain(|id, _| roster.is_member(id));
        locked(&self.deliver_backoff).retain(|id, _| roster.is_member(id));
        // A dial under way keeps its own lock.
        locked(&self.dialing).retain(|id, _| roster.is_member(id));
    }

    /// Keeps `conn` when none is open to its computer: one that wasn't a member yet when it
    /// connected may be by its next request.
    pub(super) fn adopt(&self, conn: &Connection) {
        if self.open(conn.remote_id()).is_none() {
            self.accepted(conn);
        }
    }

    /// The other members this computer has no open connection to.
    pub(super) fn unconnected(&self) -> Vec<EndpointId> {
        self.others().into_iter().filter(|id| self.open(*id).is_none()).collect()
    }

    fn open(&self, id: EndpointId) -> Option<Connection> {
        locked(&self.conns).get(&id).filter(|c| c.close_reason().is_none()).cloned()
    }

    fn forget(&self, conn: &Connection) {
        let id = conn.remote_id();
        let mut conns = locked(&self.conns);
        let evicted = conns.get(&id).is_some_and(|c| c.stable_id() == conn.stable_id());
        if evicted {
            conns.remove(&id);
        }
        drop(conns);
        self.forget_activity(conn);
        conn.close(0u32.into(), b"stale");
        if evicted {
            tracing::warn!(
                peer = %id.fmt_short(),
                name = %self.peer_label(id),
                stable_id = conn.stable_id(),
                "evicted stale/dead p2p connection; triggering redial"
            );
            self.notify_retry();
        }
    }

    async fn dial_addr_for(&self, id: EndpointId) -> EndpointAddr {
        let member_info =
            locked(&self.roster).as_ref().and_then(|r| r.members().get(&id).map(|m| (m.name.clone(), m.addr.clone())));
        let (peer_name, base_addr) = match member_info {
            Some((name, addr)) => (Some(name), addr),
            None => (None, EndpointAddr::new(id)),
        };

        let mut relays = Vec::new();
        let mut ips = Vec::new();
        for t in base_addr.addrs {
            match t {
                TransportAddr::Ip(sock) if is_routable_ip(sock.ip()) => ips.push(sock),
                TransportAddr::Ip(_) => {}
                other => relays.push(other),
            }
        }
        let sorted_roster = prioritize_direct_addrs(ips.iter().copied());
        let observed_v4_port = sorted_roster.iter().find(|s| s.is_ipv4()).map(SocketAddr::port);
        let observed_v6_port = sorted_roster.iter().find(|s| s.is_ipv6()).map(SocketAddr::port);

        let id_full = id.to_string();
        let id_short = id.fmt_short().to_string();
        let mut hints = Vec::new();
        for (key, list) in &self.options.peer_addrs {
            let matches_name = peer_name.as_deref().is_some_and(|n| n.eq_ignore_ascii_case(key));
            let matches_id = key.eq_ignore_ascii_case(&id_full) || key.eq_ignore_ascii_case(&id_short);
            if matches_name || matches_id {
                hints.extend(list.iter().cloned());
            }
        }

        for hint in hints {
            if let Ok(ip) = hint.host.parse::<IpAddr>() {
                match resolve_hint_socket(ip, hint.port, observed_v4_port, observed_v6_port) {
                    Some(sock) => ips.push(sock),
                    None if hint.port.is_none() => {
                        tracing::debug!(peer = %id.fmt_short(), host = %hint.host, "skipping peer override without port (no matching family roster port observed yet)");
                    }
                    None => {}
                }
                continue;
            }
            if hint.port.is_none() && observed_v4_port.is_none() && observed_v6_port.is_none() {
                tracing::debug!(peer = %id.fmt_short(), host = %hint.host, "skipping peer override without port (no roster port observed yet)");
                continue;
            }
            let lookup_port = hint.port.unwrap_or(0);
            match tokio::time::timeout(DNS_TIMEOUT, tokio::net::lookup_host((hint.host.as_str(), lookup_port))).await {
                Ok(Ok(resolved)) => {
                    for sock in resolved {
                        if let Some(addr) =
                            resolve_hint_socket(sock.ip(), hint.port, observed_v4_port, observed_v6_port)
                        {
                            ips.push(addr);
                        }
                    }
                }
                Ok(Err(e)) => {
                    tracing::warn!(peer = %id.fmt_short(), host = %hint.host, error = format!("{e:#}"), "peer hostname lookup failed");
                }
                Err(_) => {
                    tracing::warn!(peer = %id.fmt_short(), host = %hint.host, "peer hostname lookup timed out");
                }
            }
        }

        let sorted_ips = prioritize_direct_addrs(ips).into_iter().map(TransportAddr::Ip);
        EndpointAddr::from_parts(id, sorted_ips.chain(relays))
    }

    /// Opens a connection to `id`, one at a time per computer so two calls don't open two.
    async fn connect(self: &Arc<Self>, id: EndpointId) -> Result<Connection> {
        let dialing = locked(&self.dialing).entry(id).or_default().clone();
        let _one = dialing.lock().await;
        if let Some(conn) = self.open(id) {
            return Ok(conn);
        }
        let addr = self.dial_addr_for(id).await;
        let direct_addrs = addr.addrs.iter().filter(|a| matches!(a, TransportAddr::Ip(_))).count();
        let relay_addrs = addr.addrs.iter().filter(|a| matches!(a, TransportAddr::Relay(_))).count();
        let redial = locked(&self.peer_backoff).contains_key(&id);
        let peer_name = self.peer_label(id);
        if redial {
            tracing::info!(peer = %id.fmt_short(), name = %peer_name, direct_addrs, relay_addrs, "p2p redialing peer");
        } else {
            tracing::info!(peer = %id.fmt_short(), name = %peer_name, direct_addrs, relay_addrs, "p2p dialing peer");
        }
        match dial(&self.endpoint, addr).await {
            Ok(conn) => {
                locked(&self.conns).insert(id, conn.clone());
                self.touch_conn(&conn);
                self.backoff_reset(id);
                let (path_kind, remote) = conn_path_summary(&conn);
                tracing::info!(
                    peer = %id.fmt_short(),
                    name = %peer_name,
                    path_kind,
                    remote = %remote,
                    "p2p connected (outbound)"
                );
                // The other computer asks over it too.
                tokio::spawn(inbound::take_requests(Arc::downgrade(self), conn.clone()));
                Ok(conn)
            }
            Err(e) => {
                let delay = self.backoff_record_failure(id);
                tracing::warn!(
                    peer = %id.fmt_short(),
                    name = %peer_name,
                    direct_addrs,
                    relay_addrs,
                    retry_in_secs = delay.as_secs(),
                    error = format!("{e:#}"),
                    "p2p dial failed"
                );
                self.notify_retry();
                Err(e)
            }
        }
    }
}

impl Drop for Inner {
    // Ends the tasks answering on the kept connections, also for a node dropped without a shutdown.
    fn drop(&mut self) {
        for conn in locked(&self.conns).values() {
            conn.close(0u32.into(), b"gone");
        }
        self.retry_notify.notify_waiters();
    }
}

fn resolve_hint_socket(
    ip: IpAddr,
    explicit_port: Option<u16>,
    observed_v4_port: Option<u16>,
    observed_v6_port: Option<u16>,
) -> Option<SocketAddr> {
    if !is_routable_ip(ip) {
        return None;
    }
    let port = explicit_port.or(if ip.is_ipv4() { observed_v4_port } else { observed_v6_port })?;
    Some(SocketAddr::new(ip, port))
}

/// Opens a connection to `addr`, within [`CONNECT_TIMEOUT`].
pub(super) async fn dial(endpoint: &Endpoint, addr: EndpointAddr) -> Result<Connection> {
    Ok(tokio::time::timeout(CONNECT_TIMEOUT, endpoint.connect(addr, ALPN)).await??)
}

/// One request and its answer, within [`CALL_TIMEOUT`].
pub(super) async fn ask(conn: &Connection, request: &Request) -> Result<Response> {
    ask_with_timeout(conn, request, CALL_TIMEOUT).await
}

/// One request and its answer, within `timeout`.
pub(super) async fn ask_with_timeout(conn: &Connection, request: &Request, timeout: Duration) -> Result<Response> {
    tokio::time::timeout(timeout, wire::call(conn, request)).await?
}

#[cfg(test)]
mod tests {
    use super::super::Node;
    use super::super::testing::{agent, until};
    use super::*;
    use crate::types::{Connector, Letter, NodeOptions, Sent, parse_peer_addrs};

    #[tokio::test]
    async fn a_computer_writes_back_over_the_connection_the_other_one_opened() {
        let root = std::env::temp_dir().join(format!("codync-network-conns-{}", wire::random_hex(8)));
        let (desk, _) = Node::start(&root.join("desk"), &Connector::Private).await.expect("desk starts");
        desk.create("desk").expect("a network");
        desk.set_agents([agent("lead")]);
        let (laptop, mut inbox) = Node::start(&root.join("laptop"), &Connector::Private).await.expect("laptop starts");
        laptop.set_agents([agent("coder")]);
        laptop.join(&desk.invite().expect("an invite"), "laptop").await.expect("joined");
        desk.peers().await.expect("the desk hears the laptop");

        // Both forget every connection (two may be open when both dialed at once), as if the
        // laptop's firewall let nothing in from the desk.
        for node in [&desk, &laptop] {
            for (_, conn) in locked(&node.inner.conns).drain() {
                conn.close(0u32.into(), b"test");
            }
        }
        locked(&desk.inner.dialing).clear();

        // The laptop's retry finds no open connection and opens one; the desk writes back over it.
        laptop.inner.retry().await;
        assert!(desk.inner.open(laptop.id()).is_some(), "the desk keeps the laptop's connection");
        let coder = desk.resolve("coder@laptop").expect("the laptop's agent");
        let sent = desk.send(Letter::new("lead", coder, "hello")).await.expect("sent");
        assert_eq!(sent, Sent::Delivered);
        assert_eq!(inbox.recv().await.expect("a letter").body, "hello");
        assert!(!locked(&desk.inner.dialing).contains_key(&laptop.id()), "the desk never dialed the laptop");

        desk.shutdown().await;
        laptop.shutdown().await;
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn a_computer_refused_by_another_dials_it_again_next_time() {
        let root = std::env::temp_dir().join(format!("codync-network-refused-{}", wire::random_hex(8)));
        let (desk, _) = Node::start(&root.join("desk"), &Connector::Private).await.expect("desk starts");
        desk.create("desk").expect("a network");
        let (laptop, _) = Node::start(&root.join("laptop"), &Connector::Private).await.expect("laptop starts");
        laptop.join(&desk.invite().expect("an invite"), "laptop").await.expect("joined");
        desk.peers().await.expect("the desk hears the laptop");

        // The desk no longer counts the laptop in (here: removed; or it hasn't heard of it yet).
        desk.remove("laptop", false).expect("removed");
        until("the laptop sees the desk close its connection", || laptop.inner.open(desk.id()).is_none()).await;
        assert!(laptop.inner.hello(desk.id()).await.is_err(), "the desk refuses the laptop");
        assert!(laptop.inner.open(desk.id()).is_none(), "the refused connection isn't kept for the next try");

        desk.shutdown().await;
        laptop.shutdown().await;
        let _ = std::fs::remove_dir_all(root);
    }

    #[derive(Debug)]
    struct SilentAfterFirst {
        conns_seen: std::sync::atomic::AtomicUsize,
        blackhole_first_conn: std::sync::atomic::AtomicBool,
        probe_timed_out_on_first: std::sync::atomic::AtomicBool,
        roster: Arc<std::sync::Mutex<Option<Roster>>>,
        held: std::sync::Mutex<Vec<(Connection, iroh::endpoint::SendStream, iroh::endpoint::RecvStream)>>,
    }

    impl iroh::protocol::ProtocolHandler for SilentAfterFirst {
        async fn accept(&self, conn: Connection) -> std::result::Result<(), iroh::protocol::AcceptError> {
            use std::sync::atomic::Ordering;
            let conn_index = self.conns_seen.fetch_add(1, Ordering::SeqCst);
            while let Ok((mut send, mut recv)) = conn.accept_bi().await {
                let Ok(req) = wire::read::<Request>(&mut recv).await else { break };
                if conn_index == 0 && self.blackhole_first_conn.load(Ordering::SeqCst) {
                    self.probe_timed_out_on_first.store(true, Ordering::SeqCst);
                    locked(&self.held).push((conn.clone(), send, recv));
                    continue;
                }
                let resp = match req {
                    Request::Hello { .. } => Response::Hello {
                        roster: locked(&self.roster).clone().expect("roster"),
                        agents: vec![agent("coder").0],
                    },
                    Request::Deliver { .. } => Response::Stored,
                    Request::Join { .. } => Response::Refused { reason: "unexpected join".into() },
                };
                let _ = wire::answer(&mut send, &resp).await;
            }
            Ok(())
        }
    }

    #[tokio::test]
    async fn stale_half_open_connection_evicts_within_probe_timeout_without_hanging_call_timeout() {
        use iroh::SecretKey;
        use iroh::protocol::Router;
        use std::sync::Mutex;
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

        let root = std::env::temp_dir().join(format!("codync-network-stale-probe-{}", wire::random_hex(8)));
        let mock_key = SecretKey::generate();
        let mock_id = mock_key.public();
        let mock_endpoint = super::super::endpoint::builder(mock_key, &Connector::Private)
            .expect("builder")
            .alpns(vec![ALPN.to_vec()])
            .bind()
            .await
            .expect("mock endpoint");
        let mock_v4_port = mock_endpoint.bound_sockets().iter().find(|s| s.is_ipv4()).expect("mock ipv4 port").port();

        let opts = NodeOptions {
            peer_addrs: parse_peer_addrs(&format!("mock=127.0.0.1:{mock_v4_port}")),
            advertise_addrs: Vec::new(),
        };
        let (desk, _) =
            Node::start_with_options(&root.join("desk"), &Connector::Private, opts).await.expect("desk starts");
        desk.create("desk").expect("a network");
        desk.set_agents([agent("lead")]);

        let handler = Arc::new(SilentAfterFirst {
            conns_seen: AtomicUsize::new(0),
            blackhole_first_conn: AtomicBool::new(false),
            probe_timed_out_on_first: AtomicBool::new(false),
            roster: Arc::new(Mutex::new(None)),
            held: Mutex::default(),
        });
        let mock_router = Router::builder(mock_endpoint.clone()).accept(ALPN, handler.clone()).spawn();

        // Admit mock peer via Join, then drop join conn so desk dials conn #0 outbound.
        let join_conn = dial(&mock_endpoint, desk.inner.endpoint.addr()).await.expect("join dial");
        let ticket = wire::Ticket::decode(&desk.invite().expect("invite")).expect("decode ticket");
        let welcome =
            ask(&join_conn, &Request::Join { network: ticket.network, secret: ticket.secret, name: "mock".into() })
                .await
                .expect("join answer");
        let Response::Welcome { roster } = welcome else { panic!("expected welcome") };
        *locked(&handler.roster) = Some(roster);
        join_conn.close(0u32.into(), b"joined");
        until("join connection cleared", || desk.inner.open(mock_id).is_none()).await;

        // Open conn #0 via Hello; verify healthy stale probe passes.
        desk.inner.hello(mock_id).await.expect("initial hello opens conn #0");
        let conn0 = desk.inner.open(mock_id).expect("open conn #0");
        let old_stable = conn0.stable_id();
        locked(&desk.inner.conn_activity)
            .insert(mock_id, (old_stable, Instant::now().checked_sub(Duration::from_mins(1)).unwrap()));
        assert!(desk.inner.is_conn_stale(mock_id, old_stable, Duration::from_secs(20)));

        let req = Request::Deliver {
            envelope: Letter::new("lead", "coder@mock".parse().unwrap(), "probe check").seal(wire::now_ms()),
        };
        let healthy = desk
            .inner
            .call_with_policy(
                mock_id,
                &req,
                Duration::from_secs(20),
                Duration::from_secs(10),
                Duration::from_millis(500),
            )
            .await
            .expect("healthy stale connection passes probe");
        assert!(matches!(healthy, Response::Stored));
        assert!(!desk.inner.is_conn_stale(mock_id, old_stable, Duration::from_secs(10)));

        // Force conn #0 to silently stop replying while staying open (close_reason() == None),
        // backdate activity, and verify 150ms probe_timeout evicts conn #0 and redials conn #1 cleanly.
        handler.blackhole_first_conn.store(true, Ordering::SeqCst);
        locked(&desk.inner.conn_activity)
            .insert(mock_id, (old_stable, Instant::now().checked_sub(Duration::from_mins(1)).unwrap()));
        assert!(conn0.close_reason().is_none(), "conn #0 must still appear open before probe");

        let started = Instant::now();
        let recovered = desk
            .inner
            .call_with_policy(
                mock_id,
                &req,
                Duration::from_secs(20),
                Duration::from_secs(10),
                Duration::from_millis(150),
            )
            .await
            .expect("evicted half-open conn #0 and redialed conn #1");
        assert!(matches!(recovered, Response::Stored));
        assert!(handler.probe_timed_out_on_first.load(Ordering::SeqCst), "probe was actually sent on conn #0");
        let conn1 = desk.inner.open(mock_id).expect("redialed conn #1 kept");
        assert_ne!(conn1.stable_id(), old_stable, "stale half-open conn #0 was replaced by conn #1");
        assert!(started.elapsed() < Duration::from_secs(5), "probe + redial completed rapidly, not 20s CALL_TIMEOUT");

        locked(&handler.held).clear();
        let _ = mock_router.shutdown().await;
        desk.shutdown().await;
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn forget_does_not_clear_activity_for_replacement_connection() {
        let root = std::env::temp_dir().join(format!("codync-network-forget-race-{}", wire::random_hex(8)));
        let (desk, _) = Node::start(&root.join("desk"), &Connector::Private).await.expect("desk starts");
        desk.create("desk").expect("a network");
        let (laptop, _) = Node::start(&root.join("laptop"), &Connector::Private).await.expect("laptop starts");
        laptop.join(&desk.invite().expect("invite"), "laptop").await.expect("joined");
        desk.peers().await.expect("desk hears laptop");

        let conn1 = desk.inner.open(laptop.id()).expect("conn1");
        let conn1_id = conn1.stable_id();
        // Force a replacement connection via inbound accept on a fresh dial from laptop.
        let conn2_out = dial(&laptop.inner.endpoint, desk.inner.endpoint.addr()).await.expect("replacement dial");
        let _ = ask(&conn2_out, &Request::Hello { roster: desk.inner.roster().unwrap(), agents: Vec::new() })
            .await
            .expect("replacement hello");
        until("desk adopted conn2", || desk.inner.open(laptop.id()).is_some_and(|c| c.stable_id() != conn1_id)).await;
        let conn2 = desk.inner.open(laptop.id()).expect("conn2");
        let conn2_id = conn2.stable_id();
        assert_ne!(conn1_id, conn2_id);

        // Calling forget(&conn1) must NOT clear conn2 or conn2's conn_activity entry.
        desk.inner.forget(&conn1);
        assert_eq!(desk.inner.open(laptop.id()).expect("conn2 stays open").stable_id(), conn2_id);
        assert_eq!(
            locked(&desk.inner.conn_activity).get(&laptop.id()).map(|(sid, _)| *sid),
            Some(conn2_id),
            "forget(&conn1) must preserve conn2's conn_activity"
        );
        locked(&desk.inner.conn_activity)
            .insert(laptop.id(), (conn2_id, Instant::now().checked_sub(Duration::from_mins(1)).unwrap()));
        assert!(desk.inner.is_conn_stale(laptop.id(), conn2_id, Duration::from_secs(20)));

        conn2_out.close(0u32.into(), b"done");
        desk.shutdown().await;
        laptop.shutdown().await;
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn portless_peer_override_uses_family_matched_observed_ports_for_ip_and_dns() {
        let v4: IpAddr = "100.101.205.25".parse().unwrap();
        let v6: IpAddr = "fd7a:115c:a1e0::1".parse().unwrap();
        assert_eq!(
            resolve_hint_socket(v4, None, Some(40001), Some(40002)),
            Some("100.101.205.25:40001".parse().unwrap())
        );
        assert_eq!(
            resolve_hint_socket(v6, None, Some(40001), Some(40002)),
            Some("[fd7a:115c:a1e0::1]:40002".parse().unwrap())
        );
        assert_eq!(resolve_hint_socket(v6, None, Some(40001), None), None);
        assert_eq!(
            resolve_hint_socket(v6, Some(5555), Some(40001), None),
            Some("[fd7a:115c:a1e0::1]:5555".parse().unwrap())
        );

        let root = std::env::temp_dir().join(format!("codync-network-family-port-{}", wire::random_hex(8)));
        let opts = NodeOptions {
            peer_addrs: parse_peer_addrs("laptop=100.101.205.25,laptop=fd7a:115c:a1e0::1,laptop=localhost"),
            advertise_addrs: Vec::new(),
        };
        let (desk, _) =
            Node::start_with_options(&root.join("desk"), &Connector::Private, opts).await.expect("desk starts");
        desk.create("desk").expect("network");
        let (laptop, _) = Node::start(&root.join("laptop"), &Connector::Private).await.expect("laptop starts");
        laptop.join(&desk.invite().expect("invite"), "laptop").await.expect("joined");
        desk.peers().await.expect("desk hears laptop");

        // Inject distinct observed IPv4 (41111) and IPv6 (52222) ports into laptop's signed roster entry.
        let mut laptop_roster = laptop.inner.roster().expect("laptop roster");
        let dual_addr = EndpointAddr::new(laptop.id())
            .with_ip_addr("192.168.1.2:41111".parse().unwrap())
            .with_ip_addr("[fd7a:115c:a1e0::2]:52222".parse().unwrap());
        laptop_roster
            .sign(
                laptop.inner.endpoint.secret_key(),
                wire::now_ms() + 1000,
                crate::roster::Change::Locate { addr: dual_addr },
            )
            .expect("sign locate");
        desk.inner.merge(&laptop_roster).expect("merge dual-stack roster");

        let addr = desk.inner.dial_addr_for(laptop.id()).await;
        let ips: Vec<SocketAddr> = addr.ip_addrs().copied().collect();

        assert!(ips.contains(&SocketAddr::new(v4, 41111)));
        assert!(ips.contains(&SocketAddr::new(v6, 52222)));
        assert!(!ips.contains(&SocketAddr::new(v6, 41111)));
        assert!(!ips.contains(&SocketAddr::new("::1".parse().unwrap(), 41111)));
        assert!(ips.contains(&SocketAddr::new("127.0.0.1".parse().unwrap(), 41111)));

        desk.shutdown().await;
        laptop.shutdown().await;
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn peer_addr_override_merges_with_observed_port_and_prioritizes_tailscale() {
        let root = std::env::temp_dir().join(format!("codync-network-peer-override-{}", wire::random_hex(8)));
        let opts = NodeOptions {
            peer_addrs: parse_peer_addrs("laptop=100.101.205.25,laptop=127.0.0.1:45555"),
            advertise_addrs: Vec::new(),
        };
        let (desk, _) =
            Node::start_with_options(&root.join("desk"), &Connector::Private, opts).await.expect("desk starts");
        desk.create("desk").expect("a network");
        let (laptop, _) = Node::start(&root.join("laptop"), &Connector::Private).await.expect("laptop starts");
        laptop.set_agents(Vec::new());
        laptop.join(&desk.invite().expect("an invite"), "laptop").await.expect("joined");
        let _ = desk.peers().await.expect("peers");

        let laptop_port = laptop.inner.endpoint.bound_sockets().iter().find(|s| s.is_ipv4()).expect("ipv4 port").port();
        let addr = desk.inner.dial_addr_for(laptop.id()).await;
        let ips: Vec<SocketAddr> = addr.ip_addrs().copied().collect();
        let ts_sock = SocketAddr::new("100.101.205.25".parse().unwrap(), laptop_port);
        let lo_sock: SocketAddr = "127.0.0.1:45555".parse().unwrap();
        let ts_pos = ips.iter().position(|s| *s == ts_sock).expect("tailscale override with observed port");
        let lo_pos = ips.iter().position(|s| *s == lo_sock).expect("explicit port override");
        assert!(ts_pos < lo_pos, "tailscale CGNAT must rank ahead of loopback: {ips:?}");

        desk.shutdown().await;
        laptop.shutdown().await;
        let _ = std::fs::remove_dir_all(root);
    }
}
