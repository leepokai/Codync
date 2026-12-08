import Foundation
import os

/// An error from the Codync cloud: `{"error":{"code","message"}}`.
public struct CloudError: LocalizedError, Sendable, Equatable {
    public var status: Int
    /// `notFound`, `conflict`, `requestExpired`, … (spec §8.3).
    public var code: String
    public var message: String?

    public init(status: Int, code: String, message: String? = nil) {
        self.status = status
        self.code = code
        self.message = message
    }

    /// A refused response's body.
    init(status: Int, body: Data) {
        struct Failure: Decodable {
            struct Detail: Decodable { var code: String; var message: String? }
            var error: Detail
        }
        let e = try? JSONDecoder().decode(Failure.self, from: body)
        self.init(status: status, code: e?.error.code ?? "http\(status)", message: e?.error.message)
    }

    /// The cloud's emergency floor turned this app version away.
    var isAppUpdateRequired: Bool { status == 426 && code == "appUpdateRequired" }

    public var errorDescription: String? {
        switch code {
        case "requestExpired": "The request expired. Ask again."
        case "accountDeleted": "This account was deleted."
        case "rateLimited": "Too many requests. Try again in a little while."
        default: message ?? "Codync cloud error (\(code))"
        }
    }

    /// A busy or failing cloud, or a session token that wasn't fresh yet: trying again later
    /// settles it, so background work (launch, foreground refresh) keeps it out of the error dialog.
    public var isTransient: Bool { status >= 500 || status == 429 || status == 401 }
}

/// The user-facing `/v1` API (§8.4): account, devices, computers, access requests, claims.
/// The Clerk session token comes from the app; kit doesn't depend on ClerkKit.
public struct CloudClient: Sendable {
    public let baseURL: URL
    let identity: DeviceIdentity?
    let token: @Sendable () async throws -> String
    let session: URLSession
    /// Where an emergency floor's refusal goes.
    let floor: AppFloor
    /// How often `requestAccess` polls for the host's nonce.
    var pollInterval: Duration = .seconds(2)

    public init(baseURL: URL, identity: DeviceIdentity?, token: @escaping @Sendable () async throws -> String) {
        self.init(baseURL: baseURL, identity: identity, session: .shared, token: token)
    }

    init(baseURL: URL, identity: DeviceIdentity?, session: URLSession, floor: AppFloor = .shared,
         token: @escaping @Sendable () async throws -> String) {
        self.baseURL = baseURL
        self.identity = identity
        self.session = session
        self.floor = floor
        self.token = token
    }

    /// `Codync-App`, sent with every request to the Worker (the relay upgrade too): the cloud records this
    /// app's version and updates a cloud computer to its `minHost` before it talks to it.
    static let appHeader = "ios/\(AppVersion.current); minHost=\(VersionMismatch.minHost)"

    // MARK: account and devices


    /// Registers this device key with the account (Clerk + proof of the key).
    public func registerDevice(name: String, platform: String) async throws {
        struct Res: Decodable {}
        let _: Res = try await request("POST", "v1/devices", body: ["name": name, "platform": platform], signed: true)
    }

    /// What pairing shows a computer to prove this device's account. 403: the key isn't registered (or was revoked).
    public func deviceCertificate() async throws -> DeviceCertificate {
        struct Res: Decodable { var certificate: DeviceCertificate }
        let res: Res = try await request("POST", "v1/devices/certificate", signed: true)
        return res.certificate
    }

    public func devices() async throws -> [CloudDevice] {
        struct Res: Decodable { var devices: [CloudDevice] }
        let res: Res = try await request("GET", "v1/devices")
        return res.devices
    }

    /// Signing out: this device keeps its key and access, but the account's computers stop its alerts until it
    /// registers again (signing back in).
    public func signOutThisDevice() async throws {
        guard identity != nil else { return }
        try await send("POST", "v1/devices/sign-out", signed: true)
    }

    /// Start over: this device leaves the account, and with it every grant and pending request.
    public func revokeThisDevice() async throws {
        guard let device = try await thisDevice() else { return }
        try await send("DELETE", "v1/devices/\(device.deviceId)")
    }

    /// This device in the account; nil without a device key or when it was never registered.
    private func thisDevice() async throws -> CloudDevice? {
        guard let identity else { return nil }
        return try await devices().first(where: { $0.deviceKey == identity.publicKey })
    }

    /// This client on the session token it would send now, for a call that goes out after signing out: a
    /// session token stays valid until it expires (about a minute). Nil when there's no token to take.
    public func pinningToken() async -> CloudClient? {
        guard let token = try? await token() else { return nil }
        return CloudClient(baseURL: baseURL, identity: identity, session: session) { token }
    }

    // MARK: computers

    /// With a device identity, each computer says whether this device has access.
    public func computers() async throws -> [CloudComputer] {
        struct Res: Decodable { var computers: [CloudComputer] }
        let res: Res = try await request("GET", "v1/computers", signed: identity != nil)
        return res.computers
    }

    public func grants(_ id: ComputerID) async throws -> [CloudGrant] {
        struct Res: Decodable { var grants: [CloudGrant] }
        let res: Res = try await request("GET", "v1/computers/\(id)/grants")
        return res.grants
    }

    public func revokeGrant(_ id: ComputerID, grantId: String) async throws {
        try await send("DELETE", "v1/computers/\(id)/grants/\(grantId)")
    }

    /// Revokes only this phone's grants, so it can request a fresh approval without removing the computer.
    public func revokeDeviceAccess(_ id: ComputerID) async throws {
        guard identity != nil else { throw CloudError(status: 0, code: "noDeviceKey", message: "Sign in again on this device.") }
        guard let device = try await thisDevice() else {
            throw CloudError(status: 404, code: "notFound", message: "This phone isn't registered in your account. Sign in again.")
        }
        for grant in try await grants(id) where grant.deviceId == device.deviceId {
            try await revokeGrant(id, grantId: grant.grantId)
        }
    }

    // MARK: access requests (§4.2 B, commit-then-reveal SAS)

    /// Commit → wait for the host's nonce → reveal. Returns once `code` can be shown.
    /// The device nonce lives only in memory here, so a cloud can't learn it before the host committed.
    public func requestAccess(_ id: ComputerID, signKey: String) async throws -> AccessTicket {
        guard let identity else { throw CloudError(status: 0, code: "noDeviceKey", message: "Sign in again on this device.") }
        guard let hostKey = Data(base64URL: signKey), hostKey.count == 32, RelayCrypto.computerId(signKey: hostKey) == id else {
            throw CloudError(status: 0, code: "badSignKey", message: "This computer's key doesn't match its ID.")
        }
        let nD = Data.random(32)
        let commit = RelayCrypto.sasCommit(deviceKey: identity.deviceKey, deviceNonce: nD).base64URL
        struct Created: Decodable { var requestId: String; var expiresAt: Int64 }
        let created: Created = try await request("POST", "v1/computers/\(id)/access-requests", body: ["commit": commit], signed: true)

        do {
            var hostNonce: Data?
            while hostNonce == nil {
                let status = try await accessStatus(created.requestId)
                guard status.status == .pending else {
                    throw CloudError(status: 0, code: status.status == .expired ? "requestExpired" : status.status.rawValue, message: "The computer didn't take the request.")
                }
                if let raw = status.hostNonce {
                    guard let n = Data(base64URL: raw), n.count == 32 else { throw CloudError(status: 0, code: "badNonce", message: nil) }
                    hostNonce = n
                } else {
                    guard Int64(Date.now.timeIntervalSince1970 * 1000) < created.expiresAt else {
                        throw CloudError(status: 410, code: "requestExpired", message: nil)
                    }
                    try await Task.sleep(for: pollInterval)
                }
            }
            try await send("POST", "v1/access-requests/\(created.requestId)/reveal", body: ["nonce": nD.base64URL], signed: true)
            let code = RelayCrypto.sasCode(hostSignKey: hostKey, deviceKey: identity.deviceKey, deviceNonce: nD, hostNonce: hostNonce ?? Data())
            return AccessTicket(requestId: created.requestId, expiresAt: created.expiresAt, code: code, computerId: id, signKey: signKey)
        } catch {
            // Cancellation must finish withdrawing the old nonce exchange before renewal starts.
            await Task.detached {
                do { try await self.cancelAccess(created.requestId) }
                catch {
                    Logger(subsystem: "com.pokai.Codync", category: "Cloud").warning(
                        "Access request cleanup failed: \(error.localizedDescription, privacy: .public)")
                }
            }.value
            throw error
        }
    }

    public func accessStatus(_ requestId: String) async throws -> AccessStatus {
        try await request("GET", "v1/access-requests/\(requestId)")
    }

    public func cancelAccess(_ requestId: String) async throws {
        try await send("DELETE", "v1/access-requests/\(requestId)")
    }

    // MARK: Codync Cloud

    /// The account's cloud computers, whether this account may create them and how many, and the provider keys it gave.
    public func cloudStatus() async throws -> CloudStatus {
        try await request("GET", "v1/cloud-computers")
    }

    /// Gives Codync Cloud the key to the user's own account with `provider`. The cloud checks it there and keeps it
    /// sealed; a refusal (`422 keyRefused`) says what to fix.
    public func saveCloudKey(_ key: String, provider: String) async throws -> CloudCredential {
        struct Res: Decodable { var credential: CloudCredential }
        let res: Res = try await request("PUT", "v1/cloud-credentials/\(provider)", body: ["key": key])
        return res.credential
    }

    /// Forgets the key (`409 conflict` while a cloud computer runs on that provider).
    public func deleteCloudKey(provider: String) async throws {
        try await send("DELETE", "v1/cloud-credentials/\(provider)")
    }

    /// Creates another cloud computer named `name` on `provider` (`403 forbidden` when the cloud has Codync Cloud off,
    /// `409` at the account's limit or without that provider's key).
    public func createCloudMachine(provider: String, name: String) async throws -> CloudMachine {
        struct Res: Decodable { var cloudComputer: CloudMachine }
        let res: Res = try await request("POST", "v1/cloud-computers", body: ["provider": provider, "name": name])
        return res.cloudComputer
    }

    /// The machines in the user's `provider` account Codync doesn't run yet.
    public func importableCloudMachines(provider: String) async throws -> [ImportableMachine] {
        struct Res: Decodable { var machines: [ImportableMachine] }
        let query = provider.addingPercentEncoding(withAllowedCharacters: .urlQueryAllowed) ?? provider
        let res: Res = try await request("GET", "v1/cloud-computers/importable?provider=\(query)")
        return res.machines
    }

    /// Adds `providerId`, a machine already in the user's `provider` account, as a cloud computer named `name`: the
    /// cloud sets it up there.
    public func importCloudMachine(provider: String, providerId: String, name: String) async throws -> CloudMachine {
        struct Res: Decodable { var cloudComputer: CloudMachine }
        let res: Res = try await request("POST", "v1/cloud-computers", body: ["provider": provider, "providerId": providerId, "name": name])
        return res.cloudComputer
    }

    /// Gives it a new name; its computer in the account, and its host, take it too.
    public func renameCloudMachine(_ id: String, name: String) async throws -> CloudMachine {
        struct Res: Decodable { var cloudComputer: CloudMachine }
        let res: Res = try await request("PATCH", "v1/cloud-computers/\(id)", body: ["name": name])
        return res.cloudComputer
    }

    /// Deletes the machine, its snapshots and backup, and takes its computer out of the account.
    public func deleteCloudMachine(_ id: String) async throws {
        try await send("DELETE", "v1/cloud-computers/\(id)")
    }

    /// Erases its earlier saved states and backup, keeping the computer (`409 conflict` while it sleeps).
    public func deleteCloudSnapshots(_ id: String) async throws {
        try await send("DELETE", "v1/cloud-computers/\(id)/snapshots")
    }

    public func createClaim() async throws -> CloudClaim {
        try await request("POST", "v1/claims")
    }

    /// `claim`: the JSON object the computer signed while pairing, sent as it came.
    public func completeClaim(claimId: String, claim: Data) async throws {
        let _: Ignored = try await request("POST", "v1/claims/\(claimId)/complete", json: claim, signed: false)
    }

    // MARK: pairing codes

    /// The pairing link a short code (`Pairing.shortCode`) stands for. The cloud hands it out once.
    public func pairingLink(code: String) async throws -> String {
        struct Res: Decodable { var link: String }
        let res: Res = try await request("GET", "v1/pairing-codes/\(code)")
        return res.link
    }

    // MARK: plumbing

    private struct NoBody: Encodable {}
    private struct Ignored: Decodable {}

    private func send(_ method: String, _ path: String, body: (some Encodable)? = NoBody?.none, signed: Bool = false) async throws {
        let _: Ignored = try await request(method, path, body: body, signed: signed)
    }

    func request<T: Decodable>(_ method: String, _ path: String, body: (some Encodable)? = NoBody?.none, signed: Bool = false) async throws -> T {
        try await request(method, path, json: try body.map { try JSONEncoder().encode($0) }, signed: signed)
    }

    private func request<T: Decodable>(_ method: String, _ path: String, json: Data?, signed: Bool) async throws -> T {
        let url = baseURL.appending(path: path)
        var req = URLRequest(url: url, timeoutInterval: 20)
        req.httpMethod = method
        let data = json ?? Data()
        if json != nil {
            req.httpBody = data
            req.setValue("application/json", forHTTPHeaderField: "Content-Type")
        }
        req.setValue("Bearer \(try await token())", forHTTPHeaderField: "Authorization")
        req.setValue(Self.appHeader, forHTTPHeaderField: "Codync-App")
        if signed, let identity {
            let header = try identity.signatureHeader(method: method, authority: RelayCrypto.authority(of: url),
                                                      pathAndQuery: RelayCrypto.pathAndQuery(of: url), body: data)
            req.setValue(header, forHTTPHeaderField: "Codync-Sig")
        }
        let (bytes, response) = try await session.data(for: req)
        let status = (response as? HTTPURLResponse)?.statusCode ?? 0
        guard (200..<300).contains(status) else {
            let error = CloudError(status: status, body: bytes)
            if error.isAppUpdateRequired { await floor.refuse(error.message) }
            throw error
        }
        return try JSONDecoder().decode(T.self, from: bytes.isEmpty ? Data("{}".utf8) : bytes)
    }
}
