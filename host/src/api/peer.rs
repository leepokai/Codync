//! The program at the other end of a connection to this host.

use crate::local_peer::made_by_ours;
use axum::extract::connect_info::Connected;
use axum::serve::IncomingStream;
use futures::FutureExt as _;
use futures::future::{BoxFuture, Shared};
use socket2::{SockRef, Socket};
use std::net::IpAddr;
use tokio::net::TcpListener;

/// Who calls: the same for every request over one connection.
#[derive(Clone)]
pub struct Peer {
    ip: IpAddr,
    ours: Shared<BoxFuture<'static, bool>>,
}

impl Peer {
    /// The caller at `ip`; `end` is this host's end of its connection, given for one on this computer.
    fn new(ip: IpAddr, end: Option<Socket>) -> Self {
        let ours = async move {
            match end {
                Some(end) => made_by_ours(&end).await,
                None => false,
            }
        };
        Self { ip, ours: ours.boxed().shared() }
    }

    /// Its address: `127.0.0.1`, also where `--bind ::` has it as `::ffff:127.0.0.1`.
    pub fn ip(&self) -> IpAddr {
        self.ip
    }

    /// Whether it runs on this computer.
    pub fn is_local(&self) -> bool {
        self.ip.is_loopback()
    }

    /// Whether it runs on this computer for this host's own user ([`made_by_ours`]), asked once per connection.
    pub async fn is_ours(&self) -> bool {
        self.ours.clone().await
    }
}

impl Connected<IncomingStream<'_, TcpListener>> for Peer {
    fn connect_info(stream: IncomingStream<'_, TcpListener>) -> Self {
        let ip = stream.remote_addr().ip().to_canonical();
        // A second handle on the connection, closed once the answer is known.
        let end = ip.is_loopback().then(|| SockRef::from(stream.io()).try_clone());
        let untold = |e: &std::io::Error| tracing::warn!(error = format!("{e:#}"), "couldn't ask whose program calls");
        Self::new(ip, end.and_then(|end| end.inspect_err(untold).ok()))
    }
}

#[cfg(test)]
impl Peer {
    /// A caller at `address` that isn't there.
    pub(super) fn at(address: &str) -> Self {
        let address: std::net::SocketAddr = address.parse().expect("an address");
        Self::new(address.ip().to_canonical(), None)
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
