# Generates docs/reference/fixtures/remote-relay-vectors.json (Codync relay crypto: handshake v2, X-Wing).
# Needs `cryptography` and `kyber-py` (an ML-KEM-768 written apart from every app's, so the vectors check them).
import base64, hashlib, json, struct
from kyber_py.ml_kem import ML_KEM_768
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
from cryptography.hazmat.primitives.asymmetric.x25519 import X25519PrivateKey, X25519PublicKey
from cryptography.hazmat.primitives.ciphers.aead import ChaCha20Poly1305
from cryptography.hazmat.primitives.kdf.hkdf import HKDF, HKDFExpand
from cryptography.hazmat.primitives import hashes, hmac
from cryptography.hazmat.primitives.serialization import Encoding, PublicFormat

b64 = lambda b: base64.urlsafe_b64encode(b).rstrip(b"=").decode()
raw = lambda k: k.public_key().public_bytes(Encoding.Raw, PublicFormat.Raw)
sha = lambda b: hashlib.sha256(b).digest()

# X-Wing (draft-connolly-cfrg-xwing-kem): ML-KEM-768 + X25519, SHA3-256 combiner.
XWING_LABEL = b"\\.//^\\"
def x_pub(sk): return raw(X25519PrivateKey.from_private_bytes(sk))
def x_dh(sk, pk): return X25519PrivateKey.from_private_bytes(sk).exchange(X25519PublicKey.from_public_bytes(pk))
def xwing_expand(seed):
    e = hashlib.shake_256(seed).digest(96)
    ek_m, dk_m = ML_KEM_768._keygen_internal(e[:32], e[32:64])
    return ek_m, dk_m, e[64:], x_pub(e[64:])
def xwing_pub(seed):
    ek_m, _, _, pk_x = xwing_expand(seed); return ek_m + pk_x
def xwing_combine(ss_m, ss_x, ct_x, pk_x): return hashlib.sha3_256(ss_m + ss_x + ct_x + pk_x + XWING_LABEL).digest()
def xwing_encaps(pk, rnd):  # rnd: 32 bytes for ML-KEM, then 32 for the X25519 ephemeral
    ss_m, ct_m = ML_KEM_768._encaps_internal(pk[:1184], rnd[:32])
    ct_x = x_pub(rnd[32:])
    return ct_m + ct_x, xwing_combine(ss_m, x_dh(rnd[32:], pk[1184:]), ct_x, pk[1184:])
def xwing_decaps(seed, ct):
    _, dk_m, sk_x, pk_x = xwing_expand(seed)
    return xwing_combine(ML_KEM_768._decaps_internal(dk_m, ct[:1088]), x_dh(sk_x, ct[1088:]), ct[1088:], pk_x)
# The draft's first test vector, so this X-Wing is the draft's.
_kat_seed = bytes.fromhex("7f9c2ba4e88f827d616045507605853ed73b8093f6efbc88eb1a6eacfa66ef26")
_kat_ct, _kat_ss = xwing_encaps(xwing_pub(_kat_seed), bytes.fromhex("3cb1eea988004b93103cfb0aeefd2a686e01fa4a58e8a3639ca8a1e3f9ae57e235b8cc873c23dc62b8d260169afa2f75ab916a58d974918835d25e6a435085b2"))
assert _kat_ss.hex() == "d2df0522128f09dd8e2c92b1e905c793d8f57a54c3da25861f10bf4ca613e384"
assert xwing_decaps(_kat_seed, _kat_ct) == _kat_ss

def extract(salt, ikm):
    h = hmac.HMAC(salt, hashes.SHA256()); h.update(ikm); return h.finalize()
def expand(prk, info, n=32):
    return HKDFExpand(hashes.SHA256(), n, info).derive(prk)

host_sign = Ed25519PrivateKey.from_private_bytes(b"\x01"*32)
host_box_seed = b"\x02"*32          # X-Wing seed: the host's mailbox key
dev_sign = Ed25519PrivateKey.from_private_bytes(b"\x03"*32)
dev_eph_seed = b"\x04"*32           # X-Wing seed: the device's ephemeral handshake key
host_encaps = b"\x05"*64            # the host's encapsulation randomness in the handshake
n = b"\x06"*32
mbox_encaps = b"\x07"*64
code = b"\x08"*16
sig_nonce = b"\x09"*16

hk, bk, dk, ekd = raw(host_sign), xwing_pub(host_box_seed), raw(dev_sign), xwing_pub(dev_eph_seed)
cid = sha(hk)[:16]

hs1_input = b"codync/hs1/v2" + cid + dk + ekd + n
hs1_sig = dev_sign.sign(hs1_input)
hct, shared = xwing_encaps(ekd, host_encaps)
assert shared == xwing_decaps(dev_eph_seed, hct)
th = sha(b"codync/hs2/v2" + cid + dk + ekd + n + hct)
hs2_sig = host_sign.sign(th)
prk = extract(th, shared)
k_d2h = expand(prk, b"codync/d2h/v2")
k_h2d = expand(prk, b"codync/h2d/v2")

def frame(key, counter, flag, msg):
    nonce = b"\x00"*4 + struct.pack(">Q", counter)
    aad = b"codync/frame/v1" + struct.pack(">Q", counter)
    pt = bytes([flag]) + msg.encode()
    return b64(ChaCha20Poly1305(key).encrypt(nonce, pt, aad)), b64(pt)

req = '{"id":1,"m":"hello","b":{}}'
res = '{"id":1,"ok":{"name":"Mac"}}'
f_d2h0 = frame(k_d2h, 0, 0, req)
f_h2d0 = frame(k_h2d, 0, 0, res)
f_d2h1_more = frame(k_d2h, 1, 1, '{"id":2,"m":"se')

# SAS: commit-then-reveal (device commits to nd before it sees nh)
nd = b"\x0a"*32
nh = b"\x0b"*32
sas_commit = sha(b"codync/sascommit/v1" + dk + nd)
sas_n = struct.unpack(">I", sha(b"codync/sas/v2" + hk + dk + nd + nh)[:4])[0] % 1_000_000
# The code a phone and a computer in no account both show while the computer asks (pairing, phase 2).
pair_check_n = struct.unpack(">I", sha(b"codync/pair-check/v1" + dk + hk)[:4])[0] % 1_000_000
offer = sha(b"codync/offer/v1" + code)[:16]

# mailbox
mkct, mshared = xwing_encaps(bk, mbox_encaps)
assert mshared == xwing_decaps(host_box_seed, mkct)
client_nonce = "3F2504E0-4F89-11D3-9A0C-0305E82C3301"
mprk = extract(sha(b"codync/mbox/v2" + cid + dk + bk + mkct), mshared)
mkey = expand(mprk, b"codync/mbox-key/v2")
mpt = '{"m":"send","b":{"botId":"b1","text":"hi","clientNonce":"%s"},"ts":1790000000000}' % client_nonce
mct = ChaCha20Poly1305(mkey).encrypt(b"\x00"*12, mpt.encode(), dk + client_nonce.encode())
msig = dev_sign.sign(b"codync/mbox/v2" + cid + mkct + mct)
blob = mkct + msig + mct

# Codync-Sig request signing
path = "/v1/relay/device/%s?v=1" % b64(cid)
ts = 1790000000000
authority = "codync-cloud-staging.example.workers.dev"
canon = "codync-sig-v1\nGET\n%s\n%s\n%d\n%s\n%s" % (authority, path, ts, b64(sig_nonce), b64(sha(b"")))
req_sig = dev_sign.sign(canon.encode())
header = "v=1,kid=%s,ts=%d,nonce=%s,sig=%s" % (b64(dk), ts, b64(sig_nonce), b64(req_sig))

# ACL
acl = json.dumps({"v":1,"computerId":b64(cid),"ver":1,"devices":[{"dk":b64(dk),"grant":None}],"offers":[{"id":b64(offer),"exp":ts+600000}]}, separators=(",",":"))
acl_sig = host_sign.sign(acl.encode())

# claim signature (UTF-8, "\n"-separated, no trailing newline)
claim_canon = "codync/claim/v1\n%s\n%s\n%s\n%s\n%s" % ("clm_AAAAAAAAAAAAAAAAAAAAAA", "DAwMDAwMDAwMDAwMDAwMDA", "user_2abc", b64(cid), b64(bk))
claim_sig = host_sign.sign(claim_canon.encode())

# sealed push payload (host -> phone via APNs, opened in the Notification Service Extension)
push_seed = b"\x0c"*32
push_pub = xwing_pub(push_seed)
push_encaps = b"\x0d"*64
pkct, pshared = xwing_encaps(push_pub, push_encaps)
assert pshared == xwing_decaps(push_seed, pkct)
pprk = extract(sha(b"codync/push/v2" + cid + push_pub + pkct), pshared)
pkey = expand(pprk, b"codync/push-key/v2")
ppt = '{"title":"Reviewer","body":"Run cargo test --all?"}'
pct = ChaCha20Poly1305(pkey).encrypt(b"\x00"*12, ppt.encode(), cid)

out = {
  "about": "Codync relay protocol test vectors: handshake v2, X-Wing (ML-KEM-768 + X25519) key agreement. All binary values are base64url without padding. Ed25519 and X-Wing private keys are 32-byte seeds; X-Wing encapsulation randomness is 64 bytes (32 for ML-KEM, then 32 for X25519).",
  "keys": {
    "hostSignSeed": b64(b"\x01"*32), "hostSignPub": b64(hk),
    "hostBoxSeed": b64(host_box_seed), "hostBoxPub": b64(bk),
    "deviceSignSeed": b64(b"\x03"*32), "deviceSignPub": b64(dk),
    "computerId": b64(cid),
  },
  "handshake": {
    "deviceEphSeed": b64(dev_eph_seed), "deviceEphPub": b64(ekd),
    "hostEncapsRandomness": b64(host_encaps), "ct": b64(hct),
    "n": b64(n),
    "hs1SignInput": b64(hs1_input), "hs1Sig": b64(hs1_sig),
    "transcriptHash": b64(th), "hs2Sig": b64(hs2_sig),
    "sharedSecret": b64(shared), "prk": b64(prk),
    "kD2H": b64(k_d2h), "kH2D": b64(k_h2d),
  },
  "frames": [
    {"dir":"d2h","c":0,"final":True,"message":req,"plaintext":f_d2h0[1],"d":f_d2h0[0]},
    {"dir":"h2d","c":0,"final":True,"message":res,"plaintext":f_h2d0[1],"d":f_h2d0[0]},
    {"dir":"d2h","c":1,"final":False,"message":'{"id":2,"m":"se',"plaintext":f_d2h1_more[1],"d":f_d2h1_more[0]},
  ],
  "sas": {"deviceNonce": b64(nd), "hostNonce": b64(nh), "commit": b64(sas_commit), "code": "%06d" % sas_n},
  "pairCheck": {"code": "%06d" % pair_check_n},
  "claim": {"claimId": "clm_AAAAAAAAAAAAAAAAAAAAAA", "nonce": "DAwMDAwMDAwMDAwMDAwMDA", "userId": "user_2abc",
            "computerId": b64(cid), "boxKey": b64(bk), "canonical": claim_canon, "sig": b64(claim_sig)},
  "push": {"pushSeed": b64(push_seed), "pushPub": b64(push_pub), "encapsRandomness": b64(push_encaps), "kemCt": b64(pkct),
           "sharedSecret": b64(pshared), "key": b64(pkey), "plaintext": ppt, "sealed": b64(pkct + pct)},
  "pairing": {"code": b64(code), "offerId": b64(offer)},
  "mailbox": {
    "encapsRandomness": b64(mbox_encaps), "kemCt": b64(mkct), "clientNonce": client_nonce,
    "sharedSecret": b64(mshared), "key": b64(mkey),
    "plaintext": mpt, "ciphertext": b64(mct), "sig": b64(msig), "blob": b64(blob),
  },
  "requestSig": {
    "method":"GET","authority":authority,"pathAndQuery":path,"ts":ts,"nonce":b64(sig_nonce),"bodySha256":b64(sha(b"")),
    "canonical": canon, "sig": b64(req_sig), "header": "Codync-Sig: " + header,
  },
  "acl": {"json": acl, "d": b64(acl.encode()), "sig": b64(acl_sig)},
}
print(json.dumps(out, indent=2))
