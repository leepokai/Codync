//! Two computers agree on the hybrid post-quantum key exchange, so traffic recorded today can't be opened by a
//! future quantum computer. Only aws-lc-rs has ML-KEM: the `tls-ring` build stays classical, and iroh prefers ring
//! when a `--workspace` build turns on both, so the endpoints here name aws-lc-rs as the host's build does.
#![cfg(feature = "tls-aws-lc-rs")]

use iroh::endpoint::{Connection, presets};
use iroh::{Endpoint, RelayMode};
use noq_proto::crypto::rustls::HandshakeData;
use std::sync::Arc;
use std::time::Duration;

const ALPN: &[u8] = b"codync-network/pq-test";

async fn endpoint() -> Endpoint {
    Endpoint::builder(presets::Minimal)
        .relay_mode(RelayMode::Disabled)
        .alpns(vec![ALPN.to_vec()])
        .crypto_provider(Arc::new(rustls::crypto::aws_lc_rs::default_provider()))
        .bind()
        .await
        .expect("an endpoint on loopback")
}

fn group(conn: &Connection) -> Option<rustls::NamedGroup> {
    let data = conn.handshake_data().expect("an established connection");
    data.downcast::<HandshakeData>().expect("rustls handshake data").negotiated_key_exchange_group
}

#[tokio::test]
async fn computers_agree_on_ml_kem() {
    let (server, client) = (endpoint().await, endpoint().await);
    let addr = server.addr();
    let accept = tokio::spawn(async move {
        let incoming = server.accept().await.expect("a connection");
        let conn = incoming.await.expect("a handshake");
        (group(&conn), server)
    });
    let conn = tokio::time::timeout(Duration::from_secs(10), client.connect(addr, ALPN))
        .await
        .expect("connects within 10 s")
        .expect("connects");
    let (accepted, _server) = accept.await.expect("the accepting side");
    assert_eq!(group(&conn), Some(rustls::NamedGroup::X25519MLKEM768));
    assert_eq!(accepted, Some(rustls::NamedGroup::X25519MLKEM768));
}
