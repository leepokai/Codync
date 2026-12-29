//! The relay of the user's own: with one set, this computer dials the others through it or directly, and through no
//! other.

use super::Inner;
use crate::types::Connector;
use anyhow::{Context, Result};
use iroh::{EndpointAddr, RelayUrl, TransportAddr};

/// The relay a `Relay` connector names.
pub(super) fn own_relay(connector: &Connector) -> Result<Option<RelayUrl>> {
    match connector {
        Connector::Relay(url) => url.parse().map(Some).context("not a relay URL"),
        Connector::Public | Connector::Private => Ok(None),
    }
}

impl Inner {
    /// `addr` as this computer dials it. With a relay of the user's own it goes through no other, whatever relay that
    /// computer says it is at: one there is reached directly, or connects here itself.
    pub(super) fn by_own_relay(&self, addr: EndpointAddr) -> EndpointAddr {
        match &self.relay {
            Some(own) => through(own, addr),
            None => addr,
        }
    }
}

/// `addr` with no relay but `own`, which also stands in for another spelling of it: two computers at one relay
/// may name it with and without the dot that ends a full domain name.
fn through(own: &RelayUrl, mut addr: EndpointAddr) -> EndpointAddr {
    let host = |url: &RelayUrl| url.host_str().map(|h| h.strip_suffix('.').unwrap_or(h).to_owned());
    let spelling =
        |url: &RelayUrl| (url.scheme().to_owned(), host(url), url.port_or_known_default(), url.path().to_owned());
    let at_own = addr.relay_urls().any(|url| spelling(url) == spelling(own));
    addr.addrs.retain(|at| !matches!(at, TransportAddr::Relay(_)));
    if at_own {
        addr.addrs.insert(TransportAddr::Relay(own.clone()));
    }
    addr
}

#[cfg(test)]
mod tests {
    use super::*;
    use iroh::SecretKey;
    use std::net::{Ipv4Addr, SocketAddr};

    /// Two computers at one relay, one naming it with the dot that ends a full domain name: still found there.
    #[test]
    fn another_spelling_of_the_own_relay_is_the_own_relay() {
        let relay = |url: &str| url.parse::<RelayUrl>().expect("a relay");
        let own = relay("https://relay.example.com");
        let direct = TransportAddr::Ip(SocketAddr::from((Ipv4Addr::LOCALHOST, 7)));
        let dialed = |url: &str| {
            let addr = EndpointAddr::new(SecretKey::generate().public()).with_relay_url(relay(url));
            through(&own, addr.with_addrs([direct.clone()])).addrs.into_iter().collect::<Vec<_>>()
        };
        for same in ["https://relay.example.com.", "https://RELAY.example.com:443/"] {
            assert_eq!(dialed(same), [TransportAddr::Relay(own.clone()), direct.clone()], "{same}");
        }
        for other in ["https://relay.example.org", "http://relay.example.com", "https://relay.example.com:8443"] {
            assert_eq!(dialed(other), std::slice::from_ref(&direct), "{other}");
        }
    }
}
