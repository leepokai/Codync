import Foundation

/// The computer-use driver bots act through (`cua-driver`, shipped in Contents/Helpers; see
/// `host/src/screen/cua.rs`). We spawn it ourselves, never through `open` or LaunchServices, so
/// macOS treats it as part of Codync Screen: it uses our Accessibility and Screen Recording
/// grants and never asks for its own. It runs in MCP's direct mode on its stdin/stdout, pipes only
/// we hold: no socket exists that another process of this user could use to act with our grants.
/// The host reaches it through us (`driverTools`, `driverCall`), and we talk only to the real host
/// (`HostLink`). It exits with us (its stdin closes).
@MainActor
final class Driver {
    private var process: Process?
    private var input: FileHandle?
    private var started: Task<Void, Error>?
    private var nextID = 1
    /// Calls waiting for their answer, which arrives as the JSON of MCP's `result` (Data crosses isolation; a dictionary can't).
    private var waiting: [Int: CheckedContinuation<Data, Error>] = [:]
    private var buffer = Data()
    /// The driver's executable: Codync Screen's `Contents/Helpers/cua-driver` (tests point it at a stand-in).
    private let executable: URL
    /// How long the driver gets to answer MCP's `initialize` before it's stopped and the next call retries.
    private let startupDeadline: Duration

    init(
        executable: URL = Bundle.main.bundleURL.appending(path: "Contents/Helpers/cua-driver"),
        startupDeadline: Duration = .seconds(15)
    ) {
        self.executable = executable
        self.startupDeadline = startupDeadline
    }

    /// The driver's MCP `tools/list` result.
    func tools() async throws -> Any {
        try await request("tools/list", [:])
    }

    /// The driver's MCP `tools/call` result for one tool.
    func call(_ name: String, arguments: Any) async throws -> Any {
        try await request("tools/call", ["name": name, "arguments": arguments])
    }

    private func request(_ method: String, _ params: [String: Any]) async throws -> [String: Any] {
        try await start()
        // The host that asked may have gone while the driver started: its click or text never runs.
        try Task.checkCancellation()
        return try await send(method, params)
    }

    /// Starts the driver and finishes MCP's handshake, once.
    private func start() async throws {
        if let started { return try await started.value }
        let task = Task { try await launch() }
        started = task
        do { try await task.value } catch {
            // A stalled start was already cleared (`ended`), and a newer call may have started the
            // driver again since: forgetting that one would leave a second driver running untracked.
            if started == task { started = nil }
            throw error
        }
    }

    private func launch() async throws {
        let exe = executable
        guard FileManager.default.isExecutableFile(atPath: exe.path) else {
            throw HelperError("The computer-use driver is missing from Codync Screen. Reinstall Codync.")
        }
        let p = Process()
        p.executableURL = exe
        p.arguments = ["mcp", "--direct", "--embedded"]
        var env = ProcessInfo.processInfo.environment
        env["CUA_DRIVER_EMBEDDED"] = "1"
        env["CUA_DRIVER_HOST_BUNDLE_ID"] = Bundle.main.bundleIdentifier ?? ""
        env["CUA_DRIVER_RS_TELEMETRY_ENABLED"] = "0"
        env["CUA_DRIVER_RS_UPDATE_CHECK"] = "0"
        p.environment = env
        let stdin = Pipe(), stdout = Pipe()
        p.standardInput = stdin
        p.standardOutput = stdout
        p.standardError = FileHandle.nullDevice
        p.terminationHandler = { [weak self] ended in
            Task { @MainActor in self?.ended(ended) }
        }
        stdout.fileHandleForReading.readabilityHandler = { [weak self] handle in
            let data = handle.availableData
            // The driver closed its output: a handler left in place is called again without end.
            guard !data.isEmpty else { return handle.readabilityHandler = nil }
            Task { @MainActor in self?.received(data, from: p) }
        }
        try p.run()
        process = p
        // A write after the driver quit fails instead of killing us with SIGPIPE.
        _ = fcntl(stdin.fileHandleForWriting.fileDescriptor, F_SETNOSIGPIPE, 1)
        input = stdin.fileHandleForWriting
        let deadline = startupDeadline
        // `send` below takes this id for `initialize` (nothing runs in between).
        let handshake = nextID
        let watchdog = Task { [weak self] in
            do { try await Task.sleep(for: deadline) } catch { return }
            // The driver answered `initialize` while this was waking up: it started in time.
            guard let self, !Task.isCancelled, self.waiting[handshake] != nil else { return }
            self.stalled(p)
        }
        defer { watchdog.cancel() }
        let info = Bundle.main.infoDictionary
        do {
            _ = try await send("initialize", [
                "protocolVersion": "2025-06-18",
                "capabilities": [String: Any](),
                "clientInfo": ["name": "codync-screen", "version": info?["CFBundleShortVersionString"] as? String ?? "0"],
            ])
            try write(["jsonrpc": "2.0", "method": "notifications/initialized"])
        } catch {
            // A driver that refused the handshake is still running: stop it before the next call starts another.
            if process === p {
                p.terminate()
                ended(p, reason: error.localizedDescription)
            }
            throw error
        }
    }

    private func send(_ method: String, _ params: [String: Any]) async throws -> [String: Any] {
        let id = nextID
        nextID += 1
        let result = try await withCheckedThrowingContinuation { (continuation: CheckedContinuation<Data, Error>) in
            waiting[id] = continuation
            do {
                try write(["jsonrpc": "2.0", "id": id, "method": method, "params": params])
            } catch {
                waiting.removeValue(forKey: id)?.resume(throwing: error)
            }
        }
        return (try JSONSerialization.jsonObject(with: result)) as? [String: Any] ?? [:]
    }

    private func write(_ message: [String: Any]) throws {
        guard let input else { throw HelperError("The computer-use driver isn't running.") }
        var line = try JSONSerialization.data(withJSONObject: message)
        line.append(0x0A)
        try input.write(contentsOf: line)
    }

    private func received(_ data: Data, from driver: Process) {
        // Output a stopped driver flushed late would otherwise land in its successor's buffer.
        guard !data.isEmpty, process === driver else { return }
        buffer.append(data)
        while let nl = buffer.firstIndex(of: 0x0A) {
            let line = buffer[buffer.startIndex..<nl]
            buffer.removeSubrange(buffer.startIndex...nl)
            guard let msg = (try? JSONSerialization.jsonObject(with: line)) as? [String: Any],
                  let id = (msg["id"] as? NSNumber)?.intValue, let waiter = waiting.removeValue(forKey: id)
            else { continue }
            if let error = msg["error"] as? [String: Any] {
                waiter.resume(throwing: HelperError(error["message"] as? String ?? "the computer-use driver refused the request"))
            } else {
                let result = msg["result"] as? [String: Any] ?? [:]
                waiter.resume(with: Result { try JSONSerialization.data(withJSONObject: result) })
            }
        }
    }

    /// The driver never finished starting: stop it, so its waiters fail and the next call starts it again.
    private func stalled(_ stalled: Process) {
        guard process === stalled else { return }
        stalled.terminate()
        ended(stalled, reason: "The computer-use driver didn't start in time.")
    }

    /// The driver quit: whatever waited on it fails, and the next call starts it again.
    private func ended(_ ended: Process, reason: String = "The computer-use driver stopped.") {
        guard process === ended else { return }
        process = nil
        input = nil
        started = nil
        buffer = Data()
        let failed = waiting
        waiting = [:]
        for waiter in failed.values { waiter.resume(throwing: HelperError(reason)) }
    }
}
