import CryptoKit
import Foundation
import Security
import os

/// This app install's keys for one account context (§3.2): an Ed25519 device key that hosts
/// authorize, and an X-Wing push key that opens notification contents. Private keys stay in the Keychain.
public struct DeviceIdentity: Sendable {
    /// Ed25519, b64url.
    public let publicKey: String
    /// X-Wing public key (1216 bytes), b64url (§6.7); `registerDevice` gives it to each computer.
    public let pushKey: String
    let signing: Curve25519.Signing.PrivateKey
    let push: XWingMLKEM768X25519.PrivateKey

    init(signing: Curve25519.Signing.PrivateKey, push: XWingMLKEM768X25519.PrivateKey) {
        self.signing = signing
        self.push = push
        publicKey = signing.publicKey.rawRepresentation.base64URL
        pushKey = push.publicKey.rawRepresentation.base64URL
    }

    /// Ed25519 `rawRepresentation`.
    static let deviceService = "com.pokai.Codync.device-key"
    /// X-Wing `seedRepresentation` (32 bytes).
    static let pushService = "com.pokai.Codync.push-kem"
    /// The X25519 push keys from before X-Wing: deleted when the new key is made, never carried over.
    static let classicalPushService = "com.pokai.Codync.push-key"

    /// Loads this context's keys, creating whichever is missing.
    public static func load(context: SharedStore.Context) throws -> DeviceIdentity {
        let signing = try Curve25519.Signing.PrivateKey(rawRepresentation: Keychain.readOrAdd(service: deviceService, account: context.id) {
            Curve25519.Signing.PrivateKey().rawRepresentation
        })
        let push = try pushKey(Keychain.readOrAdd(service: pushService, account: context.id) {
            Keychain.deleteAll(service: classicalPushService)
            return try XWingMLKEM768X25519.PrivateKey.generate().seedRepresentation
        })
        return DeviceIdentity(signing: signing, push: push)
    }

    static func pushKey(_ seed: Data) throws -> XWingMLKEM768X25519.PrivateKey {
        try XWingMLKEM768X25519.PrivateKey(seedRepresentation: seed, publicKey: nil)
    }

    /// Deleting an account: hosts and the cloud can no longer tie anything to it.
    public static func delete(context: SharedStore.Context) {
        Keychain.delete(service: deviceService, account: context.id)
        Keychain.delete(service: pushService, account: context.id)
    }

    /// Start over: every account context's keys.
    static func deleteAll() {
        for service in [deviceService, pushService] { Keychain.deleteAll(service: service) }
    }

    /// Whether `context` has a device key yet (`load` creates one).
    static func exists(context: SharedStore.Context) -> Bool {
        (try? Keychain.read(service: deviceService, account: context.id)) != nil
    }

    /// Hands `source`'s keys to `target`, which must have none: hosts keep seeing the same device.
    static func move(from source: SharedStore.Context, to target: SharedStore.Context) throws {
        for service in [deviceService, pushService] {
            guard let raw = try Keychain.read(service: service, account: source.id) else { continue }
            try Keychain.add(raw, service: service, account: target.id)
            Keychain.delete(service: service, account: source.id)
        }
    }

    var deviceKey: Data { signing.publicKey.rawRepresentation }

    func sign(_ data: Data) throws -> Data { try signing.signature(for: data) }

    /// The `Codync-Sig` header value (§5).
    public func signatureHeader(method: String, authority: String, pathAndQuery: String, body: Data) throws -> String {
        try signatureHeader(method: method, authority: authority, pathAndQuery: pathAndQuery, body: body,
                            ts: Int64(Date.now.timeIntervalSince1970 * 1000), nonce: Data.random(16).base64URL)
    }

    func signatureHeader(method: String, authority: String, pathAndQuery: String, body: Data, ts: Int64, nonce: String) throws -> String {
        let input = RelayCrypto.requestSigInput(method: method, authority: authority, pathAndQuery: pathAndQuery, ts: ts, nonce: nonce, body: body)
        return "v=1,kid=\(publicKey),ts=\(ts),nonce=\(nonce),sig=\(try sign(input).base64URL)"
    }

    /// For the Notification Service Extension: opens §6.7's `sealed` with the push key of
    /// `contextID`. Never creates keys; nil when anything doesn't check out.
    public static func openPush(sealed: String, computerId: ComputerID, contextID: String) -> PushAlert? {
        let log = Logger(subsystem: "com.pokai.Codync.ios", category: "PushDecrypt")
        do {
            guard let raw = try Keychain.read(service: pushService, account: contextID) else {
                log.error("Notification push key missing; re-register this device")
                return nil
            }
            let alert = openPush(sealed: sealed, computerId: computerId, key: try pushKey(raw))
            if alert == nil { log.error("Notification authentication or content decoding failed") }
            return alert
        } catch {
            log.error("Notification key unavailable: \(error.localizedDescription)")
            return nil
        }
    }

    static func openPush(sealed: String, computerId: ComputerID, key: XWingMLKEM768X25519.PrivateKey) -> PushAlert? {
        guard let plain = try? RelayCrypto.openPush(sealed: sealed, computerId: computerId, pushPrivate: key),
              let alert = try? JSONDecoder().decode(PushAlert.self, from: plain) else { return nil }
        return alert
    }
}

/// Generic-password items holding 32-byte private keys (§3.2): this device only, never synced,
/// readable after first unlock (pushes arrive while locked).
enum Keychain {
    struct Failure: LocalizedError {
        let status: OSStatus
        var errorDescription: String? { "Keychain error \(status)" }
    }

    /// iOS app, widgets and notification extension share `CodyncKeychainGroup` from Info.plist.
    /// An unsigned build leaves `$(AppIdentifierPrefix)` empty; a group without the team prefix
    /// would fail with -34018, so it is left unset there.
    private static let accessGroup: String? = {
        guard let group = Bundle.main.object(forInfoDictionaryKey: "CodyncKeychainGroup") as? String,
              group.range(of: #"^[A-Z0-9]{10}\."#, options: .regularExpression) != nil else { return nil }
        return group
    }()

    private static func query(service: String, account: String) -> [CFString: Any] {
        var q: [CFString: Any] = [
            kSecClass: kSecClassGenericPassword,
            kSecAttrService: service,
            kSecAttrAccount: account,
            kSecAttrSynchronizable: false,
        ]
        if let accessGroup, !accessGroup.isEmpty { q[kSecAttrAccessGroup] = accessGroup }
        return q
    }

    #if DEBUG
    /// The Kit's test bundle has no Keychain entitlement (-34018), so tests keep keys here; nil uses the Keychain.
    static let memory = OSAllocatedUnfairLock<[String: Data]?>(initialState: nil)
    #endif

    static func read(service: String, account: String) throws -> Data? {
        #if DEBUG
        if let stored = memory.withLock({ $0 }) { return stored["\(service)/\(account)"] }
        #endif
        var q = query(service: service, account: account)
        q[kSecReturnData] = true
        q[kSecMatchLimit] = kSecMatchLimitOne
        var out: CFTypeRef?
        switch SecItemCopyMatching(q as CFDictionary, &out) {
        case errSecSuccess: return out as? Data
        case errSecItemNotFound: return nil
        case let status: throw Failure(status: status)
        }
    }

    /// The stored key, or a new one from `make`; if another process stored one first, that one.
    static func readOrAdd(service: String, account: String, _ make: () throws -> Data) throws -> Data {
        if let stored = try read(service: service, account: account) { return stored }
        let made = try make()
        do {
            try add(made, service: service, account: account)
            return made
        } catch let error as Failure where error.status == errSecDuplicateItem {
            guard let stored = try read(service: service, account: account) else { throw Failure(status: errSecItemNotFound) }
            return stored
        }
    }

    static func add(_ raw: Data, service: String, account: String) throws {
        #if DEBUG
        if memory.withLock({ $0 != nil }) {
            try memory.withLock { stored in
                guard stored?["\(service)/\(account)"] == nil else { throw Failure(status: errSecDuplicateItem) }
                stored?["\(service)/\(account)"] = raw
            }
            return
        }
        #endif
        var q = query(service: service, account: account)
        q[kSecValueData] = raw
        q[kSecAttrAccessible] = kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
        let status = SecItemAdd(q as CFDictionary, nil)
        guard status == errSecSuccess else { throw Failure(status: status) }
    }

    static func delete(service: String, account: String) {
        #if DEBUG
        if memory.withLock({ $0 != nil }) { memory.withLock { $0?["\(service)/\(account)"] = nil }; return }
        #endif
        SecItemDelete(query(service: service, account: account) as CFDictionary)
    }

    /// Every key of `service`, whichever account context holds it.
    static func deleteAll(service: String) {
        #if DEBUG
        if memory.withLock({ $0 != nil }) { memory.withLock { $0 = $0?.filter { !$0.key.hasPrefix("\(service)/") } }; return }
        #endif
        var q = query(service: service, account: "")
        q.removeValue(forKey: kSecAttrAccount)
        SecItemDelete(q as CFDictionary)
    }
}
