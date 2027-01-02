//! Requests to a program of this user on this computer, over connections of their own: the system says first whose program
//! took the connection (`local_peer`), and only then does anything go over it.
use super::Unreached;
use crate::local_peer::{Holder, Link};
use axum::http::{Request, Uri};
use futures::future::BoxFuture;
use hyper_util::client::legacy::Client;
use hyper_util::rt::{TokioExecutor, TokioIo};
use reqwest::{Body, Response, Url};
use socket2::SockRef;
use std::error::Error;
use std::io::ErrorKind;
use std::mem::MaybeUninit;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::LazyLock;
use std::task::{Context, Poll};
use std::time::Duration;
use tokio::net::TcpStream;
use tower::Service;

/// How long a program that listens may take to take a connection: a computer under load is slow to.
const TAKEN_WITHIN: Duration = Duration::from_secs(20);

/// Where `url` leads on this computer; none when it leads to another.
pub(super) fn here(url: &Url) -> Option<SocketAddr> {
    let ip = match url.host()? {
        url::Host::Ipv4(ip) => IpAddr::V4(ip),
        url::Host::Ipv6(ip) => IpAddr::V6(ip),
        url::Host::Domain(name) => name.eq_ignore_ascii_case("localhost").then_some(Ipv4Addr::LOCALHOST.into())?,
    };
    let local = url.scheme() == "http" && ip.to_canonical().is_loopback();
    local.then(|| SocketAddr::new(ip, url.port_or_known_default().unwrap_or_default()))
}

/// Connections to this user's programs, each used again while it is open.
pub(super) type Connections = Client<Connect, Body>;

pub(super) fn connections() -> Connections {
    Client::builder(TokioExecutor::new()).build(Connect)
}

/// The ones the whole process shares.
pub(super) fn shared() -> &'static Connections {
    static SHARED: LazyLock<Connections> = LazyLock::new(connections);
    &SHARED
}

/// Makes `call`. Its time limit, when it has one, holds for the whole answer, which has come when this ends.
pub(super) async fn send(connections: &Connections, call: reqwest::Request) -> Result<Response, Unreached> {
    let limit = call.timeout().copied();
    let call = Request::<Body>::try_from(call).map_err(|e| Unreached::NotListening(e.to_string()))?;
    let Some(limit) = limit else {
        return Ok(connections.request(call).await?.map(Body::wrap).into());
    };
    let whole = async {
        let (head, body) = connections.request(call).await?.into_parts();
        let body = axum::body::to_bytes(axum::body::Body::new(body), usize::MAX).await;
        Ok(axum::http::Response::from_parts(head, body.map_err(|e| Unreached::BrokeOff(e.to_string()))?).into())
    };
    tokio::time::timeout(limit, whole).await.unwrap_or(Err(Unreached::TimedOut))
}

impl From<hyper_util::client::legacy::Error> for Unreached {
    fn from(error: hyper_util::client::legacy::Error) -> Self {
        // `Connect`'s own answer is among the causes.
        let mut causes = std::iter::successors(error.source(), |&cause| cause.source());
        let own = causes.find_map(|cause| cause.downcast_ref::<Self>()).cloned();
        own.unwrap_or_else(|| Self::BrokeOff(format!("{:#}", anyhow::Error::new(error))))
    }
}

/// Opens a connection, and hands it over once the system says that one of this user's programs took it.
#[derive(Clone)]
pub(super) struct Connect;

impl Service<Uri> for Connect {
    type Response = TokioIo<TcpStream>;
    type Error = Unreached;
    type Future = BoxFuture<'static, Result<Self::Response, Unreached>>;

    fn poll_ready(&mut self, _: &mut Context<'_>) -> Poll<Result<(), Unreached>> {
        Poll::Ready(Ok(()))
    }

    fn call(&mut self, to: Uri) -> Self::Future {
        let address = Url::parse(&to.to_string()).ok().and_then(|url| here(&url));
        Box::pin(async move {
            let address = address.ok_or_else(|| Unreached::NotListening(format!("{to} isn't this computer")))?;
            connect(address).await.map(TokioIo::new)
        })
    }
}

async fn connect(address: SocketAddr) -> Result<TcpStream, Unreached> {
    let failed =
        |e: std::io::Error| Unreached::NotListening(format!("nothing answers on port {}: {e}", address.port()));
    let stream = TcpStream::connect(address).await.map_err(failed)?;
    let link = Link::new(stream.local_addr().map_err(failed)?, stream.peer_addr().map_err(failed)?);
    // A program that ends before it took the connection closes it: nobody listens any more.
    let closed = async {
        if stream.peek(&mut [0]).await.is_ok_and(|read| read > 0) {
            std::future::pending::<()>().await;
        }
    };
    let taken = tokio::select! {
        biased;
        () = closed => Err(nobody(address.port())),
        taken = taken(link) => taken,
    };
    match taken {
        Ok(()) => Ok(stream),
        // Closed just now: on macOS what nobody holds any more looks like another user's.
        Err(_) if hung_up(&stream) => Err(nobody(address.port())),
        Err(error) => Err(error),
    }
}

/// Whether the far end has closed `stream`, as the system has it now.
fn hung_up(stream: &TcpStream) -> bool {
    let read = SockRef::from(stream).peek(&mut [MaybeUninit::uninit()]);
    read.map_or_else(|error| error.kind() != ErrorKind::WouldBlock, |read| read == 0)
}

/// Waits until a program takes the connection `link`: an error unless it is one of this user's, as far as the system tells.
async fn taken(link: Link) -> Result<(), Unreached> {
    match link.settled(TAKEN_WITHIN).await {
        Holder::Ours | Holder::Untold => Ok(()),
        Holder::System | Holder::Theirs => Err(Unreached::NotYours(link.port())),
        Holder::Nobody => Err(nobody(link.port())),
    }
}

fn nobody(port: u16) -> Unreached {
    Unreached::NotListening(format!("nothing takes calls on port {port}"))
}

/// What this user's host on `port` says of itself (`/health`), and whether as a success: one that is still starting says
/// so with `starting`, as a success or not (`api::Startup`).
pub(crate) async fn health(port: u16) -> Result<(bool, serde_json::Value), Unreached> {
    let call = crate::http().get(format!("http://127.0.0.1:{port}/health")).timeout(Duration::from_secs(2)).build();
    let answer = send(shared(), call.map_err(|e| Unreached::NotListening(e.to_string()))?).await?;
    let success = answer.status().is_success();
    Ok((success, answer.json().await.map_err(|e| Unreached::BrokeOff(e.to_string()))?))
}
