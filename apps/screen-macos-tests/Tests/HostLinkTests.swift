import Foundation
import Testing
@testable import ScreenLink

@MainActor private func eventually(_ message: String, _ condition: () -> Bool) async throws {
    for _ in 0..<1000 {
        if condition() { return }
        try await Task.sleep(for: .milliseconds(5))
    }
    throw HelperError("socket check timed out: \(message)")
}

/// A socket path short enough for `sun_path` (the per-user temporary folder's is too long).
private func socketPath() -> String {
    "/tmp/codync-hl-\(getpid())-\(UInt32.random(in: 0...UInt32.max)).sock"
}

/// Listens on a Unix socket the way codync-host does; one entry per accepted connection.
@MainActor private final class Host {
    final class Connection {
        let fd: Int32
        let io: DispatchIO
        var buffer = Data()
        var messages: [[String: Any]] = []
        var closed = false
        init(fd: Int32) {
            self.fd = fd
            io = DispatchIO(type: .stream, fileDescriptor: fd, queue: .main) { _ in close(fd) }
            io.setLimit(lowWater: 1)
        }
    }

    let path = socketPath()
    private let fd: Int32
    private let source: DispatchSourceRead
    private(set) var connections: [Connection] = []

    init() throws {
        let path = path
        unlink(path)
        let fd = socket(AF_UNIX, SOCK_STREAM, 0)
        self.fd = fd
        var addr = sockaddr_un()
        addr.sun_family = sa_family_t(AF_UNIX)
        withUnsafeMutableBytes(of: &addr.sun_path) { buf in
            buf.copyBytes(from: path.utf8)
            buf[path.utf8.count] = 0
        }
        let bound = withUnsafePointer(to: &addr) {
            $0.withMemoryRebound(to: sockaddr.self, capacity: 1) { bind(fd, $0, socklen_t(MemoryLayout<sockaddr_un>.size)) }
        }
        guard bound == 0, listen(fd, 8) == 0 else { throw HelperError("can't listen on \(path)") }
        source = DispatchSource.makeReadSource(fileDescriptor: fd, queue: .main)
        source.setEventHandler { [weak self] in
            MainActor.assumeIsolated { self?.accept() }
        }
        source.resume()
    }

    private func accept() {
        let client = Darwin.accept(fd, nil, nil)
        guard client >= 0 else { return }
        var on: Int32 = 1
        setsockopt(client, SOL_SOCKET, SO_NOSIGPIPE, &on, socklen_t(MemoryLayout<Int32>.size))
        let c = Connection(fd: client)
        connections.append(c)
        c.io.read(offset: 0, length: Int.max, queue: .main) { done, data, _ in
            MainActor.assumeIsolated {
                if let data { c.buffer.append(contentsOf: data) }
                while let nl = c.buffer.firstIndex(of: 0x0a) {
                    let line = c.buffer[c.buffer.startIndex..<nl]
                    c.buffer.removeSubrange(c.buffer.startIndex...nl)
                    if let msg = try? JSONSerialization.jsonObject(with: line) as? [String: Any] { c.messages.append(msg) }
                }
                if done { c.closed = true }
            }
        }
    }

    func send(_ method: String, on c: Connection) {
        let data = Data((#"{"id":1,"method":"\#(method)","params":{}}"# + "\n").utf8)
        c.io.write(offset: 0, data: data.withUnsafeBytes { DispatchData(bytes: $0) }, queue: .main) { _, _, _ in }
    }

    func drop(_ c: Connection) {
        c.io.close(flags: .stop)
    }

    func stop() {
        source.cancel()
        close(fd)
        for c in connections { c.io.close(flags: .stop) }
        unlink(path)
    }
}

@Test(arguments: [false, true]) @MainActor func oldSocketRepliesCannotAnswerANewerConnectionsRequest(throwsError: Bool) async throws {
    let host = try Host()
    defer { host.stop() }
    let link = HostLink(path: host.path, verify: { _ in nil })
    defer { link.stop() }
    var pending: CheckedContinuation<Void, Never>?
    var resumed = false
    link.handler = { method, _ in
        if method == "old" {
            await withCheckedContinuation { pending = $0 }
            resumed = true
            if throwsError { throw HelperError("old socket failure") }
        }
        return ["method": method]
    }
    link.start()
    try await eventually("first connection ready") { host.connections.count == 1 && link.isConnected }
    host.send("old", on: host.connections[0])
    try await eventually("first handler suspended") { pending != nil }
    host.drop(host.connections[0])
    try await eventually("replacement connection ready") { host.connections.count == 2 && link.isConnected }
    let replacement = host.connections[1]
    host.send("new", on: replacement)
    try await eventually("replacement reply received") { replacement.messages.count == 1 }
    pending?.resume()
    pending = nil
    try await eventually("first handler resumed") { resumed }
    try await Task.sleep(for: .milliseconds(100))
    #expect(replacement.messages.count == 1, "the old handler must not reuse its request ID on the new socket")
    #expect((replacement.messages.first?["result"] as? [String: String])?["method"] == "new")
}

/// A request still running when its host hangs up is cancelled, so a delayed action (a driver
/// call waiting for the driver to start) never runs for a host that's gone.
@Test @MainActor func aRequestStillRunningWhenTheHostHangsUpIsCancelled() async throws {
    let host = try Host()
    defer { host.stop() }
    let link = HostLink(path: host.path, verify: { _ in nil })
    defer { link.stop() }
    var started = false
    var cancelled: Bool?
    link.handler = { _, _ in
        started = true
        try? await Task.sleep(for: .seconds(30))
        cancelled = Task.isCancelled
        return [String: Any]()
    }
    link.start()
    try await eventually("connected") { host.connections.count == 1 && link.isConnected }
    host.send("driverCall", on: host.connections[0])
    try await eventually("handler running") { started }
    host.drop(host.connections[0])
    try await eventually("handler cancelled") { cancelled != nil }
    #expect(cancelled == true)
}

/// A host that keeps failing the check is retried every 2 s but logged once, while every refusal is counted.
@Test @MainActor func aRepeatedRefusalIsLoggedOnce() async throws {
    let host = try Host()
    defer { host.stop() }
    let link = HostLink(path: host.path, verify: { _ in .wrongSignature })
    defer { link.stop() }
    var logged: [String] = []
    link.log = { logged.append($0) }
    for _ in 0..<5 { link.start() }
    #expect(link.refused == [.wrongSignature: 5])
    #expect(logged.count == 1)
    #expect(logged.first?.contains("wrong_signature") == true)
}

/// A refusal after a host that passed starts a new streak, logged at once.
@Test @MainActor func aRefusalAfterAGoodHostIsLoggedAgain() async throws {
    let host = try Host()
    defer { host.stop() }
    let verdict = HostVerdict()
    let link = HostLink(path: host.path, verify: { _ in verdict.passes ? nil : .wrongSignature })
    defer { link.stop() }
    var logged: [String] = []
    link.log = { logged.append($0) }
    link.start()
    link.start()
    #expect(logged.count == 1)
    verdict.passes = true
    link.start()
    #expect(link.isConnected)
    link.stop()
    verdict.passes = false
    link.start()
    #expect(logged.count == 2)
}

/// Whether the stand-in host passes the check, changed by a test while its link holds the check.
@MainActor private final class HostVerdict {
    var passes = false
}

/// A listener that isn't the host gets hung up on unread, and the real host hears about it.
@Test @MainActor func aListenerThatFailsTheCheckIsRefusedAndReported() async throws {
    let host = try Host()
    defer { host.stop() }
    var checks = 0
    let link = HostLink(path: host.path, verify: { _ in
        checks += 1
        return checks == 1 ? .wrongSignature : nil
    })
    defer { link.stop() }
    var asked: [String] = []
    link.handler = { method, _ in
        asked.append(method)
        return [String: Any]()
    }
    link.start()
    #expect(!link.isConnected)
    #expect(link.refused == [.wrongSignature: 1])
    try await eventually("the impostor's socket closed") { host.connections.first?.closed == true }
    try await eventually("reconnected to the real host") { host.connections.count == 2 && link.isConnected }
    let real = host.connections[1]
    try await eventually("refusal reported") { !real.messages.isEmpty }
    #expect(real.messages[0]["method"] as? String == "refused")
    #expect((real.messages[0]["params"] as? [String: Any])?["reason"] as? String == "wrong_signature")
    #expect(asked.isEmpty, "nothing the refused listener sent may run")
    #expect(link.refused.isEmpty)
}

/// The real check, on another process of this user: `nc`, Apple-signed, meets `anchor apple`
/// and is refused as codync-host. So is this test process itself.
@Test @MainActor func onlyCodyncHostPassesThePeerCheck() async throws {
    let path = socketPath()
    unlink(path)
    defer { unlink(path) }
    let server = socket(AF_UNIX, SOCK_STREAM, 0)
    defer { close(server) }
    var addr = sockaddr_un()
    addr.sun_family = sa_family_t(AF_UNIX)
    withUnsafeMutableBytes(of: &addr.sun_path) { buf in
        buf.copyBytes(from: path.utf8)
        buf[path.utf8.count] = 0
    }
    let bound = withUnsafePointer(to: &addr) {
        $0.withMemoryRebound(to: sockaddr.self, capacity: 1) { bind(server, $0, socklen_t(MemoryLayout<sockaddr_un>.size)) }
    }
    #expect(bound == 0 && listen(server, 1) == 0)
    let nc = Process()
    nc.executableURL = URL(fileURLWithPath: "/usr/bin/nc")
    nc.arguments = ["-U", path]
    nc.standardInput = Pipe()
    nc.standardOutput = FileHandle.nullDevice
    try nc.run()
    defer { nc.terminate() }
    let peer = accept(server, nil, nil)
    defer { close(peer) }
    #expect(PeerIdentity.check(peer, meets: "anchor apple") == nil)
    #expect(PeerIdentity.check(peer, meets: PeerIdentity.hostRequirement(team: "7FUM8A8H72")) == .wrongSignature)

    var pair: [Int32] = [0, 0]
    #expect(socketpair(AF_UNIX, SOCK_STREAM, 0, &pair) == 0)
    defer { close(pair[0]); close(pair[1]) }
    #expect(PeerIdentity.check(pair[0], meets: PeerIdentity.hostRequirement(team: "7FUM8A8H72")) == .wrongSignature)
    #expect(PeerIdentity.checkHost(pair[0]) != nil, "a build without its team refuses every host")
}
