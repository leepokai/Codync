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
    /// What it shows as inside its group (`review` for `.claude/skills/review`); the path from an older host.
    public var name: String
    /// The kind of setting it is, which group it shows in.
    public var category: Category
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

    /// Kept, untrusted, failed or unreadable: the user may want to look.
    public var hasProblem: Bool { [.kept, .untrusted, .failed].contains(status) || error != nil }

    /// The kind of agent setting a file is, in the order the groups show.
    public enum Category: String, Codable, Sendable, CaseIterable, Comparable {
        case instructions, settings, mcp, skills, agents, commands, rules
        /// A category this version doesn't know, or none (an older host): shown as Files.
        case unknown

        public init(from decoder: any Decoder) throws {
            self = Self(rawValue: try decoder.singleValueContainer().decode(String.self)) ?? .unknown
        }

        /// The group's title, an L10n key.
        public var title: String {
            switch self {
            case .instructions: "Instructions"
            case .settings: "Settings"
            case .mcp: "MCP servers"
            case .skills: "Skills"
            case .agents: "Subagents"
            case .commands: "Commands"
            case .rules: "Rules"
            case .unknown: "Files"
            }
        }

        private var order: Int { Self.allCases.firstIndex(of: self) ?? Self.allCases.count }

        public static func < (lhs: Self, rhs: Self) -> Bool { lhs.order < rhs.order }
    }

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

    public init(path: String, agent: String, status: Status, name: String? = nil, category: Category = .unknown,
                at: String? = nil, servers: [ProjectMcpServer]? = nil, error: String? = nil) {
        self.path = path
        self.name = name ?? path
        self.category = category
        self.agent = agent
        self.status = status
        self.at = at
        self.servers = servers
        self.error = error
    }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        path = try c.decode(String.self, forKey: .path)
        name = (try? c.decodeIfPresent(String.self, forKey: .name)) ?? path
        category = (try? c.decodeIfPresent(Category.self, forKey: .category)) ?? .unknown
        agent = try c.decodeIfPresent(String.self, forKey: .agent) ?? ""
        status = (try? c.decodeIfPresent(Status.self, forKey: .status)) ?? .unknown
        at = try? c.decodeIfPresent(String.self, forKey: .at)
        servers = try? c.decodeIfPresent([ProjectMcpServer].self, forKey: .servers)
        error = try? c.decodeIfPresent(String.self, forKey: .error)
    }
}

/// One agent's files of one category, under a foldable heading in Bot settings.
public struct ProjectSettingsGroup: Hashable, Sendable, Identifiable {
    public var agent: String
    public var category: ProjectSettingsFile.Category
    public var files: [ProjectSettingsFile]

    /// Stable across updates, so the user's fold or unfold sticks to it.
    public var id: String { "\(agent):\(category.rawValue)" }

    /// A file in it is kept, untrusted, failed or unreadable: it starts open, its summary in the attention color.
    public var hasProblem: Bool { files.contains(where: \.hasProblem) }

    /// How many of its files have each status ([`[ProjectSettingsFile].statusSummary`]).
    public var summary: [(key: String, count: Int)] { files.statusSummary }

    /// `groups` under their agents, each agent once, in the order the groups come.
    public static func byAgent(_ groups: [Self]) -> [(agent: String, groups: [Self])] {
        var agents: [(agent: String, groups: [Self])] = []
        for group in groups {
            if let last = agents.indices.last, agents[last].agent == group.agent {
                agents[last].groups.append(group)
            } else {
                agents.append((group.agent, [group]))
            }
        }
        return agents
    }
}

public extension [ProjectSettingsFile] {
    /// How many of these files have each status, as (L10n template with `{count}`, count), most problematic last;
    /// statuses no file has, and files whose status this version doesn't know, are left out. A group's summary, or a
    /// folded agent's.
    var statusSummary: [(key: String, count: Int)] {
        let phrases: [(ProjectSettingsFile.Status, String)] = [
            (.linked, "{count} linked"), (.layered, "{count} under the bot's own"), (.kept, "{count} not used"),
            (.untrusted, "{count} not trusted"), (.failed, "{count} couldn't link"),
        ]
        return phrases.compactMap { status, key in
            let count = self.count { $0.status == status }
            return count > 0 ? (key, count) : nil
        }
    }
}

public extension ProjectSettings {
    /// Past this many files the list gets a filter field.
    static let searchableAbove = 6

    /// Many enough files to offer a filter.
    var isSearchable: Bool { files.count > Self.searchableAbove }

    /// The filter that applies: `typed`, trimmed, while the field shows (none once a few files are left).
    func activeFilter(_ typed: String) -> String {
        isSearchable ? typed.trimmingCharacters(in: .whitespaces) : ""
    }

    /// The files by agent (in the order the host lists them), then by category in its fixed order; with a `filter`,
    /// only the files whose name or path contains it (any case), and no empty group.
    func groups(filter: String = "") -> [ProjectSettingsGroup] {
        let query = filter.trimmingCharacters(in: .whitespaces)
        let shown = query.isEmpty ? files : files.filter {
            $0.name.localizedCaseInsensitiveContains(query) || $0.path.localizedCaseInsensitiveContains(query)
        }
        var agents: [String] = []
        for file in shown where !agents.contains(file.agent) { agents.append(file.agent) }
        return agents.flatMap { agent in
            let mine = shown.filter { $0.agent == agent }
            return ProjectSettingsFile.Category.allCases.compactMap { category in
                let files = mine.filter { $0.category == category }
                return files.isEmpty ? nil : ProjectSettingsGroup(agent: agent, category: category, files: files)
            }
        }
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
