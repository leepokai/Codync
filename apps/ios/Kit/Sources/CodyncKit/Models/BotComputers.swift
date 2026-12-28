import Foundation

/// The other computers a bot could use, as its Computer page lists them (`botComputers`): each of the user's other
/// computers in this computer's networks, what it lets the bot do and what the bot runs there. The grants live on
/// those computers; the host asks them and answers ([remote computers](docs/features/remote-computers.md)).
public struct BotComputers: Decodable, Equatable, Sendable {
    /// This computer is in a network: without one its bots can't work on other computers.
    public var inNetwork: Bool
    /// This computer is a cloud computer, as it says; the account's own list says it too.
    public var cloud: Bool
    public var computers: [BotComputer]

    public init(inNetwork: Bool, cloud: Bool = false, computers: [BotComputer]) {
        self.inNetwork = inNetwork
        self.cloud = cloud
        self.computers = computers
    }

    /// Lenient: a row this app can't read is left out rather than failing the list.
    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        inNetwork = (try? c.decodeIfPresent(Bool.self, forKey: .inNetwork)) ?? false
        cloud = (try? c.decodeIfPresent(Bool.self, forKey: .cloud)) ?? false
        computers = ((try? c.decodeIfPresent([Lenient<BotComputer>].self, forKey: .computers)) ?? []).compactMap(\.value)
    }

    private enum CodingKeys: String, CodingKey { case inNetwork, cloud, computers }

    /// The computers a thread's folder may be on: those that let the bot work in their files.
    public var withFiles: [BotComputer] { computers.filter { $0.allowed?.files == true } }

    /// What to know before a bot on cloud computer `home` gets access to another computer, in the words of that
    /// computer's own Allow card; `provider`: who runs it, when the account's list says.
    public static func cloudWarning(home: String, provider: String?) -> String {
        guard let provider else {
            return L10n.fill(L10n.tr("{computer} is a cloud computer. Its provider could use this access too, not only your bot: allow it only if you trust them."),
                             ["computer": home])
        }
        return L10n.fill(L10n.tr("{computer} is a cloud computer at {provider}. {provider} could use this access too, not only your bot: allow it only if you trust them."),
                         ["computer": home, "provider": provider])
    }
}

/// Where the Computer page's Other computers stand.
public enum OtherComputersState: Equatable, Sendable {
    case loading
    /// A host from before remote computers ("unknown method"): the section isn't shown.
    case unsupported
    /// The host's own words.
    case failed(String)
    case loaded(BotComputers)

    /// A list that couldn't be read, by why.
    public static func failure(_ message: String) -> Self {
        message.localizedCaseInsensitiveContains("unknown method") ? .unsupported : .failed(message)
    }
}

/// Whether the bot's commands on that computer run in its sandbox: on unless the user turned it off there.
public enum RemoteSandbox: String, Codable, Hashable, Sendable {
    case on, off
}

/// Whether a computer can run the sandbox at all, as it says (an older one doesn't, and can't take the switch).
public enum SandboxSupport: String, Decodable, Sendable {
    case full, partial, unsupported
}

/// What a computer lets the bot do there, or what the bot asked it for (`allowed`, `pending`).
public struct RemoteGrant: Codable, Hashable, Sendable {
    public enum Kind: String, CaseIterable, Sendable {
        case files, shell, screen
    }

    public var files: Bool
    public var shell: Bool
    public var screen: Bool
    public var sandbox: RemoteSandbox
    public var folders: [String]

    public init(files: Bool = false, shell: Bool = false, screen: Bool = false, sandbox: RemoteSandbox = .on,
                folders: [String] = []) {
        self.files = files
        self.shell = shell
        self.screen = screen
        self.sandbox = sandbox
        self.folders = folders
    }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        files = (try? c.decodeIfPresent(Bool.self, forKey: .files)) ?? false
        shell = (try? c.decodeIfPresent(Bool.self, forKey: .shell)) ?? false
        screen = (try? c.decodeIfPresent(Bool.self, forKey: .screen)) ?? false
        // Left out by an older computer, which always sandboxes where it can.
        sandbox = (try? c.decodeIfPresent(RemoteSandbox.self, forKey: .sandbox)) ?? .on
        folders = (try? c.decodeIfPresent([String].self, forKey: .folders)) ?? []
    }

    public subscript(kind: Kind) -> Bool {
        switch kind {
        case .files: files
        case .shell: shell
        case .screen: screen
        }
    }
}

/// Whether a computer can serve remote work, as far as this computer knows. One a newer host names reads as away:
/// shown, never changed.
public enum ComputerReach: String, Sendable {
    case ready, tooOld, away
}

/// A command the bot runs on that computer (its `jobs` there).
public struct RemoteJob: Decodable, Hashable, Identifiable, Sendable {
    public var id: String
    public var command: String
    public var cwd: String
    public var running: Bool
    /// When it started (ms); nil when that computer didn't say.
    public var started: Int64?
    public var exitCode: Int?

    public init(id: String, command: String, cwd: String = "", running: Bool = true, started: Int64? = nil, exitCode: Int? = nil) {
        self.id = id
        self.command = command
        self.cwd = cwd
        self.running = running
        self.started = started
        self.exitCode = exitCode
    }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(String.self, forKey: .job)
        command = (try? c.decodeIfPresent(String.self, forKey: .command)) ?? ""
        cwd = (try? c.decodeIfPresent(String.self, forKey: .cwd)) ?? ""
        running = (try? c.decodeIfPresent(Bool.self, forKey: .running)) ?? false
        started = try? c.decodeIfPresent(Int64.self, forKey: .started)
        exitCode = try? c.decodeIfPresent(Int.self, forKey: .exitCode)
    }

    private enum CodingKeys: String, CodingKey { case job, command, cwd, running, started, exitCode }
}

/// One of the bot's other computers: a row of its Computer page.
public struct BotComputer: Decodable, Hashable, Identifiable, Sendable {
    /// How the row reads beside the computer's name.
    public enum Status: Equatable, Sendable {
        case online
        /// It didn't answer; `since` is when it last did, nil when it never has.
        case away(since: Date?)
        /// Its Codync can't serve remote work: the row is disabled with the reason.
        case tooOld
    }

    /// The name a tool's `computer` takes (`vps`, or `vps.home` where two networks have one).
    public var computer: String
    public var computerId: String
    public var network: String
    public var online: Bool
    public var reach: ComputerReach
    public var allowed: RemoteGrant?
    /// Asked for there, waiting for someone to allow it on that computer.
    public var pending: RemoteGrant?
    /// Its screen can be used now (its own computer access is set up).
    public var computerUse: Bool
    /// Whether it can run the sandbox; nil from a computer too old to say.
    public var sandboxSupport: SandboxSupport?
    /// What its sandbox doesn't hold there, or why it can't run one (the host's words).
    public var sandboxGaps: String
    public var os: String
    public var version: String
    /// When it last answered (ms), 0 never.
    public var answeredAt: Int64
    /// What the bot runs there; empty when it runs nothing or the computer wasn't asked.
    public var jobs: [RemoteJob]

    public var id: String { computerId.isEmpty ? computer : computerId }

    public init(computer: String, computerId: String = "", network: String = "", online: Bool = true, reach: ComputerReach = .ready,
                allowed: RemoteGrant? = nil, pending: RemoteGrant? = nil, computerUse: Bool = false,
                sandboxSupport: SandboxSupport? = .full, sandboxGaps: String = "", os: String = "",
                version: String = "", answeredAt: Int64 = 0, jobs: [RemoteJob] = []) {
        self.computer = computer
        self.computerId = computerId
        self.network = network
        self.online = online
        self.reach = reach
        self.allowed = allowed
        self.pending = pending
        self.computerUse = computerUse
        self.sandboxSupport = sandboxSupport
        self.sandboxGaps = sandboxGaps
        self.os = os
        self.version = version
        self.answeredAt = answeredAt
        self.jobs = jobs
    }

    /// Lenient, but for its name: a row without one says nothing to show.
    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        computer = try c.decode(String.self, forKey: .computer)
        computerId = (try? c.decodeIfPresent(String.self, forKey: .computerId)) ?? ""
        network = (try? c.decodeIfPresent(String.self, forKey: .network)) ?? ""
        online = (try? c.decodeIfPresent(Bool.self, forKey: .online)) ?? false
        let reach = (try? c.decodeIfPresent(String.self, forKey: .reach)) ?? ComputerReach.ready.rawValue
        self.reach = ComputerReach(rawValue: reach) ?? .away
        allowed = try? c.decodeIfPresent(RemoteGrant.self, forKey: .allowed)
        pending = try? c.decodeIfPresent(RemoteGrant.self, forKey: .pending)
        computerUse = (try? c.decodeIfPresent(Bool.self, forKey: .computerUse)) ?? false
        sandboxSupport = (try? c.decodeIfPresent(SandboxSupport.self, forKey: .sandboxSupport)) ?? nil
        sandboxGaps = (try? c.decodeIfPresent(String.self, forKey: .sandboxGaps)) ?? ""
        os = (try? c.decodeIfPresent(String.self, forKey: .os)) ?? ""
        version = (try? c.decodeIfPresent(String.self, forKey: .version)) ?? ""
        answeredAt = (try? c.decodeIfPresent(Int64.self, forKey: .answeredAt)) ?? 0
        jobs = ((try? c.decodeIfPresent([Lenient<RemoteJob>].self, forKey: .jobs)) ?? []).compactMap(\.value)
    }

    private enum CodingKeys: String, CodingKey {
        case computer, computerId, network, online, reach, allowed, pending, computerUse, sandboxSupport, sandboxGaps, os,
             version, answeredAt, jobs
    }

    /// Its switch: on while it allows the bot something or the bot asked it for something.
    public var isOn: Bool { allowed != nil || pending != nil }

    /// What its toggles and folders show: what the bot asked for while that waits, else what it has.
    public var shown: RemoteGrant? { pending ?? allowed }

    /// Asked for more than it has: "Waiting for Allow on vps" until someone allows it there.
    public var waitsForAllow: Bool { pending != nil }

    public var status: Status {
        if reach == .tooOld { return .tooOld }
        if online && reach == .ready { return .online }
        return .away(since: answeredAt > 0 ? Date(timeIntervalSince1970: TimeInterval(answeredAt) / 1000) : nil)
    }

    /// Its switch and toggles change only while it answers; an away row is read only, a too old one disabled.
    public var editable: Bool { status == .online }

    /// Whether a toggle can be turned on from here: Use the computer only where that computer's screen can be used.
    public func canRaise(_ kind: RemoteGrant.Kind) -> Bool {
        kind != .screen || computerUse
    }

    /// Whether its Sandbox switch shows: Shell is on and that computer can run the sandbox and says so.
    public var hasSandboxSwitch: Bool {
        shown?.shell == true && (sandboxSupport == .full || sandboxSupport == .partial)
    }

    /// Shell is on there and that computer can't run the sandbox: its commands run as they are.
    public var runsUnsandboxed: Bool { shown?.shell == true && sandboxSupport == .unsupported }

    /// The jobs still running, for its Now list.
    public var running: [RemoteJob] { jobs.filter(\.running) }
}

/// A change to one of the bot's computers (`setBotComputer`): only the keys that change are sent, the host keeps the
/// rest. Raising a toggle (or turning the switch on) asks that computer, which waits for its Allow; lowering applies
/// at once. Shell needing Files is the host's rule, not repeated here.
public struct BotComputerChange: Encodable, Equatable, Sendable {
    public var botId: String
    public var computer: String
    public var on: Bool
    public var files: Bool?
    public var shell: Bool?
    public var screen: Bool?
    public var sandbox: RemoteSandbox?
    /// The whole list, when it changes.
    public var folders: [String]?

    public init(botId: String, computer: String, on: Bool, files: Bool? = nil, shell: Bool? = nil, screen: Bool? = nil,
                sandbox: RemoteSandbox? = nil, folders: [String]? = nil) {
        self.botId = botId
        self.computer = computer
        self.on = on
        self.files = files
        self.shell = shell
        self.screen = screen
        self.sandbox = sandbox
        self.folders = folders
    }

    /// Whether it asks that computer for more: a toggle turned on, or its sandbox off. (Adding a folder asks in its own
    /// prompt, which carries the warning.)
    public var asksMore: Bool { files == true || shell == true || screen == true || sandbox == .off }

    /// The Sandbox switch moved: off waits for Allow on that computer, back on applies at once.
    public static func sandbox(_ on: Bool, on row: BotComputer, botId: String) -> Self {
        Self(botId: botId, computer: row.computer, on: true, sandbox: on ? .on : .off)
    }

    /// The switch turned on: Files in the folders picked.
    public static func switchOn(_ row: BotComputer, botId: String, folders: [String]) -> Self {
        Self(botId: botId, computer: row.computer, on: true, files: true, folders: folders)
    }

    /// The switch turned off: every grant there given up, its jobs stopped.
    public static func switchOff(_ row: BotComputer, botId: String) -> Self {
        Self(botId: botId, computer: row.computer, on: false)
    }

    /// One toggle moved. The host turns the computer off for the bot when that lowers the last one.
    public static func toggle(_ kind: RemoteGrant.Kind, to value: Bool, on row: BotComputer, botId: String) -> Self {
        var change = Self(botId: botId, computer: row.computer, on: true)
        switch kind {
        case .files: change.files = value
        case .shell: change.shell = value
        case .screen: change.screen = value
        }
        return change
    }

    /// A folder added to those it works in there.
    public static func adding(_ folder: String, on row: BotComputer, botId: String) -> Self {
        let had = row.shown?.folders ?? []
        let folders = had.contains(folder) ? had : had + [folder]
        return Self(botId: botId, computer: row.computer, on: true, folders: folders)
    }

    /// A folder taken out of those it works in there.
    public static func removing(_ folder: String, on row: BotComputer, botId: String) -> Self {
        Self(botId: botId, computer: row.computer, on: true, folders: (row.shown?.folders ?? []).filter { $0 != folder })
    }
}

/// A folder on another computer a thread works in (`startThread`'s `setup.remote`, a task's `remote`): the thread
/// still runs on the bot's computer and works there with the remote tools.
public struct RemoteFolder: Codable, Hashable, Sendable {
    /// The worktree that computer made for the thread, once made.
    public struct Made: Codable, Hashable, Sendable {
        public var path: String
        public var cwd: String
        public var branch: String

        public init(path: String, cwd: String, branch: String) {
            self.path = path
            self.cwd = cwd
            self.branch = branch
        }
    }

    public var computer: String
    public var path: String
    /// It asked for a git worktree of its own there.
    public var worktree: Bool?
    public var made: Made?

    public init(computer: String, path: String, worktree: Bool? = nil, made: Made? = nil) {
        self.computer = computer
        self.path = path
        self.worktree = worktree
        self.made = made
    }

    /// Where its thread works there: its worktree's folder once made, else the folder.
    public var cwd: String { made?.cwd ?? path }

    /// `computer:/path`, as the agent and every client name a remote place.
    public var named: String { "\(computer):\(cwd)" }

    /// A folder typed for another computer, trimmed, when it reads as a full path there (`/srv/app`, `C:\work`,
    /// `C:/work`); else nil. That computer takes no `~/app`, which its shell alone would expand.
    public static func fullPath(_ typed: String) -> String? {
        let path = typed.trimmingCharacters(in: .whitespacesAndNewlines)
        return path.range(of: #"^(/|[A-Za-z]:[\\/])"#, options: .regularExpression) == nil ? nil : path
    }
}
