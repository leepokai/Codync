//! This computer's long-term keys (spec §3.1): an Ed25519 signing key (its
//! identity; the computer id is derived from it) and an X-Wing box key (mailbox).
//!
//! Kept in `identity.json` (0600) next to, never inside, the database: copying
//! the database must not copy the identity. Blocking `std::fs`: load once at start.

use crate::remote::crypto::{self, KemSecret, b64};
use anyhow::{Context, Result, bail};
use ed25519_dalek::SigningKey;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

const FILE: &str = "identity.json";
/// `identity.json`'s version: 2 holds an X-Wing box seed. A version 1 file (an X25519 box
/// key) gets a new box key; its signing key, so the computer id, stays.
const VERSION: u32 = 2;
/// The upgraded version 2 file while `identity.json` still holds version 1. An updater that
/// rolls back restarts the previous host, which only reads version 1, so the upgrade replaces
/// `identity.json` only once this host has outlived that check ([`Identity::commit_upgrade`]).
const UPGRADE: &str = "identity.next.json";

pub struct Identity {
    pub sign: SigningKey,
    pub box_secret: KemSecret,
}

#[derive(Serialize, Deserialize)]
struct File {
    v: u32,
    sign: String,
    #[serde(rename = "box")]
    box_key: String,
}

fn path(dir: &Path) -> PathBuf {
    dir.join(FILE)
}

impl Identity {
    /// Reads `identity.json`; `None` when this computer has none yet. A malformed file is an
    /// error, never silently replaced (that would make this a different computer).
    pub fn load(dir: &Path) -> Result<Option<Self>> {
        let p = path(dir);
        let text = match std::fs::read_to_string(&p) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e).with_context(|| format!("reading {}", p.display())),
        };
        let parse = |text: &str| -> Result<(u32, Self)> {
            let f: File = serde_json::from_str(text)?;
            let sign = SigningKey::from_bytes(&crypto::unb64_n(&f.sign)?);
            let box_secret = match f.v {
                VERSION => KemSecret::from_seed(crypto::unb64_n(&f.box_key)?),
                1 => KemSecret::generate(),
                v => bail!("unsupported version {v}"),
            };
            Ok((f.v, Self { sign, box_secret }))
        };
        let (v, id) = parse(&text).with_context(|| {
            format!(
                "{} is damaged; restore it, or delete it to become a new computer (every phone pairs again)",
                p.display()
            )
        })?;
        if v == VERSION {
            return Ok(Some(id));
        }
        // Version 1: the upgrade made on an earlier start, if it is this computer's.
        let next = dir.join(UPGRADE);
        if let Ok(text) = std::fs::read_to_string(&next)
            && let Ok((VERSION, upgraded)) = parse(&text)
            && upgraded.sign_pub() == id.sign_pub()
        {
            return Ok(Some(upgraded));
        }
        id.save(&next)?;
        tracing::info!(computer_id = id.computer_id(), "gave this computer a post-quantum box key");
        Ok(Some(id))
    }

    /// Makes a pending version 2 upgrade `identity.json`. Called once this host has run past
    /// an updater's health check, so a rollback before then restarts a host that can read it.
    pub fn commit_upgrade(dir: &Path) -> Result<()> {
        match std::fs::rename(dir.join(UPGRADE), path(dir)) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            r => r.with_context(|| format!("writing {}", path(dir).display())),
        }
    }

    pub fn load_or_create(dir: &Path) -> Result<Self> {
        if let Some(id) = Self::load(dir)? {
            return Ok(id);
        }
        let id = Self { sign: SigningKey::from_bytes(&crypto::random()), box_secret: KemSecret::generate() };
        id.save(&path(dir))?;
        tracing::info!(computer_id = id.computer_id(), "created this computer's identity");
        Ok(id)
    }

    /// Writes a version 2 file at `p` (tmp + rename, so a crash never leaves half a file).
    fn save(&self, p: &Path) -> Result<()> {
        let file = File { v: VERSION, sign: b64(self.sign.as_bytes()), box_key: b64(self.box_secret.seed()) };
        let tmp = p.with_extension("json.tmp");
        write_private(&tmp, serde_json::to_string(&file)?.as_bytes())?;
        std::fs::rename(&tmp, p).with_context(|| format!("writing {}", p.display()))
    }

    pub fn sign_pub(&self) -> [u8; 32] {
        self.sign.verifying_key().to_bytes()
    }

    /// The X-Wing public key phones seal mailbox messages to (`boxKey`).
    pub fn box_pub(&self) -> Vec<u8> {
        self.box_secret.public()
    }

    pub fn sign_pub_b64(&self) -> String {
        b64(&self.sign_pub())
    }

    pub fn box_pub_b64(&self) -> String {
        b64(&self.box_pub())
    }

    pub fn cid_raw(&self) -> [u8; 16] {
        crypto::computer_id_raw(&self.sign_pub())
    }

    pub fn computer_id(&self) -> String {
        crypto::computer_id(&self.sign_pub())
    }

    pub fn sign(&self, msg: &[u8]) -> [u8; 64] {
        crypto::sign(&self.sign, msg)
    }

    /// `Codync-Sig` header value for a request to `authority` (the lowercase Host header,
    /// with a non-default port). The spec's `sign_request(method, path_query, body)`
    /// plus the authority, which the signature covers.
    pub fn sign_request(&self, method: &str, authority: &str, path_query: &str, body: &[u8]) -> String {
        let ts = crate::store::now_ms();
        let nonce = b64(&crypto::random::<16>());
        let input = crypto::request_sig_input(method, authority, path_query, ts, &nonce, body);
        crypto::request_sig_header(&self.sign, ts, &nonce, &input)
    }
}

/// Creates `path` readable by this user only, before any secret is written to it.
pub(crate) fn write_private(path: &Path, bytes: &[u8]) -> Result<()> {
    use std::io::Write as _;
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        opts.mode(0o600);
    }
    let mut f = opts.open(path).with_context(|| format!("creating {}", path.display()))?;
    #[cfg(unix)]
    {
        // `mode` only applies to new files: a leftover tmp keeps its old permissions.
        use std::os::unix::fs::PermissionsExt as _;
        f.set_permissions(std::fs::Permissions::from_mode(0o600))?;
    }
    f.write_all(bytes)?;
    f.sync_all()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("codync-id-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn created_once_private_and_stable() {
        let dir = temp_dir();
        assert!(Identity::load(&dir).unwrap().is_none());
        let a = Identity::load_or_create(&dir).unwrap();
        let b = Identity::load_or_create(&dir).unwrap();
        assert_eq!(a.computer_id(), b.computer_id());
        assert_eq!(a.box_pub(), b.box_pub());
        assert_eq!(a.computer_id().len(), 22);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = std::fs::metadata(dir.join(FILE)).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        assert!(!dir.join(format!("{FILE}.tmp")).exists());
    }

    #[test]
    fn a_version_1_file_keeps_its_computer_and_gets_a_post_quantum_box_key() {
        let dir = temp_dir();
        let sign = b64(&[1u8; 32]);
        std::fs::write(dir.join(FILE), format!("{{\"v\":1,\"sign\":\"{sign}\",\"box\":\"{}\"}}", b64(&[2u8; 32])))
            .unwrap();
        let a = Identity::load(&dir).unwrap().unwrap();
        assert_eq!(b64(a.sign.as_bytes()), sign);
        assert_eq!(a.box_pub().len(), crypto::KEM_PUB);
        assert_ne!(a.box_secret.seed(), &[2u8; 32], "the classical box key is never reused");
        let b = Identity::load(&dir).unwrap().unwrap();
        assert_eq!((a.computer_id(), a.box_pub()), (b.computer_id(), b.box_pub()), "upgraded once, then stable");
        assert!(
            std::fs::read_to_string(dir.join(FILE)).unwrap().starts_with("{\"v\":1,"),
            "a rolled-back update restarts a host that reads version 1"
        );
        Identity::commit_upgrade(&dir).unwrap();
        assert!(std::fs::read_to_string(dir.join(FILE)).unwrap().starts_with("{\"v\":2,"));
        assert!(!dir.join(UPGRADE).exists());
        let c = Identity::load(&dir).unwrap().unwrap();
        assert_eq!(a.box_pub(), c.box_pub());
        Identity::commit_upgrade(&dir).unwrap();
    }

    #[test]
    fn damaged_file_is_an_error_not_a_new_identity() {
        let dir = temp_dir();
        std::fs::write(dir.join(FILE), "{\"v\":1,\"sign\":\"nope\"}").unwrap();
        assert!(Identity::load_or_create(&dir).is_err());
        assert_eq!(std::fs::read_to_string(dir.join(FILE)).unwrap(), "{\"v\":1,\"sign\":\"nope\"}");
    }

    #[test]
    fn signed_requests_verify() {
        let id = Identity::load_or_create(&temp_dir()).unwrap();
        let header = id.sign_request("post", "Cloud.Example:8787", "/v1/host/register", b"{}");
        let field = |k: &str| header.split(',').find_map(|p| p.strip_prefix(&format!("{k}="))).unwrap().to_owned();
        assert_eq!(field("kid"), id.sign_pub_b64());
        let input = crypto::request_sig_input(
            "POST",
            "cloud.example:8787",
            "/v1/host/register",
            field("ts").parse().unwrap(),
            &field("nonce"),
            b"{}",
        );
        crypto::verify(&id.sign_pub(), input.as_bytes(), &crypto::unb64_n(&field("sig")).unwrap()).unwrap();
    }
}
