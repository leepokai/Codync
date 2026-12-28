import CodyncKit
import Foundation
import Testing

struct AgentMcpTests {
    @Test func decodesServersAndFallsBackOnUnknownGroupOrState() throws {
        let json = """
        {
          "supported": true,
          "checkedAt": 1700000000000,
          "servers": [
            {"name": "claude.ai Gmail", "group": "account", "state": "connected", "detail": "https://gmail.example"},
            {"name": "broken", "group": "shared", "state": "failed", "detail": "npx", "reason": "timed out"},
            {"name": "future", "group": "orgManaged", "state": "reconnecting"}
          ]
        }
        """
        let decoded = try JSONDecoder().decode(AgentMcp.self, from: Data(json.utf8))
        #expect(decoded.supported == true)
        #expect(decoded.checkedAt == 1_700_000_000_000)
        #expect(decoded.servers(in: .account).map(\.name) == ["claude.ai Gmail"])
        #expect(decoded.servers(in: .shared).map(\.name) == ["broken", "future"])
        #expect(decoded.servers[1].reason == "timed out")
        #expect(decoded.servers[2].group == .shared)
        #expect(decoded.servers[2].state == .unchecked)
        #expect(decoded.servers[2].detail.isEmpty)
    }

    @Test func missingFieldsDecodeAsUnsupportedAndEmpty() throws {
        let decoded = try JSONDecoder().decode(AgentMcp.self, from: Data("{}".utf8))
        #expect(decoded.supported == false)
        #expect(decoded.checkedAt == 0)
        #expect(decoded.servers.isEmpty)
    }

    /// #596: the Agent pickers never call an installed agent "not installed".
    @Test func anAgentThatCannotRunSaysWhyInThePickers() throws {
        func name(_ rest: String) throws -> String {
            let json = #"{"id": "pi", "name": "Pi", "command": "", "installHint": "", "# + rest + "}"
            return try JSONDecoder().decode(Backend.self, from: Data(json.utf8)).pickerName
        }
        #expect(try name(#""available": true, "installed": true, "curated": true"#) == "Pi")
        #expect(try name(#""available": false, "installed": true, "curated": true, "node": "missing""#) == "Pi (needs Node.js)")
        #expect(try name(#""available": false, "installed": true, "curated": true"#) == "Pi (can't run yet)")
        #expect(try name(#""available": false, "installed": false, "curated": true, "node": "missing""#) == "Pi (not installed)")
        #expect(try name(#""available": false, "curated": false, "node": "missing""#) == "Pi (needs Node.js)")
        #expect(try name(#""available": false"#) == "Pi (not installed)")
    }

    @Test func backendSupportsAgentMcpDefaultsFalseForOlderHosts() throws {
        let older = """
        {"id": "claude", "name": "Claude Code", "available": true, "command": "claude", "installHint": ""}
        """
        let newer = """
        {"id": "claude", "name": "Claude Code", "available": true, "command": "claude", "installHint": "", "agentMcp": true}
        """
        #expect(try JSONDecoder().decode(Backend.self, from: Data(older.utf8)).supportsAgentMcp == false)
        #expect(try JSONDecoder().decode(Backend.self, from: Data(newer.utf8)).supportsAgentMcp == true)
    }
}
