import Foundation

/// What `agentMcp` answers for one agent and login: the MCP servers that login reaches and how each one stands.
public struct AgentMcp: Decodable, Sendable, Equatable {
    public var supported: Bool
    /// When the host last read them (ms since the epoch).
    public var checkedAt: Int64
    public var servers: [AgentMcpServer]

    public init(supported: Bool, checkedAt: Int64 = 0, servers: [AgentMcpServer] = []) {
        self.supported = supported
        self.checkedAt = checkedAt
        self.servers = servers
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        supported = (try? c.decodeIfPresent(Bool.self, forKey: .supported)) ?? false
        checkedAt = (try? c.decodeIfPresent(Int64.self, forKey: .checkedAt)) ?? 0
        servers = (try? c.decodeIfPresent([AgentMcpServer].self, forKey: .servers)) ?? []
    }

    private enum CodingKeys: String, CodingKey { case supported, checkedAt, servers }

    /// The servers of `group`, in the order the host sent them.
    public func servers(in group: AgentMcpServer.Group) -> [AgentMcpServer] { servers.filter { $0.group == group } }
}

public struct AgentMcpServer: Decodable, Sendable, Equatable, Identifiable {
    /// Where the server comes from: the login's own account, or the setup every login shares.
    public enum Group: String, Sendable { case account, shared }
    public enum State: String, Sendable { case connected, needsAuth, failed, unchecked, disabled }

    public var name: String
    public var group: Group
    public var state: State
    public var detail: String
    /// Why it failed, when the host knows.
    public var reason: String?
    public var id: String { "\(group.rawValue)/\(name)" }

    public init(name: String, group: Group, state: State, detail: String = "", reason: String? = nil) {
        self.name = name
        self.group = group
        self.state = state
        self.detail = detail
        self.reason = reason
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        name = try c.decode(String.self, forKey: .name)
        // A value a newer host adds still reads: a server in the shared setup that wasn't checked.
        group = (try? c.decodeIfPresent(String.self, forKey: .group)).flatMap(Group.init) ?? .shared
        state = (try? c.decodeIfPresent(String.self, forKey: .state)).flatMap(State.init) ?? .unchecked
        detail = (try? c.decodeIfPresent(String.self, forKey: .detail)) ?? ""
        reason = try? c.decodeIfPresent(String.self, forKey: .reason)
    }

    private enum CodingKeys: String, CodingKey { case name, group, state, detail, reason }
}
