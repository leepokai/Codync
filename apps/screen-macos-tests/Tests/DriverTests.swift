import Foundation
import Testing
@testable import ScreenLink

/// How the stand-in driver behaves.
private enum Mode: String {
    /// Answers every request.
    case answers
    /// Answers `tools/call` with a JSON-RPC error.
    case refuses
    /// Never answers `initialize`.
    case silent
    /// Answers `initialize` with a JSON-RPC error, and keeps running.
    case refusesHandshake
    /// Quits on its first `tools/call` (a marker file remembers it did), answers after that.
    case quitsOnce
}

/// A folder with a stand-in `cua-driver` speaking MCP on stdin/stdout. Each start writes its pid
/// to `pids`, one line per launch.
private struct StandIn {
    let folder: URL
    var executable: URL { folder.appending(path: "cua-driver") }
    var pidsFile: URL { folder.appending(path: "pids") }

    init(_ mode: Mode) throws {
        folder = FileManager.default.temporaryDirectory.appending(path: "codync-driver-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        // JSONSerialization escapes "/" as "\/", so methods are matched on their last word.
        let script = """
        #!/bin/bash
        MODE=\(mode.rawValue)
        DIR='\(folder.path)'
        echo $$ >> "$DIR/pids"
        answer() { printf '{"jsonrpc":"2.0","id":%s,"result":%s}\\n' "$1" "$2"; }
        while IFS= read -r line; do
          id=$(printf '%s' "$line" | sed -n 's/.*"id":\\([0-9]*\\).*/\\1/p')
          case "$line" in
            *'"method":"initialize"'*)
              [ "$MODE" = silent ] && continue
              if [ "$MODE" = refusesHandshake ]; then
                printf '{"jsonrpc":"2.0","id":%s,"error":{"code":-32603,"message":"no display"}}\\n' "$id"
                continue
              fi
              answer "$id" '{"protocolVersion":"2025-06-18"}' ;;
            *'list"'*) answer "$id" '{"tools":[{"name":"click"}]}' ;;
            *'call"'*)
              if [ "$MODE" = refuses ]; then
                printf '{"jsonrpc":"2.0","id":%s,"error":{"code":-32602,"message":"no such window"}}\\n' "$id"
              elif [ "$MODE" = quitsOnce ] && [ ! -e "$DIR/quit" ]; then
                touch "$DIR/quit"; exit 0
              else
                answer "$id" '{"content":[{"type":"text","text":"clicked"}]}'
              fi ;;
          esac
        done
        """
        try script.write(to: executable, atomically: true, encoding: .utf8)
        try FileManager.default.setAttributes([.posixPermissions: 0o755], ofItemAtPath: executable.path)
        // macOS checks a new executable on its first run, which can outlast a short startup deadline
        // on a loaded machine: pay that once here, with stdin closed so the script ends at once.
        let warmUp = Process()
        warmUp.executableURL = executable
        warmUp.standardInput = FileHandle.nullDevice
        try warmUp.run()
        warmUp.waitUntilExit()
        try FileManager.default.removeItem(at: pidsFile)
    }

    /// The pids of every stand-in started so far.
    var pids: [pid_t] {
        ((try? String(contentsOf: pidsFile, encoding: .utf8)) ?? "").split(separator: "\n").compactMap { pid_t($0) }
    }

    /// The stand-ins still running.
    var alive: [pid_t] { pids.filter { kill($0, 0) == 0 } }

    func remove() {
        for pid in pids { kill(pid, SIGKILL) }
        try? FileManager.default.removeItem(at: folder)
    }
}

@MainActor private func eventually(_ message: String, _ condition: () -> Bool) async throws {
    for _ in 0..<1000 {
        if condition() { return }
        try await Task.sleep(for: .milliseconds(5))
    }
    throw HelperError("driver check timed out: \(message)")
}

private func text(_ result: Any) -> String? {
    let content = (result as? [String: Any])?["content"] as? [[String: Any]]
    return content?.first?["text"] as? String
}

/// The driver starts once, finishes MCP's handshake, and each answer reaches the call it belongs to.
@Test @MainActor func callsAreRelayedToOneDriver() async throws {
    let standIn = try StandIn(.answers)
    defer { standIn.remove() }
    let driver = Driver(executable: standIn.executable)
    let tools = try await driver.tools()
    #expect(((tools as? [String: Any])?["tools"] as? [[String: Any]])?.first?["name"] as? String == "click")
    let calls = (1...2).map { x in Task { try await text(driver.call("click", arguments: ["x": x])) } }
    var answers: [String?] = []
    for call in calls { answers.append(try await call.value) }
    #expect(answers == ["clicked", "clicked"])
    #expect(standIn.pids.count == 1, "one driver serves every call")
}

/// A JSON-RPC error from the driver fails that call with the driver's message.
@Test @MainActor func aRefusedCallFailsWithTheDriversMessage() async throws {
    let standIn = try StandIn(.refuses)
    defer { standIn.remove() }
    let driver = Driver(executable: standIn.executable)
    do {
        _ = try await driver.call("click", arguments: [:])
        Issue.record("a refused call can't succeed")
    } catch {
        #expect(error.localizedDescription == "no such window")
    }
    #expect(standIn.pids.count == 1, "a refused call doesn't restart the driver")
}

/// A driver that never answers `initialize` is stopped at the deadline, and the next call starts a fresh one.
@Test @MainActor func aDriverThatNeverStartsIsStoppedAndRetried() async throws {
    let standIn = try StandIn(.silent)
    defer { standIn.remove() }
    let driver = Driver(executable: standIn.executable, startupDeadline: .milliseconds(300))
    for _ in 0..<2 {
        do {
            _ = try await driver.tools()
            Issue.record("a driver that never answered can't be used")
        } catch {
            #expect(error.localizedDescription == "The computer-use driver didn't start in time.")
        }
    }
    #expect(standIn.pids.count == 2, "one fresh driver per call")
    try await eventually("stalled drivers stopped") { standIn.alive.isEmpty }
}

/// A driver that refuses MCP's handshake is stopped, and the next call starts a fresh one.
@Test @MainActor func aDriverThatRefusesTheHandshakeIsStoppedAndRetried() async throws {
    let standIn = try StandIn(.refusesHandshake)
    defer { standIn.remove() }
    let driver = Driver(executable: standIn.executable)
    for _ in 0..<2 {
        do {
            _ = try await driver.tools()
            Issue.record("a driver that refused the handshake can't be used")
        } catch {
            #expect(error.localizedDescription == "no display")
        }
    }
    #expect(standIn.pids.count == 2, "one fresh driver per call")
    try await eventually("refused drivers stopped") { standIn.alive.isEmpty }
}

/// Calls that arrive while a stalled start is being failed never leave two drivers running.
@Test @MainActor func callsAroundAStalledStartLeaveNoStrayDriver() async throws {
    let standIn = try StandIn(.silent)
    defer { standIn.remove() }
    let driver = Driver(executable: standIn.executable, startupDeadline: .milliseconds(50))
    let calls = (0..<40).map { i in
        Task {
            try? await Task.sleep(for: .milliseconds(5 * i))
            _ = try? await driver.tools()
        }
    }
    for call in calls { await call.value }
    // Every start stalled; each was stopped, so none is left running behind the driver's back.
    try await eventually("every stalled driver stopped") { standIn.alive.isEmpty }
}

/// A driver that quits mid-call fails that call, and the next call starts it again.
@Test @MainActor func aDriverThatQuitsFailsItsCallAndRestarts() async throws {
    let standIn = try StandIn(.quitsOnce)
    defer { standIn.remove() }
    let driver = Driver(executable: standIn.executable)
    do {
        _ = try await driver.call("click", arguments: [:])
        Issue.record("a call whose driver quit can't succeed")
    } catch {
        #expect(error.localizedDescription == "The computer-use driver stopped.")
    }
    #expect(try await text(driver.call("click", arguments: [:])) == "clicked")
    #expect(standIn.pids.count == 2)
}

/// Without its executable, the driver can't start and says so.
@Test @MainActor func aMissingDriverSaysToReinstall() async throws {
    let driver = Driver(executable: URL(filePath: "/nonexistent/cua-driver"))
    do {
        _ = try await driver.tools()
        Issue.record("a missing driver can't answer")
    } catch {
        #expect(error.localizedDescription.contains("Reinstall Codync"))
    }
}
