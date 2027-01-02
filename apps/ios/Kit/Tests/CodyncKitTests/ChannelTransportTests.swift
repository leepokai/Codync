import CryptoKit
import Foundation
import Testing
@testable import CodyncKit

private let v = Vectors.shared

/// One direction of a fake WebSocket.
actor Pipe {
    private var items: [String] = []
    private var waiters: [CheckedContinuation<String, Error>] = []
    private var closedCode: Int?

    func push(_ s: String) {
        guard closedCode == nil else { return }
        if waiters.isEmpty { items.append(s) } else { waiters.removeFirst().resume(returning: s) }
    }

    func pop() async throws -> String {
        if !items.isEmpty { return items.removeFirst() }
        if let closedCode { throw SocketClosed(code: closedCode) }
        return try await withCheckedThrowingContinuation { waiters.append($0) }
    }

    func close(_ code: Int) {
        guard closedCode == nil else { return }
        closedCode = code
        for w in waiters { w.resume(throwing: SocketClosed(code: code)) }
        waiters = []
    }
}

final class FakeSocket: ChannelSocket {
    let endpoint: Endpoint
    let toDevice = Pipe()
    let toHost = Pipe()

    init(_ endpoint: Endpoint) { self.endpoint = endpoint }

    func send(_ text: String) async throws { await toHost.push(text) }
    func receive() async throws -> String { try await toDevice.pop() }
    func ping() async throws {}
    func close(code: Int) {
        Task {
            await toDevice.close(code)
            await toHost.close(code)
        }
    }
}

private func object(_ text: String) -> [String: Any] {
    (try? JSONSerialization.jsonObject(with: Data(text.utf8)) as? [String: Any]) ?? [:]
}

private func text(_ obj: [String: Any]) -> String {
    String(decoding: (try? JSONSerialization.data(withJSONObject: obj)) ?? Data(), as: UTF8.self)
}

/// The host (or, for DO messages, the relay) on the far end of a fake socket.
struct HostSide {
    let socket: FakeSocket
    var sealer: RelayCrypto.FrameSealer?
    var opener: RelayCrypto.FrameOpener?

    init(_ socket: FakeSocket) { self.socket = socket }

    /// Next message that isn't a relay ping.
    func raw() async throws -> [String: Any] {
        while true {
            let o = object(try await socket.toHost.pop())
            if o["t"] as? String != "ping" { return o }
        }
    }

    func push(_ obj: [String: Any]) async { await socket.toDevice.push(text(obj)) }

    /// Verifies the device's hello and answers with a welcome signed by `hostKey`.
    @discardableResult
    mutating func accept(hostKey: Curve25519.Signing.PrivateKey = v.hostSign) async throws -> [String: Any] {
        let hello = try await raw()
        #expect(hello["t"] as? String == "hello")
        #expect(hello["v"] as? Int == 2)
        let dk = Data(base64URL: hello["dk"] as? String ?? "") ?? Data()
        let ekD = Data(base64URL: hello["ek"] as? String ?? "") ?? Data()
        let n = Data(base64URL: hello["n"] as? String ?? "") ?? Data()
        let cid = RelayCrypto.computerIdRaw(signKey: v.b64("keys", "hostSignPub"))
        let sig = Data(base64URL: hello["sig"] as? String ?? "") ?? Data()
        #expect(try Curve25519.Signing.PublicKey(rawRepresentation: dk)
            .isValidSignature(sig, for: RelayCrypto.hs1Input(cid: cid, dk: dk, ekD: ekD, n: n)))
        #expect(ekD.count == RelayCrypto.kemPublicCount)
        let (ct, ss) = try RelayCrypto.encapsulate(to: ekD)
        let th = RelayCrypto.transcriptHash(cid: cid, dk: dk, ekD: ekD, n: n, ct: ct)
        await push(["t": "welcome", "v": 2, "ct": ct.base64URL, "sig": try hostKey.signature(for: th).base64URL])
        let keys = RelayCrypto.channelKeys(sharedSecret: ss, transcriptHash: th)
        sealer = RelayCrypto.FrameSealer(key: keys.h2d)
        opener = RelayCrypto.FrameOpener(key: keys.d2h)
        return hello
    }

    /// Next inner message from the device.
    mutating func receive() async throws -> [String: Any] {
        while true {
            let f = try await raw()
            guard f["t"] as? String == "f", var o = opener else { continue }
            let c = (f["c"] as? NSNumber)?.uint64Value ?? .max
            let message = try o.open(c: c, d: Data(base64URL: f["d"] as? String ?? "") ?? Data())
            opener = o
            if let message { return (try JSONSerialization.jsonObject(with: message) as? [String: Any]) ?? [:] }
        }
    }

    mutating func send(_ inner: [String: Any]) async throws {
        guard var s = sealer else { return }
        for frame in try s.seal(try JSONSerialization.data(withJSONObject: inner)) {
            await push(["t": "f", "c": frame.c, "d": frame.d.base64URL])
        }
        sealer = s
    }
}

/// A dialer handing each new fake socket to the test.
private func fakeDialer() -> (Dialer, AsyncStream<FakeSocket>) {
    let (sockets, sink) = AsyncStream<FakeSocket>.makeStream()
    return ({ endpoint in
        let s = FakeSocket(endpoint)
        sink.yield(s)
        return s
    }, sockets)
}

/// These tests answer the handshake themselves. A direct address gets 1.5 s in the app; on a
/// busy runner the test is not scheduled in time, the attempt is cancelled, and the test waits
/// until its limit.
private func testChannel(_ computer: Computer, pairingCode: String? = nil, dial: @escaping Dialer) -> ChannelTransport {
    ChannelTransport(computer: computer, identity: v.identity, pairingCode: pairingCode, dial: dial,
                     directBudget: .seconds(20), watchesNetwork: false)
}

private func helloBody() -> [String: Any] { [
    "hostId": "h1", "name": "Studio", "version": "3.0.0", "os": "macos", "backends": [], "rev": 0,
    "computerId": v.str("keys", "computerId"), "signKey": v.str("keys", "hostSignPub"), "boxKey": v.str("keys", "hostBoxPub"),
    "urls": ["http://10.0.0.2:19222"], "cloud": "https://cloud.example.dev", "device": "macstudio",
] }

extension ChannelTransport {
    fileprivate func hasComputerObserver() -> Bool { !computerObservers.isEmpty }
}

private func waitFor(_ states: AsyncStream<LinkState>, _ match: (LinkState) -> Bool) async -> LinkState? {
    for await s in states where match(s) { return s }
    return nil
}

@Test(.timeLimit(.minutes(1))) func withNoRelayAnAddressFoundOnTheNetworkIsDialed() async throws {
    let (dial, sockets) = fakeDialer()
    var computer = v.computer
    computer.cloud = nil
    computer.urls = []
    let t = ChannelTransport(computer: computer, identity: v.identity, pairingCode: nil, dial: dial, watchesNetwork: false,
                             discovered: { _ in ["http://192.168.1.9:19222"] })
    await t.start()
    var socketIterator = sockets.makeAsyncIterator()
    let socket = try #require(await socketIterator.next())
    guard case let .direct(url) = socket.endpoint else { Issue.record("not direct"); return }
    #expect(url.absoluteString == "ws://192.168.1.9:19222/channel?v=1")
    await t.shutdown()
}

@Test(.timeLimit(.minutes(1))) func directChannelMultiplexesCallsAndStreams() async throws {
    let (dial, sockets) = fakeDialer()
    var computer = v.computer
    computer.boxKey = nil
    computer.urls = ["http://127.0.0.1:1"]
    let t = testChannel(computer, dial: dial)
    let a = t.states()
    let b = t.states()
    let updates = t.computerUpdates()
    await t.start()
    var socketIterator = sockets.makeAsyncIterator()
    let socket = try #require(await socketIterator.next())
    guard case let .direct(url) = socket.endpoint else { Issue.record("not direct"); return }
    #expect(url.absoluteString == "ws://127.0.0.1:1/channel?v=1")
    var host = HostSide(socket)
    let h = try await host.accept()
    #expect(h["pair"] == nil)

    // Every consumer sees the same state.
    #expect(await waitFor(a) { $0 == .ready(.direct) } == .ready(.direct))
    #expect(await waitFor(b) { $0 == .ready(.direct) } == .ready(.direct))

    // Sync shares the transport's hello. Both the store and the address observer get that one reply.
    let syncHello = Task { try await t.helloForSync() }
    let first = try await host.receive()
    #expect(first["m"] as? String == "hello")
    // Subscribe before answering. The merge is yielded once; a listener that
    // attaches after the actor has already applied hello never sees it, and the
    // test then sits until its time limit. On a busy runner that lost the race
    // every retry.
    let waiter = Task {
        var iterator = updates.makeAsyncIterator()
        return await iterator.next()
    }
    let subscribed = ContinuousClock.now + .seconds(5)
    while await !t.hasComputerObserver() {
        try #require(ContinuousClock.now < subscribed)
        await Task.yield()
    }
    try await host.send(["id": first["id"] ?? 0, "ok": helloBody()])
    let merged = try #require(await waiter.value)
    #expect(try JSONDecoder().decode(Hello.self, from: await syncHello.value).name == merged.name)
    #expect(merged.boxKey == v.str("keys", "hostBoxPub"))
    #expect(merged.urls == ["http://10.0.0.2:19222"])
    #expect(merged.cloud?.absoluteString == "https://cloud.example.dev")
    #expect(merged.device == "macstudio" && merged.name == "Studio")

    // Two calls in flight, answered out of order.
    async let usage = t.call("usage", body: Data(#"{"refresh":false}"#.utf8), timeout: 10)
    async let sync = t.call("sync", body: Data(#"{"since":7}"#.utf8), timeout: 10)
    let r1 = try await host.receive()
    let r2 = try await host.receive()
    #expect(r1["id"] as? Int != r2["id"] as? Int)
    for r in [r2, r1] { try await host.send(["id": r["id"] ?? 0, "ok": ["method": r["m"] ?? ""]]) }
    #expect(object(String(decoding: try await usage, as: UTF8.self))["method"] as? String == "usage")
    #expect(object(String(decoding: try await sync, as: UTF8.self))["method"] as? String == "sync")
    let syncBody = [r1, r2].first { $0["m"] as? String == "sync" }?["b"] as? [String: Any]
    #expect(syncBody?["since"] as? Int == 7)

    // Errors keep their HTTP status.
    let denied = Task { try await t.call("setScreenEnabled", body: Data(#"{"enabled":true}"#.utf8), timeout: 10) }
    let r3 = try await host.receive()
    try await host.send(["id": r3["id"] ?? 0, "err": ["status": 403, "message": "Only on the computer."]])
    await #expect(throws: HostError.http(403, "Only on the computer.")) { _ = try await denied.value }

    // A stream yields events until its consumer stops; the host is then told to cancel.
    let reader = Task {
        var got: [Data] = []
        for try await d in t.stream(.events(since: 5, client: "ios")) {
            got.append(d)
            if got.count == 2 { break }
        }
        return got
    }
    let sub = try await host.receive()
    #expect(sub["sub"] as? String == "events")
    #expect((sub["b"] as? [String: Any])?["since"] as? Int == 5)
    #expect((sub["b"] as? [String: Any])?["client"] as? String == "ios")
    try await host.send(["id": sub["id"] ?? 0, "ev": ["type": "hello", "hostId": "h1", "rev": 9]])
    try await host.send(["id": sub["id"] ?? 0, "ev": ["type": "resync"]])
    let got = try await reader.value
    #expect(got.count == 2 && object(String(decoding: got[1], as: UTF8.self))["type"] as? String == "resync")
    let cancel = try await host.receive()
    #expect(cancel["id"] as? Int == sub["id"] as? Int && cancel["cancel"] as? Bool == true)

    // Revoked: no retry.
    await socket.toDevice.close(4003)
    guard case .unauthorized = await waitFor(t.states(), { if case .unauthorized = $0 { true } else { false } }) else {
        Issue.record("expected unauthorized"); return
    }
    await #expect(throws: HostError.self) { _ = try await t.call("hello", body: Data(), timeout: 1) }
    await t.shutdown()
}

@Test(.timeLimit(.minutes(1))) func screenCandidateStreamIsBoundedAndCancelledOnOverflow() async throws {
    let (dial, sockets) = fakeDialer()
    var computer = v.computer
    computer.urls = ["http://127.0.0.1:1"]
    let t = testChannel(computer, dial: dial)
    await t.start()
    var it = sockets.makeAsyncIterator()
    var host = HostSide(try #require(await it.next()))
    try await host.accept()
    let hello = try await host.receive()
    try await host.send(["id": hello["id"] ?? 0, "ok": helloBody()])

    let candidates = t.stream(.screenCandidates("s"))
    let sub = try await host.receive()
    #expect(sub["sub"] as? String == "screenCandidates")
    #expect((sub["b"] as? [String: Any])?["session"] as? String == "s")
    // Nobody reads: one event past the buffer ends the stream and the host's subscription.
    for _ in 0...ScreenCandidate.maxCount + 2 {
        try await host.send(["id": sub["id"] ?? 0, "ev": ["type": "candidate"]])
    }
    let cancel = try await host.receive()
    #expect(cancel["id"] as? Int == sub["id"] as? Int && cancel["cancel"] as? Bool == true)
    var read = 0
    await #expect(throws: ScreenError.candidateOverflow) {
        for try await _ in candidates { read += 1 }
    }
    #expect(read == ScreenCandidate.maxCount + 2)
    await t.shutdown()
}

@Test(.timeLimit(.minutes(1))) func changedHostIdentityIsNotRetried() async throws {
    let (dial, sockets) = fakeDialer()
    var computer = v.computer
    computer.urls = ["http://127.0.0.1:1"]
    let t = testChannel(computer, dial: dial)
    await t.start()
    var it = sockets.makeAsyncIterator()
    var host = HostSide(try #require(await it.next()))
    try await host.accept(hostKey: Curve25519.Signing.PrivateKey())
    #expect(await t.settled(within: .seconds(5)) == .unauthorized(ChannelTransport.identityChanged))
    await t.shutdown()
}

/// With no relay after them, the direct addresses aren't cut at `directBudget`: a handshake a busy computer answers
/// late still connects (a signed-out pairing on a slow CI runner failed with "Can't reach your computer").
@Test(.timeLimit(.minutes(1))) func withNoRelayASlowHandshakeStillConnects() async throws {
    let (dial, sockets) = fakeDialer()
    var computer = v.computer
    computer.urls = ["http://192.168.1.20:19222"]
    computer.cloud = nil
    let t = ChannelTransport(computer: computer, identity: v.identity, pairingCode: nil, dial: dial,
                             directBudget: .milliseconds(50), watchesNetwork: false)
    await t.start()
    var it = sockets.makeAsyncIterator()
    var host = HostSide(try #require(await it.next()))
    // Well past the 50 ms budget, so a relay-backed computer would have given this address up.
    try await Task.sleep(for: .milliseconds(500)) // sleep-ok: the late answer under test, not a wait for an event.
    try await host.accept()
    #expect(await t.settled(within: .seconds(5)) == .ready(.direct))
    await t.shutdown()
}

@Test func onlyUnreachableIPv4LiteralsAreSkipped() throws {
    for host in ["10.0.0.1", "172.16.0.1", "172.31.255.255", "192.168.0.1", "100.64.0.1", "100.127.255.255"] {
        let url = try #require(URL(string: "ws://\(host)"))
        #expect(!ChannelTransport.canDial(url, cellular: true, tailscale: false))
        #expect(ChannelTransport.canDial(url, cellular: false, tailscale: true))
    }
    let vpn = try #require(URL(string: "ws://100.64.0.1"))
    #expect(!ChannelTransport.canDial(vpn, cellular: false, tailscale: false))
    #expect(ChannelTransport.canDial(vpn, cellular: true, tailscale: true))
    for host in ["100.63.255.255", "100.128.0.0", "172.15.0.1", "172.32.0.1", "host.example", "[::1]"] {
        let url = try #require(URL(string: "ws://\(host)"))
        #expect(ChannelTransport.canDial(url, cellular: true, tailscale: false))
    }
}

@Test(.timeLimit(.minutes(1))) func directCanStillWinAfterTheRelayStarts() async throws {
    let (dial, sockets) = fakeDialer()
    var computer = relayComputer()
    computer.urls = ["http://host.example"]
    computer.route = .automatic
    let t = testChannel(computer, dial: dial)
    await t.start()
    var it = sockets.makeAsyncIterator()
    var direct = HostSide(try #require(await it.next()))
    let relay = try #require(await it.next())
    guard case .relay = relay.endpoint else { Issue.record("expected the relay"); return }
    try await direct.accept()
    #expect(await t.settled(within: .seconds(5)) == .ready(.direct))
    await #expect(throws: SocketClosed.self) { _ = try await relay.receive() }
    await t.shutdown()
}

@Test(.timeLimit(.minutes(1))) func directRejectFallsBackToTheRelay() async throws {
    let (dial, sockets) = fakeDialer()
    var computer = v.computer
    computer.urls = ["http://192.168.1.20:19222"]
    computer.cloud = URL(string: "https://cloud.example.dev")
    let t = testChannel(computer, dial: dial)
    await t.start()
    let screenRoute = Task { try await t.screenRelayRequired() }
    var it = sockets.makeAsyncIterator()
    // Some other host now answers at the saved LAN address; its reject isn't signed.
    let stranger = HostSide(try #require(await it.next()))
    _ = try await stranger.raw()
    await stranger.push(["t": "reject", "code": "unauthorized"])
    let socket = try #require(await it.next())
    guard case .relay = socket.endpoint else { Issue.record("expected the relay"); return }
    var relay = HostSide(socket)
    await relay.push(["t": "presence", "online": true, "lastSeenAt": NSNull()])
    try await relay.accept()
    #expect(await t.settled(within: .seconds(5)) == .ready(.relay))
    #expect(try await screenRoute.value)
    #expect(await !t.isStopped)
    await t.shutdown()
}

@Test(.timeLimit(.minutes(1))) func routeOrderFollowsTheComputer() async throws {
    var computer = v.computer
    computer.urls = ["http://192.168.1.20:19222"]
    computer.cloud = URL(string: "https://cloud.example.dev")

    computer.route = .cloudflareFirst
    let (dial, sockets) = fakeDialer()
    let first = testChannel(computer, dial: dial)
    await first.start()
    var it = sockets.makeAsyncIterator()
    let socket = try #require(await it.next())
    guard case .relay = socket.endpoint else { Issue.record("Cloudflare first dials the relay first"); return }
    await first.shutdown()

    computer.route = .directOnly
    let (dial2, sockets2) = fakeDialer()
    let second = testChannel(computer, dial: dial2)
    await second.start()
    var it2 = sockets2.makeAsyncIterator()
    let stranger = HostSide(try #require(await it2.next()))
    _ = try await stranger.raw()
    await stranger.push(["t": "reject", "code": "unauthorized"])
    let retry = try #require(await it2.next())
    if case .relay = retry.endpoint { Issue.record("direct only never dials the relay") }
    await second.shutdown()
}

@Test(.timeLimit(.minutes(1))) func relayPresenceAndMailbox() async throws {
    let (dial, sockets) = fakeDialer()
    var computer = v.computer
    computer.urls = []
    computer.cloud = URL(string: "https://cloud.example.dev")
    let t = testChannel(computer, dial: dial)
    let mailbox = t.mailboxEvents()
    await t.start()
    var it = sockets.makeAsyncIterator()
    let socket = try #require(await it.next())
    guard case let .relay(request) = socket.endpoint else { Issue.record("not relay"); return }
    #expect(request.url?.absoluteString == "wss://cloud.example.dev/v1/relay/device/\(computer.id)?v=1")
    let sig = request.value(forHTTPHeaderField: "Codync-Sig") ?? ""
    #expect(sig.hasPrefix("v=1,kid=\(v.identity.publicKey),ts="))
    var relay = HostSide(socket)

    await relay.push(["t": "presence", "online": false, "lastSeenAt": 1_790_000_000_000])
    let seen = Date(milliseconds: 1_790_000_000_000)
    #expect(await t.settled(within: .seconds(5)) == .hostOffline(lastSeen: seen))
    await #expect(throws: HostError.computerOffline(lastSeen: seen)) { _ = try await t.call("hello", body: Data(), timeout: 1) }

    // The relay is waking it (a cloud computer asleep): still offline, the mailbox too, but on its way.
    await relay.push(["t": "presence", "online": false, "lastSeenAt": 1_790_000_000_000, "waking": 1_790_000_100_000])
    #expect(await waitFor(t.states()) { $0 == .hostOffline(lastSeen: seen, waking: true) } == .hostOffline(lastSeen: seen, waking: true))

    // Queue a message: it goes out sealed for the host's box key.
    let nonce = "3F2504E0-4F89-11D3-9A0C-0305E82C3301"
    async let queued: Void = t.enqueue(botId: "b1", text: "hi", clientNonce: nonce)
    let put = try await relay.raw()
    #expect(put["t"] as? String == "mbox.put" && put["nonce"] as? String == nonce)
    let blob = try #require(Data(base64URL: put["d"] as? String ?? ""))
    let kemCount = RelayCrypto.kemCiphertextCount
    let kct = Data(blob.prefix(kemCount)), mboxSig = blob.dropFirst(kemCount).prefix(64), ct = blob.dropFirst(kemCount + 64)
    let cid = RelayCrypto.computerIdRaw(signKey: v.b64("keys", "hostSignPub"))
    #expect(v.deviceSign.publicKey.isValidSignature(mboxSig, for: RelayCrypto.label("codync/mbox/v2") + cid + kct + ct))
    let key = RelayCrypto.mailboxKey(sharedSecret: try RelayCrypto.decapsulate(v.hostBox, kct), cid: cid,
                                     dk: v.b64("keys", "deviceSignPub"), hostBoxKey: v.b64("keys", "hostBoxPub"), kct: kct)
    let box = try ChaChaPoly.SealedBox(nonce: ChaChaPoly.Nonce(data: Data(count: 12)), ciphertext: ct.dropLast(16), tag: ct.suffix(16))
    let inner = object(String(decoding: try ChaChaPoly.open(box, using: key, authenticating: v.b64("keys", "deviceSignPub") + Data(nonce.utf8)), as: UTF8.self))
    #expect(inner["m"] as? String == "send")
    #expect((inner["b"] as? [String: Any])?["clientNonce"] as? String == nonce)
    #expect((inner["b"] as? [String: Any])?["text"] as? String == "hi")
    await relay.push(["t": "mbox.ok", "nonce": nonce, "state": "queued"])
    try await queued

    // The relay refusing says why.
    let refused = Task { try await t.enqueue(botId: "b1", text: "again", clientNonce: "n2") }
    _ = try await relay.raw()
    await relay.push(["t": "mbox.err", "nonce": "n2", "code": "full"])
    await #expect(throws: MailboxError.rejected("full")) { try await refused.value }

    async let listed = t.listQueued()
    #expect(try await relay.raw()["t"] as? String == "mbox.list")
    await relay.push(["t": "mbox.items", "items": [["nonce": nonce, "exp": 1, "state": "queued"]]])
    #expect(try await listed.map(\.nonce) == [nonce])

    async let cancelled = t.cancelQueued(clientNonce: nonce)
    #expect(try await relay.raw()["t"] as? String == "mbox.cancel")
    await relay.push(["t": "mbox.cancelled", "nonce": nonce])
    #expect(await cancelled == .cancelled)

    async let gone = t.cancelQueued(clientNonce: "n3")
    _ = try await relay.raw()
    await relay.push(["t": "mbox.gone", "nonce": "n3", "state": "delivering"])
    #expect(await gone == .delivering)

    await relay.push(["t": "mbox.expired", "nonce": "n4"])
    var events = mailbox.makeAsyncIterator()
    #expect(await events.next() == .expired(nonce: "n4"))

    // The host comes online: a fresh handshake through the relay.
    await relay.push(["t": "presence", "online": true, "lastSeenAt": nil as Int? as Any])
    try await relay.accept()
    #expect(await waitFor(t.states()) { $0 == .ready(.relay) } == .ready(.relay))
    await #expect(throws: MailboxError.self) {
        async let online: Void = t.enqueue(botId: "b1", text: "x", clientNonce: "n5")
        _ = try await relay.raw()
        await relay.push(["t": "mbox.err", "nonce": "n5", "code": "hostOnline"])
        try await online
    }
    await t.shutdown()
}

@Test(.timeLimit(.minutes(1))) func pairingSendsOnlyPairThenStopsOn4100() async throws {
    let (dial, sockets) = fakeDialer()
    var computer = v.computer
    computer.urls = ["http://127.0.0.1:1"]
    let code = v.str("pairing", "code")
    let t = testChannel(computer, pairingCode: code, dial: dial)
    await t.start()
    var it = sockets.makeAsyncIterator()
    let socket = try #require(await it.next())
    var host = HostSide(socket)
    let h = try await host.accept()
    #expect(h["pair"] as? Bool == true)
    async let paired = t.call("pair", body: Data(#"{"code":"\#(code)","name":"iPhone","platform":"ios"}"#.utf8), timeout: 10)
    let first = try await host.receive()
    #expect(first["m"] as? String == "pair")
    #expect((first["b"] as? [String: Any])?["code"] as? String == code)
    try await host.send(["id": first["id"] ?? 0, "ok": ["computerId": computer.id, "name": "Studio"]])
    #expect(object(String(decoding: try await paired, as: UTF8.self))["name"] as? String == "Studio")
    await socket.toDevice.close(4100)
    #expect(await waitFor(t.states()) { if case .failed = $0 { true } else { false } } == .failed("Paired."))
    await t.shutdown()
}

/// Pairing shows the account's certificate and claim; a computer in no account answers with the claim it
/// signed, which comes back as it was sent, for the cloud.
@Test(.timeLimit(.minutes(1))) func pairCarriesTheAccountProofAndReturnsTheSignedClaim() async throws {
    let (dial, sockets) = fakeDialer()
    var direct = v.computer
    direct.urls = ["http://127.0.0.1:1"]
    let computer = direct
    let certificate = DeviceCertificate(payload: #"{"v":1,"exp":1}"#, sig: "c2ln")
    async let paired = HostConnector.pair(Pairing(computer: computer, code: v.str("pairing", "code")), identity: v.identity,
                                          deviceName: "iPhone", platform: "ios", certificate: certificate,
                                          claim: CloudClaim(claimId: "clm_1", nonce: "n1"), dial: dial)
    var it = sockets.makeAsyncIterator()
    var host = HostSide(try #require(await it.next()))
    try await host.accept()
    let request = try await host.receive()
    let body = try #require(request["b"] as? [String: Any])
    #expect(body["certificate"] as? [String: String] == ["payload": certificate.payload, "sig": certificate.sig])
    #expect(body["claim"] as? [String: String] == ["claimId": "clm_1", "nonce": "n1"])
    let signed = ["computerId": computer.id, "signKey": computer.signKey, "version": "2.36.0", "sig": "s"]
    try await host.send(["id": request["id"] ?? 0, "ok": ["computerId": computer.id, "name": "Studio", "claim": signed]])
    let result = try await paired
    #expect(result.computer.name == "Studio")
    #expect(try JSONSerialization.jsonObject(with: try #require(result.claim)) as? [String: String] == signed)
}

@Test func lapsedLeaseIsRetriedNotARevocation() throws {
    let reject = { (code: String) in ChannelTransport.rejection(try ChannelTransport.decodeWire(#"{"t":"reject","code":"\#(code)"}"#)) }
    // The computer couldn't confirm the account's approval lately: the channel keeps trying.
    guard case .wait(.failed) = try reject("leaseExpired") else { Issue.record("expected a retrying failure"); return }
    guard case .stop(.unauthorized) = try reject("revoked") else { Issue.record("expected a revocation"); return }
}

// MARK: version refusals (docs/reference/compatibility.md)

private func relayComputer() -> Computer {
    var computer = v.computer
    computer.urls = []
    computer.cloud = URL(string: "https://cloud.example.dev")
    return computer
}

/// A host from before 2.58.1 can't read this hello: its `reject` names no version.
@Test(.timeLimit(.minutes(1))) func aHostTooOldForTheHandshakeAsksToUpdateItAndIsAskedAgain() async throws {
    let (dial, sockets) = fakeDialer()
    let t = testChannel(relayComputer(), dial: dial)
    await t.start()
    var it = sockets.makeAsyncIterator()
    let relay = HostSide(try #require(await it.next()))
    await relay.push(["t": "presence", "online": true, "lastSeenAt": NSNull()])
    let hello = try await relay.raw()
    #expect(hello["t"] as? String == "hello" && hello["v"] as? Int == 2)
    await relay.push(["t": "reject", "code": "unsupportedVersion", "message": "Update Codync on this computer."])
    let refused = LinkState.refused(.updateHost(version: nil, minimum: VersionMismatch.minHost))
    #expect(await t.settled(within: .seconds(5)) == refused)
    // The computer may be updated meanwhile: the same handshake is tried again, the notice showing.
    #expect(await !t.isStopped)
    await #expect(throws: HostError.versionRefused(.updateHost(version: nil, minimum: VersionMismatch.minHost))) {
        _ = try await t.call("hello", body: Data(), timeout: 1)
    }
    let again = HostSide(try #require(await it.next()))
    await again.push(["t": "presence", "online": true, "lastSeenAt": NSNull()])
    #expect(try await again.raw()["v"] as? Int == 2)
    #expect(await t.state == refused)
    await t.shutdown()
}

/// A newer host names its version and the oldest app it serves: this app has to update (and asks again meanwhile).
@Test(.timeLimit(.minutes(1))) func aHostNewerThanThisAppAsksToUpdateTheApp() async throws {
    let (dial, sockets) = fakeDialer()
    let t = testChannel(relayComputer(), dial: dial)
    await t.start()
    var it = sockets.makeAsyncIterator()
    let relay = HostSide(try #require(await it.next()))
    await relay.push(["t": "presence", "online": true, "lastSeenAt": NSNull()])
    _ = try await relay.raw()
    await relay.push(["t": "reject", "code": "unsupportedVersion", "message": "Update the app.", "version": "3.1.0", "minApp": "3.0.0"])
    // Tests run without an app version, which is never below `minApp`: the host's own version is the minimum.
    #expect(await t.settled(within: .seconds(5)) == .refused(.updateApp(minimum: "3.1.0")))
    #expect(await !t.isStopped)
    await t.shutdown()
}

/// A host that closes with 4400 and no `reject` predates the handshake it can't read.
@Test(.timeLimit(.minutes(1))) func closingWith4400AsksToUpdateTheComputer() async throws {
    let (dial, sockets) = fakeDialer()
    let t = testChannel(relayComputer(), dial: dial)
    await t.start()
    var it = sockets.makeAsyncIterator()
    let socket = try #require(await it.next())
    let relay = HostSide(socket)
    await relay.push(["t": "presence", "online": true, "lastSeenAt": NSNull()])
    _ = try await relay.raw()
    await socket.toDevice.close(4400)
    #expect(await t.settled(within: .seconds(5)) == .refused(.updateHost(version: nil, minimum: VersionMismatch.minHost)))
    await t.shutdown()
}

/// A direct-only cloud computer still surfaces a direct refusal and bare 4400 close instead of dropping them.
@Test(.timeLimit(.minutes(1))) func directOnlySurfacesVersionRefusalAndBare4400() async throws {
    var computer = v.computer
    computer.urls = ["http://127.0.0.1:1"]
    computer.cloud = URL(string: "https://cloud.example.dev")
    computer.route = .directOnly

    let (dial1, sockets1) = fakeDialer()
    let t1 = testChannel(computer, dial: dial1)
    await t1.start()
    var it1 = sockets1.makeAsyncIterator()
    let host1 = HostSide(try #require(await it1.next()))
    _ = try await host1.raw()
    await host1.push(["t": "reject", "code": "unsupportedVersion"])
    #expect(await t1.settled(within: .seconds(5)) == .refused(.updateHost(version: nil, minimum: VersionMismatch.minHost)))
    await t1.shutdown()

    let (dial2, sockets2) = fakeDialer()
    let t2 = testChannel(computer, dial: dial2)
    await t2.start()
    var it2 = sockets2.makeAsyncIterator()
    let socket2 = try #require(await it2.next())
    let host2 = HostSide(socket2)
    _ = try await host2.raw()
    await socket2.toDevice.close(4400)
    #expect(await t2.settled(within: .seconds(5)) == .refused(.updateHost(version: nil, minimum: VersionMismatch.minHost)))
    await t2.shutdown()
}

/// Pairing a computer too old for this app: update Codync on it, never a retry with another handshake.
@Test(.timeLimit(.minutes(1))) func pairingAComputerThatRefusesTheHandshakeAsksToUpdateIt() async throws {
    let (dial, sockets) = fakeDialer()
    var computer = v.computer
    computer.urls = ["http://127.0.0.1:1"]
    computer.cloud = nil
    let pairing = Pairing(computer: computer, code: v.str("pairing", "code"))
    let paired = Task {
        try await HostConnector.pair(pairing, identity: v.identity, deviceName: "iPhone", platform: "ios",
                                     certificate: nil, claim: nil, dial: dial)
    }
    var it = sockets.makeAsyncIterator()
    let host = HostSide(try #require(await it.next()))
    #expect(try await host.raw()["v"] as? Int == 2)
    await host.push(["t": "reject", "code": "unsupportedVersion"])
    await #expect(throws: Pairing.Problem.outdatedHost) { _ = try await paired.value }
}

@Test func unsupportedVersionRejectsPickTheUpdateNotice() throws {
    let reject = { (json: String) in ChannelTransport.rejection(try ChannelTransport.decodeWire(json)) }
    guard case .stop(.refused(.updateHost(nil, VersionMismatch.minHost))) = try reject(#"{"t":"reject","code":"unsupportedVersion"}"#) else {
        Issue.record("an old host's reject asks to update the computer"); return
    }
    guard case .stop(.refused(.updateApp("3.0.1"))) = try reject(#"{"t":"reject","code":"unsupportedVersion","version":"3.0.1","minApp":"3.0.0"}"#) else {
        Issue.record("a newer host's reject asks to update this app"); return
    }
}

/// A mailbox key pinned before 2.58.1 is classical: no mailbox until the next hello pins the X-Wing one.
@Test(.timeLimit(.minutes(1))) func aStoredClassicalBoxKeyIsNotPinned() async throws {
    var computer = relayComputer()
    computer.boxKey = Data(repeating: 9, count: 32).base64URL
    #expect(computer.mailboxKey == nil)
    // Decoded from what an older app saved, the computer itself stays as it was.
    let stored = try JSONDecoder().decode(Computer.self, from: try JSONEncoder().encode(computer))
    #expect(stored == computer && stored.mailboxKey == nil)

    let t = testChannel(computer, dial: { _ in throw HostError.unreachable })
    await #expect(throws: HostError.self) { try await t.enqueue(botId: "b1", text: "hi", clientNonce: "n") }
    // The hello's X-Wing key replaces it.
    var hello = try JSONDecoder().decode(Hello.self, from: JSONSerialization.data(withJSONObject: helloBody()))
    await t.merge(hello)
    #expect(await t.computer.mailboxKey == v.b64("keys", "hostBoxPub"))
    // A classical key from a hello is never pinned.
    hello.boxKey = Data(repeating: 7, count: 32).base64URL
    await t.merge(hello)
    #expect(await t.computer.boxKey == v.str("keys", "hostBoxPub"))
}
