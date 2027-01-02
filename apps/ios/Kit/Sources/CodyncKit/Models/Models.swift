import Foundation

// Wire types for codync-host (see host/src/api/). Field names match the
// host's camelCase JSON. Timestamps are epoch milliseconds.

/// Just enough of a `bot` event to detect deletions.
struct BotStub: Decodable {
    var id: String
    var deleted: Bool?
    var rev: Int64
}

public struct Entry: Codable, Identifiable, Hashable, Sendable {
    public var id: String
    public var seq: Int64
    /// The chat it's in: a bot's, or a group's.
    public var botId: String
    public var rev: Int64
    /// user | agent | thought | tool | plan | permission | notice
    public var kind: String
    public var turn: Int64
    public var data: EntryData
    public var createdAt: Int64
    public var updatedAt: Int64

    public init(id: String, seq: Int64, botId: String, rev: Int64, kind: String, turn: Int64, data: EntryData, createdAt: Int64, updatedAt: Int64) {
        self.id = id
        self.seq = seq
        self.botId = botId
        self.rev = rev
        self.kind = kind
        self.turn = turn
        self.data = data
        self.createdAt = createdAt
        self.updatedAt = updatedAt
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(String.self, forKey: .id)
        seq = try c.decode(Int64.self, forKey: .seq)
        botId = try c.decode(String.self, forKey: .botId)
        rev = try c.decode(Int64.self, forKey: .rev)
        kind = try c.decode(String.self, forKey: .kind)
        turn = try c.decode(Int64.self, forKey: .turn)
        data = try c.decode(EntryData.self, forKey: .data)
        createdAt = try c.decode(Int64.self, forKey: .createdAt)
        updatedAt = try c.decode(Int64.self, forKey: .updatedAt)
    }

    /// Chat-visible (Grok Bot model): user messages, final replies, approval cards, notices. Of memory and context,
    /// only a fresh conversation gets a line: memory lives in the bot's memory settings, a summary keeps the same
    /// conversation going, and a kept handoff changed nothing.
    public var isChat: Bool {
        switch kind {
        case "user", "permission": true
        case "notice": data.memory == nil && data.memoryFile == nil && data.compaction == nil && data.handoff?.status != "kept"
        case "agent": data.final == true
        default: false
        }
    }

    /// The routine whose run this line announces. The failure notices (`retry`; `error` style from hosts before 2.21)
    /// and "Created routine" (no `runId`) name a routine too.
    public var routineRun: String? {
        kind == "notice" && data.runId != nil && data.retry == nil && data.style != "error" ? data.routineId : nil
    }

    /// A message a reply can quote: the user's or a final bot reply, once the computer has it.
    public var isReplyable: Bool {
        (kind == "user" || (kind == "agent" && data.final == true)) && !id.hasPrefix("local-")
    }

    /// How a reply quotes this message until the computer's own quote arrives: who wrote it and its
    /// text, or its file names.
    public var replyQuote: ReplyQuote {
        let names = (data.attachments?.map(\.name) ?? []) + (data.files?.map(\.name) ?? [])
        let text = data.text.flatMap { $0.isEmpty ? nil : $0 } ?? names.joined(separator: ", ")
        return ReplyQuote(id: id, author: kind == "user" ? "user" : data.author ?? botId, text: String(text.prefix(500)),
                          artifact: data.artifact?.id)
    }

    /// The quote of a part the user selected in this message. An empty part, or an artifact card, quotes the whole message.
    public func replyQuote(part: String) -> ReplyQuote {
        var quote = replyQuote
        let part = part.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !part.isEmpty, quote.artifact == nil else { return quote }
        quote.text = String(part.prefix(4000))
        quote.part = true
        return quote
    }

    public var date: Date { Date(milliseconds: createdAt) }
}

public struct FileDiff: Codable, Hashable, Sendable {
    public var path: String
    public var added: Int
    public var removed: Int
    public var isNew: Bool
    public var startLine: Int
    public var patch: String
}

public struct Location: Codable, Hashable, Sendable {
    public var path: String
    public var line: Int?
}

public struct PermissionOption: Codable, Hashable, Sendable, Identifiable {
    public var optionId: String
    public var name: String
    /// allow_once | allow_conversation | allow_always | reject_once | reject_always
    public var kind: String
    public var id: String { optionId }
}

public struct PlanItem: Codable, Hashable, Sendable {
    public var content: String
    public var status: String
    public var priority: String?
}

public struct Usage: Codable, Hashable, Sendable {
    public var providers: [UsageProvider]
    /// The agents the Usage screen can show or hide. Absent from a host older than the chooser.
    public var services: [UsageService]?
    public init(providers: [UsageProvider] = [], services: [UsageService]? = nil) {
        self.providers = providers
        self.services = services
    }
}

/// An agent the Usage screen can show or hide. The host keeps the choice, so every app follows it.
public struct UsageService: Codable, Hashable, Sendable, Identifiable {
    public var id: String
    public var name: String
    public var shown: Bool
    /// The agent's ACP registry id, which its logo goes by. Without one, its `id`.
    public var registry: String? = nil

    /// What a mascot needs of an agent that may have no reading.
    public var provider: UsageProvider { UsageProvider(id: id, name: name, windows: [], source: "", updatedAt: 0, registry: registry) }
}

public struct UsageProvider: Codable, Hashable, Sendable, Identifiable {
    public var id: String
    public var name: String
    public var windows: [UsageWindow]
    public var source: String
    public var updatedAt: Int64
    /// Since when the default login's checks fail, which leaves `windows` from before. Nil while they work.
    public var failedAt: Int64? = nil
    /// The agent's ACP registry id, which its logo goes by. Absent from a host that doesn't name it.
    public var registry: String? = nil
    /// What the default login is called, when the host knows. Only sent beside `loginProfiles`.
    public var defaultLoginProfile: String? = nil
    /// The agent's other logins, each with its own windows. Empty for an agent with one login: `windows` is then all there is.
    public var loginProfiles: [UsageLoginProfile] = []
}

public extension UsageProvider {
    /// In an extension, so the memberwise initializer stays. A host or a saved widget snapshot older than
    /// login profiles names none.
    init(from decoder: any Decoder) throws {
        let values = try decoder.container(keyedBy: CodingKeys.self)
        id = try values.decode(String.self, forKey: .id)
        name = try values.decode(String.self, forKey: .name)
        windows = try values.decode([UsageWindow].self, forKey: .windows)
        source = try values.decode(String.self, forKey: .source)
        updatedAt = try values.decode(Int64.self, forKey: .updatedAt)
        failedAt = try values.decodeIfPresent(Int64.self, forKey: .failedAt)
        registry = try values.decodeIfPresent(String.self, forKey: .registry)
        defaultLoginProfile = try values.decodeIfPresent(String.self, forKey: .defaultLoginProfile)
        loginProfiles = try values.decodeIfPresent([UsageLoginProfile].self, forKey: .loginProfiles) ?? []
    }

    /// The agent's logins, the default one first. A single entry for an agent with one login.
    var logins: [UsageLogin] {
        [UsageLogin(id: nil, name: defaultLoginProfile, windows: windows, failedAt: failedAt)]
            + loginProfiles.map { UsageLogin(id: $0.id, name: $0.name, windows: $0.windows, failedAt: $0.failedAt) }
    }

    /// The login closest to a plan limit, which is what a compact view shows: the default login when none has a
    /// limit, or on a tie.
    var tightestLogin: UsageLogin {
        let all = logins
        return all.max { ($0.tightest?.percent ?? -1) < ($1.tightest?.percent ?? -1) } ?? all[0]
    }
}

public extension Usage {
    /// The reading of `agent`'s login `profile` (nil: its default login), and the agent: what a thread on it may still
    /// use of its plan. Nil when the host shows no reading for that agent.
    func login(agent: String, profile: String?) -> (provider: UsageProvider, login: UsageLogin)? {
        guard let provider = providers.first(where: { $0.id == agent || $0.registry == agent }),
              let login = provider.logins.first(where: { $0.id == profile }) else { return nil }
        return (provider, login)
    }
}

/// One of an agent's logins with what it has used. The default login has no id, and no name unless the host knows it.
public struct UsageLogin: Identifiable, Hashable, Sendable {
    public var id: String?
    public var name: String?
    public var windows: [UsageWindow]
    /// Since when its checks fail, which leaves `windows` from before. Nil while they work.
    public var failedAt: Int64? = nil

    /// Shown, but not current: its last check failed.
    public var isOutOfDate: Bool { failedAt != nil && !windows.isEmpty }

    /// Plan windows. A note (today's tokens, a dollar balance) is not a limit.
    public var limits: [UsageWindow] { windows.filter { $0.text == nil } }

    public var tightest: UsageWindow? { limits.max { $0.percent < $1.percent } }
}

/// Another login of an agent (a signed-in account) and what it has used. No windows: no reading yet.
public struct UsageLoginProfile: Codable, Hashable, Sendable, Identifiable {
    public var id: String
    public var name: String
    public var windows: [UsageWindow]
    public var updatedAt: Int64
    /// Since when its checks fail, which leaves `windows` from before. Nil while they work.
    public var failedAt: Int64? = nil
}

public struct UsageWindow: Codable, Hashable, Sendable, Identifiable {
    public var id: String
    public var label: String
    public var percent: Double
    public var resetsAt: Int64?
    /// Human text when only that is known ("Sep 26 at 12pm (Asia/Taipei)").
    public var resetsText: String?
    /// A reading that isn't a share of a cap ("$4.20", "1.2M tokens", "Unlimited"). Shown instead of the percent.
    public var text: String? = nil
    public var resetDate: Date? { resetsAt.map(Date.init(milliseconds:)) ?? resetsText.flatMap { Self.parseReset($0) } }

    /// Claude Code's text: "Sep 26 at 12pm (Asia/Taipei)", "Sep 25 at 7:30pm (Asia/Taipei)", or just "7:30pm (…)".
    /// The year isn't given: the next such date from `now`.
    static func parseReset(_ text: String, now: Date = .now) -> Date? {
        guard let match = text.firstMatch(of: /^(?:(\w{3} \d{1,2}) at )?(\d{1,2})(?::(\d{2}))?(am|pm)(?: \(([^)]+)\))?$/) else { return nil }
        var cal = Calendar(identifier: .gregorian)
        cal.timeZone = match.5.flatMap { TimeZone(identifier: String($0)) } ?? .current
        guard let hour12 = Int(match.2) else { return nil }
        var parts = cal.dateComponents([.year, .month, .day], from: now)
        if let day = match.1 {
            let f = DateFormatter() // app-format-ok: reads Claude Code's English
            f.locale = Locale(identifier: "en_US_POSIX")
            f.dateFormat = "MMM d"
            guard let md = f.date(from: String(day)) else { return nil }
            let c = Calendar(identifier: .gregorian).dateComponents([.month, .day], from: md)
            parts.month = c.month
            parts.day = c.day
        }
        parts.hour = hour12 % 12 + (match.4 == "pm" ? 12 : 0)
        parts.minute = match.3.flatMap { Int($0) } ?? 0
        guard var date = cal.date(from: parts) else { return nil }
        // Past by more than a day: it means next year (or tomorrow, for a bare time).
        if date < now - 86_400 || (match.1 == nil && date < now) {
            date = cal.date(byAdding: match.1 == nil ? .day : .year, value: 1, to: date) ?? date
        }
        return date
    }

    /// How the Usage tab names a window labeled `label`: "Session" for the 5-hour one, "Opus" for "Weekly · Opus",
    /// else the label.
    public static func title(ofLabel label: String) -> String {
        if label == "5-hour" { return "Session" }
        if let model = label.split(separator: " · ").dropFirst().first { return String(model) }
        return label
    }

    /// "resets in 3h 20m" / "resets Sep 26 at 12pm", or nil.
    public var resetDescription: String? {
        if let d = resetDate { return "resets in \(RelativeTime.until(d))" }
        return resetsText.map { "resets \($0.replacingOccurrences(of: #" \(.*\)$"#, with: "", options: .regularExpression))" }
    }
}

public struct Backend: Codable, Hashable, Sendable, Identifiable {
    public var id: String
    public var name: String
    public var available: Bool
    public var command: String
    public var installHint: String
    /// ACP registry id, for the agent's icon (`agent-<id>` in the asset catalog).
    public var registry: String?
    /// Its cheapest model, an alias the agent moves to its newest release (Claude's `haiku`); nil where it has none.
    public var cheapest: String?
    public var description: String?
    public var installed: Bool?
    /// Known to Codync by name: it can install and sign in to it.
    public var curated: Bool?
    /// Missing when the host can't tell.
    public var signedIn: Bool?
    /// Whether the computer's own login of it is there to run on (`hasDefaultLogin`); nil from older hosts.
    public var defaultLogin: Bool?
    public var canInstall: Bool?
    /// Only for an agent that runs on Node.js, on a computer without its own: Codync's copy
    /// is `missing` or `added`.
    public var node: String?
    /// Its login profiles beside the default one (nil from older hosts, which hides the feature).
    public var loginProfiles: [LoginProfile]?
    /// The login the computer already has, beside `loginProfiles` (nil from older hosts).
    public var defaultLoginProfile: DefaultLoginProfile?
    /// How an account login profile of it signs in: `terminal` (its CLI), or `browser` (the agent itself, on the
    /// computer). nil: the agent keeps one sign-in of its own, so only API key profiles can be added to it.
    public var loginProfileSignIn: String?
    /// The variable names its API key usually goes in, to start a key form with.
    public var loginKeys: [String]?
    /// True when the host lists this agent's MCP servers per login (`agentMcp`). Nil on older hosts.
    public var agentMcp: Bool?
    public var agentMcpOffHint: String?

    /// An account login profile's agent signs it in itself, in a browser on the computer: no terminal opens.
    public var loginProfilesSignInInBrowser: Bool { loginProfileSignIn == "browser" }

    /// The host lists this agent's MCP servers per login (`agentMcp`).
    public var supportsAgentMcp: Bool { agentMcp == true }

    /// It can't run until Node.js is added to the computer.
    public var needsNode: Bool { node == "missing" }

    /// The agent as the Agent pickers name it: one that can't run here says why, as its card under Extensions does.
    public var pickerName: String {
        if available { return name }
        if installed != true, curated == true { return "\(name) (not installed)" }
        if needsNode { return "\(name) (needs Node.js)" }
        return installed == true ? "\(name) (can't run yet)" : "\(name) (not installed)"
    }
}

/// How an agent can be signed in, from asking the agent itself.
public struct AgentAuth: Decodable, Sendable {
    public var signedIn: Bool?
    /// The agent's own words when it wants signing in (can hold a pairing code).
    public var detail: String?
    public var methods: [AuthMethod]
    /// Keys saved on the computer for this agent (names only).
    public var savedEnv: [String]?
    /// Codync's own sign-in command is available.
    public var login: Bool?
}

public struct AuthMethod: Decodable, Sendable, Identifiable, Hashable {
    public enum Kind: String, Decodable, Sendable {
        /// Runs in a setup terminal.
        case terminal
        /// The agent signs itself in (usually a browser on the computer).
        case agent
        /// Keys typed here, kept on the computer.
        case envVar
    }

    public struct Var: Decodable, Sendable, Hashable {
        public var name: String
        public var label: String
        public var secret: Bool
        public var optional: Bool
    }

    public var id: String
    public var name: String
    public var description: String?
    public var kind: Kind?
    public var vars: [Var]?
    public var link: String?
}

/// What a setup terminal on the computer runs.
public enum SetupStep: String, Codable, Sendable {
    case install, node, login
}

public struct Hello: Codable, Sendable {
    public var icons: [String: CustomIcon]?
    public var iconsRevision: Int64?
    public var hostId: String
    public var name: String
    public var version: String
    /// The host's store schema, which the mirror's rows were synced under (missing from older hosts).
    public var schema: Int?
    public var os: String
    /// laptop · macmini · macstudio · imac · macpro · desktop · linux (missing from older hosts).
    public var device: String?
    public var home: String?
    public var backends: [Backend]
    public var rev: Int64
    /// Missing from hosts that predate remote screen.
    public var screen: ScreenState?
    /// The host's current direct addresses.
    public var urls: [String]?
    /// Channel identity (§9.4); missing only on loopback to an older host.
    public var computerId: ComputerID?
    public var signKey: String?
    public var boxKey: String?
    /// The oldest app version this host serves (missing from hosts that predate the check).
    public var minApp: String?
    /// The cloud relay the host uses; nil = cloud off.
    public var cloud: String?
    /// `installHostUpdate` can update this computer from here (missing from older hosts: it can't).
    public var canUpdate: Bool?
    /// The latest release the computer found; nil while unknown (development builds, older hosts).
    public var latestVersion: String?
    /// Bots' agents outlive the host, so an update doesn't interrupt them (missing from older hosts: it does).
    public var keepsWork: Bool?
    /// The computer could join an account: a signed-in phone may offer to add it (`HostClient.joinAccount`).
    public var canJoinAccount: Bool?
    /// A bot with a new message moves to the top of the roster (missing from older hosts).
    public var autoOrder: Bool?
    /// The Threads lists show bot-started threads' status marks (`setBotThreadStatus`, off by default). Missing from
    /// older hosts, which hide nothing.
    public var botThreadStatus: Bool?
    /// This host serves workflows. Missing on older hosts, which is the same as false.
    public var workflows: Bool?
    /// This host starts a thread the user asks for (`startThread`). Missing on older hosts: it doesn't.
    public var startThread: Bool?
    /// A thread may start without a bot, on an agent it names (`startThread` without `botId`). Missing on older hosts.
    public var threadsWithoutBot: Bool?
    /// A routine can name the folder its runs work in (`folder`). Missing on older hosts: it can't.
    public var routineFolder: Bool?
    /// A bot has projects (`Bot.projects`) and lives in its own folder. Missing on older hosts: its `cwd` is the project.
    public var projects: Bool?
    /// What its sandbox can enforce. Missing on older hosts.
    public var sandbox: HostSandbox?
    /// A new worktree gets the bot's `sharedFolders` linked: the setting shows. Missing on older hosts.
    public var worktreeFill: Bool?
    /// A thread without a bot gets a folder of its own when none is sent.
    public var threadFolders: Bool?
    /// A thread the user starts may name its place (`ThreadSetup.place`). Missing on older hosts.
    public var threadPlace: Bool?
    /// A bot's `maxThreads` may be null: Unlimited shows in its settings. Missing on older hosts.
    public var unlimitedThreads: Bool?
    /// The most a bot's `maxThreads` may be. Missing on older hosts: 6 (`Bot.olderMaxThreads`).
    public var maxThreadsLimit: Int?
    /// A thread's work row names its model, which `setThreadModel` switches. Missing on older hosts.
    public var threadModel: Bool?
    /// `setThreadModel` also switches a thread's agent and login (`backend`, `loginProfile`). Missing on older hosts.
    public var threadAgent: Bool?
    /// The user may rename their threads (`renameWork`), and a thread's work row carries how full its context is.
    /// Missing on older hosts.
    public var renameThreads: Bool?
    /// A routine's run takes messages like any thread (`talk` false only before its thread is there), and can be
    /// renamed. Missing on older hosts, whose runs take none and keep their name.
    public var routineRunsTalk: Bool?
    /// How many days after a thread last finished the computer deletes it, 0 never (`setThreadKeepDays`). Missing on
    /// older hosts, which don't list older threads (`olderThreads`) either.
    public var threadKeepDays: Int?
    /// Devices and bots may be given a notification level. Missing on older hosts, which only have on and off.
    public var notificationLevels: Bool?
    /// The apps given MCP access can be listed and revoked here (`mcpClients`, `mcpClientRevoke`). Missing on older hosts.
    public var mcpAccess: Bool?
    /// A bot chat's message box picks its agent, login and model with `setChatModel`. Missing on older hosts: it saves
    /// the bot (`updateBot`).
    public var chatModel: Bool?
    /// A thread the user picked an agent for can follow its bot again (`setThreadModel` with `follow`). Missing on
    /// older hosts.
    public var threadFollow: Bool?
    /// A thread's permissions, Fast mode and compaction change from its model panel (`setThreadOptions`), and Thread
    /// settings carry their own (`Bot.threadMode`…). Missing on older hosts.
    public var threadOptions: Bool?
    /// A message every agent was out of usage for goes out again on its own once a limit resets (`setAutoResend`, on
    /// by default). Missing on older hosts, which have no switch.
    public var autoResend: Bool?
    /// Plan threads (`/plan`, `readPlan`, plan rows on `work`). Missing on older hosts: no
    /// way in shows.
    public var planThreads: Bool?
    /// A group there takes bots of the user's other computers (`groupBots`). Missing on older hosts.
    public var groupsAcross: Bool?
    /// The browser a bot can get (`Bot.browser`). Missing on older hosts, which have none.
    public var browser: BrowserState?
}

public struct RecentWorkspace: Codable, Sendable, Identifiable {
    public var path: String
    public var usedAt: Int64
    public var id: String { path }
}

public struct DirListing: Codable, Sendable {
    public var recent: [RecentWorkspace]?
    public var ancestors: [DirItem]?
    public var path: String
    public var parent: String?
    public var isGit: Bool
    public var dirs: [DirItem]
}

public struct DirItem: Codable, Hashable, Sendable, Identifiable {
    public var name: String
    public var path: String
    public var isGit: Bool
    public var id: String { path }
}

/// Create / update payload for a group chat.
public struct GroupDraft: Codable, Hashable, Sendable {
    public var id: String?
    public var kind = "group"
    public var name: String
    /// What the group is for; its bots are told.
    public var description = ""
    public var members: [String]
    /// The bots of other computers, by address; nil where the computer takes none (`Hello.groupsAcross`), so it isn't sent.
    public var remoteMembers: [Address]?
    public var pinned: Bool?
    /// The group's limits (`groupRounds`, `groupReplies`); nil where the host has none, so it isn't sent.
    public var limits: [String: Limit]?

    public struct Address: Codable, Hashable, Sendable {
        public var id: String
    }

    /// `remote`: the addresses of the bots of other computers.
    public init(name: String, description: String = "", members: [String], remote: [String]? = nil) {
        self.name = OneLine.text(name)
        self.description = description
        self.members = members
        remoteMembers = remote?.map(Address.init)
    }

    public init(_ group: Bot) {
        id = group.id
        name = group.name
        description = group.description
        members = group.members
        pinned = group.pinned
        limits = group.limits
    }
}

/// Create / update payload for a bot.
public struct BotDraft: Codable, Hashable, Sendable {
    public var id: String?
    public var name: String
    public var description: String
    public var avatarColor: String
    public var avatarShape: String
    public var backend: String
    public var command: String?
    /// The login profile it runs on. Sent as null when nil (`BotUpdate`): the login the computer already has.
    public var loginProfile: String?
    public var cwd: String
    /// Sent as null when nil (`BotUpdate`): the agent's default.
    public var mode: String?
    public var model: String?
    public var modelOptions: [String: String] = [:]
    public var fastMode: Bool?
    /// Nil where the host has none (an older one), so it isn't sent.
    public var fallbacks: [BotFallback]?
    public var selfFallbacks: Bool?
    /// Thread settings' agent for the threads; nil turns it off (sent as null by `BotUpdate`).
    public var threadAgent: BotFallback?
    /// Nil where the host has no Thread settings (an older one), so neither it nor `threadAgent` is sent.
    public var threadFallbacks: [BotFallback]?
    /// With Thread settings on, the threads' permissions, Fast mode and compaction; nil: the chat's (`threadsMode`…).
    public var threadMode: String?
    public var threadFastMode: Bool?
    public var threadCompaction: CompactionThreshold?
    public var pinned: Bool?
    public var hidden: Bool?
    public var notify: Bool?
    /// This bot's level on every device; nil follows each device's own (sent as null by `BotUpdate`).
    public var notificationLevel: NotificationLevel?
    public var connectors: [String]?
    public var skills: [String]?
    public var computer: Bool?
    public var browser: Bool?
    public var manageTeam: Bool?
    /// Nil from a host without the switch, so it isn't sent.
    public var offeredToNetwork: Bool?
    public var reachableByAssistants: Bool?
    /// Only sent when the user changes it: unset, the host picks by the bot's folder.
    public var sharedMemory: Bool?
    /// Only sent when the user changes it.
    public var harnessMemory: Bool?
    /// The memory settings: each only sent when the user changes it.
    public var codyncMemory: Bool?
    public var rememberPerson: Bool?
    public var dreamAgent: DreamAgent?
    public var dreamModelRule: DreamModelRule?
    /// The whole map: the host keeps what is sent.
    public var dreamModels: [String: String]?
    public var dreamIdleMinutes: Int?
    public var dreamBatch: Int?
    /// Nil where the host offers no setting (a new bot, an agent it can't ask), so it isn't sent.
    public var compaction: CompactionThreshold?
    /// Nil where the host has no box (an older one, a new bot), so it isn't sent.
    public var maxThreads: ThreadLimit?
    /// Nil where the host has no such setting, so it isn't sent.
    public var threadWorktrees: Bool?
    /// Nil where the host has no such setting, so it isn't sent.
    public var slowNearLimit: Bool?
    public var slowNearLimitPercent: Int?
    public var pauseNearLimit: Bool?
    public var pauseNearLimitPercent: Int?
    /// Nil where the bot has no such switch, so it isn't sent.
    public var agentMessaging: Bool?
    public var harnessMcp: Bool?
    /// Nil where the bot has no such switch, or the user's agent config decides it, so it isn't sent.
    public var idleCompaction: Bool?
    public var cacheWarming: Bool?
    /// *Compact while idle*'s time and size. Nil where the host has none, so they aren't sent.
    public var idleCompactionAfter: IdleChoice?
    public var idleCompactionSize: IdleChoice?
    /// The bot's limits (`Limit.Key`), by wire key; sent whole, the host merges them. Nil where the host has none.
    public var limits: [String: Limit]?
    /// The whole list, the first the default. Nil where the host has no projects (an older one), so it isn't sent.
    public var projects: [String]?
    /// Nil where the host has no such setting, so it isn't sent.
    public var worktreeMode: WorktreeMode?
    /// The whole map, per project. Nil where the host has no such setting, so it isn't sent.
    public var sharedFolders: [String: [String]]?

    public init(name: String = "", description: String = "", avatarColor: String = AvatarPalette.colors.randomElement()!.id,
                avatarShape: String = AvatarPalette.shapes.randomElement()!, backend: String = "claude", cwd: String = "",
                mode: String? = AgentMode.auto) {
        self.name = name
        self.description = description
        self.avatarColor = avatarColor
        self.avatarShape = avatarShape
        self.backend = backend
        self.cwd = cwd
        self.mode = mode
    }

    public init(_ bot: Bot) {
        id = bot.id
        name = bot.name
        description = bot.description
        avatarColor = bot.avatarColor
        avatarShape = bot.avatarShape
        backend = bot.backend
        command = bot.command
        loginProfile = bot.loginProfile
        cwd = bot.managedWorkspace ? "" : bot.cwd
        mode = bot.mode
        model = bot.model
        modelOptions = bot.modelOptions
        fastMode = bot.fastMode
        fallbacks = bot.fallbacks
        selfFallbacks = bot.selfFallbacks
        threadAgent = bot.threadAgent
        threadFallbacks = bot.threadFallbacks
        threadMode = bot.threadMode
        threadFastMode = bot.threadFastMode
        threadCompaction = bot.threadCompaction
        pinned = bot.pinned
        hidden = bot.hidden
        notify = bot.notify
        notificationLevel = bot.notificationLevel
        connectors = bot.connectors
        skills = bot.skills
        computer = bot.computer
        browser = bot.browser
        manageTeam = bot.manageTeam
        offeredToNetwork = bot.offeredToNetwork
        reachableByAssistants = bot.reachableByAssistants
        compaction = bot.compaction
        maxThreads = bot.maxThreads
        threadWorktrees = bot.threadWorktrees
        slowNearLimit = bot.slowNearLimit
        slowNearLimitPercent = bot.slowNearLimitPercent
        pauseNearLimit = bot.pauseNearLimit
        pauseNearLimitPercent = bot.pauseNearLimitPercent
        agentMessaging = bot.agentMessaging
        harnessMcp = bot.harnessMcp
        // One the user's agent config decides is never sent back as Codync's own.
        idleCompaction = bot.idleCompactionFrom == nil ? bot.idleCompaction : nil
        cacheWarming = bot.cacheWarmingFrom == nil ? bot.cacheWarming : nil
        if bot.idleCompactionAdvice != nil {
            idleCompactionAfter = IdleChoice(bot.idleCompactionAfter)
            idleCompactionSize = IdleChoice(bot.idleCompactionSize)
        }
        limits = bot.limits
        projects = bot.projects
        worktreeMode = bot.worktreeMode
        sharedFolders = bot.sharedFolders
    }

    /// Adds `path` as the last project (the default when it's the first); one already there stays where it is.
    public mutating func addProject(_ path: String) {
        var list = projects ?? []
        if !list.contains(path) { list.append(path) }
        projects = list
    }

    public mutating func removeProject(_ path: String) {
        projects?.removeAll { $0 == path }
        sharedFolders?[path] = nil
    }

    /// The folders of `project` linked into each of its new worktrees.
    public func sharedFolders(of project: String) -> [String] { sharedFolders?[project] ?? [] }

    /// `input` as the host takes a shared folder's name, a plain path inside the project (`node_modules`, `.cache/pip`):
    /// trimmed, no `./` or trailing slash; nil for an absolute path, one with `..`, or nothing.
    public static func sharedFolderName(_ input: String) -> String? {
        let text = input.trimmingCharacters(in: .whitespacesAndNewlines)
        let parts = text.split { $0 == "/" || $0 == "\\" }.filter { $0 != "." }
        let absolute = text.hasPrefix("/") || text.hasPrefix("\\") || text.range(of: "^[A-Za-z]:", options: .regularExpression) != nil
        guard !absolute, !parts.isEmpty, !parts.contains("..") else { return nil }
        return parts.joined(separator: "/")
    }

    /// Adds `input` to `project`'s shared folders (once); false for a name `sharedFolderName` refuses.
    @discardableResult
    public mutating func addSharedFolder(_ input: String, to project: String) -> Bool {
        guard let name = Self.sharedFolderName(input) else { return false }
        var list = sharedFolders(of: project)
        if !list.contains(name) { list.append(name) }
        sharedFolders = (sharedFolders ?? [:]).merging([project: list]) { $1 }
        return true
    }

    public mutating func removeSharedFolder(_ name: String, from project: String) {
        let list = sharedFolders(of: project).filter { $0 != name }
        sharedFolders?[project] = list.isEmpty ? nil : list
    }

    /// Moves `path` first: threads start there.
    public mutating func makeDefaultProject(_ path: String) {
        guard var list = projects, let index = list.firstIndex(of: path) else { return }
        list.insert(list.remove(at: index), at: 0)
        projects = list
    }

    /// This draft with each field it hasn't changed from `base` (the bot as the form loaded it) taken from `fresh`
    /// (the bot as the host has it now), so saving the form keeps a change made elsewhere: a bot that manages the
    /// team, another device. A field that differs in `sent` (the draft a save on the way carries) was edited here too,
    /// even when it's back at `base` by now.
    public func rebased(from base: BotDraft, onto fresh: BotDraft, sent: BotDraft? = nil) -> BotDraft {
        let sent = sent ?? base
        var draft = self
        func follow<Value: Equatable>(_ field: WritableKeyPath<BotDraft, Value>) {
            if self[keyPath: field] == base[keyPath: field], sent[keyPath: field] == base[keyPath: field] { draft[keyPath: field] = fresh[keyPath: field] }
        }
        follow(\.name); follow(\.description); follow(\.avatarColor); follow(\.avatarShape); follow(\.backend)
        follow(\.command); follow(\.loginProfile); follow(\.cwd); follow(\.mode); follow(\.model); follow(\.modelOptions)
        follow(\.fastMode); follow(\.fallbacks); follow(\.selfFallbacks); follow(\.threadAgent); follow(\.threadFallbacks);
        follow(\.threadMode); follow(\.threadFastMode); follow(\.threadCompaction); follow(\.pinned); follow(\.hidden)
        follow(\.notify); follow(\.notificationLevel); follow(\.connectors); follow(\.skills); follow(\.computer); follow(\.browser); follow(\.manageTeam)
        follow(\.sharedMemory); follow(\.harnessMemory); follow(\.codyncMemory); follow(\.rememberPerson)
        follow(\.dreamAgent); follow(\.dreamModelRule); follow(\.dreamModels); follow(\.dreamIdleMinutes); follow(\.dreamBatch); follow(\.offeredToNetwork); follow(\.reachableByAssistants)
        follow(\.compaction); follow(\.maxThreads); follow(\.threadWorktrees); follow(\.slowNearLimit); follow(\.slowNearLimitPercent); follow(\.pauseNearLimit); follow(\.pauseNearLimitPercent); follow(\.agentMessaging); follow(\.harnessMcp); follow(\.projects); follow(\.worktreeMode)
        follow(\.sharedFolders); follow(\.idleCompaction); follow(\.cacheWarming)
        follow(\.idleCompactionAfter); follow(\.idleCompactionSize)
        // Limit by limit: one changed on another device survives a save here that changed a different one.
        if let fresh = fresh.limits {
            var merged = draft.limits ?? [:]
            for (key, value) in fresh where self.limits?[key] == base.limits?[key] && sent.limits?[key] == base.limits?[key] { merged[key] = value }
            draft.limits = merged
        }
        return draft
    }
}

public extension Date {
    init(milliseconds: Int64) { self.init(timeIntervalSince1970: Double(milliseconds) / 1000) }
}
