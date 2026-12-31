import Foundation

// A bot as codync-host sends it (`bot` events, `sync`); field names match its camelCase JSON.

public struct Bot: Codable, Identifiable, Hashable, Sendable {
    public var id: String
    /// `agent`, or `group`: several bots and the user in one chat (it has no agent, folder or harness).
    public var kind: String
    /// A group's bots.
    public var members: [String]
    /// A group's bots of other computers, beside `members`.
    public var remoteMembers: [RemoteMember] = []
    /// The computer that has this group, where that is another one: its name and members aren't changed here.
    public var ownedBy: GroupOwner?
    public var name: String
    public var description: String
    public var avatarColor: String
    public var avatarShape: String
    public var customIcon: CustomIcon?
    public var backend: String
    public var command: String?
    /// The login profile it runs on; nil for the login the computer already has.
    public var loginProfile: String?
    public var cwd: String
    /// The bot's own folder, which the host made and keeps versions of, rather than a project the user chose.
    public var managedWorkspace: Bool = false
    /// The agent mode it works in (Claude's Manual / Plan / Auto…): the agent's id, or `auto` for its Auto mode
    /// under any id. Nil keeps the agent's default.
    public var mode: String?
    public var model: String?
    /// The model's own settings (effort, fast…): agent option id → value.
    public var modelOptions: [String: String] = [:]
    /// The agent's Fast mode (Claude Code, Codex): faster replies for more usage.
    public var fastMode: Bool = false
    /// What the agent says about Fast mode: `unknown` (no session yet), `offered`, `unsupported`,
    /// or `refused` (it turned it off; `fastModeIssue` says why).
    public var fastModeSupport: String = "unknown"
    public var fastModeIssue: String?
    /// Agents that carry on, in order, when the bot's own can't answer (`AgentFallback.swift`). Nil from an older host.
    public var fallbacks: [BotFallback]?
    /// The bot may set its own fallbacks. Nil from an older host.
    public var selfFallbacks: Bool?
    /// Thread settings: the agent its threads run on; nil while they run on the bot's own.
    public var threadAgent: BotFallback?
    /// With Thread settings on, the threads' fallbacks. Nil from an older host: no Thread settings there.
    public var threadFallbacks: [BotFallback]?
    /// With Thread settings on, the threads' permissions (a mode id), Fast mode and compaction; nil: the chat's (Fast
    /// mode only on the chat's agent), and from an older host.
    public var threadMode: String?
    public var threadFastMode: Bool?
    public var threadCompaction: CompactionThreshold?
    public var pinned: Bool
    /// The computer's lead bot: the host makes the first, and the user may pick another (`setLead`) or delete it.
    /// Placed in the list like any bot, never hidden, and the one a call or shortcut that names no bot talks to.
    public var lead: Bool = false
    /// Where the user dragged it, lowest first within its `band`; ties sort by recent activity.
    public var position: Int = 0
    /// The user's section in the roster ("Work"); nil in none.
    public var section: String?
    public var hidden: Bool
    /// A group that is a conversation between two bots, opened from a bot's chat: in no list of bots. Nil for any other.
    public var conversation: Conversation?
    public var notify: Bool?
    /// Its own notification level over each device's; nil follows them.
    public var notificationLevel: NotificationLevel?
    /// Installed connector / skill ids this bot uses (see `Market.swift`).
    public var connectors: [String]
    public var skills: [String]
    /// The bot can see and operate the computer's desktop (the built-in `computer` tools).
    public var computer: Bool
    /// The bot has a browser of its own on its computer (the built-in `browser` tools). Nil from an older host.
    public var browser: Bool?
    /// The bot can create bots (which can too) and change any bot's setup (the built-in `manage` tools). Nil from an older host.
    public var manageTeam: Bool?
    /// Other computers in the user's networks list this bot and may message it. Nil from an older host.
    public var offeredToNetwork: Bool?
    /// The user's cloud assistant lists this bot and may message it. Nil from an older host.
    public var reachableByAssistants: Bool?
    /// The bot that created this one; nil when the user did.
    public var createdBy: String?
    /// Uses the memory all the user's bots share ("About you"). Nil from an older host.
    public var sharedMemory: Bool?
    /// Keeps the harness's own memory (Claude Code's…) on beside Codync's. Nil where it has no switch.
    public var harnessMemory: Bool?
    /// The harness keeps one memory for all its sessions that Codync can't turn off (Hermes Agent, Gemini CLI):
    /// every bot on it shares it. Nil from an older host.
    public var harnessMemoryShared: Bool?
    /// Codync's own memory is on; off only beside the harness's own (`harnessMemory`). Nil from an older host.
    public var codyncMemory: Bool?
    /// The bot remembers things about the user as a person, not only the work. Nil from an older host.
    public var rememberPerson: Bool?
    /// The bot keeps what the user says about themselves, as its switch and its memories make it (only in the memory all
    /// bots share, unless its harness's own is its only memory): the line under the switch. Nil from an older host.
    public var rememberingPerson: Bool?
    /// Dreaming's own agent, login and model; nil: the bot's own agent, on the model `dreamModelRule` picks.
    public var dreamAgent: BotFallback?
    /// Which model of the bot's agent dreaming runs on; nil from an older host.
    public var dreamModelRule: DreamModelRule?
    /// The model dreaming runs on for each agent id under Per agent.
    public var dreamModels: [String: String]?
    /// Quiet minutes before dreaming runs, and messages it reads a run; nil is the host's default (20, 15).
    public var dreamIdleMinutes: Int?
    public var dreamBatch: Int?
    /// When Codync summarizes its chat ahead of time. Nil where it doesn't (an agent it can't ask, a group, an
    /// older host): no setting to show.
    public var compaction: CompactionThreshold?
    /// The sizes `compaction` may take; nil until the agent has told its context window.
    public var compactionTokens: TokenRange?
    /// Where the agent compacts on its own by the user's settings (Claude Code's `autoCompactWindow`), shown beside
    /// Auto; nil when unknown.
    public var agentCompactSize: Int?
    /// Codync summarizes a long chat while it's idle, before its cache expires (*Compact while idle*). Nil exactly where
    /// `compaction` is: no switch to show.
    public var idleCompaction: Bool?
    /// `.agent` where the user's own agent config decides `idleCompaction`: shown, not changed.
    public var idleCompactionFrom: SettingSource?
    /// What *Compact while idle* runs: the agent's own compact command (`/compact`), or nil where it has none and Codync
    /// starts a new session with a summary.
    public var idleCompactionVia: String?
    /// The user's own time (minutes) and size (tokens) for *Compact while idle*; nil: the recommended ones.
    public var idleCompactionAfter: Int?
    public var idleCompactionSize: Int?
    /// What to show beside them. Nil where the bot has no such switch, or from a host without them: no rows to show.
    public var idleCompactionAdvice: IdleAdvice?
    /// The agent's own keep-warm pings (*Keep the cache warm*). Nil for an agent that sends none, or where its state is
    /// unknown (`cacheWarmingFrom` is then `.agent`).
    public var cacheWarming: Bool?
    /// `.agent` where the user's own agent config (or the agent itself) decides `cacheWarming`: shown, not changed.
    public var cacheWarmingFrom: SettingSource?
    /// Moves whenever memory changes, so an open memory screen fetches it again.
    public var memoryRev: Int64?
    /// Created without a name: the host names it after its first few conversations.
    public var autoName: Bool = false
    /// The box of threads that run without a bot: the Threads tab's "No bot". False from an older host.
    public var plain: Bool = false
    public var createdAt: Int64

    // Runtime, filled in by the host.
    public var rev: Int64
    /// idle | working | needsYou | failed (`Bot.status(wire:)`)
    public var status: String
    public var activity: String
    public var startedAt: Int64?
    /// A group or a conversation: who is answering there now, or still to.
    public var answering: [Answering] = []
    /// Where the running turn talks: the bot's own chat, or a group.
    public var workingChat: String?
    public var runningMode: String?
    /// The running turn works in `runningMode` while the picked `mode` waits for the next one.
    public var modeWaits: ModeWaits?
    /// The fallback it runs on; nil on its own agent.
    public var agentStep: AgentStep?
    /// Agents of its chain resting now.
    public var resting: [AgentRest] = []
    /// The `/` commands of the agent it runs on now. Empty from an older host, and for a group.
    public var agentCommands: [AgentCommand] = []
    /// Why side questions (`/side`) don't run for it on this computer (no OS sandbox holds its agent); nil where they
    /// do, and from an older host.
    public var sideUnavailable: String?
    /// What it keeps running on the computer. Empty from an older host, and for a group.
    public var devServers: [DevServer] = []
    /// Its box (`WorkTask.swift`): live and waiting tasks, then the ones ended in the last day. Empty from an
    /// older host: the feature doesn't show.
    public var work: [WorkTask] = []
    /// The most threads it runs at once. Nil from an older host: no setting to show.
    public var maxThreads: ThreadLimit?
    /// Its group chats that work now (or wait on the user in their group), oldest first: threads outside its
    /// box and its seats. Empty from an older host.
    public var groupChats: [GroupChat] = []
    /// Threads of its that work at once in one git repository each get a worktree. Nil from an older host: no
    /// setting to show.
    public var threadWorktrees: Bool?
    /// Usage limits (the bot's usage brakes, off by default). Near its agent's usage limit (past
    /// `slowNearLimitPercent` of a window) it runs one thread at a time; off, up to `maxThreads`. Nil from an older
    /// host: no setting to show.
    public var slowNearLimit: Bool?
    public var slowNearLimitPercent: Int?
    /// Work bots hand each other without the user pauses for a Continue once an agent is past `pauseNearLimitPercent`
    /// of a window. Nil from an older host: no setting to show.
    public var pauseNearLimit: Bool?
    public var pauseNearLimitPercent: Int?
    /// The agent's own messaging between sessions of the computer, allowed in Limits (off by default). Nil for an agent
    /// with none Codync can close, or an older host: no switch to show.
    public var agentMessaging: Bool?
    public var harnessMcp: Bool?
    /// Its brakes on runaway work (`Limit.Key`), each off by default, by wire key. Nil from an older host: none shows.
    public var limits: [String: Limit]?
    /// Its folder is in a git repository: where `threadWorktrees` matters.
    public var gitRepo: Bool = false
    /// The user's folders it sends work to, the first its default; `cwd` is then always its own folder. Nil from an
    /// older host, where `cwd` is the project.
    public var projects: [String]?
    /// Whether each of `projects` is in a git repository, in the same order.
    public var projectGitRepos: [Bool] = []
    /// When its threads get a git worktree. Nil from an older host (`threadWorktrees`) or a mode this app doesn't know.
    public var worktreeMode: WorktreeMode?
    /// Per project path: folders of its main checkout, relative to it, linked into each new worktree of it
    /// (`node_modules`). Nil from an older host: no setting to show.
    public var sharedFolders: [String: [String]]?
    /// Whether its chat uses its default project's agent settings, and the files that brings (`ProjectSettings`).
    /// Nil without a default project, when that project has no agent config, or from an older host.
    public var projectSettings: ProjectSettings?
    /// What its Sandbox section shows. Nil for a group, or from an older host.
    public var sandbox: BotSandbox?

    /// `path` is one of its projects and in a git repository: looked up by path, so a reorder or an unsaved add in
    /// a form can't shift it.
    public func isGitProject(_ path: String) -> Bool {
        zip(projects ?? [], projectGitRepos).contains { $0 == path && $1 }
    }
    /// Whether the computer has git. Nil from an older host: it reads as installed.
    public var gitInstalled: Bool?
    /// Why its chat opens no plan thread here (the OS sandbox can't hold its agent there): its Plan items show it
    /// instead. Nil where plans open, and from an older host.
    public var planUnavailable: PlanUnavailable?
    /// How it stands outside its chat (`Bot.Outside`). Nil from an older host: the chat's own status.
    public var outside: Outside?
    public var unread: Int
    /// How many of `unread` are cards waiting on the user: the badge turns amber. 0 from an older host.
    public var waiting: Int = 0
    /// The messages in the badge the user hasn't read: what `markRead` clears (waiting cards stay counted).
    public var unseen: Int { unread - waiting }
    /// Its chat's dot in the roster (`NotificationDot`): amber while a card waits, else white while something is
    /// unread. A host before dots doesn't say: worked out from `unread` and `waiting` the same way.
    public var dot: NotificationDot?
    public var lastMessage: String?
    /// The user wrote `lastMessage`: it begins with "You: ". False from an older host.
    public var lastMine = false
    public var lastAt: Int64

    /// `lastMessage` as a list shows it: the user's own says so in the app's language.
    public func lastLine(_ tr: (String) -> String = { L10n.tr($0) }) -> String? {
        guard lastMine, let lastMessage, lastMessage.hasPrefix("You: ") else { return lastMessage }
        return L10n.fill(tr("You: {text}"), ["text": String(lastMessage.dropFirst("You: ".count))])
    }

    public var isGroup: Bool { kind == "group" }
    public var isConversation: Bool { conversation != nil }
    /// Counted and listed by the widgets and the Control Center control: a group room isn't a bot.
    public var showsInWidgets: Bool { !hidden && !isGroup }
    public var isWorking: Bool { status == "working" || status == "needsYou" }
    /// Working right now in this chat (not in a group it's in, or the reverse).
    public func isWorking(in chat: String) -> Bool {
        isWorking && (workingChat ?? id) == chat
    }
    public var needsYou: Bool { status == "needsYou" }

    /// A bot's status (its chat's, or `outside`'s) in today's words: a host before 2.57.0 says `needsInput` and
    /// `error`. The Live Activity's `ContentState` keeps the old words (`init(outside:)`).
    public static func status(wire: String) -> String {
        switch wire {
        case "needsInput": "needsYou"
        case "error": "failed"
        default: wire
        }
    }
    /// Its band in the list: pinned bots, then the rest. Dragging stays inside a band.
    public var band: Int { pinned ? 0 : 1 }
    /// `rememberingPerson`, or the switch from an older host that doesn't say.
    public var remembersPerson: Bool { rememberingPerson ?? rememberPerson ?? true }
    /// Where it works, as a list shows it: its default project's name, else its own folder, or (an older host) its
    /// project folder's name.
    public var folderName: String {
        projects?.first?.folderName ?? (managedWorkspace ? L10n.tr("Own folder") : (cwd as NSString).lastPathComponent)
    }
}

public extension Bot {
    struct Conversation: Codable, Hashable, Sendable {
        /// The other side when it isn't a bot of this computer (another computer's bot, a coding agent session).
        public var peer: Peer?
        /// The level its side session here runs at now: allow | auto | ask.
        public var level: String?
        /// The members that are threads, which no list shows.
        public var threads: [Side]?
        /// Who talks there, in order.
        public var sides: [Party]?

        public init(peer: Peer? = nil, level: String? = nil, threads: [Side]? = nil) {
            self.peer = peer
            self.level = level
            self.threads = threads
        }

        /// A thread that is one of the sides: `id` its row, `botId` its bot.
        public struct Side: Codable, Hashable, Sendable {
            public var id: String
            public var taskId: String
            public var title: String
            public var botId: String
        }
    }

    struct Peer: Codable, Hashable, Sendable {
        public var id: String
        public var name: String
        /// Its name apart from `place`, the computer it is on.
        public var label: String?
        public var place: String?

        public init(id: String, name: String, label: String? = nil, place: String? = nil) {
            self.id = id
            self.name = name
            self.label = label
            self.place = place
        }
    }
}

/// Which model of the bot's own agent dreaming runs on: the bot's, the agent's cheapest, or one per agent.
public enum DreamModelRule: String, Codable, Hashable, Sendable, CaseIterable {
    case same, cheapest, perAgent
}

/// Dreaming's agent as an edit sends it: the bot's own (`null` on the wire), or one the user picked.
public enum DreamAgent: Codable, Hashable, Sendable {
    case followsBot
    case fixed(BotFallback)

    public init(from decoder: Decoder) throws {
        let c = try decoder.singleValueContainer()
        self = c.decodeNil() ? .followsBot : .fixed(try c.decode(BotFallback.self))
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.singleValueContainer()
        switch self {
        case .followsBot: try c.encodeNil()
        case .fixed(let step): try c.encode(step)
        }
    }
}

extension Bot {
    /// Lenient: a host that is a little newer or older than the app still yields a usable bot.
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(String.self, forKey: .id)
        kind = try c.decodeIfPresent(String.self, forKey: .kind) ?? "agent"
        members = try c.decodeIfPresent([String].self, forKey: .members) ?? []
        remoteMembers = (try? c.decodeIfPresent([RemoteMember].self, forKey: .remoteMembers)) ?? []
        ownedBy = (try? c.decodeIfPresent(GroupOwner.self, forKey: .ownedBy)).flatMap { $0 }
        name = try c.decodeIfPresent(String.self, forKey: .name) ?? "Bot" // interface-text-ok: kept as its name
        description = try c.decodeIfPresent(String.self, forKey: .description) ?? ""
        avatarColor = try c.decodeIfPresent(String.self, forKey: .avatarColor) ?? "blue"
        avatarShape = try c.decodeIfPresent(String.self, forKey: .avatarShape) ?? "blob"
        customIcon = try c.decodeIfPresent(CustomIcon.self, forKey: .customIcon)
        backend = try c.decodeIfPresent(String.self, forKey: .backend) ?? "custom"
        command = try c.decodeIfPresent(String.self, forKey: .command)
        loginProfile = try? c.decodeIfPresent(String.self, forKey: .loginProfile)
        cwd = try c.decodeIfPresent(String.self, forKey: .cwd) ?? ""
        managedWorkspace = try c.decodeIfPresent(Bool.self, forKey: .managedWorkspace) ?? false
        mode = try c.decodeIfPresent(String.self, forKey: .mode)
        model = try c.decodeIfPresent(String.self, forKey: .model)
        modelOptions = try c.decodeIfPresent([String: String].self, forKey: .modelOptions) ?? [:]
        fastMode = try c.decodeIfPresent(Bool.self, forKey: .fastMode) ?? false
        fastModeSupport = try c.decodeIfPresent(String.self, forKey: .fastModeSupport) ?? "unknown"
        fastModeIssue = try c.decodeIfPresent(String.self, forKey: .fastModeIssue)
        // A chain that doesn't decode stays unknown (nil), so saving the settings never sends an empty one.
        fallbacks = try? c.decodeIfPresent([BotFallback].self, forKey: .fallbacks)
        selfFallbacks = try? c.decodeIfPresent(Bool.self, forKey: .selfFallbacks)
        // Thread settings that doesn't decode stays unknown (nil), like a chain, so saving the settings never turns it off.
        do {
            threadAgent = try c.decodeIfPresent(BotFallback.self, forKey: .threadAgent)
            threadFallbacks = try c.decodeIfPresent([BotFallback].self, forKey: .threadFallbacks)
        } catch {
            threadAgent = nil
            threadFallbacks = nil
        }
        threadMode = (try? c.decodeIfPresent(String.self, forKey: .threadMode)).flatMap { $0 }
        threadFastMode = (try? c.decodeIfPresent(Bool.self, forKey: .threadFastMode)).flatMap { $0 }
        threadCompaction = (try? c.decodeIfPresent(CompactionThreshold.self, forKey: .threadCompaction)).flatMap { $0 }
        pinned = try c.decodeIfPresent(Bool.self, forKey: .pinned) ?? false
        lead = try c.decodeIfPresent(Bool.self, forKey: .lead) ?? false
        position = try c.decodeIfPresent(Int.self, forKey: .position) ?? 0
        section = try c.decodeIfPresent(String.self, forKey: .section)
        hidden = try c.decodeIfPresent(Bool.self, forKey: .hidden) ?? false
        conversation = try? c.decodeIfPresent(Conversation.self, forKey: .conversation)
        notify = try c.decodeIfPresent(Bool.self, forKey: .notify)
        notificationLevel = try c.decodeIfPresent(NotificationLevel.self, forKey: .notificationLevel)
        connectors = try c.decodeIfPresent([String].self, forKey: .connectors) ?? []
        skills = try c.decodeIfPresent([String].self, forKey: .skills) ?? []
        // The name of its computer on a bot of another one (`RemoteBot`), which reads it itself.
        computer = (try? c.decodeIfPresent(Bool.self, forKey: .computer)) ?? false
        browser = try c.decodeIfPresent(Bool.self, forKey: .browser)
        manageTeam = try c.decodeIfPresent(Bool.self, forKey: .manageTeam)
        offeredToNetwork = try c.decodeIfPresent(Bool.self, forKey: .offeredToNetwork)
        reachableByAssistants = try c.decodeIfPresent(Bool.self, forKey: .reachableByAssistants)
        createdBy = try c.decodeIfPresent(String.self, forKey: .createdBy)
        sharedMemory = try c.decodeIfPresent(Bool.self, forKey: .sharedMemory)
        harnessMemory = try c.decodeIfPresent(Bool.self, forKey: .harnessMemory)
        harnessMemoryShared = try c.decodeIfPresent(Bool.self, forKey: .harnessMemoryShared)
        codyncMemory = try? c.decodeIfPresent(Bool.self, forKey: .codyncMemory)
        rememberPerson = try? c.decodeIfPresent(Bool.self, forKey: .rememberPerson)
        rememberingPerson = try? c.decodeIfPresent(Bool.self, forKey: .rememberingPerson)
        dreamAgent = try? c.decodeIfPresent(BotFallback.self, forKey: .dreamAgent)
        dreamModelRule = (try? c.decodeIfPresent(String.self, forKey: .dreamModelRule)).flatMap { $0 }.map { DreamModelRule(rawValue: $0) ?? .cheapest }
        dreamModels = try? c.decodeIfPresent([String: String].self, forKey: .dreamModels)
        dreamIdleMinutes = try? c.decodeIfPresent(Int.self, forKey: .dreamIdleMinutes)
        dreamBatch = try? c.decodeIfPresent(Int.self, forKey: .dreamBatch)
        compaction = try c.decodeIfPresent(CompactionThreshold.self, forKey: .compaction)
        compactionTokens = try? c.decodeIfPresent(TokenRange.self, forKey: .compactionTokens)
        agentCompactSize = try? c.decodeIfPresent(Int.self, forKey: .agentCompactSize)
        idleCompaction = (try? c.decodeIfPresent(Bool.self, forKey: .idleCompaction)).flatMap { $0 }
        idleCompactionFrom = (try? c.decodeIfPresent(SettingSource.self, forKey: .idleCompactionFrom)).flatMap { $0 }
        idleCompactionVia = (try? c.decodeIfPresent(String.self, forKey: .idleCompactionVia)).flatMap { $0 }
        idleCompactionAfter = (try? c.decodeIfPresent(Int.self, forKey: .idleCompactionAfter)).flatMap { $0 }
        idleCompactionSize = (try? c.decodeIfPresent(Int.self, forKey: .idleCompactionSize)).flatMap { $0 }
        idleCompactionAdvice = (try? c.decodeIfPresent(IdleAdvice.self, forKey: .idleCompactionAdvice)).flatMap { $0 }
        cacheWarming = (try? c.decodeIfPresent(Bool.self, forKey: .cacheWarming)).flatMap { $0 }
        cacheWarmingFrom = (try? c.decodeIfPresent(SettingSource.self, forKey: .cacheWarmingFrom)).flatMap { $0 }
        memoryRev = try c.decodeIfPresent(Int64.self, forKey: .memoryRev)
        autoName = try c.decodeIfPresent(Bool.self, forKey: .autoName) ?? false
        plain = (try? c.decodeIfPresent(Bool.self, forKey: .plain)) ?? false
        createdAt = try c.decodeIfPresent(Int64.self, forKey: .createdAt) ?? 0
        rev = try c.decodeIfPresent(Int64.self, forKey: .rev) ?? 0
        status = Bot.status(wire: try c.decodeIfPresent(String.self, forKey: .status) ?? "idle")
        activity = try c.decodeIfPresent(String.self, forKey: .activity) ?? ""
        startedAt = try c.decodeIfPresent(Int64.self, forKey: .startedAt)
        answering = (try? c.decodeIfPresent([Answering].self, forKey: .answering)) ?? []
        workingChat = try c.decodeIfPresent(String.self, forKey: .workingChat)
        runningMode = try c.decodeIfPresent(String.self, forKey: .runningMode)
        modeWaits = try? c.decodeIfPresent(ModeWaits.self, forKey: .modeWaits)
        agentStep = try? c.decodeIfPresent(AgentStep.self, forKey: .agentStep)
        resting = (try? c.decodeIfPresent([AgentRest].self, forKey: .resting)) ?? []
        agentCommands = (try? c.decodeIfPresent([AgentCommand].self, forKey: .agentCommands)) ?? []
        sideUnavailable = try? c.decodeIfPresent(String.self, forKey: .sideUnavailable)
        devServers = (try? c.decodeIfPresent([DevServer].self, forKey: .devServers)) ?? []
        work = (try? c.decodeIfPresent(WorkList.self, forKey: .work))?.tasks ?? []
        // Null is no ceiling; no field, a host before the box.
        maxThreads = c.contains(.maxThreads) && (try? c.decodeNil(forKey: .maxThreads)) == true ? .unlimited
            : (try? c.decodeIfPresent(Int.self, forKey: .maxThreads)).map {
                .count(min(max($0, Bot.maxThreadsRange.lowerBound), Bot.maxThreadsRange.upperBound))
            }
        groupChats = (try? c.decodeIfPresent(GroupChatList.self, forKey: .groupChats))?.threads ?? []
        threadWorktrees = try? c.decodeIfPresent(Bool.self, forKey: .threadWorktrees)
        slowNearLimit = try? c.decodeIfPresent(Bool.self, forKey: .slowNearLimit)
        slowNearLimitPercent = try? c.decodeIfPresent(Int.self, forKey: .slowNearLimitPercent)
        pauseNearLimit = try? c.decodeIfPresent(Bool.self, forKey: .pauseNearLimit)
        pauseNearLimitPercent = try? c.decodeIfPresent(Int.self, forKey: .pauseNearLimitPercent)
        agentMessaging = try? c.decodeIfPresent(Bool.self, forKey: .agentMessaging)
        harnessMcp = try? c.decodeIfPresent(Bool.self, forKey: .harnessMcp)
        limits = Limit.decodeMap(try? c.decodeIfPresent([String: LenientLimit].self, forKey: .limits))
        gitRepo = (try? c.decodeIfPresent(Bool.self, forKey: .gitRepo)) ?? false
        projects = try? c.decodeIfPresent([String].self, forKey: .projects)
        projectGitRepos = (try? c.decodeIfPresent([Bool].self, forKey: .projectGitRepos)) ?? []
        worktreeMode = try? c.decodeIfPresent(WorktreeMode.self, forKey: .worktreeMode)
        sharedFolders = try? c.decodeIfPresent([String: [String]].self, forKey: .sharedFolders)
        projectSettings = try? c.decodeIfPresent(ProjectSettings.self, forKey: .projectSettings)
        sandbox = try? c.decodeIfPresent(BotSandbox.self, forKey: .sandbox)
        gitInstalled = try? c.decodeIfPresent(Bool.self, forKey: .gitInstalled)
        // One this app can't read (no text) offers plans as before: the host still refuses one with its notice.
        planUnavailable = (try? c.decodeIfPresent(PlanUnavailable.self, forKey: .planUnavailable)).flatMap { $0 }
        outside = try? c.decodeIfPresent(Outside.self, forKey: .outside)
        unread = try c.decodeIfPresent(Int.self, forKey: .unread) ?? 0
        waiting = try c.decodeIfPresent(Int.self, forKey: .waiting) ?? 0
        // One this app doesn't know (a newer host's) shows none.
        dot = c.contains(.dot) ? (try? c.decodeIfPresent(NotificationDot.self, forKey: .dot)) ?? nil
            : .ofChat(unread: unread, waiting: waiting)
        lastMessage = try c.decodeIfPresent(String.self, forKey: .lastMessage)
        lastMine = try c.decodeIfPresent(Bool.self, forKey: .lastMine) ?? false
        lastAt = try c.decodeIfPresent(Int64.self, forKey: .lastAt) ?? createdAt
    }
}

/// When a bot's threads get a git worktree of their own, in a project that is a git repository.
public enum WorktreeMode: String, Codable, CaseIterable, Sendable {
    case off, sideBySide, always

    /// Its name, a phrase to look up.
    public var title: String {
        switch self {
        case .off: "Off"
        case .sideBySide: "Side by side"
        case .always: "Always"
        }
    }

    /// What it does, in one line: a phrase to look up.
    public var line: String {
        switch self {
        case .off: "Threads work in the project itself"
        case .sideBySide: "A thread gets its own worktree when another thread works in the same repository"
        case .always: "Every thread works in a worktree of its own; your checkout is never touched"
        }
    }
}

extension String {
    /// A folder path's name: its last component (`/` or `\` separated), or the path itself.
    public var folderName: String {
        split { $0 == "/" || $0 == "\\" }.last.map(String.init) ?? self
    }
}
