//! The end-to-end encrypted channel between a device and this host (spec §6.1–§6.6,
//! §9.5), independent of how it travels: a direct WebSocket (`GET /channel`, served
//! here) or a relay link (the relay client feeds a [`Transport`] per link).
//!
//! Flow: `hello` → checks (cheap first) → `welcome` → encrypted frames carrying the
//! inner RPC: requests run through [`api::dispatch`] (responses may come back out of
//! order), `sub` streams events or a setup terminal, `cancel` ends either.
//! The device's authorization is re-checked on every request, whenever the device
//! table changes and when its lease runs out; a revoked device is closed at once.

mod pairing;
mod subscriptions;

use crate::LockExt;
use crate::api;
use crate::api::devices::{self, Caller, RejectCode};
use crate::hub::Hub;
use crate::remote::crypto::{self, FrameError, Opener, Sealer};
use crate::store::{Device, DeviceAccount, DeviceSource, Scope, now_ms};
use axum::extract::ws::{CloseFrame, Message, WebSocket};
use futures::{SinkExt as _, StreamExt as _};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::mpsc;
use tokio::task::AbortHandle;
use tokio::time::{Instant, sleep_until, timeout};

/// Largest WebSocket message accepted (and the Cloudflare limit); 256 KiB chunks fit.
pub const MAX_WS_MESSAGE: usize = 1 << 20;
/// Largest reassembled authorized device → host message (5 MiB icon + base64/JSON).
const MAX_INBOUND: usize = 8 << 20;
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
/// Channel keys are replaced (close `4011`) after this long.
const MAX_AGE: Duration = Duration::from_hours(24);
/// A pairing channel only lives long enough to redeem its code.
const PAIRING_MAX_AGE: Duration = Duration::from_mins(2);
const DIRECT_PING: Duration = Duration::from_secs(15);
const MAX_REQUESTS: usize = 32;
const MAX_SUBS: usize = 4;

/// WebSocket close codes (§7.6).
mod close {
    pub const NORMAL: u16 = 1000;
    pub const TIMEOUT: u16 = 1011;
    pub const UNAUTHORIZED: u16 = 4001;
    pub const PROTOCOL: u16 = 4002;
    pub const REKEY: u16 = 4011;
    pub const TOO_LARGE: u16 = 4013;
    pub const PAIRED: u16 = 4100;
    pub const PAIRING_EXPIRED: u16 = 4410;
}

/// Something to put on the wire.
#[derive(Debug)]
pub enum Out {
    /// A plaintext channel message (`welcome`, `reject`, `f`).
    Msg(Value),
    /// Close with this code and reason; nothing follows.
    Close(u16, &'static str),
}

/// One channel's wire, whatever carries it. `incoming` yields the device's channel
/// messages (`Value::Null` for anything that isn't a JSON text message) and ends when
/// the device is gone.
pub struct Transport {
    pub incoming: mpsc::Receiver<Value>,
    pub outgoing: mpsc::Sender<Out>,
}

pub enum ChannelKind {
    Direct {
        peer: IpAddr,
    },
    /// A relay link, with what the relay's `open` said about it.
    Relay {
        link: String,
        dk: String,
        pair: bool,
    },
}

impl ChannelKind {
    /// Where pairing attempts are counted from.
    fn source(&self) -> String {
        match self {
            Self::Direct { peer } => peer.to_canonical().to_string(),
            Self::Relay { link, .. } => format!("link:{link}"),
        }
    }
}

/// Serves `GET /channel` after the WebSocket upgrade.
pub async fn serve_direct(hub: Arc<Hub>, socket: WebSocket, peer: IpAddr) {
    let (mut sink, mut stream) = socket.split();
    let (in_tx, incoming) = mpsc::channel(64);
    let (outgoing, mut out_rx) = mpsc::channel::<Out>(64);
    let reader = tokio::spawn(async move {
        while let Some(Ok(msg)) = stream.next().await {
            let v = match msg {
                Message::Text(t) => serde_json::from_str(t.as_str()).unwrap_or(Value::Null),
                Message::Binary(_) => Value::Null,
                Message::Close(_) => break,
                Message::Ping(_) | Message::Pong(_) => continue,
            };
            if in_tx.send(v).await.is_err() {
                break;
            }
        }
    });
    let writer = tokio::spawn(async move {
        let mut ping = tokio::time::interval(DIRECT_PING);
        ping.tick().await;
        loop {
            tokio::select! {
                out = out_rx.recv() => {
                    let msg = match out {
                        Some(Out::Msg(v)) => Message::Text(v.to_string().into()),
                        Some(Out::Close(code, reason)) => Message::Close(Some(CloseFrame { code, reason: reason.into() })),
                        None => Message::Close(None),
                    };
                    let last = matches!(msg, Message::Close(_));
                    if sink.send(msg).await.is_err() || last {
                        break;
                    }
                }
                _ = ping.tick() => {
                    if sink.send(Message::Ping(axum::body::Bytes::new())).await.is_err() {
                        break;
                    }
                }
            }
        }
    });
    run(hub, Transport { incoming, outgoing }, ChannelKind::Direct { peer }).await;
    let _ = writer.await;
    reader.abort();
}

/// What the encrypted part of the channel sends: inner messages get sealed, the rest passes.
enum ToDevice {
    Inner(Value),
    Plain(Value),
    Close(u16, &'static str),
}

/// Owns the host → device counter: seals inner messages in order, stops at the first close.
async fn write_frames(mut sealer: Sealer, mut rx: mpsc::Receiver<ToDevice>, out: mpsc::Sender<Out>) {
    while let Some(msg) = rx.recv().await {
        let sent = match msg {
            ToDevice::Plain(v) => out.send(Out::Msg(v)).await.is_ok(),
            ToDevice::Close(code, reason) => {
                let _ = out.send(Out::Close(code, reason)).await;
                return;
            }
            ToDevice::Inner(v) => {
                let Some(frames) = sealer.seal(v.to_string().as_bytes()) else {
                    let _ = out.send(Out::Close(close::REKEY, "rekey")).await;
                    return;
                };
                let mut ok = true;
                for f in frames {
                    ok = ok && out.send(Out::Msg(f)).await.is_ok();
                }
                ok
            }
        };
        if !sent {
            return;
        }
    }
}

/// Runs one channel to its end.
pub async fn run(hub: Arc<Hub>, t: Transport, kind: ChannelKind) {
    let Transport { mut incoming, outgoing } = t;
    let Some(hs) = handshake(&hub, &mut incoming, &outgoing, &kind).await else { return };
    let (tx, rx) = mpsc::channel(256);
    let mut writer = tokio::spawn(write_frames(Sealer::new(hs.keys.h2d), rx, outgoing));
    let mut ch = Channel {
        hub,
        tx,
        jobs: Arc::default(),
        key: hs.key,
        caller: Arc::new(Caller::Local),
        lease: None,
        online: None,
        relayed: matches!(kind, ChannelKind::Relay { .. }),
    };
    let opener = Opener::new(hs.keys.d2h, if hs.device.is_some() { MAX_INBOUND } else { 1 << 20 });
    let (code, reason) = if let Some(d) = hs.device {
        ch.set_device(&d);
        ch.serve(&mut incoming, opener, &mut writer).await
    } else {
        ch.caller = Arc::new(Caller::Pairing { key: ch.key.clone() });
        ch.pair(&mut incoming, opener, &kind).await
    };
    for job in ch.jobs.locked().drain() {
        if let (_, Job::Sub(h)) = job {
            h.abort();
        }
    }
    let _ = ch.tx.send(ToDevice::Close(code, reason)).await;
    let hub = ch.hub.clone();
    drop(ch);
    // `serve` already took the writer's end when it stopped first; polling it again panics.
    if !writer.is_finished() {
        let _ = writer.await;
    }
    // Only now, with the answer and the `4100` handed to the transport: a relay publishes the
    // new ACL (offer gone) behind them on the same socket, so the pairing link isn't cut first.
    if code == close::PAIRED {
        hub.auth_changed();
    }
}

/// Why a `hello` got no `welcome` (`channel_handshake_failed.reason`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HandshakeFailure {
    /// A `hello` of another handshake version: a phone or desktop app from before X-Wing.
    UnsupportedVersion,
    /// Missing or ill-sized `ek`, `n` or `sig`, or an `ek` that isn't an X-Wing key.
    Malformed,
    BadSignature,
}

impl HandshakeFailure {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::UnsupportedVersion => "unsupported_version",
            Self::Malformed => "malformed",
            Self::BadSignature => "bad_signature",
        }
    }
}

struct Handshake {
    key: String,
    keys: crypto::Keys,
    /// `None` for a pairing channel.
    device: Option<Device>,
}

async fn send_reject(out: &mpsc::Sender<Out>, code: RejectCode) {
    let mut reject = json!({"t": "reject", "code": code, "message": code.message()});
    if code == RejectCode::UnsupportedVersion {
        // Unsigned, so only a hint: a client from before the X-Wing handshake can't read the
        // `hello` that names these, and a newer client tells "update this app" from "update the
        // computer" by them (a host from before them sends neither).
        reject["version"] = env!("CARGO_PKG_VERSION").into();
        reject["minApp"] = crate::compat::MIN_APP.into();
    }
    let _ = out.send(Out::Msg(reject)).await;
    let _ = out.send(Out::Close(code.close_code(), "rejected")).await;
}

async fn handshake(
    hub: &Hub,
    incoming: &mut mpsc::Receiver<Value>,
    out: &mpsc::Sender<Out>,
    kind: &ChannelKind,
) -> Option<Handshake> {
    let protocol_error = async || {
        let _ = out.send(Out::Close(close::PROTOCOL, "protocolError")).await;
    };
    let hello = match timeout(HANDSHAKE_TIMEOUT, incoming.recv()).await {
        Ok(Some(v)) => v,
        Ok(None) => return None,
        Err(_) => {
            let _ = out.send(Out::Close(close::TIMEOUT, "no hello")).await;
            return None;
        }
    };
    let dk = hello["dk"].as_str().unwrap_or_default().to_owned();
    let Ok(dk_raw) = crypto::unb64_n::<32>(&dk) else {
        protocol_error().await;
        return None;
    };
    if hello["t"] != "hello" {
        protocol_error().await;
        return None;
    }
    if hello["v"] != crypto::HANDSHAKE_VERSION {
        crate::analytics::handshake_failed(hub, &dk, HandshakeFailure::UnsupportedVersion);
        send_reject(out, RejectCode::UnsupportedVersion).await;
        return None;
    }
    let pair = hello["pair"].as_bool().unwrap_or(false);
    if let ChannelKind::Relay { dk: open_dk, pair: open_pair, .. } = kind
        && (*open_dk != dk || *open_pair != pair)
    {
        protocol_error().await;
        return None;
    }
    // Authorization before any cryptography.
    let device = if pair {
        if !hub.pairing.locked().open() {
            send_reject(out, RejectCode::PairingClosed).await;
            return None;
        }
        None
    } else {
        match devices::authorize(hub, &dk) {
            Ok(d) => Some(d),
            Err(code) => {
                send_reject(out, code).await;
                return None;
            }
        }
    };
    let field = |k: &str| hello[k].as_str().unwrap_or_default();
    let (Ok(ek_d), Ok(n), Ok(sig)) =
        (crypto::unb64(field("ek")), crypto::unb64_n::<32>(field("n")), crypto::unb64_n::<64>(field("sig")))
    else {
        crate::analytics::handshake_failed(hub, &dk, HandshakeFailure::Malformed);
        protocol_error().await;
        return None;
    };
    let cid = hub.identity.cid_raw();
    if crypto::verify(&dk_raw, &crypto::hs1_input(&cid, &dk_raw, &ek_d, &n), &sig).is_err() {
        crate::analytics::handshake_failed(hub, &dk, HandshakeFailure::BadSignature);
        send_reject(out, RejectCode::BadSignature).await;
        return None;
    }
    // A signed `ek` that isn't an X-Wing key: a client that signs but can't build one.
    let Ok((ct, shared)) = crypto::kem_encapsulate(&ek_d) else {
        crate::analytics::handshake_failed(hub, &dk, HandshakeFailure::Malformed);
        protocol_error().await;
        return None;
    };
    let th = crypto::transcript_hash(&cid, &dk_raw, &ek_d, &n, &ct);
    let welcome = json!({"t": "welcome", "v": crypto::HANDSHAKE_VERSION, "ct": crypto::b64(&ct),
        "sig": crypto::b64(&hub.identity.sign(&th))});
    if out.send(Out::Msg(welcome)).await.is_err() {
        return None;
    }
    Some(Handshake { key: dk, keys: crypto::channel_keys(&shared, &th), device })
}

enum Job {
    Request,
    Sub(AbortHandle),
}

/// Marks a device connected while it has a live channel.
struct Online(Arc<Hub>, String);

impl Online {
    fn new(hub: Arc<Hub>, key: String, relayed: bool) -> Self {
        *hub.connected.locked().entry(key.clone()).or_default() += 1;
        if let Err(error) = hub.store.touch_device(&key) {
            tracing::warn!(error = format!("{error:#}"), "couldn't record when a device was last seen");
        }
        crate::analytics::phone_connected(&hub, &key, relayed);
        Self(hub, key)
    }
}

impl Drop for Online {
    fn drop(&mut self) {
        let mut map = self.0.connected.locked();
        if let Some(n) = map.get_mut(&self.1) {
            *n -= 1;
            if *n == 0 {
                map.remove(&self.1);
            }
        }
    }
}

struct Channel {
    hub: Arc<Hub>,
    tx: mpsc::Sender<ToDevice>,
    jobs: Arc<Mutex<HashMap<u64, Job>>>,
    key: String,
    caller: Arc<Caller>,
    lease: Option<Instant>,
    online: Option<Online>,
    /// It came through a relay, not over Wi-Fi or Tailscale.
    relayed: bool,
}

type CloseWith = (u16, &'static str);

fn frame_close(e: &FrameError) -> CloseWith {
    match e {
        FrameError::Protocol => (close::PROTOCOL, "protocolError"),
        FrameError::TooLarge => (close::TOO_LARGE, "tooLarge"),
        FrameError::Rekey => (close::REKEY, "rekey"),
    }
}

fn err(id: u64, status: u16, message: &str) -> Value {
    json!({"id": id, "err": {"status": status, "message": message}})
}

impl Channel {
    fn set_device(&mut self, d: &Device) {
        self.caller = Arc::new(Caller::Device { key: d.key.clone(), scopes: d.scopes.clone() });
        self.lease = match (d.source, d.lease_until) {
            (DeviceSource::Account, Some(until)) => {
                let left = u64::try_from(until - now_ms()).unwrap_or(0) + 1;
                Some(Instant::now() + Duration::from_millis(left))
            }
            _ => None,
        };
    }

    async fn send(&self, v: Value) {
        let _ = self.tx.send(ToDevice::Inner(v)).await;
    }

    /// Re-checks the device; on failure sends `reject` and says how to close.
    async fn recheck(&mut self) -> Result<(), CloseWith> {
        match devices::authorize(&self.hub, &self.key) {
            Ok(d) => {
                self.set_device(&d);
                Ok(())
            }
            Err(code) => {
                // Gone from the table while connected: it was revoked.
                let code = if code == RejectCode::Unauthorized { RejectCode::Revoked } else { code };
                tracing::info!(device = self.key, ?code, "closing channel: device no longer authorized");
                Err(self.reject(code).await)
            }
        }
    }

    /// Sends `reject` (outside the channel's encryption) and says how to close.
    async fn reject(&self, code: RejectCode) -> CloseWith {
        let _ = self.tx.send(ToDevice::Plain(json!({"t": "reject", "code": code, "message": code.message()}))).await;
        (code.close_code(), if code == RejectCode::RateLimited { "rateLimited" } else { "rejected" })
    }

    async fn serve(
        &mut self,
        incoming: &mut mpsc::Receiver<Value>,
        mut opener: Opener,
        writer: &mut tokio::task::JoinHandle<()>,
    ) -> CloseWith {
        let mut auth = self.hub.auth.subscribe();
        // A new relay address (or the relay on or off) reaches phones only in `hello`: reconnecting
        // reads it again, over this route or the old relay while it is still up (`relay::MOVE_GRACE`).
        let mut cloud = self.hub.cloud.config.subscribe();
        let mut account = self.hub.cloud.account_changed.subscribe();
        let rekey_at = Instant::now() + MAX_AGE;
        loop {
            let lease = self.lease;
            tokio::select! {
                msg = incoming.recv() => {
                    let Some(msg) = msg else { return (close::NORMAL, "") };
                    let message = match opener.open(&msg) {
                        Ok(m) => m,
                        Err(e) => return frame_close(&e),
                    };
                    if self.online.is_none() {
                        self.online = Some(Online::new(self.hub.clone(), self.key.clone(), self.relayed));
                    }
                    if let Some(bytes) = message
                        && let Err(close) = self.handle(&bytes).await
                    {
                        return close;
                    }
                }
                changed = auth.changed() => {
                    if changed.is_err() {
                        return (close::NORMAL, "");
                    }
                    if let Err(close) = self.recheck().await {
                        return close;
                    }
                }
                () = sleep_until(lease.unwrap_or(rekey_at)), if lease.is_some() => {
                    if let Err(close) = self.recheck().await {
                        return close;
                    }
                }
                () = sleep_until(rekey_at) => return (close::REKEY, "rekey"),
                _ = cloud.changed() => return (close::REKEY, "relay"),
                _ = account.changed() => return (close::REKEY, "account"),
                _ = &mut *writer => return (close::NORMAL, ""),
            }
        }
    }

    /// One inner message from an authorized device.
    async fn handle(&mut self, bytes: &[u8]) -> Result<(), CloseWith> {
        let protocol = (close::PROTOCOL, "protocolError");
        let v: Value = serde_json::from_slice(bytes).map_err(|_| protocol)?;
        let id = v["id"].as_u64().filter(|id| u32::try_from(*id).is_ok()).ok_or(protocol)?;
        if v["cancel"] == true {
            self.cancel(id).await;
            return Ok(());
        }
        if self.jobs.locked().contains_key(&id) {
            self.send(err(id, 400, "that id is already in use")).await;
            return Ok(());
        }
        // Every request re-checks the device (revocation, lease) before it runs.
        self.recheck().await?;
        if let Some(kind) = v["sub"].as_str() {
            self.subscribe(id, kind, &v["b"]).await;
        } else if let Some(method) = v["m"].as_str() {
            self.request(id, method.to_owned(), v["b"].clone()).await;
        } else {
            return Err(protocol);
        }
        Ok(())
    }

    fn count(&self, subs: bool) -> usize {
        self.jobs.locked().values().filter(|j| matches!(j, Job::Sub(_)) == subs).count()
    }

    async fn request(&self, id: u64, method: String, b: Value) {
        if self.count(false) >= MAX_REQUESTS {
            self.send(err(id, 429, "too many requests in flight")).await;
            return;
        }
        self.jobs.locked().insert(id, Job::Request);
        let (hub, caller, jobs, tx) = (self.hub.clone(), self.caller.clone(), self.jobs.clone(), self.tx.clone());
        tokio::spawn(async move {
            let reply = match api::dispatch(&hub, &caller, &method, b).await {
                Ok(ok) => json!({"id": id, "ok": ok}),
                Err(e) => {
                    let (status, message) = api::error_status(&e);
                    err(id, status.as_u16(), &message)
                }
            };
            // Cancelled: the work is done (never aborted midway), the answer is dropped.
            if jobs.locked().remove(&id).is_some() {
                let _ = tx.send(ToDevice::Inner(reply)).await;
            }
        });
    }

    async fn cancel(&self, id: u64) {
        let job = self.jobs.locked().remove(&id);
        if let Some(Job::Sub(h)) = job {
            h.abort();
            self.send(json!({"id": id, "end": true})).await;
        }
    }
}

#[cfg(test)]
mod tests {
    mod accounts;
    mod screen_signaling;
    use super::*;
    use crate::remote::identity::Identity;
    use crate::store::Store;
    use ed25519_dalek::SigningKey;

    /// A computer in `user_1`'s account (on the Codync cloud), so phones of that account pair without asking.
    fn temp_hub() -> Arc<Hub> {
        let hub = unowned_hub();
        hub.store.kv_set("test_cloud_url", "https://dev-api.codync.dev").unwrap();
        let owner = crate::remote::cloud::Owner { user_id: "user_1".into(), email: Some("kevin@example.com".into()) };
        crate::remote::owner::remember(&hub, Some(&owner)).unwrap();
        hub
    }

    fn unowned_hub() -> Arc<Hub> {
        let dir = std::env::temp_dir().join(format!("codync-ch-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::open(&dir.join("t.db")).unwrap();
        let identity = Identity::load_or_create(&dir).unwrap();
        Hub::new(store, "host".into(), identity, "token".into(), 0)
    }

    /// A `pair` body for `p`, signed in to `user`.
    fn pair_body(p: &Phone, code: &str, name: &str, platform: &str, user: &str) -> Value {
        json!({"code": code, "name": name, "platform": platform,
               "certificate": crate::remote::certificate::test_certificate(&p.dk(), user)})
    }

    /// The device end of a channel, over in-memory pipes.
    struct Phone {
        key: SigningKey,
        tx: mpsc::Sender<Value>,
        rx: mpsc::Receiver<Out>,
        sealer: Option<Sealer>,
        opener: Option<Opener>,
        /// The host's side of this channel.
        run: tokio::task::JoinHandle<()>,
    }

    impl Phone {
        fn connect(hub: &Arc<Hub>, key: SigningKey, kind: ChannelKind) -> Self {
            let (tx, incoming) = mpsc::channel(64);
            let (outgoing, rx) = mpsc::channel(64);
            let run = tokio::spawn(run(hub.clone(), Transport { incoming, outgoing }, kind));
            Self { key, tx, rx, sealer: None, opener: None, run }
        }

        fn direct(hub: &Arc<Hub>, key: SigningKey) -> Self {
            Self::connect(hub, key, ChannelKind::Direct { peer: IpAddr::from([10, 0, 0, 2]) })
        }

        fn dk(&self) -> String {
            crypto::b64(self.key.verifying_key().as_bytes())
        }

        async fn next(&mut self) -> Out {
            timeout(Duration::from_secs(5), self.rx.recv()).await.expect("host answers in time").expect("still open")
        }

        async fn hello(&mut self, hub: &Hub, pair: bool) -> Out {
            let ek = crypto::KemSecret::generate();
            let ek_pub = ek.public();
            let n = crypto::random::<32>();
            let dk = self.key.verifying_key().to_bytes();
            let cid = hub.identity.cid_raw();
            let sig = crypto::sign(&self.key, &crypto::hs1_input(&cid, &dk, &ek_pub, &n));
            let hello = json!({"t": "hello", "v": 2, "dk": self.dk(), "ek": crypto::b64(&ek_pub),
                "n": crypto::b64(&n), "sig": crypto::b64(&sig), "pair": pair});
            self.tx.send(hello).await.unwrap();
            let out = self.next().await;
            if let Out::Msg(w) = &out
                && w["t"] == "welcome"
            {
                let ct = crypto::unb64(w["ct"].as_str().unwrap()).unwrap();
                let th = crypto::transcript_hash(&cid, &dk, &ek_pub, &n, &ct);
                crypto::verify(&hub.identity.sign_pub(), &th, &crypto::unb64_n(w["sig"].as_str().unwrap()).unwrap())
                    .expect("welcome is signed by the host");
                let keys = crypto::channel_keys(&ek.decapsulate(&ct).unwrap(), &th);
                self.sealer = Some(Sealer::new(keys.d2h));
                self.opener = Some(Opener::new(keys.h2d, 16 << 20));
            }
            out
        }

        async fn send(&mut self, v: Value) {
            for f in self.sealer.as_mut().unwrap().seal(v.to_string().as_bytes()).unwrap() {
                self.tx.send(f).await.unwrap();
            }
        }

        /// The next inner message, or the close that ended the channel.
        async fn recv(&mut self) -> Result<Value, (u16, Value)> {
            let mut last_plain = Value::Null;
            loop {
                match self.next().await {
                    Out::Msg(f) if f["t"] == "f" => {
                        if let Some(bytes) = self.opener.as_mut().unwrap().open(&f).unwrap() {
                            return Ok(serde_json::from_slice(&bytes).unwrap());
                        }
                    }
                    Out::Msg(plain) => last_plain = plain,
                    Out::Close(code, _) => return Err((code, last_plain)),
                }
            }
        }

        async fn call(&mut self, id: u64, m: &str, b: Value) -> Value {
            self.send(json!({"id": id, "m": m, "b": b})).await;
            loop {
                let v = self.recv().await.expect("channel stays open");
                if v["id"] == id && (v.get("ok").is_some() || v.get("err").is_some()) {
                    return v;
                }
            }
        }
    }

    fn closed(out: &Out) -> u16 {
        match out {
            Out::Close(code, _) => *code,
            Out::Msg(v) => panic!("expected a close, got {v}"),
        }
    }

    async fn paired_phone(hub: &Arc<Hub>) -> SigningKey {
        let key = SigningKey::from_bytes(&crypto::random());
        let code = hub.pairing.locked().issue().code;
        let mut p = Phone::direct(hub, key.clone());
        assert!(matches!(p.hello(hub, true).await, Out::Msg(v) if v["t"] == "welcome"));
        p.send(json!({"id": 1, "m": "pair", "b": pair_body(&p, &code, "Kevin's iPhone", "ios", "user_1")})).await;
        let reply = p.recv().await.unwrap();
        assert_eq!(reply["ok"]["computerId"], hub.identity.computer_id());
        assert_eq!(p.recv().await.unwrap_err().0, close::PAIRED);
        key
    }

    #[tokio::test]
    async fn android_pairing_preserves_authorization_and_one_time_code() {
        let hub = temp_hub();
        let key = SigningKey::from_bytes(&crypto::random());
        let code = hub.pairing.locked().issue().code;
        let mut phone = Phone::direct(&hub, key.clone());
        assert!(matches!(phone.hello(&hub, true).await, Out::Msg(v) if v["t"] == "welcome"));
        let reply = phone.call(1, "pair", pair_body(&phone, &code, "Android phone", "android", "user_1")).await;
        assert_eq!(reply["ok"]["computerId"], hub.identity.computer_id());
        assert_eq!(phone.recv().await.unwrap_err().0, close::PAIRED);
        let device = hub.store.device(&phone.dk()).unwrap();
        assert_eq!(device.platform, "android");
        assert_eq!(device.source, DeviceSource::Local);
        assert_eq!(device.scopes, [Scope::Control, Scope::Screen]);
        assert!(!hub.pairing.locked().open());

        let mut connected = Phone::direct(&hub, key);
        assert!(matches!(connected.hello(&hub, false).await, Out::Msg(v) if v["t"] == "welcome"));
        let hello = connected.call(1, "hello", json!({})).await;
        assert_eq!(hello["ok"]["computerId"], hub.identity.computer_id());
        let refused = connected.call(2, "setScreenEnabled", json!({"enabled": true})).await;
        assert_eq!(refused["err"]["status"], 403);
    }

    #[tokio::test]
    async fn unknown_device_is_rejected() {
        let hub = temp_hub();
        let mut p = Phone::direct(&hub, SigningKey::from_bytes(&crypto::random()));
        let Out::Msg(reject) = p.hello(&hub, false).await else { panic!("expected reject") };
        assert_eq!(reject["code"], "unauthorized");
        assert_eq!(closed(&p.next().await), 4001);
    }

    #[tokio::test]
    async fn pairing_then_normal_connection() {
        let hub = temp_hub();
        let key = paired_phone(&hub).await;
        let d = hub.store.device(&crypto::b64(key.verifying_key().as_bytes())).unwrap();
        assert_eq!((d.source, d.name.as_str()), (DeviceSource::Local, "Kevin's iPhone"));
        assert!(!hub.pairing.locked().open(), "the code is used up");

        let mut p = Phone::direct(&hub, key);
        assert!(matches!(p.hello(&hub, false).await, Out::Msg(v) if v["t"] == "welcome"));
        let hello = p.call(1, "hello", json!({})).await;
        assert_eq!(hello["ok"]["computerId"], hub.identity.computer_id());
        assert_eq!(hello["ok"]["signKey"], hub.identity.sign_pub_b64());
        assert_eq!(hello["ok"]["minApp"], crate::compat::MIN_APP);
        assert_eq!(hub.connected.locked().get(&p.dk()), Some(&1));
        assert!(hub.store.device(&p.dk()).unwrap().last_seen_at.is_some());

        // Loopback-only methods are refused over the channel.
        for m in [
            "setScreenEnabled",
            "setAnalytics",
            "track",
            "reportError",
            "pairing",
            "devices",
            "revokeDevice",
            "claimSign",
            "computerCall",
            "computerTools",
        ] {
            assert_eq!(p.call(2, m, json!({})).await["err"]["status"], 403, "{m}");
        }
        assert_eq!(p.call(3, "pair", json!({})).await["err"]["status"], 403);
    }

    #[tokio::test]
    async fn paired_device_thread_writes_require_the_expected_target() {
        use crate::chat::calls::context::tests::bot;

        let hub = temp_hub();
        let key = paired_phone(&hub).await;
        let mut phone = Phone::direct(&hub, key);
        assert!(matches!(phone.hello(&hub, false).await, Out::Msg(v) if v["t"] == "welcome"));
        let owner = bot("guarded-owner", "Mika", "/tmp");
        let thread =
            crate::store::BotConfig { thread_of: Some(owner.id.clone()), ..bot("guarded-thread", "Mika", "/tmp") };
        hub.store.save_bot(&owner).unwrap();
        hub.store.save_bot(&thread).unwrap();
        crate::chat::work::put_working_for_test(&hub.store, &owner.id, &thread.id);
        let mut actor = hub.attach_bot_for_test(&thread.id);
        let rev = hub.store.current_rev();
        let upload_id = uuid::Uuid::new_v4().to_string();
        let mut upload = json!({"botId": owner.id, "taskId": "i1", "uploadId": upload_id, "name": "test.txt",
                                "data": "YQ==", "offset": 0, "done": true});
        let mut send = json!({"botId": owner.id, "taskId": "i1", "text": "Hello", "clientNonce": "test"});
        for (method, body) in [(api::SEND_TO_EXPECTED_THREAD, &mut send), (api::UPLOAD_TO_EXPECTED_THREAD, &mut upload)]
        {
            let missing = phone.call(1, method, body.clone()).await;
            assert_eq!(missing["err"]["status"], 400, "{method}: {missing}");
            assert_eq!(missing["err"]["message"], "`expectedThreadId` is required");
            body["expectedThreadId"] = "unknown".into();
            let unknown = phone.call(2, method, body.clone()).await;
            assert_eq!(unknown["err"]["status"], 400, "{method}: {unknown}");
            assert!(unknown["err"]["message"].as_str().unwrap().contains("changed threads"));
            body["expectedThreadId"] = json!(thread.id);
        }
        assert_eq!(hub.store.current_rev(), rev);
        assert!(actor.try_recv().is_err());
        assert!(crate::chat::uploads::resolve(&crate::chat::uploads::root(&thread), &upload_id).is_err());

        let uploaded = phone.call(3, api::UPLOAD_TO_EXPECTED_THREAD, upload).await;
        assert_eq!(uploaded["ok"]["attachment"]["id"], upload_id, "{uploaded}");
        send["attachments"] = json!([upload_id]);
        let sent = phone.call(4, api::SEND_TO_EXPECTED_THREAD, send.clone()).await;
        assert_eq!(sent["ok"]["entry"]["botId"], thread.id, "{sent}");
        assert_eq!(sent["ok"]["entry"]["data"]["attachments"][0]["name"], "test.txt");
        assert!(actor.try_recv().is_ok());
        let repeat = phone.call(5, api::SEND_TO_EXPECTED_THREAD, send).await;
        assert_eq!(repeat["ok"]["entry"]["id"], sent["ok"]["entry"]["id"]);
        assert!(actor.try_recv().is_err());
    }

    #[tokio::test]
    async fn paired_device_recall_for_edit_checks_the_thread_before_mailbox_acceptance() {
        use crate::agent::bot::{Cmd, RecallRefused, RecallVia};
        use crate::chat::calls::context::tests::bot;

        let hub = temp_hub();
        let key = paired_phone(&hub).await;
        let mut phone = Phone::direct(&hub, key);
        assert!(matches!(phone.hello(&hub, false).await, Out::Msg(v) if v["t"] == "welcome"));
        let owner = bot("recall-owner", "Mika", "/tmp");
        let thread =
            crate::store::BotConfig { thread_of: Some(owner.id.clone()), ..bot("replacement", "Mika", "/tmp") };
        hub.store.save_bot(&owner).unwrap();
        hub.store.save_bot(&thread).unwrap();
        crate::chat::work::put_working_for_test(&hub.store, &owner.id, &thread.id);
        let (observed, mut commands) = tokio::sync::mpsc::unbounded_channel();
        hub.observe_send_for_test(move |_, bot, cmd| {
            if matches!(cmd, Cmd::Recall { .. }) {
                let _ = observed.send(bot.to_owned());
            }
        });
        let body = json!({"botId": owner.id, "taskId": "i1", "entryId": "queued", "via": "key", "draftMerged": true});
        let method = api::RECALL_QUEUED_FOR_EDIT;
        let missing = phone.call(1, method, body.clone()).await;
        assert_eq!(missing["err"]["status"], 400);
        assert_eq!(missing["err"]["message"], "`expectedThreadId` is required");
        let mut invalid = body.clone();
        invalid["expectedThreadId"] = json!(" ");
        let invalid = phone.call(2, method, invalid).await;
        assert_eq!(invalid["err"]["status"], 400);
        assert!(invalid["err"]["message"].as_str().unwrap().contains("non-empty"));
        let mut moved = body.clone();
        moved["expectedThreadId"] = json!("original");
        let moved = phone.call(3, method, moved).await;
        assert_eq!(moved["err"]["status"], 400);
        assert!(moved["err"]["message"].as_str().unwrap().contains("changed threads"));

        let mut checked = body.clone();
        checked["expectedThreadId"] = json!(thread.id);
        let mut missing_task = checked.clone();
        missing_task.as_object_mut().unwrap().remove("taskId");
        let missing_task = phone.call(4, method, missing_task).await;
        assert_eq!(missing_task["err"]["status"], 400);
        assert!(missing_task["err"]["message"].as_str().unwrap().contains("requires"));
        let denied = Caller::Device { key: phone.dk(), scopes: vec![Scope::Screen] };
        let denied = api::dispatch(&hub, &denied, method, checked.clone()).await.unwrap_err();
        assert_eq!(api::error_status(&denied).0.as_u16(), 403);
        assert!(commands.try_recv().is_err(), "no refused request may reach the mailbox");

        let mut actor = hub.attach_bot_for_test(&thread.id);
        for (method, body) in [(method, checked), ("recallQueued", body)] {
            let respond = async {
                let Some(Cmd::Recall { entry_id, ask, reply }) = actor.recv().await else { panic!("expected Recall") };
                assert_eq!(entry_id, "queued");
                assert_eq!(ask.via, RecallVia::Key);
                assert!(ask.draft_merged);
                reply.send(Err(RecallRefused::Sending)).unwrap();
            };
            let (result, ()) = tokio::time::timeout(std::time::Duration::from_secs(5), async {
                tokio::join!(phone.call(5, method, body), respond)
            })
            .await
            .expect("the actor answers the recall");
            assert_eq!(result["ok"], json!({"refused": "sending"}));
            assert_eq!(commands.try_recv().unwrap(), thread.id);
        }
    }

    #[tokio::test]
    async fn pair_hello_without_a_code_is_refused_before_any_crypto() {
        let hub = temp_hub();
        let (tx, incoming) = mpsc::channel(4);
        let (outgoing, mut rx) = mpsc::channel(4);
        tokio::spawn(run(
            hub.clone(),
            Transport { incoming, outgoing },
            ChannelKind::Direct { peer: [10, 0, 0, 2].into() },
        ));
        let dk = crypto::b64(SigningKey::from_bytes(&[1; 32]).verifying_key().as_bytes());
        // A garbage key and signature: only a pre-crypto check can answer pairingClosed.
        tx.send(json!({"t": "hello", "v": 2, "dk": dk, "ek": "x", "n": "x", "sig": "x", "pair": true})).await.unwrap();
        let Some(Out::Msg(reject)) = rx.recv().await else { panic!("expected reject") };
        assert_eq!(reject["code"], "pairingClosed");
        assert_eq!(closed(&rx.recv().await.unwrap()), 4410);
    }

    #[tokio::test]
    async fn a_classical_hello_is_refused_with_the_version_it_needs() {
        let hub = temp_hub();
        let key = SigningKey::from_bytes(&[1; 32]);
        let dk = crypto::b64(key.verifying_key().as_bytes());
        let (tx, incoming) = mpsc::channel(4);
        let (outgoing, mut rx) = mpsc::channel(4);
        tokio::spawn(run(
            hub.clone(),
            Transport { incoming, outgoing },
            ChannelKind::Direct { peer: [10, 0, 0, 2].into() },
        ));
        // A paired app from before X-Wing: version 1 and a 32-byte X25519 `ek`.
        let (ek, n) = (crypto::random::<32>(), crypto::random::<32>());
        let sig = crypto::sign(
            &key,
            &[b"codync/hs1/v1".as_slice(), &hub.identity.cid_raw(), &key.verifying_key().to_bytes(), &ek, &n].concat(),
        );
        tx.send(json!({"t": "hello", "v": 1, "dk": dk, "ek": crypto::b64(&ek), "n": crypto::b64(&n), "sig": crypto::b64(&sig)}))
            .await
            .unwrap();
        let Some(Out::Msg(reject)) = rx.recv().await else { panic!("expected reject") };
        assert_eq!(reject["code"], "unsupportedVersion");
        assert_eq!(reject["version"], env!("CARGO_PKG_VERSION"));
        assert_eq!(reject["minApp"], crate::compat::MIN_APP);
        assert_eq!(closed(&rx.recv().await.unwrap()), 4400);
    }

    #[tokio::test]
    async fn pairing_channel_only_takes_pair_and_codes_are_single_use() {
        let hub = temp_hub();
        let code = hub.pairing.locked().issue().code;
        hub.pairing.locked().issue();
        let mut p = Phone::direct(&hub, SigningKey::from_bytes(&crypto::random()));
        p.hello(&hub, true).await;
        p.send(json!({"id": 1, "m": "hello", "b": {}})).await;
        assert_eq!(p.recv().await.unwrap_err().0, close::PROTOCOL);

        let mut p = Phone::direct(&hub, SigningKey::from_bytes(&crypto::random()));
        p.hello(&hub, true).await;
        p.send(json!({"id": 1, "m": "pair", "b": pair_body(&p, &code, "A", "ios", "user_1")})).await;
        assert!(p.recv().await.unwrap()["ok"].is_object());

        let mut p = Phone::direct(&hub, SigningKey::from_bytes(&crypto::random()));
        p.hello(&hub, true).await;
        p.send(json!({"id": 1, "m": "pair", "b": pair_body(&p, &code, "B", "ios", "user_1")})).await;
        assert_eq!(p.recv().await.unwrap()["err"]["status"], 403, "a used code doesn't work twice");
        assert_eq!(p.recv().await.unwrap_err().0, close::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn revoking_closes_the_channel_and_its_subscription() {
        let hub = temp_hub();
        let bot = serde_json::from_value(json!({"id": "b1", "name": "Test", "createdAt": 0})).unwrap();
        hub.store.save_bot(&bot).unwrap();
        hub.set_runtime("b1", |runtime| runtime.status = crate::hub::BotStatus::Working);
        let key = paired_phone(&hub).await;
        let dk = crypto::b64(key.verifying_key().as_bytes());
        let mut p = Phone::direct(&hub, key);
        p.hello(&hub, false).await;
        assert!(p.call(1, "registerDevice", json!({"ticket": "t1", "name": "iPhone"})).await["ok"].is_object());
        assert!(p.call(2, "registerActivity", json!({"ticket": "a1", "botId": "b1"})).await["ok"].is_object());
        p.send(json!({"id": 3, "sub": "events", "b": {"since": hub.store.current_rev(), "client": "ios"}})).await;
        let hello = p.recv().await.unwrap();
        assert_eq!((hello["id"].as_u64(), hello["ev"]["type"].as_str()), (Some(3), Some("hello")));
        assert_eq!(p.recv().await.unwrap()["ev"]["type"], "icons");
        assert!(hub.phone_connected());

        assert!(hub.revoke_device(&dk).unwrap());
        let (code, reject) = p.recv().await.unwrap_err();
        assert_eq!(code, 4003);
        assert_eq!(reject["code"], "revoked");
        assert!(hub.store.push_tickets().is_empty());
        assert_eq!(hub.store.activity_tickets("b1").len(), 0);
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(!hub.phone_connected(), "the events subscription ended with the channel");
        assert!(hub.connected.locked().is_empty());
    }

    #[tokio::test]
    async fn a_new_relay_address_makes_phones_reconnect_and_read_it() {
        let hub = temp_hub();
        let key = paired_phone(&hub).await;
        let mut p = Phone::direct(&hub, key);
        p.hello(&hub, false).await;
        assert!(p.call(1, "hello", json!({})).await["ok"].is_object());
        hub.store.kv_set("test_cloud_url", "https://relay.example.com").unwrap();
        hub.cloud.config.send_modify(|g| *g += 1);
        let (code, _) = p.recv().await.unwrap_err();
        assert_eq!(code, close::REKEY, "a rekey close reconnects at once on every client");
        let key = paired_phone(&hub).await;
        let mut again = Phone::direct(&hub, key);
        again.hello(&hub, false).await;
        assert_eq!(again.call(1, "hello", json!({})).await["ok"]["cloud"], "https://relay.example.com");
    }

    #[tokio::test]
    async fn account_devices_need_a_synced_live_lease() {
        let hub = temp_hub();
        let key = SigningKey::from_bytes(&crypto::random());
        let dk = crypto::b64(key.verifying_key().as_bytes());
        let device = Device {
            key: dk.clone(),
            name: "Phone".into(),
            platform: "ios".into(),
            source: DeviceSource::Account,
            grant_id: Some("grt_x".into()),
            scopes: vec![Scope::Control],
            lease_until: Some(now_ms() + 300),
            created_at: now_ms(),
            last_seen_at: None,
            account: DeviceAccount::Unrecorded,
        };
        hub.store.put_device(&device).unwrap();
        let mut p = Phone::direct(&hub, key.clone());
        let Out::Msg(reject) = p.hello(&hub, false).await else { panic!("expected reject") };
        assert_eq!(reject["code"], "leaseExpired", "refused until the cloud state was applied");

        hub.cloud_synced.store(true, std::sync::atomic::Ordering::Release);
        let mut p = Phone::direct(&hub, key.clone());
        assert!(matches!(p.hello(&hub, false).await, Out::Msg(v) if v["t"] == "welcome"));
        assert_eq!(p.call(1, "screenOffer", json!({})).await["err"]["status"], 403, "no screen scope");
        let (code, reject) = p.recv().await.unwrap_err();
        assert_eq!((code, reject["code"].as_str()), (4001, Some("leaseExpired")), "closed when the lease ran out");
    }

    #[tokio::test]
    async fn relay_link_hello_must_match_open() {
        let hub = temp_hub();
        let key = paired_phone(&hub).await;
        let other = crypto::b64(SigningKey::from_bytes(&crypto::random()).verifying_key().as_bytes());
        let kind = ChannelKind::Relay { link: "l1".into(), dk: other, pair: false };
        let mut p = Phone::connect(&hub, key.clone(), kind);
        assert_eq!(closed(&p.hello(&hub, false).await), close::PROTOCOL);

        let dk = crypto::b64(key.verifying_key().as_bytes());
        let mut p = Phone::connect(&hub, key, ChannelKind::Relay { link: "l2".into(), dk, pair: false });
        assert!(matches!(p.hello(&hub, false).await, Out::Msg(v) if v["t"] == "welcome"));
    }

    #[tokio::test]
    async fn replayed_or_bad_frames_close_the_channel() {
        let hub = temp_hub();
        let key = paired_phone(&hub).await;
        let mut p = Phone::direct(&hub, key);
        p.hello(&hub, false).await;
        let frames = p.sealer.as_mut().unwrap().seal(br#"{"id":1,"m":"hello","b":{}}"#).unwrap();
        p.tx.send(frames[0].clone()).await.unwrap();
        assert!(p.recv().await.unwrap()["ok"].is_object());
        p.tx.send(frames[0].clone()).await.unwrap();
        assert_eq!(p.recv().await.unwrap_err().0, close::PROTOCOL, "replay");
    }

    #[tokio::test]
    async fn cancelled_subscription_ends() {
        let hub = temp_hub();
        let key = paired_phone(&hub).await;
        let mut p = Phone::direct(&hub, key);
        p.hello(&hub, false).await;
        p.send(json!({"id": 7, "sub": "events", "b": {"since": 0}})).await;
        assert_eq!(p.recv().await.unwrap()["ev"]["type"], "hello");
        assert_eq!(p.recv().await.unwrap()["ev"]["type"], "icons");
        p.send(json!({"id": 7, "cancel": true})).await;
        assert_eq!(p.recv().await.unwrap(), json!({"id": 7, "end": true}));
        assert_eq!(p.call(8, "hello", json!({})).await["id"], 8, "the channel goes on");
        p.send(json!({"id": 9, "sub": "term", "b": {"term": "nope"}})).await;
        assert_eq!(p.recv().await.unwrap()["err"]["status"], 404);
    }

    #[tokio::test]
    async fn device_table_changes_only_after_the_pairing_close_is_queued() {
        let hub = temp_hub();
        let code = hub.pairing.locked().issue().code;
        let key = SigningKey::from_bytes(&crypto::random());
        let dk = crypto::b64(key.verifying_key().as_bytes());
        let mut auth = hub.auth.subscribe();
        auth.mark_unchanged();
        let mut p = Phone::connect(&hub, key, ChannelKind::Relay { link: "p".into(), dk, pair: true });
        p.hello(&hub, true).await;
        p.send(json!({"id": 1, "m": "pair", "b": pair_body(&p, &code, "A", "ios", "user_1")})).await;
        auth.changed().await.unwrap();
        // The relay republishes the ACL on this change: the answer and 4100 must already be queued.
        let mut last = None;
        while let Ok(out) = p.rx.try_recv() {
            last = Some(out);
        }
        assert!(matches!(last, Some(Out::Close(close::PAIRED, _))), "got {last:?}");
    }

    #[tokio::test]
    async fn a_device_that_stops_reading_ends_the_channel_cleanly() {
        let hub = temp_hub();
        let key = paired_phone(&hub).await;
        let mut p = Phone::direct(&hub, key);
        p.hello(&hub, false).await;
        assert_eq!(p.call(1, "hello", json!({})).await["id"], 1);
        // The transport is gone: the next answer can't be written, so the writer ends first.
        p.rx.close();
        p.send(json!({"id": 2, "m": "hello", "b": {}})).await;
        timeout(Duration::from_secs(5), p.run).await.expect("the channel ends").expect("without a panic");
    }
}
