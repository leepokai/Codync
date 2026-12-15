import Foundation

struct HelperError: LocalizedError {
    let errorDescription: String?
    init(_ message: String) { errorDescription = message }
}

/// JSON-RPC 2.0, one message per line, over the host's `~/.codync/screen.sock`.
/// The host sends requests; we answer them and send notifications. Reconnects forever, and talks
/// only to a host that passes `verify` (`PeerIdentity`): anything else is hung up on unread.
@MainActor
final class HostLink {
    typealias Handler = @MainActor (_ method: String, _ params: [String: Any]) async throws -> Any
    /// nil when the socket's peer may be the host, else why not.
    typealias Verify = @MainActor (_ fd: Int32) -> PeerRefusal?

    /// One connected socket: replies go to the socket their request came on, and the requests
    /// still running for it are cancelled when it closes.
    private final class Channel {
        let io: DispatchIO
        var running: [Int: Task<Void, Never>] = [:]
        var nextRequest = 0
        init(_ io: DispatchIO) { self.io = io }

        func close() {
            io.close(flags: .stop)
            for task in running.values { task.cancel() }
            running = [:]
        }
    }

    /// Answers the host's requests.
    var handler: Handler?
    private var channel: Channel?
    private let path: String
    private let verify: Verify
    private var reconnectTask: Task<Void, Never>?
    private var buffer = Data()
    private(set) var isConnected = false
    /// Hosts refused since the last report, told to the next host that passes.
    private(set) var refused: [PeerRefusal: Int] = [:]
    /// When each reason was last logged: a host that keeps failing the check (a Homebrew or
    /// `cargo run` host) is retried every 2 s, and logged only once per `refusalLogEvery`.
    private var refusalLogged: [PeerRefusal: ContinuousClock.Instant] = [:]
    static let refusalLogEvery: Duration = .seconds(600)
    /// Where refusals are logged (tests collect them).
    var log: @MainActor (String) -> Void = { NSLog("%@", $0) }
    /// Runs on every (re)connect: the host forgets us when we drop.
    var onConnect: (@MainActor () -> Void)?
    var onDisconnect: (@MainActor () -> Void)?

    /// The data folder's socket. `CODYNC_HOME` moves it only in debug builds: a release build
    /// never lets its environment point it at a socket somebody else chose.
    static var socketPath: String {
        let folder = Bundle.main.object(forInfoDictionaryKey: "CodyncDataFolder") as? String ?? ".codync"
        var base = NSHomeDirectory() + "/" + folder
        #if DEBUG
        if let home = ProcessInfo.processInfo.environment["CODYNC_HOME"] { base = home }
        #endif
        return base + "/screen.sock"
    }

    init(path: String? = nil, verify: @escaping Verify = PeerIdentity.checkHost) {
        self.path = path ?? Self.socketPath
        self.verify = verify
    }

    func start() {
        reconnectTask?.cancel()
        reconnectTask = nil
        guard channel == nil else { return }
        let fd = Self.connect(path)
        guard fd >= 0 else { return retry() }
        if let refusal = verify(fd) {
            close(fd)
            refused[refusal, default: 0] += 1
            logRefusal(refusal)
            return retry()
        }
        // A refusal after this host is the start of a new streak: log it at once.
        refusalLogged = [:]
        let io = DispatchIO(type: .stream, fileDescriptor: fd, queue: .main) { _ in close(fd) }
        io.setLimit(lowWater: 1)
        let c = Channel(io)
        channel = c
        isConnected = true
        buffer = Data()
        receive(on: c)
        reportRefusals()
        onConnect?()
    }

    func stop() {
        reconnectTask?.cancel()
        reconnectTask = nil
        if let c = channel {
            channel = nil
            c.close()
        }
        isConnected = false
        onDisconnect?()
    }

    /// A connected socket to `path`, or -1.
    private static func connect(_ path: String) -> Int32 {
        var addr = sockaddr_un()
        addr.sun_family = sa_family_t(AF_UNIX)
        guard path.utf8.count < MemoryLayout.size(ofValue: addr.sun_path) else { return -1 }
        withUnsafeMutableBytes(of: &addr.sun_path) { buf in
            buf.copyBytes(from: path.utf8)
            buf[path.utf8.count] = 0
        }
        let fd = socket(AF_UNIX, SOCK_STREAM, 0)
        guard fd >= 0 else { return -1 }
        var on: Int32 = 1
        setsockopt(fd, SOL_SOCKET, SO_NOSIGPIPE, &on, socklen_t(MemoryLayout<Int32>.size))
        let connected = withUnsafePointer(to: &addr) {
            $0.withMemoryRebound(to: sockaddr.self, capacity: 1) {
                Darwin.connect(fd, $0, socklen_t(MemoryLayout<sockaddr_un>.size)) == 0
            }
        }
        if connected { return fd }
        close(fd)
        return -1
    }

    /// The host isn't running (yet), or wasn't the host: try again shortly.
    private func retry() {
        reconnectTask = Task { [weak self] in
            do { try await Task.sleep(for: .seconds(2)) } catch { return }
            self?.start()
        }
    }

    private func drop(_ c: Channel) {
        guard c === channel else { return }
        isConnected = false
        onDisconnect?()
        channel = nil
        c.close()
        retry()
    }

    /// Logs the first refusal for each reason, then at most once per `refusalLogEvery`.
    private func logRefusal(_ reason: PeerRefusal) {
        let now = ContinuousClock.now
        if let last = refusalLogged[reason], now - last < Self.refusalLogEvery { return }
        refusalLogged[reason] = now
        let count = refused[reason] ?? 0
        log("Codync Screen: refused a process on screen.sock that isn't codync-host (\(reason.rawValue), \(count) since the last report)")
    }

    private func reportRefusals() {
        for (reason, count) in refused.sorted(by: { $0.key.rawValue < $1.key.rawValue }) {
            notify("refused", ["reason": reason.rawValue, "count": count])
        }
        refused = [:]
    }

    private func receive(on c: Channel) {
        c.io.read(offset: 0, length: Int.max, queue: .main) { [weak self] done, data, error in
            MainActor.assumeIsolated {
                guard let self, c === self.channel else { return }
                if let data, !data.isEmpty {
                    self.buffer.append(contentsOf: data)
                    self.drain(on: c)
                }
                // A read that ends, with or without an error, is the socket closing.
                if done { self.drop(c) }
            }
        }
    }

    private func drain(on c: Channel) {
        while let nl = buffer.firstIndex(of: 0x0A) {
            let line = buffer[buffer.startIndex..<nl]
            buffer.removeSubrange(buffer.startIndex...nl)
            guard let msg = (try? JSONSerialization.jsonObject(with: line)) as? [String: Any],
                  let method = msg["method"] as? String
            else { continue }
            let id = msg["id"].map { "\($0)" }
            let params = msg["params"] as? [String: Any] ?? [:]
            let key = c.nextRequest
            c.nextRequest += 1
            c.running[key] = Task {
                await self.run(method, params, id: id, on: c)
                c.running[key] = nil
            }
        }
    }

    private func run(_ method: String, _ params: [String: Any], id: String?, on c: Channel) async {
        guard c === channel, isConnected else { return }
        do {
            guard let handler else { throw HelperError("not ready") }
            let result = try await handler(method, params)
            guard c === channel, isConnected else { return }
            if let id { send(["jsonrpc": "2.0", "id": Int(id) ?? 0, "result": result]) }
        } catch {
            guard c === channel, isConnected else { return }
            if let id {
                send(["jsonrpc": "2.0", "id": Int(id) ?? 0, "error": ["code": -32000, "message": error.localizedDescription]])
            }
        }
    }

    func notify(_ method: String, _ params: [String: Any]) {
        send(["jsonrpc": "2.0", "method": method, "params": params])
    }

    private func send(_ msg: [String: Any]) {
        guard let c = channel, isConnected, var data = try? JSONSerialization.data(withJSONObject: msg) else { return }
        data.append(0x0A)
        let chunk = data.withUnsafeBytes { DispatchData(bytes: $0) }
        c.io.write(offset: 0, data: chunk, queue: .main) { [weak self] done, _, error in
            MainActor.assumeIsolated {
                if done, error != 0 { self?.drop(c) }
            }
        }
    }
}
