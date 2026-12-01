import Foundation

/// The bot's chat using its default project's agent settings (`CLAUDE.md`, `.mcp.json`, skills…), as the host says
/// in `Bot.projectSettings` (docs/features/project-agent-settings.md). Only the host and `setProjectSettings` change
/// it: `updateBot` ignores it.
public struct ProjectSettings: Codable, Hashable, Sendable {
    /// The default project the answer is for.
    public var project: String
    public var state: State
    /// The project's agent files, with what became of each.
    public var files: [ProjectSettingsFile]

    /// `ask` until the user answers the chat's offer, then `on` or `off`.
    public enum State: String, Codable, Sendable {
        case ask, on, off
        /// A state this version doesn't know.
        case unknown

        public init(from decoder: any Decoder) throws {
            self = Self(rawValue: try decoder.singleValueContainer().decode(String.self)) ?? .unknown
        }
    }

    public init(project: String, state: State, files: [ProjectSettingsFile] = []) {
        self.project = project
        self.state = state
        self.files = files
    }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        project = try c.decode(String.self, forKey: .project)
        state = (try? c.decodeIfPresent(State.self, forKey: .state)) ?? .unknown
        files = (try? c.decodeIfPresent([ProjectSettingsFile].self, forKey: .files)) ?? []
    }

    public var isOn: Bool { state == .on }
}

/// One of the project's agent files and what became of it in the bot's folder.
public struct ProjectSettingsFile: Codable, Hashable, Sendable, Identifiable {
    /// Relative to the project (`CLAUDE.md`, `.claude/skills/review`).
    public var path: String
    /// The agent that reads it: a backend id (`claude`, `codex`…).
    public var agent: String
    public var status: Status
    /// Where it is linked instead, when the bot has its own of the same name (layered).
    public var at: String?
    /// `.mcp.json`'s servers, as the session gets them.
    public var servers: [ProjectMcpServer]?
    /// `.mcp.json` couldn't be read.
    public var error: String?

    public var id: String { "\(agent):\(path)" }

    public enum Status: String, Codable, Sendable {
        /// Linked by the same name in the bot's folder.
        case linked
        /// Linked under the bot's own file of the same name (`at`).
        case layered
        /// Not used: the bot has its own.
        case kept
        /// Linked, but Codex doesn't trust the project, so it doesn't read it.
        case untrusted
        /// Its link couldn't be made (on Windows: links need Developer Mode).
        case failed
        /// A status this version doesn't know.
        case unknown

        public init(from decoder: any Decoder) throws {
            self = Self(rawValue: try decoder.singleValueContainer().decode(String.self)) ?? .unknown
        }
    }

    public init(path: String, agent: String, status: Status, at: String? = nil, servers: [ProjectMcpServer]? = nil,
                error: String? = nil) {
        self.path = path
        self.agent = agent
        self.status = status
        self.at = at
        self.servers = servers
        self.error = error
    }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        path = try c.decode(String.self, forKey: .path)
        agent = try c.decodeIfPresent(String.self, forKey: .agent) ?? ""
        status = (try? c.decodeIfPresent(Status.self, forKey: .status)) ?? .unknown
        at = try? c.decodeIfPresent(String.self, forKey: .at)
        servers = try? c.decodeIfPresent([ProjectMcpServer].self, forKey: .servers)
        error = try? c.decodeIfPresent(String.self, forKey: .error)
    }
}

/// A server of the project's `.mcp.json`: its name there, and the one the session knows it by.
public struct ProjectMcpServer: Codable, Hashable, Sendable {
    public var name: String
    /// `project-<name>` when the name was taken by one of Codync's or the bot's own.
    public var runsAs: String

    /// Renamed for the session.
    public var renamed: Bool { runsAs != name }

    enum CodingKeys: String, CodingKey {
        case name
        case runsAs = "as"
    }

    public init(name: String, runsAs: String? = nil) {
        self.name = name
        self.runsAs = runsAs ?? name
    }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        name = try c.decode(String.self, forKey: .name)
        runsAs = (try? c.decodeIfPresent(String.self, forKey: .runsAs)) ?? name
    }
}

/// What a project settings offer in the chat shows below its text.
public enum ProjectSettingsPrompt: Equatable, Sendable {
    /// Use project settings / Not now.
    case offer
    /// The user's answer, as a caption.
    case answered(on: Bool)
}

public extension EntryData {
    /// A project settings offer's part under its text, for `bot` (whose chat it is in): the two actions while the bot
    /// is still asked about that project and the notice isn't answered; the answer once it is; else nothing.
    func projectSettingsPrompt(bot: Bot?) -> ProjectSettingsPrompt? {
        guard let project = projectSettings else { return nil }
        switch projectSettingsAnswer {
        case "on": return .answered(on: true)
        case "off": return .answered(on: false)
        case nil: break
        default: return nil
        }
        guard let settings = bot?.projectSettings, settings.project == project, settings.state == .ask else { return nil }
        return .offer
    }
}
