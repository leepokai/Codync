//! The program at the other end of a connection to this host.

use crate::local_peer::{Holder, Link};
use axum::extract::connect_info::Connected;
use axum::serve::IncomingStream;
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;
use tokio::net::TcpListener;
use tokio::sync::OnceCell;

/// How long to look for a caller's end of its connection: it has been there since it called, unless it hung up.
const LOOK: Duration = Duration::from_millis(250);

/// Who calls: the same for every request over one connection.
#[derive(Clone)]
pub struct Peer {
    address: SocketAddr,
    link: Link,
    ours: Arc<OnceCell<bool>>,
}

impl Peer {
    /// The caller at `address`, connected to this host at `here`.
    fn new(here: SocketAddr, address: SocketAddr) -> Self {
        Self { address, link: Link::new(here, address), ours: Arc::default() }
    }

    pub fn ip(&self) -> IpAddr {
        self.address.ip()
    }

    /// Whether it runs on this computer: loopback, also as IPv6 writes it (`::ffff:127.0.0.1` under `--bind ::`).
    pub fn is_local(&self) -> bool {
        self.ip().to_canonical().is_loopback()
    }

    /// Whether it runs on this computer for this host's own user, as far as the system tells: root's may (an SSH server's
    /// far end), and may use any user's files anyway. The system is asked once per connection.
    pub async fn is_ours(&self) -> bool {
        let ask = async || {
            self.is_local() && matches!(self.link.settled(LOOK).await, Holder::Ours | Holder::Root | Holder::Untold)
        };
        *self.ours.get_or_init(ask).await
    }
}

impl Connected<IncomingStream<'_, TcpListener>> for Peer {
    fn connect_info(stream: IncomingStream<'_, TcpListener>) -> Self {
        let address = *stream.remote_addr();
        // Its own address is gone only with the connection, and then there is no caller to find.
        Self::new(stream.io().local_addr().unwrap_or(address), address)
    }
}

#[cfg(test)]
impl Peer {
    /// A caller at `address` that isn't there.
    pub(super) fn at(address: &str) -> Self {
        Self::new(SocketAddr::from(([127, 0, 0, 1], 19222)), address.parse().expect("an address"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::Router;
    use axum::extract::ConnectInfo;
    use axum::routing::get;

    #[test]
    fn only_loopback_counts_as_this_computer() {
        assert!(Peer::at("127.0.0.1:50000").is_local());
        assert!(Peer::at("[::1]:50000").is_local());
        assert!(Peer::at("[::ffff:127.0.0.1]:50000").is_local(), "IPv4 loopback seen through `--bind ::`");
        assert!(!Peer::at("192.168.1.20:50000").is_local());
        assert!(!Peer::at("[::ffff:192.168.1.20]:50000").is_local());
        assert!(!Peer::at("100.101.102.103:50000").is_local());
    }

    #[tokio::test]
    async fn a_program_of_this_user_is_known_by_its_connection() {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind a free port");
        let url = format!("http://{}", listener.local_addr().expect("a bound address"));
        let answer = async |ConnectInfo(peer): ConnectInfo<Peer>| peer.is_ours().await.to_string();
        let app = Router::new().route("/", get(answer)).into_make_service_with_connect_info::<Peer>();
        tokio::spawn(axum::serve(listener, app).into_future());
        let answer = reqwest::get(url).await.expect("an answer").text().await.expect("its text");
        assert_eq!(answer, "true");
    }
}
