//! Wire cryptography of the phone ↔ host protocol (docs/reference/remote-relay.md §5, §6):
//! the signed X-Wing handshake, frame sealing and chunking, mailbox opening,
//! push sealing, SAS, pairing offer ids and the canonical strings that get signed.
//!
//! Every key agreement is X-Wing (ML-KEM-768 + X25519, draft-connolly-cfrg-xwing-kem),
//! post-quantum with no classical-only path; signatures stay Ed25519.
//!
//! Pure functions over bytes, no host state: `tests/e2e.rs` includes this file
//! as its device-side implementation, so it must only use external crates.
//! Every construction is checked against `docs/reference/fixtures/remote-relay-vectors.json`.

use anyhow::{Result, anyhow, bail, ensure};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{ChaCha20Poly1305, Nonce};
use ed25519_dalek::{Signature, SigningKey, VerifyingKey};
use hkdf::Hkdf;
use sha2::{Digest, Sha256};
use x_wing::{Decapsulate as _, KeyExport as _};

/// Largest plaintext chunk in one frame (§6.3).
pub const CHUNK: usize = 256 * 1024;
/// A channel is rekeyed (closed with `4011`) before either counter reaches this (§3.5).
pub const REKEY_AT: u64 = 1 << 32;

const FLAG_FINAL: u8 = 0x00;
const FLAG_MORE: u8 = 0x01;

pub fn b64(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

pub fn unb64(s: &str) -> Result<Vec<u8>> {
    URL_SAFE_NO_PAD.decode(s).map_err(|_| anyhow!("not base64url"))
}

/// Decodes base64url of exactly `N` bytes.
pub fn unb64_n<const N: usize>(s: &str) -> Result<[u8; N]> {
    unb64(s)?.try_into().map_err(|_| anyhow!("expected {N} bytes"))
}

pub fn random<const N: usize>() -> [u8; N] {
    let mut out = [0u8; N];
    getrandom::fill(&mut out).expect("the OS random source is always available on macOS and Linux");
    out
}

pub fn sha256(parts: &[&[u8]]) -> [u8; 32] {
    let mut h = Sha256::new();
    for p in parts {
        h.update(p);
    }
    h.finalize().into()
}

/// Constant-time equality for secrets (pairing codes, tokens).
pub fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// `SHA-256(hostSignPub)[0..16]`: the raw computer id.
pub fn computer_id_raw(sign_pub: &[u8; 32]) -> [u8; 16] {
    let mut out = [0u8; 16];
    out.copy_from_slice(&sha256(&[sign_pub])[..16]);
    out
}

pub fn computer_id(sign_pub: &[u8; 32]) -> String {
    b64(&computer_id_raw(sign_pub))
}

pub fn verify(key: &[u8; 32], msg: &[u8], sig: &[u8; 64]) -> Result<()> {
    let key = VerifyingKey::from_bytes(key).map_err(|_| anyhow!("bad public key"))?;
    key.verify_strict(msg, &Signature::from_bytes(sig)).map_err(|_| anyhow!("bad signature"))
}

pub fn sign(key: &SigningKey, msg: &[u8]) -> [u8; 64] {
    use ed25519_dalek::Signer as _;
    key.sign(msg).to_bytes()
}

// MARK: X-Wing (ML-KEM-768 + X25519)

/// An X-Wing public (encapsulation) key.
pub const KEM_PUB: usize = x_wing::ENCAPSULATION_KEY_SIZE;
/// An X-Wing ciphertext.
pub const KEM_CT: usize = x_wing::CIPHERTEXT_SIZE;

/// An X-Wing private key, kept as its 32-byte seed.
pub struct KemSecret(x_wing::DecapsulationKey);

impl KemSecret {
    pub fn from_seed(seed: [u8; 32]) -> Self {
        Self(x_wing::DecapsulationKey::from(seed))
    }

    pub fn generate() -> Self {
        Self::from_seed(random())
    }

    pub fn seed(&self) -> &[u8; 32] {
        self.0.as_bytes()
    }

    pub fn public(&self) -> Vec<u8> {
        x_wing::Decapsulator::encapsulation_key(&self.0).to_bytes().to_vec()
    }

    /// The shared secret of a ciphertext sealed to this key.
    pub fn decapsulate(&self, ct: &[u8]) -> Result<[u8; 32]> {
        let ct = x_wing::Ciphertext::try_from(ct).map_err(|_| anyhow!("expected a {KEM_CT}-byte X-Wing ciphertext"))?;
        Ok(self.0.decapsulate(&ct).into())
    }
}

/// Encapsulates to an X-Wing public key with fresh randomness: `(ciphertext, shared secret)`.
pub fn kem_encapsulate(public: &[u8]) -> Result<(Vec<u8>, [u8; 32])> {
    kem_encapsulate_with(public, &random())
}

fn kem_public(key: &[u8]) -> Result<x_wing::EncapsulationKey> {
    x_wing::EncapsulationKey::try_from(key).map_err(|_| anyhow!("expected a {KEM_PUB}-byte X-Wing key"))
}

/// [`kem_encapsulate`] with given randomness (32 bytes for ML-KEM, then 32 for X25519): only for
/// fixed test vectors and for the live path's OS randomness.
pub fn kem_encapsulate_with(public: &[u8], randomness: &[u8; 64]) -> Result<(Vec<u8>, [u8; 32])> {
    let key = kem_public(public)?;
    let (ct, ss) = key.encapsulate_deterministic(&(*randomness).into());
    Ok((ct.to_vec(), ss.into()))
}

/// Checks that `key` is a well-formed X-Wing public key.
pub fn check_kem_public(key: &[u8]) -> Result<()> {
    kem_public(key).map(drop)
}

fn hkdf_key(salt: &[u8], ikm: &[u8], info: &[u8]) -> [u8; 32] {
    let hk = Hkdf::<Sha256>::new(Some(salt), ikm);
    let mut out = [0u8; 32];
    hk.expand(info, &mut out).expect("32 bytes is a valid HKDF-SHA256 output length");
    out
}

fn aead(key: &[u8; 32]) -> ChaCha20Poly1305 {
    ChaCha20Poly1305::new(key.into())
}

// MARK: handshake (§6.2)

/// The handshake version in `hello` and `welcome`: 2 is X-Wing. Any other is rejected with
/// `unsupportedVersion`.
pub const HANDSHAKE_VERSION: u64 = 2;

/// What the device signs in `hello`; `ek_d` is its ephemeral X-Wing public key.
pub fn hs1_input(cid_raw: &[u8; 16], dk: &[u8; 32], ek_d: &[u8], n: &[u8; 32]) -> Vec<u8> {
    [b"codync/hs1/v2".as_slice(), cid_raw, dk, ek_d, n].concat()
}

/// `TH`: what the host signs in `welcome`, and the HKDF salt. `ct` is the host's X-Wing
/// ciphertext to `ek_d`.
pub fn transcript_hash(cid_raw: &[u8; 16], dk: &[u8; 32], ek_d: &[u8], n: &[u8; 32], ct: &[u8]) -> [u8; 32] {
    sha256(&[b"codync/hs2/v2", cid_raw, dk, ek_d, n, ct])
}

/// Per-direction channel keys.
pub struct Keys {
    pub d2h: [u8; 32],
    pub h2d: [u8; 32],
}

pub fn channel_keys(shared: &[u8; 32], th: &[u8; 32]) -> Keys {
    let hk = Hkdf::<Sha256>::new(Some(th), shared);
    let mut keys = Keys { d2h: [0; 32], h2d: [0; 32] };
    hk.expand(b"codync/d2h/v2", &mut keys.d2h).expect("32 bytes is a valid HKDF-SHA256 output length");
    hk.expand(b"codync/h2d/v2", &mut keys.h2d).expect("32 bytes is a valid HKDF-SHA256 output length");
    keys
}

// MARK: frames (§6.3)

fn frame_nonce(c: u64) -> Nonce {
    let mut n = [0u8; 12];
    n[4..].copy_from_slice(&c.to_be_bytes());
    n.into()
}

fn frame_aad(c: u64) -> Vec<u8> {
    [b"codync/frame/v1".as_slice(), &c.to_be_bytes()].concat()
}

pub fn seal_frame(key: &[u8; 32], c: u64, last: bool, chunk: &[u8]) -> Vec<u8> {
    let plaintext = [&[if last { FLAG_FINAL } else { FLAG_MORE }], chunk].concat();
    aead(key)
        .encrypt(&frame_nonce(c), Payload { msg: &plaintext, aad: &frame_aad(c) })
        .expect("ChaCha20-Poly1305 accepts any chunk up to 256 KiB")
}

/// Returns `(last, chunk)`.
pub fn open_frame(key: &[u8; 32], c: u64, d: &[u8]) -> Result<(bool, Vec<u8>)> {
    let mut plain = aead(key)
        .decrypt(&frame_nonce(c), Payload { msg: d, aad: &frame_aad(c) })
        .map_err(|_| anyhow!("frame doesn't decrypt"))?;
    ensure!(!plain.is_empty(), "empty frame");
    let flag = plain.remove(0);
    match flag {
        FLAG_FINAL => Ok((true, plain)),
        FLAG_MORE => Ok((false, plain)),
        _ => bail!("bad frame flag"),
    }
}

/// The sending half of a channel direction: counts frames from 0.
pub struct Sealer {
    key: [u8; 32],
    next: u64,
}

impl Sealer {
    pub fn new(key: [u8; 32]) -> Self {
        Self { key, next: 0 }
    }

    /// One inner message as `f` frames (`{"t":"f","c","d"}`), or `None` once the counter must rekey.
    pub fn seal(&mut self, message: &[u8]) -> Option<Vec<serde_json::Value>> {
        let chunks: Vec<&[u8]> = if message.is_empty() { vec![&[]] } else { message.chunks(CHUNK).collect() };
        if self.next + chunks.len() as u64 > REKEY_AT {
            return None;
        }
        let total = chunks.len();
        Some(
            chunks
                .into_iter()
                .enumerate()
                .map(|(i, chunk)| {
                    let c = self.next;
                    self.next += 1;
                    serde_json::json!({"t": "f", "c": c, "d": b64(&seal_frame(&self.key, c, i + 1 == total, chunk))})
                })
                .collect(),
        )
    }
}

/// Why a received frame ends the channel.
#[derive(Debug, PartialEq, Eq)]
pub enum FrameError {
    /// Wrong counter, bad tag, malformed frame: close `4002`.
    Protocol,
    /// The reassembled message is over the limit: close `4013`.
    TooLarge,
    /// The counter reached 2^32: close `4011`.
    Rekey,
}

/// The receiving half: requires consecutive counters and reassembles chunks.
pub struct Opener {
    key: [u8; 32],
    next: u64,
    buf: Vec<u8>,
    limit: usize,
}

impl Opener {
    pub fn new(key: [u8; 32], limit: usize) -> Self {
        Self { key, next: 0, buf: vec![], limit }
    }

    /// Feeds one `f` frame; returns a whole inner message once its last chunk arrived.
    pub fn open(&mut self, frame: &serde_json::Value) -> Result<Option<Vec<u8>>, FrameError> {
        if self.next >= REKEY_AT {
            return Err(FrameError::Rekey);
        }
        let c = frame["c"].as_u64().ok_or(FrameError::Protocol)?;
        if frame["t"] != "f" || c != self.next {
            return Err(FrameError::Protocol);
        }
        let d = frame["d"].as_str().and_then(|d| unb64(d).ok()).ok_or(FrameError::Protocol)?;
        let (last, chunk) = open_frame(&self.key, c, &d).map_err(|_| FrameError::Protocol)?;
        self.next += 1;
        if self.buf.len() + chunk.len() > self.limit {
            return Err(FrameError::TooLarge);
        }
        self.buf.extend_from_slice(&chunk);
        Ok(last.then(|| std::mem::take(&mut self.buf)))
    }
}

// MARK: mailbox (§6.4)

/// Verifies and decrypts a mailbox blob (`kemCt ‖ sig ‖ ct`) sent by `dk`; returns the inner JSON bytes.
pub fn open_mailbox(
    box_key: &KemSecret,
    cid_raw: &[u8; 16],
    dk: &[u8; 32],
    client_nonce: &str,
    blob: &[u8],
) -> Result<Vec<u8>> {
    ensure!(blob.len() > KEM_CT + 64 + 16, "mailbox blob too short");
    let (kem_ct, rest) = blob.split_at(KEM_CT);
    let (sig, ct) = rest.split_at(64);
    let sig: [u8; 64] = sig.try_into()?;
    verify(dk, &[b"codync/mbox/v2".as_slice(), cid_raw, kem_ct, ct].concat(), &sig)?;
    let key = mailbox_key(&box_key.decapsulate(kem_ct)?, cid_raw, dk, &box_key.public(), kem_ct);
    aead(&key)
        .decrypt(&[0u8; 12].into(), Payload { msg: ct, aad: &[dk.as_slice(), client_nonce.as_bytes()].concat() })
        .map_err(|_| anyhow!("mailbox blob doesn't decrypt"))
}

fn mailbox_key(shared: &[u8; 32], cid_raw: &[u8; 16], dk: &[u8; 32], box_pub: &[u8], kem_ct: &[u8]) -> [u8; 32] {
    let salt = sha256(&[b"codync/mbox/v2", cid_raw, dk, box_pub, kem_ct]);
    hkdf_key(&salt, shared, b"codync/mbox-key/v2")
}

// MARK: push (§6.7)

/// How many bytes sealing adds to a push plaintext: the X-Wing ciphertext and the AEAD tag.
pub const PUSH_OVERHEAD: usize = KEM_CT + 16;

/// Seals a notification's `{"title","body"}` JSON to a device's X-Wing push key. `randomness`
/// is the encapsulation's (fresh for every notification; tests pass a fixed one). Returns `sealed`.
pub fn seal_push(cid_raw: &[u8; 16], push_key: &[u8], plaintext: &[u8], randomness: &[u8; 64]) -> Result<String> {
    seal_to(PUSH_LABELS, cid_raw, push_key, plaintext, randomness)
}

const PUSH_LABELS: (&[u8], &[u8]) = (b"codync/push/v2", b"codync/push-key/v2");

/// X-Wing to `public` with `randomness`, then AEAD under the key `labels` (salt, key) derive for `cid_raw` (zero
/// nonce: each key seals once; `cid_raw` as AAD). Returns `kemCt ‖ ct`, base64url.
fn seal_to(
    labels: (&[u8], &[u8]),
    cid_raw: &[u8; 16],
    public: &[u8],
    plaintext: &[u8],
    randomness: &[u8; 64],
) -> Result<String> {
    let (kem_ct, shared) = kem_encapsulate_with(public, randomness)?;
    let key = sealed_key(labels, &shared, cid_raw, public, &kem_ct);
    let ct = aead(&key)
        .encrypt(&[0u8; 12].into(), Payload { msg: plaintext, aad: cid_raw })
        .map_err(|_| anyhow!("too large to seal"))?;
    Ok(b64(&[kem_ct.as_slice(), &ct].concat()))
}

fn sealed_key(
    (salt_label, key_label): (&[u8], &[u8]),
    shared: &[u8; 32],
    cid_raw: &[u8; 16],
    public: &[u8],
    kem_ct: &[u8],
) -> [u8; 32] {
    hkdf_key(&sha256(&[salt_label, cid_raw, public, kem_ct]), shared, key_label)
}

// MARK: network invites

/// Seals a codync-network invite to the box key of the computer `cid_raw` (a cloud computer the user adds to a
/// network): the cloud carries it and can't read it. Returns `kemCt ‖ ct`, base64url.
pub fn seal_invite(cid_raw: &[u8; 16], box_pub: &[u8], plaintext: &[u8]) -> Result<String> {
    seal_to(INVITE_LABELS, cid_raw, box_pub, plaintext, &random())
}

const INVITE_LABELS: (&[u8], &[u8]) = (b"codync/invite/v1", b"codync/invite-key/v1");

/// Opens what [`seal_invite`] sealed to this computer.
pub fn open_invite(box_key: &KemSecret, cid_raw: &[u8; 16], sealed: &str) -> Result<Vec<u8>> {
    let blob = unb64(sealed)?;
    ensure!(blob.len() > KEM_CT + 16, "sealed invite too short");
    let (kem_ct, ct) = blob.split_at(KEM_CT);
    let key = sealed_key(INVITE_LABELS, &box_key.decapsulate(kem_ct)?, cid_raw, &box_key.public(), kem_ct);
    aead(&key)
        .decrypt(&[0u8; 12].into(), Payload { msg: ct, aad: cid_raw })
        .map_err(|_| anyhow!("sealed invite doesn't open"))
}

// MARK: SAS, offers, canonical strings (§4, §5)

pub fn sas_commit(dk: &[u8; 32], device_nonce: &[u8; 32]) -> [u8; 32] {
    sha256(&[b"codync/sascommit/v1", dk, device_nonce])
}

/// The 6-digit code both screens show.
pub fn sas_code(host_sign_pub: &[u8; 32], dk: &[u8; 32], device_nonce: &[u8; 32], host_nonce: &[u8; 32]) -> String {
    six_digits(&sha256(&[b"codync/sas/v2", host_sign_pub, dk, device_nonce, host_nonce]))
}

/// The code a pairing phone and a computer in no account both show while the computer asks: a phone that
/// isn't the one in the user's hand shows another code.
pub fn pair_check_code(dk: &[u8; 32], host_sign_pub: &[u8; 32]) -> String {
    six_digits(&sha256(&[b"codync/pair-check/v1", dk, host_sign_pub]))
}

fn six_digits(h: &[u8; 32]) -> String {
    format!("{:06}", u32::from_be_bytes([h[0], h[1], h[2], h[3]]) % 1_000_000)
}

/// The ACL `offers[].id` (and relay `pair=`) for a pairing code.
pub fn offer_id(code: &[u8; 16]) -> String {
    b64(&sha256(&[b"codync/offer/v1", code])[..16])
}

/// What the host signs to join an account (`claimSign`).
pub fn claim_input(claim_id: &str, nonce: &str, user_id: &str, computer_id: &str, box_key: &str) -> String {
    format!("codync/claim/v1\n{claim_id}\n{nonce}\n{user_id}\n{computer_id}\n{box_key}")
}

/// The `Codync-Sig` signing input.
pub fn request_sig_input(method: &str, authority: &str, path_query: &str, ts: i64, nonce: &str, body: &[u8]) -> String {
    format!(
        "codync-sig-v1\n{}\n{}\n{path_query}\n{ts}\n{nonce}\n{}",
        method.to_ascii_uppercase(),
        authority.to_ascii_lowercase(),
        b64(&sha256(&[body]))
    )
}

/// The `Codync-Sig` header value.
pub fn request_sig_header(key: &SigningKey, ts: i64, nonce: &str, input: &str) -> String {
    let kid = b64(key.verifying_key().as_bytes());
    let sig = b64(&sign(key, input.as_bytes()));
    format!("v=1,kid={kid},ts={ts},nonce={nonce},sig={sig}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn vectors() -> Value {
        serde_json::from_str(include_str!("../../../docs/reference/fixtures/remote-relay-vectors.json")).unwrap()
    }

    fn b(v: &Value) -> Vec<u8> {
        unb64(v.as_str().unwrap()).unwrap()
    }

    fn b32(v: &Value) -> [u8; 32] {
        unb64_n(v.as_str().unwrap()).unwrap()
    }

    fn b64n<const N: usize>(v: &Value) -> [u8; N] {
        unb64_n(v.as_str().unwrap()).unwrap()
    }

    struct Keys {
        host: SigningKey,
        host_box: KemSecret,
        device: SigningKey,
    }

    fn keys(v: &Value) -> Keys {
        let k = &v["keys"];
        let host = SigningKey::from_bytes(&b32(&k["hostSignSeed"]));
        let host_box = KemSecret::from_seed(b32(&k["hostBoxSeed"]));
        let device = SigningKey::from_bytes(&b32(&k["deviceSignSeed"]));
        assert_eq!(b64(host.verifying_key().as_bytes()), k["hostSignPub"]);
        assert_eq!(b64(&host_box.public()), k["hostBoxPub"]);
        assert_eq!(host_box.public().len(), KEM_PUB);
        assert_eq!(b64(device.verifying_key().as_bytes()), k["deviceSignPub"]);
        assert_eq!(computer_id(host.verifying_key().as_bytes()), k["computerId"]);
        Keys { host, host_box, device }
    }

    #[test]
    fn handshake_vectors() {
        let v = vectors();
        let k = keys(&v);
        let h = &v["handshake"];
        let cid = computer_id_raw(k.host.verifying_key().as_bytes());
        let dk = k.device.verifying_key().to_bytes();
        let dev_eph = KemSecret::from_seed(b32(&h["deviceEphSeed"]));
        let ek_d = dev_eph.public();
        assert_eq!(b64(&ek_d), h["deviceEphPub"]);
        let n = b32(&h["n"]);
        let (ct, ss) = kem_encapsulate_with(&ek_d, &b64n(&h["hostEncapsRandomness"])).unwrap();
        assert_eq!(b64(&ct), h["ct"]);
        assert_eq!(ct.len(), KEM_CT);

        let hs1 = hs1_input(&cid, &dk, &ek_d, &n);
        assert_eq!(b64(&hs1), h["hs1SignInput"]);
        let sig = sign(&k.device, &hs1);
        assert_eq!(b64(&sig), h["hs1Sig"]);
        verify(&dk, &hs1, &sig).unwrap();

        let th = transcript_hash(&cid, &dk, &ek_d, &n, &ct);
        assert_eq!(b64(&th), h["transcriptHash"]);
        assert_eq!(b64(&sign(&k.host, &th)), h["hs2Sig"]);

        assert_eq!(ss, dev_eph.decapsulate(&ct).unwrap());
        assert_eq!(b64(&ss), h["sharedSecret"]);
        let (prk, _) = Hkdf::<Sha256>::extract(Some(&th), &ss);
        assert_eq!(b64(&prk), h["prk"]);
        let keys = channel_keys(&ss, &th);
        assert_eq!(b64(&keys.d2h), h["kD2H"]);
        assert_eq!(b64(&keys.h2d), h["kH2D"]);

        assert!(kem_encapsulate(&ek_d[..32]).is_err(), "a short (classical) key is refused");
        assert!(dev_eph.decapsulate(&ct[..32]).is_err(), "a short ciphertext is refused");
        let fresh = kem_encapsulate(&ek_d).unwrap();
        assert_ne!(fresh.0, ct, "live encapsulation is randomized");
        assert_eq!(dev_eph.decapsulate(&fresh.0).unwrap(), fresh.1);
        let mut tampered = hs1.clone();
        tampered[20] ^= 1;
        assert!(verify(&dk, &tampered, &sig).is_err());
    }

    #[test]
    fn frame_vectors() {
        let v = vectors();
        let h = &v["handshake"];
        let (d2h, h2d) = (b32(&h["kD2H"]), b32(&h["kH2D"]));
        for f in v["frames"].as_array().unwrap() {
            let key = if f["dir"] == "d2h" { &d2h } else { &h2d };
            let c = f["c"].as_u64().unwrap();
            let last = f["final"].as_bool().unwrap();
            let msg = f["message"].as_str().unwrap().as_bytes();
            let plaintext = b(&f["plaintext"]);
            assert_eq!(plaintext[0], u8::from(!last));
            assert_eq!(&plaintext[1..], msg);
            let d = seal_frame(key, c, last, msg);
            assert_eq!(b64(&d), f["d"]);
            assert_eq!(open_frame(key, c, &d).unwrap(), (last, msg.to_vec()));
            assert!(open_frame(key, c + 1, &d).is_err(), "the counter is bound to the frame");
        }
    }

    #[test]
    fn sealer_and_opener_chunk_count_and_limit() {
        let key = [7u8; 32];
        let mut sealer = Sealer::new(key);
        let mut opener = Opener::new(key, 1024 * 1024);
        let big = vec![b'x'; CHUNK * 2 + 5];
        let frames = sealer.seal(&big).unwrap();
        assert_eq!(frames.len(), 3);
        assert_eq!(opener.open(&frames[0]), Ok(None));
        assert_eq!(opener.open(&frames[1]), Ok(None));
        assert_eq!(opener.open(&frames[2]), Ok(Some(big)));

        let empty = sealer.seal(b"").unwrap();
        assert_eq!(opener.open(&empty[0]), Ok(Some(vec![])));

        // Replay and reordering are both a counter mismatch.
        let a = sealer.seal(b"a").unwrap();
        let b = sealer.seal(b"b").unwrap();
        assert_eq!(opener.open(&b[0]), Err(FrameError::Protocol));
        let mut small = Opener::new(key, 4);
        let mut s2 = Sealer::new(key);
        assert_eq!(small.open(&s2.seal(b"12345").unwrap()[0]), Err(FrameError::TooLarge));
        drop(a);

        let mut near_end = Sealer { key, next: REKEY_AT - 1 };
        assert!(near_end.seal(b"x").is_some());
        assert!(near_end.seal(b"x").is_none(), "no frame may use counter 2^32");
    }

    #[test]
    fn mailbox_vector_opens() {
        let v = vectors();
        let k = keys(&v);
        let m = &v["mailbox"];
        let cid = computer_id_raw(k.host.verifying_key().as_bytes());
        let dk = k.device.verifying_key().to_bytes();
        let (kem_ct, ss) = kem_encapsulate_with(&k.host_box.public(), &b64n(&m["encapsRandomness"])).unwrap();
        assert_eq!(b64(&kem_ct), m["kemCt"]);
        assert_eq!(b64(&ss), m["sharedSecret"]);
        assert_eq!(b64(&mailbox_key(&ss, &cid, &dk, &k.host_box.public(), &kem_ct)), m["key"]);
        let blob = b(&m["blob"]);
        assert_eq!(blob, [kem_ct.as_slice(), &b(&m["sig"]), &b(&m["ciphertext"])].concat());

        let nonce = m["clientNonce"].as_str().unwrap();
        let plain = open_mailbox(&k.host_box, &cid, &dk, nonce, &blob).unwrap();
        assert_eq!(plain, m["plaintext"].as_str().unwrap().as_bytes());

        assert!(open_mailbox(&k.host_box, &cid, &dk, "other-nonce", &blob).is_err(), "nonce is authenticated");
        let mut tampered = blob.clone();
        *tampered.last_mut().unwrap() ^= 1;
        assert!(open_mailbox(&k.host_box, &cid, &dk, nonce, &tampered).is_err(), "signature covers ct");
        let other = SigningKey::from_bytes(&[9u8; 32]).verifying_key().to_bytes();
        assert!(open_mailbox(&k.host_box, &cid, &other, nonce, &blob).is_err(), "sender is authenticated");
    }

    #[test]
    fn push_vector_seals() {
        let v = vectors();
        let k = keys(&v);
        let p = &v["push"];
        let cid = computer_id_raw(k.host.verifying_key().as_bytes());
        let push_priv = KemSecret::from_seed(b32(&p["pushSeed"]));
        let push_key = push_priv.public();
        assert_eq!(b64(&push_key), p["pushPub"]);
        let randomness = b64n(&p["encapsRandomness"]);
        let (kem_ct, ss) = kem_encapsulate_with(&push_key, &randomness).unwrap();
        assert_eq!(b64(&kem_ct), p["kemCt"]);
        assert_eq!(b64(&ss), p["sharedSecret"]);
        let plaintext = p["plaintext"].as_str().unwrap().as_bytes();
        let sealed = seal_push(&cid, &push_key, plaintext, &randomness).unwrap();
        assert_eq!(sealed, p["sealed"]);
        assert_eq!(unb64(&sealed).unwrap().len(), plaintext.len() + PUSH_OVERHEAD);
        assert!(seal_push(&cid, &push_key[..32], plaintext, &randomness).is_err(), "a classical key is refused");
    }

    #[test]
    fn sas_offer_claim_and_request_sig_vectors() {
        let v = vectors();
        let k = keys(&v);
        let dk = k.device.verifying_key().to_bytes();
        let s = &v["sas"];
        let (nd, nh) = (b32(&s["deviceNonce"]), b32(&s["hostNonce"]));
        assert_eq!(b64(&sas_commit(&dk, &nd)), s["commit"]);
        assert_eq!(sas_code(k.host.verifying_key().as_bytes(), &dk, &nd, &nh), s["code"]);
        assert_eq!(pair_check_code(&dk, k.host.verifying_key().as_bytes()), v["pairCheck"]["code"]);

        let p = &v["pairing"];
        assert_eq!(offer_id(&unb64_n(p["code"].as_str().unwrap()).unwrap()), p["offerId"]);

        let c = &v["claim"];
        let input = claim_input(
            c["claimId"].as_str().unwrap(),
            c["nonce"].as_str().unwrap(),
            c["userId"].as_str().unwrap(),
            c["computerId"].as_str().unwrap(),
            c["boxKey"].as_str().unwrap(),
        );
        assert_eq!(input, c["canonical"]);
        assert_eq!(b64(&sign(&k.host, input.as_bytes())), c["sig"]);

        let r = &v["requestSig"];
        assert_eq!(b64(&sha256(&[b""])), r["bodySha256"]);
        let ts = r["ts"].as_i64().unwrap();
        let nonce = r["nonce"].as_str().unwrap();
        let input = request_sig_input(
            r["method"].as_str().unwrap(),
            r["authority"].as_str().unwrap(),
            r["pathAndQuery"].as_str().unwrap(),
            ts,
            nonce,
            b"",
        );
        assert_eq!(input, r["canonical"]);
        let header = request_sig_header(&k.device, ts, nonce, &input);
        assert_eq!(format!("Codync-Sig: {header}"), r["header"]);

        let a = &v["acl"];
        let json = a["json"].as_str().unwrap();
        assert_eq!(b64(json.as_bytes()), a["d"]);
        assert_eq!(b64(&sign(&k.host, json.as_bytes())), a["sig"]);
    }

    #[test]
    fn an_invite_opens_only_for_the_computer_it_was_sealed_to() {
        let box_key = KemSecret::generate();
        let cid = [7u8; 16];
        let sealed = seal_invite(&cid, &box_key.public(), b"codync-network:invite").unwrap();
        assert_eq!(open_invite(&box_key, &cid, &sealed).unwrap(), b"codync-network:invite");
        assert!(open_invite(&box_key, &[8u8; 16], &sealed).is_err(), "bound to the computer");
        assert!(open_invite(&KemSecret::generate(), &cid, &sealed).is_err(), "only its box key opens it");
    }
}
