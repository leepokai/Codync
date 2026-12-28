import CryptoKit
import Foundation

// The relay protocol's cryptography (docs/reference/remote-relay.md §5, §6; every key agreement X-Wing), checked field by field
// against docs/reference/fixtures/remote-relay-vectors.json. Labels are ASCII without a trailing NUL.

extension Data {
    /// Strict base64url without padding (RFC 4648 §5).
    init?(base64URL string: String) {
        guard string.utf8.allSatisfy({ Data.urlAlphabet.contains($0) }), string.count % 4 != 1 else { return nil }
        var s = string.replacingOccurrences(of: "-", with: "+").replacingOccurrences(of: "_", with: "/")
        s += String(repeating: "=", count: (4 - s.count % 4) % 4)
        self.init(base64Encoded: s)
    }

    var base64URL: String {
        base64EncodedString()
            .replacingOccurrences(of: "+", with: "-")
            .replacingOccurrences(of: "/", with: "_")
            .replacingOccurrences(of: "=", with: "")
    }

    static func random(_ count: Int) -> Data {
        var g = SystemRandomNumberGenerator()
        return Data((0..<count).map { _ in UInt8.random(in: .min ... .max, using: &g) })
    }

    private static let urlAlphabet = Set("ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_".utf8)
}

public enum RelayCryptoError: Error, Equatable {
    case badKey
    case badSignature
    case decryptFailed
    case badCounter
    case tooLarge
    case malformed
}

public enum RelayCrypto {
    /// Largest plaintext chunk per frame (§6.3).
    static let chunkSize = 256 * 1024
    /// Reassembly limit for host → device messages.
    static let maxInbound = 16 * 1024 * 1024

    static func sha256(_ parts: Data...) -> Data {
        var h = SHA256()
        for p in parts { h.update(data: p) }
        return Data(h.finalize())
    }

    static func label(_ s: String) -> Data { Data(s.utf8) }

    static func u64be(_ v: UInt64) -> Data { withUnsafeBytes(of: v.bigEndian) { Data($0) } }

    // MARK: identifiers

    public static func computerId(signKey: Data) -> ComputerID { computerIdRaw(signKey: signKey).base64URL }

    static func computerIdRaw(signKey: Data) -> Data { sha256(signKey).prefix(16) }

    /// The 16 raw bytes behind a computer ID, or nil when it isn't one.
    static func computerIdRaw(_ id: ComputerID) -> Data? {
        guard id.count == 22, let raw = Data(base64URL: id), raw.count == 16 else { return nil }
        return raw
    }

    /// `offerId` of a pairing code (§4.1).
    static func offerId(code: Data) -> String { sha256(label("codync/offer/v1"), code).prefix(16).base64URL }

    // MARK: X-Wing + HKDF

    /// Every key agreement is X-Wing (ML-KEM-768 + X25519): its public keys and ciphertexts have these sizes.
    static let kemPublicCount = 1216
    static let kemCiphertextCount = 1120

    static func kemPublicKey(_ raw: Data) throws -> XWingMLKEM768X25519.PublicKey {
        guard raw.count == kemPublicCount, let key = try? XWingMLKEM768X25519.PublicKey(rawRepresentation: raw) else {
            throw RelayCryptoError.badKey
        }
        return key
    }

    /// A fresh encapsulation to `publicKey`: its ciphertext and shared secret.
    static func encapsulate(to publicKey: Data) throws -> (ct: Data, sharedSecret: Data) {
        let result = try kemPublicKey(publicKey).encapsulate()
        return (result.encapsulated, result.sharedSecret.withUnsafeBytes { Data($0) })
    }

    static func decapsulate(_ priv: XWingMLKEM768X25519.PrivateKey, _ ct: Data) throws -> Data {
        guard ct.count == kemCiphertextCount, let ss = try? priv.decapsulate(ct) else { throw RelayCryptoError.malformed }
        return ss.withUnsafeBytes { Data($0) }
    }

    static func extract(salt: Data, ikm: Data) -> Data {
        HKDF<SHA256>.extract(inputKeyMaterial: SymmetricKey(data: ikm), salt: salt).withUnsafeBytes { Data($0) }
    }

    static func expand(_ prk: Data, _ info: String) -> SymmetricKey {
        HKDF<SHA256>.expand(pseudoRandomKey: prk, info: label(info), outputByteCount: 32)
    }

    // MARK: handshake (§6.2)

    static func hs1Input(cid: Data, dk: Data, ekD: Data, n: Data) -> Data {
        label("codync/hs1/v2") + cid + dk + ekD + n
    }

    static func transcriptHash(cid: Data, dk: Data, ekD: Data, n: Data, ct: Data) -> Data {
        sha256(label("codync/hs2/v2"), cid, dk, ekD, n, ct)
    }

    struct ChannelKeys {
        var prk: Data
        var d2h: SymmetricKey
        var h2d: SymmetricKey
    }

    static func channelKeys(sharedSecret ss: Data, transcriptHash th: Data) -> ChannelKeys {
        let prk = extract(salt: th, ikm: ss)
        return ChannelKeys(prk: prk, d2h: expand(prk, "codync/d2h/v2"), h2d: expand(prk, "codync/h2d/v2"))
    }

    /// The device's half of one handshake: a fresh X-Wing key and nonce each connection.
    struct Handshake {
        let cid: Data
        let dk: Data
        let hostSignKey: Curve25519.Signing.PublicKey
        let ephemeral: XWingMLKEM768X25519.PrivateKey
        /// `ephemeral`'s public key, the hello's `ek`.
        let ekD: Data
        let n: Data

        init(computer: Computer, deviceKey: Data, ephemeral: XWingMLKEM768X25519.PrivateKey? = nil, n: Data = .random(32)) throws {
            guard let sk = Data(base64URL: computer.signKey), sk.count == 32,
                  let hostKey = try? Curve25519.Signing.PublicKey(rawRepresentation: sk),
                  computerId(signKey: sk) == computer.id else { throw RelayCryptoError.badKey }
            cid = computerIdRaw(signKey: sk)
            dk = deviceKey
            hostSignKey = hostKey
            self.ephemeral = try ephemeral ?? .generate()
            ekD = self.ephemeral.publicKey.rawRepresentation
            self.n = n
        }

        var signInput: Data { hs1Input(cid: cid, dk: dk, ekD: ekD, n: n) }

        /// Checks `welcome.sig` against the pinned host key, then opens the host's encapsulation `ct`
        /// and derives both directions' keys.
        func finish(ct: Data, sig: Data) throws -> ChannelKeys {
            guard ct.count == kemCiphertextCount else { throw RelayCryptoError.malformed }
            let th = transcriptHash(cid: cid, dk: dk, ekD: ekD, n: n, ct: ct)
            guard hostSignKey.isValidSignature(sig, for: th) else { throw RelayCryptoError.badSignature }
            return channelKeys(sharedSecret: try decapsulate(ephemeral, ct), transcriptHash: th)
        }
    }

    // MARK: frames (§6.3)

    static func frameNonce(_ c: UInt64) -> Data { Data(count: 4) + u64be(c) }
    static func frameAAD(_ c: UInt64) -> Data { label("codync/frame/v1") + u64be(c) }

    static func sealFrame(key: SymmetricKey, counter c: UInt64, final: Bool, chunk: Data) throws -> Data {
        let box = try ChaChaPoly.seal(Data([final ? 0 : 1]) + chunk, using: key,
                                      nonce: ChaChaPoly.Nonce(data: frameNonce(c)), authenticating: frameAAD(c))
        return box.ciphertext + box.tag
    }

    static func openFrame(key: SymmetricKey, counter c: UInt64, d: Data) throws -> (final: Bool, chunk: Data) {
        guard d.count >= 17 else { throw RelayCryptoError.malformed }
        let box = try ChaChaPoly.SealedBox(nonce: ChaChaPoly.Nonce(data: frameNonce(c)), ciphertext: d.dropLast(16), tag: d.suffix(16))
        guard let plain = try? ChaChaPoly.open(box, using: key, authenticating: frameAAD(c)),
              let flag = plain.first, flag <= 1 else { throw RelayCryptoError.decryptFailed }
        return (flag == 0, plain.dropFirst())
    }

    /// One direction's sender: every inner message becomes ≤ 256 KiB chunks with consecutive counters.
    struct FrameSealer {
        let key: SymmetricKey
        private(set) var counter: UInt64 = 0

        init(key: SymmetricKey) { self.key = key }

        /// Past 2^32 frames the channel must be replaced (`4011 rekey`).
        var exhausted: Bool { counter >= 1 << 32 }

        mutating func seal(_ message: Data) throws -> [(c: UInt64, d: Data)] {
            var out: [(UInt64, Data)] = []
            var rest = message[...]
            repeat {
                let chunk = rest.prefix(RelayCrypto.chunkSize)
                rest = rest.dropFirst(chunk.count)
                out.append((counter, try sealFrame(key: key, counter: counter, final: rest.isEmpty, chunk: Data(chunk))))
                counter += 1
            } while !rest.isEmpty
            return out
        }
    }

    /// One direction's receiver: demands the exact next counter and reassembles chunks.
    struct FrameOpener {
        let key: SymmetricKey
        let limit: Int
        private(set) var counter: UInt64 = 0
        private var buffer = Data()

        init(key: SymmetricKey, limit: Int = RelayCrypto.maxInbound) {
            self.key = key
            self.limit = limit
        }

        /// A whole message once its last chunk arrived, else nil.
        mutating func open(c: UInt64, d: Data) throws -> Data? {
            guard c == counter else { throw RelayCryptoError.badCounter }
            let (final, chunk) = try openFrame(key: key, counter: c, d: d)
            counter += 1
            guard buffer.count + chunk.count <= limit else { throw RelayCryptoError.tooLarge }
            buffer += chunk
            guard final else { return nil }
            defer { buffer = Data() }
            return buffer
        }
    }

    // MARK: mailbox (§6.4)

    struct Mailbox {
        var kct: Data
        var ciphertext: Data
        var sig: Data
        var blob: Data { kct + sig + ciphertext }
    }

    /// Seals one inner message for an offline host. A fresh encapsulation every time (MUST):
    /// the fixed nonce is only safe because the key is never reused.
    static func sealMailbox(_ plaintext: Data, hostBoxKey: Data, computerId: ComputerID, deviceKey dk: Data, clientNonce: String,
                            sign: (Data) throws -> Data) throws -> Mailbox {
        let (kct, ss) = try encapsulate(to: hostBoxKey)
        return try sealMailbox(plaintext, kct: kct, sharedSecret: ss, hostBoxKey: hostBoxKey, computerId: computerId,
                               deviceKey: dk, clientNonce: clientNonce, sign: sign)
    }

    /// The seal for one encapsulation (`kct`, `ss`); only `sealMailbox` above may pick them.
    static func sealMailbox(_ plaintext: Data, kct: Data, sharedSecret ss: Data, hostBoxKey: Data, computerId: ComputerID,
                            deviceKey dk: Data, clientNonce: String, sign: (Data) throws -> Data) throws -> Mailbox {
        guard let cid = computerIdRaw(computerId) else { throw RelayCryptoError.badKey }
        let key = mailboxKey(sharedSecret: ss, cid: cid, dk: dk, hostBoxKey: hostBoxKey, kct: kct)
        let box = try ChaChaPoly.seal(plaintext, using: key, nonce: ChaChaPoly.Nonce(data: Data(count: 12)),
                                      authenticating: dk + Data(clientNonce.utf8))
        let ct = box.ciphertext + box.tag
        return Mailbox(kct: kct, ciphertext: ct, sig: try sign(label("codync/mbox/v2") + cid + kct + ct))
    }

    static func mailboxKey(sharedSecret ss: Data, cid: Data, dk: Data, hostBoxKey: Data, kct: Data) -> SymmetricKey {
        expand(extract(salt: sha256(label("codync/mbox/v2"), cid, dk, hostBoxKey, kct), ikm: ss), "codync/mbox-key/v2")
    }

    // MARK: push (§6.7)

    static func pushKey(sharedSecret ss: Data, cid: Data, pushKey: Data, kct: Data) -> SymmetricKey {
        expand(extract(salt: sha256(label("codync/push/v2"), cid, pushKey, kct), ikm: ss), "codync/push-key/v2")
    }

    /// Opens `sealed = b64url(kct ‖ ct)` with the device's push key.
    static func openPush(sealed: String, computerId: ComputerID, pushPrivate: XWingMLKEM768X25519.PrivateKey) throws -> Data {
        guard let raw = Data(base64URL: sealed), raw.count > kemCiphertextCount + 16, let cid = computerIdRaw(computerId) else {
            throw RelayCryptoError.malformed
        }
        let kct = Data(raw.prefix(kemCiphertextCount))
        let ct = raw.dropFirst(kemCiphertextCount)
        let key = pushKey(sharedSecret: try decapsulate(pushPrivate, kct), cid: cid,
                          pushKey: pushPrivate.publicKey.rawRepresentation, kct: kct)
        let box = try ChaChaPoly.SealedBox(nonce: ChaChaPoly.Nonce(data: Data(count: 12)), ciphertext: ct.dropLast(16), tag: ct.suffix(16))
        guard let plain = try? ChaChaPoly.open(box, using: key, authenticating: cid) else { throw RelayCryptoError.decryptFailed }
        return plain
    }

    // MARK: SAS (§4.2 B)

    static func sasCommit(deviceKey dk: Data, deviceNonce nD: Data) -> Data {
        sha256(label("codync/sascommit/v1"), dk, nD)
    }

    static func sasCode(hostSignKey: Data, deviceKey dk: Data, deviceNonce nD: Data, hostNonce nH: Data) -> String {
        sixDigits(sha256(label("codync/sas/v2"), hostSignKey, dk, nD, nH))
    }

    /// The code a computer in no account shows while it asks whether to let this phone in (pairing, phase 2):
    /// a phone that isn't the one in the user's hand shows another one.
    static func pairCheck(deviceKey dk: Data, hostSignKey: Data) -> String {
        sixDigits(sha256(label("codync/pair-check/v1"), dk, hostSignKey))
    }

    /// The hash's first 4 bytes, big-endian, as 6 zero-padded digits.
    private static func sixDigits(_ h: Data) -> String {
        let v = h.prefix(4).reduce(UInt32(0)) { $0 << 8 | UInt32($1) }
        let s = String(v % 1_000_000)
        return String(repeating: "0", count: 6 - s.count) + s
    }

    // MARK: Codync-Sig (§5)

    static func requestSigInput(method: String, authority: String, pathAndQuery: String, ts: Int64, nonce: String, body: Data) -> Data {
        Data([
            "codync-sig-v1", method.uppercased(), authority.lowercased(), pathAndQuery,
            String(ts), nonce, sha256(body).base64URL,
        ].joined(separator: "\n").utf8)
    }

    /// The `Host` header value of `url`: lowercased, with a non-default port.
    static func authority(of url: URL) -> String {
        let host = (url.host(percentEncoded: false) ?? "").lowercased()
        let defaultPort = ["https": 443, "wss": 443, "http": 80, "ws": 80][url.scheme?.lowercased() ?? ""]
        guard let port = url.port, port != defaultPort else { return host }
        return "\(host):\(port)"
    }

    /// Path and query exactly as sent on the request line.
    static func pathAndQuery(of url: URL) -> String {
        let path = url.path(percentEncoded: true)
        let query = url.query(percentEncoded: true).map { "?\($0)" } ?? ""
        return (path.isEmpty ? "/" : path) + query
    }
}
