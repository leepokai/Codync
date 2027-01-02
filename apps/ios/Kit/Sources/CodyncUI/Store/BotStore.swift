import CodyncKit
import Foundation
import Observation

/// Opens the screen viewer, optionally watching a bot that's using the computer.
public struct ScreenRequest: Identifiable, Hashable, Sendable {
    public var watching: String?
    public var id: String { watching ?? "computer" }
    public init(watching: String? = nil) { self.watching = watching }
}

/// Where a message from this phone is: on its way, waiting in the relay mailbox for an offline
/// computer, accepted by the computer, or not sent.
public enum SendProgress: Sendable {
    case sending, queued, delivered, failed, cancelled
}

/// One computer's mirror (bots, transcripts) for a client (iPhone app, Mac window), kept by one
/// events stream (catch-up since `rev`, then live) over the encrypted channel.
/// `AccountStore` holds one per computer.
@MainActor
@Observable
public final class BotStore {
    var interruptedBrowsers: [String: String] = [:]
    var browserGrants: [String: BrowserGrant] = [:]
    var browserTaking: Set<String> = []
    var browserLeaving: Set<String> = []
    public internal(set) var icons: [String: CustomIcon] = [:]
    var iconsRevision: Int64 = -1
    var iconsEpoch: UInt64 = 0
    public enum Connection: Equatable {
        case unpaired
        case connecting
        case online
        /// The relay says the computer isn't connected; messages can wait in its mailbox. `waking`: the relay is
        /// starting it (a cloud computer asleep).
        case computerOffline(lastSeen: Date?, waking: Bool = false)
        /// Can't reach the computer at all (no direct route, no relay), or it can't confirm this
        /// device's access for now.
        case offline(String)
        /// Revoked, or the computer's identity changed.
        case unauthorized(String)
    }

    public private(set) var computer: Computer
    public internal(set) var connection: Connection = .connecting {
        didSet { if connection != .connecting { unanswered = connection != .online } }
    }
    /// It couldn't be reached since it last answered: the attempts that follow aren't waited for.
    private var unanswered = false
    /// The first catch-up has arrived: everything the host had when this app connected.
    public internal(set) var caughtUp = false
    var catchUpRev = Int64.max
    /// Bots were kept from an earlier launch: they show before the computer says which it has now.
    var keepsBots = false
    /// What it has to say is waited for; not of a computer that can't be reached, turned this phone away or needs an update.
    var answers: Bool { mismatch == nil && (connection == .online || connection == .connecting && !unanswered) }
    /// Its bots are on their way for the first time.
    public var awaitsBots: Bool { !caughtUp && !keepsBots && answers }
    /// When the Bots list last said *No bots yet* of it (ms); nil again once that is counted as said too early.
    @ObservationIgnored private(set) var listedEmptyAt: Int64?

    /// The Bots list says *No bots yet* of it. One that doesn't answer isn't noted: nobody can know there.
    public func listedEmpty() { if answers { listedEmptyAt = Int64(Date.now.timeIntervalSince1970 * 1000) } }

    /// A bot came: was it there when the list said that there is none? A minute is for the computer's clock.
    func checkListedEmpty() {
        guard let said = listedEmptyAt, roster.contains(where: { $0.createdAt < said - 60_000 }) else { return }
        listedEmptyAt = nil
        Analytics.shared.capture(.botListEmptyEarly)
    }

    /// This events stream has delivered its whole catch-up; false again as soon as the stream stops or is replaced.
    var streamCaughtUp = false
    /// Online and caught up on this stream: the roster matches the host, so the icon badge stops using
    /// the computer's alert counts.
    var rosterIsCurrent: Bool { connection == .online && streamCaughtUp }
    /// The `since` this connection's events stream was opened with; the `hello` that opens its
    /// catch-up reads it (after a mirror reset `rev` no longer says what was requested).
    var requestedSince: Int64 = 0
    /// Per bot, the lowest synced main-chat `seq` held when this connection's catch-up began
    /// (empty when it began from rev 0). See `isOutsideLoadedWindow`.
    var windowFloors: [String: Int64] = [:]
    static let dropGrace: Duration = .seconds(5)
    static let initialConnectionGrace: Duration = .seconds(1)
    var heldDrop: Connection?
    var dropTimer: Task<Void, Never>?
    /// How long an action waits for a reconnect before it gives up.
    static let actionPatience: Duration = .seconds(20)
    /// Actions waiting for the link to come back.
    var waiting = 0
    public internal(set) var hostRoute: HostRoute?
    public internal(set) var client: HostClient?
    public internal(set) var hello: Hello?
    /// Summaries for the roster pins and the workflow list. Not written into the bot cache, and not a rev.
    public internal(set) var workflows: [WorkflowSummary] = []
    /// Bumped when an open workflow should reload its graph.
    public internal(set) var workflowReload = 0
    /// Bumped when an open run should reload. Run and step events do not reload a graph.
    public internal(set) var workflowRunReload = 0
    /// Per bot, bumped when its other computers changed (`botComputers` event): its open Computer page asks again.
    public internal(set) var botComputersReload: [String: Int] = [:]
    /// The bots whose Sandbox change the host hasn't answered yet.
    public internal(set) var sandboxSaving: Set<String> = []
    public internal(set) var deletedWorkflows: Set<String> = []
    /// The host's version and `minApp`, kept even when the rest of its `hello` can't be read.
    public internal(set) var hostVersion: HostVersion?
    /// The computer refused this app's handshake (`LinkState.refused`): which side must update. Cleared once it connects.
    public internal(set) var refusal: VersionMismatch?
    /// An update this phone asked of the computer; cleared when its version changes.
    public internal(set) var hostUpdate: HostUpdate?
    /// Who runs it when it's a Codync Cloud computer, as the account lists it; nil for the user's own.
    public internal(set) var cloudHosting: CloudHosting?
    /// This cloud computer has been behind this app for longer than its update takes (`watchCloudUpdate`): it stopped updating.
    public internal(set) var cloudUpdateStalled = false
    @ObservationIgnored var cloudUpdateWatch: Task<Void, Never>?
    public internal(set) var bots: [String: Bot] = [:] { didSet { botsById.changed(to: bots) } }
    public internal(set) var entries: [String: [Entry]] = [:] {
        didSet {
            chatRows.changed(to: entries)
            chatEntries.changed(to: entries)
            chatPages.changed(to: entries)
        }
    }
    /// Threads' transcripts as they come in, by thread id: never part of a chat, and gone with the thread.
    public internal(set) var threadEntries: [String: [Entry]] = [:] { didSet { transcripts.changed(to: threadEntries) } }
    @ObservationIgnored private let botsById = ObservedByKey<Bot, Bot?> { $0 }
    @ObservationIgnored private let chatRows = ObservedByKey<[Entry], [Entry]> { ($0 ?? []).filter { $0.isShown && $0.isChat } }
    @ObservationIgnored private let chatEntries = ObservedByKey<[Entry], [Entry]> { ($0 ?? []).filter(\.isShown) }
    /// Whether the computer can be asked for what came before: it needs an entry the computer numbered, a step's too.
    @ObservationIgnored private let chatPages = ObservedByKey<[Entry], Bool> {
        ($0 ?? []).contains { $0.isShown && $0.seq > 0 && $0.seq != Int64.max }
    }
    @ObservationIgnored private let transcripts = ObservedByKey<[Entry], [Entry]> { $0 ?? [] }
    /// Ended threads older than the bots' `work` carries, as far as the Threads list paged them (`BotStore+OlderThreads`).
    public internal(set) var olderThreads = OlderThreadList()
    /// Moved on when the older threads start over (a new `hello`, another keep choice): a page asked before is dropped.
    public internal(set) var olderThreadsGeneration = 0
    /// *Show bot threads' status* as the mirror last saved it: what the Threads list goes by until a `hello` comes.
    var cachedBotThreadStatus: Bool?
    /// A page of older threads came since launch (`thread_list_moved_on_open`).
    @ObservationIgnored var olderThreadsOpened = false
    var loadingOlderThreads = false
    public internal(set) var usage: Usage
    /// The newest order still to send, and the task sending them (`setUsageOrder`).
    @ObservationIgnored var usageOrderWaiting: [String]?
    @ObservationIgnored var usageOrderSending: Task<Void, Never>?
    /// The computer's remote screen (`nil`: the host predates it).
    public internal(set) var screen: ScreenState?
    /// The computer's network of the user's computers (`nil`: the host predates it).
    public internal(set) var network: NetworkView?
    /// Its networks as it listed itself when it was last heard, for what its bots are called there while it is away
    /// (`GroupHomes`); nil where it never said.
    @ObservationIgnored var keptNetworks: [NetworkView.Network]?
    /// The apps given MCP access here, as last read (`nil`: not read yet).
    public internal(set) var mcpApps: [McpApp]?
    /// The latest read of `mcpApps` started: an older one's reply is dropped.
    @ObservationIgnored var mcpAppsRead = 0
    /// The computer's installs, running on their own or just ended (`agentSetups`).
    public internal(set) var agentSetups: [AgentSetup] = []
    /// The computer keeps an install running with no app watching (`agentSetups` in its stream's hello); an older one
    /// ends it when its terminal closes.
    var runsSetups = false
    /// Installs that ended or ask something since the user last looked: Extensions shows each until it is opened or
    /// put away.
    public internal(set) var setupNotices: [AgentSetup] = []
    /// Installed on the computer, for the Plugins screen and bot settings.
    public internal(set) var installedConnectors: [InstalledConnector] = []
    /// The last `agentMcp` answer per agent and login (`agentMcp(for:)`), so a reopened card shows at once.
    private var agentMcpCache: [AgentLogin: AgentMcp] = [:]
    public internal(set) var installedSkills: [InstalledSkill] = []
    /// Bots whose older history has been fully paged in.
    public internal(set) var historyComplete: Set<String> = []
    /// The groups of other computers whose newest messages this device may not have (`BotStore+GroupsAcross`).
    var groupsToRead: Set<String> = []
    var composerDrafts: [String: String] = [:]
    /// Files going out with each draft's next message (`BotStore+DraftFiles`).
    var composerFiles: [String: [OutgoingFile]] = [:]
    /// What was pasted into each draft, sent along so memory never takes it as the user's own words.
    @ObservationIgnored var composerPasted: [String: [String]] = [:]
    public let fileDownloads = FileDownloads()
    var artifacts = ArtifactCache()
    /// The agents' model lists this computer gave (`models(for:)`): a model panel opens on one at once.
    private var modelLists: [AgentLogin: AgentModels] = [:]
    public var lastError: String?
    /// The open conversation (navigation path).
    public var selection: String?
    /// The remote screen viewer (iPhone); `codync://screen` opens it.
    public var screenRequest: ScreenRequest?

    /// A bot whose details its conversation should open (from the view of all bots' work), on which page, consumed
    /// by it.
    public internal(set) var detailsRequest: (botId: String, tab: DetailsTab)?

    /// A task whose card its bot's conversation should bring into view, consumed by it.
    public internal(set) var cardRequest: (botId: String, task: WorkTask)?

    /// A Shortcuts request, consumed by the matching conversation.
    public internal(set) var voiceCallRequest: String?
    @ObservationIgnored var preparingVoiceCall: UUID?

    // Platform hooks (push registration, Live Activities, widgets).
    /// Each time the channel becomes ready.
    public var onConnected: (@MainActor (BotStore) -> Void)?
    public var onBotUpdated: (@MainActor (Bot) -> Void)?
    /// A message to the bot from this phone moved along (the Live Activity follows it).
    public var onSent: (@MainActor (Bot, SendProgress) -> Void)?
    /// A prompt reached the computer or its mailbox.
    var onPromptSent: @MainActor () -> Void = { ReviewInvitation.shared.sent() }
    /// A bot appeared, changed or went away, or this stream's catch-up finished (`rosterIsCurrent`).
    var onRosterChanged: (@MainActor () -> Void)?
    /// Bots deleted on this phone, until the computer says so too.
    @ObservationIgnored var deletedHere: Set<String> = []
    /// A bot went away (deleted here or elsewhere): a chat open on it closes.
    var onBotDeleted: (@MainActor (_ botId: String, _ elsewhere: Bool) -> Void)?
    /// A thread was dropped here: a page open on it closes.
    var onThreadDropped: (@MainActor (_ botId: String, _ taskId: String) -> Void)?
    /// The computer's addresses or keys changed (merged from its `hello`); persist it.
    var onComputerChanged: (@MainActor (Computer) -> Void)?

    public let storage: SharedStore.Context
    /// Opens a channel to the computer as it is now: its route, and the addresses and keys merged since.
    let makeTransport: @MainActor (Computer) async throws -> any HostTransport
    var transport: (any HostTransport)?
    var retired = false
    /// Files of messages not delivered yet (by client nonce), kept for a retry.
    @ObservationIgnored var outgoingFiles: [String: [OutgoingFile]] = [:]
    /// The message sent from here last: its row in the queue scrolls into view (`QueuedMessages`).
    @ObservationIgnored var lastSentNonce: String?
    /// Section moves shown but not answered yet, oldest first.
    @ObservationIgnored var pendingSectionMoves: [SectionMove] = []

    var rev: Int64 = 0
    var hostId: String?
    var streamTask: Task<Void, Never>?
    /// Replacing or dropping it clears `streamCaughtUp`: no new stream has caught up yet.
    var eventsTask: Task<Void, Never>? { didSet { streamCaughtUp = false } }
    var isActive = true
    /// A call's audio: what the computer tells its voice (`CallCue`), and its end.
    struct VoiceCall {
        let hear: @MainActor (CallCue) -> Void
        let end: @MainActor () -> Void
    }
    @ObservationIgnored var voiceCalls: [UUID: VoiceCall] = [:]
    /// The newest cue each call heard (`CallCue.seq`), kept across engine switches: a replayed one isn't said again.
    @ObservationIgnored var heardCues: [UUID: Int64] = [:]
    @ObservationIgnored var shortcutSends = 0
    /// Calls whose end is still on its way to the computer.
    @ObservationIgnored var callEnds = 0
    var saveTask: Task<Void, Never>?
    var rewound = false
    /// While everything is fetched again (`refetchAll`): the entries the computer has sent since it began.
    var refetched: Set<String>?
    /// Events stayed undecodable after the rewind.
    var unreadable = false
    /// This app's marketing version, compared with the host's `minApp`.
    private let appVersion: String
    /// While one side needs an update there's nothing to sync; `hello` is asked again this often.
    static let mismatchRecheck: Duration = .seconds(30)

    /// Permission cards whose answer is on its way, with the chosen option: the card shows
    /// a spinner on it and takes no second answer.
    public internal(set) var answering: [String: String] = [:]

    /// The last queued message brought back to a message box (`recallQueued`): the box flashes and takes its quote.
    public internal(set) var lastRecall: Recall?

    /// The chats on screen, by the view showing each.
    @ObservationIgnored var readingViews: [UUID: String] = [:]

    /// What the mirror was synced under (`syncStamp`): from the cache, then from each hello. Nil: nothing held yet.
    var cacheStamp: String?

    /// Loads this context's `DeviceIdentity` itself.
    public convenience init(computer: Computer, storage: SharedStore.Context) {
        self.init(computer: computer, storage: storage) { current in
            try await HostConnector.connect(current, identity: try DeviceIdentity.load(context: storage))
        }
    }

    init(computer: Computer, storage: SharedStore.Context,
         appVersion: String = AppVersion.current,
         transport: @escaping @MainActor (Computer) async throws -> any HostTransport) {
        self.appVersion = appVersion
        self.computer = computer
        self.storage = storage
        makeTransport = transport
        usage = storage.usage[computer.id] ?? Usage()
        composerDrafts = Self.chatDrafts(storage.composerDrafts[computer.id] ?? [:])
        restoreComposerFiles()
        loadCache()
        watchCloudUpdate()
    }

    // MARK: derived

    /// Offline in any way: the computer is off, unreachable, or refuses this device.
    public var isOffline: Bool {
        switch connection {
        case .computerOffline, .offline, .unauthorized: true
        default: false
        }
    }

    /// Offline, but sends can wait in the relay mailbox until the computer is back.
    public var canQueue: Bool {
        // Only the warning is delayed; relay delivery can queue during that grace.
        if case .computerOffline = heldDrop ?? connection { computer.mailboxKey != nil && transport is any RemoteTransport } else { false }
    }

    /// Can't reach a computer with no relay: text waits on this phone until it can (`sendHeld`).
    public var holdsOnPhone: Bool {
        guard computer.cloud == nil else { return false }
        switch connection {
        case .connecting, .offline: return true
        default: return false
        }
    }

    /// What headers show: a reconnect the grace period keeps quiet reads "Connecting…"
    /// as soon as an action is waiting on it.
    public var shownConnection: Connection { waiting > 0 && connection == .online ? .connecting : connection }

    public var hostName: String { hello?.name ?? computer.name }

    /// Which side must update before this app and the host can work together
    /// (docs/reference/compatibility.md). `nil` until the host has answered, and whenever
    /// a version can't be read: an unknown is never a reason to lock someone out.
    public var mismatch: VersionMismatch? {
        if let reason = AppFloor.shared.reason { return .appFloor(reason: reason) }
        if let refusal { return refusal }
        guard let hostVersion else { return nil }
        if let found = VersionMismatch.check(app: appVersion, hostVersion: hostVersion.version, minApp: hostVersion.minApp) {
            return found
        }
        // The host sends data this app can't read and is newer: this app is behind,
        // whatever the host's `minApp` says.
        if unreadable, AppVersion.isBelow(appVersion, hostVersion.version) {
            return .updateApp(minimum: hostVersion.version)
        }
        return nil
    }

    /// A Codync Cloud computer older than this app's `minHost`: the cloud updates it on its own (this app's
    /// `Codync-App` header asks for it), so nobody has to update it.
    public var awaitsCloudUpdate: Bool {
        if case .updateHost = mismatch { cloudHosting != nil } else { false }
    }

    /// The cloud is moving this computer to the host this app needs, and that hasn't taken longer than it should: it
    /// reads as updating, not as something for the user to do.
    public var isCloudUpdating: Bool { awaitsCloudUpdate && !cloudUpdateStalled }

    /// The cloud's update of this computer never landed: the card says so instead of spinning for good.
    public var isCloudUpdateStalled: Bool { awaitsCloudUpdate && cloudUpdateStalled }

    /// A Codync Cloud computer that's asleep, or on its way up: a connection or a message wakes it, so it isn't offline.
    public var isAsleep: Bool {
        if case .computerOffline = connection { isWaking || cloudHosting?.state.isAsleep == true } else { false }
    }

    /// The relay is waking this cloud computer (about 10 to 30 seconds): it's coming, not offline. Only the relay says
    /// so: the account list's `starting` stays after a wake whose host never came back.
    public var isWaking: Bool {
        if case .computerOffline(_, waking: true) = connection { true } else { false }
    }

    /// Can't be reached, and not because it's updating or asleep (or waking): messaging a sleeping cloud computer
    /// wakes it (Android `AppState.unreachable`).
    public var isUnreachable: Bool { isOffline && !isUpdating && !isAsleep && refusal == nil }
    /// Its heading offers Reconnect: unreachable with access, since a retry without it fails the same way.
    public var canReconnect: Bool {
        if case .unauthorized = connection { return false }
        return isUnreachable
    }

        /// Roster order: the lead, pinned bots, then where the user dragged them, then most recent activity.
    public var roster: [Bot] {
        bots.values.filter { !$0.hidden && !$0.isConversation }.sorted {
            if $0.band != $1.band { return $0.band < $1.band }
            if $0.position != $1.position { return $0.position < $1.position }
            return $0.lastAt > $1.lastAt
        }
    }

    /// The visible bots run more than one agent, so the roster marks each with its agent's logo. Not before
    /// `hello`: it names the logos, and without it every badge would be the same generic one.
    public var mixesAgents: Bool { hello != nil && bots.values.filter { !$0.hidden }.mixesAgents }

    /// Every section on this computer by name, hidden and pinned bots' too (a row's "Move to section").
    public var sections: [String] { RosterSection.sorted(Set(bots.values.compactMap(\.section))) }

    /// The host has answered and works with this app (`mismatch` nil): the controls that call it (sections, the lead,
    /// a queued message's actions, Select Text, rewind, the Library, renaming the computer) wait for this, so a host
    /// below `minHost` offers nothing that would fail.
    public var hostSupported: Bool { hostVersion != nil && mismatch == nil }

    /// Section controls (a bot's `section`, `renameSection`, "Move to section") show on a supported host.
    public var supportsSections: Bool { hostSupported }

    /// "Make lead agent" (`setLead`) and the lead's Delete wait for a supported host.
    public var supportsLeadChoice: Bool { hostSupported }

    /// The first host that goes without a lead on request (`removeLead`).
    static let removeLeadHost = "2.66.0"

    /// "Remove as lead agent" (`removeLead`) shows only on a host that has it.
    public var supportsLeadRemoval: Bool {
        hostSupported && hostVersion.map { !AppVersion.isBelow($0.version, Self.removeLeadHost) } ?? false
    }

    /// A queued message is sent now (`steer`) or taken back (`unqueue`) on a supported host; before that it only shows.
    public var supportsQueueActions: Bool { hostSupported }

    /// From host 2.59.1 a queued message comes back to the message box to edit (`recallQueued`); an older host shows no Edit.
    public var supportsRecall: Bool {
        hostVersion.map { !AppVersion.isBelow($0.version, recallHost) } ?? false
    }

    /// Select Text replies to a part of a message (`send`'s `replyPart`) on a supported host.
    public var supportsReplyPart: Bool { hostSupported }

    /// Display name for a harness id, as the host reports it (falls back to the built-in list).
    public func backendName(_ id: String) -> String {
        hello?.backends.first { $0.id == id }?.name ?? BackendInfo.name(id)
    }

    /// "Claude Code (Work)": a login on a login profile, and the computer's own when `own` asks for it by name (two logins
    /// of one agent).
    func loginName(_ login: AgentLogin, own: Bool) -> String {
        let backend = hello?.backends.first { $0.id == login.backend }
        let agent = backendName(login.backend)
        let profile = login.loginProfile.map { id in backend?.loginProfiles?.first { $0.id == id }?.name ?? L10n.tr("New login profile") }
            ?? (own ? backend?.defaultLoginProfile?.name ?? L10n.tr("Default login profile") : nil)
        return profile.map { "\(agent) (\($0))" } ?? agent
    }

    /// A fallback phrase in the app's language, its names put in after (a name holding " while " stays whole).
    func filled(_ phrase: FallbackPhrase) -> String { L10n.fill(L10n.tr(phrase.key), phrase.values) }

    /// The ACP registry id an agent's logo is under.
    func agentRegistry(_ id: String) -> String {
        hello?.backends.first { $0.id == id }?.registry ?? id
    }

    /// `backends` as the Agent pickers list them, once per login (`Backend.loginSeats`).
    func loginSeats(_ backends: [Backend], on: AgentLogin, logins: (Backend) -> [String?]? = { _ in nil }) -> [LoginSeat] {
        backends.flatMap { backend in
            let label = backend.available ? backend.name : L10n.tr(backend.pickerName)
            return backend.loginSeats(label: label, on: on, logins: logins(backend))
        }
    }

    /// `login` as the Agent pickers name it, listed or not.
    func seat(of login: AgentLogin) -> LoginSeat {
        loginSeats(hello?.backends.filter { $0.id == login.backend } ?? [], on: login) { _ in [login.loginProfile] }.first
            ?? LoginSeat(login: login, agent: backendName(login.backend))
    }

    /// The agents a chat's box can switch its bot to, once per login: the installed ones and the one in use.
    public func readySeats(on: AgentLogin) -> [LoginSeat] {
        loginSeats((hello?.backends ?? []).filter { $0.available || $0.id == on.backend }, on: on)
    }

    /// The bots hidden from the list, never the plain box; unsorted: `HiddenRoster.items` orders them.
    public var hiddenBots: [Bot] { bots.values.filter { $0.hidden && !$0.plain } }
    /// The box of threads that run without a bot: a hidden bot of the host's own, listed only on the Threads tab.
    public var plainBox: Bot? { bots.values.first(where: \.plain) }

    /// Everything in a bot's or group's chat this device has, oldest first (steps included).
    /// A chat as the views read it (`Entry.isShown`). The rest stays only in `entries`, for `upsert`'s rev guard against
    /// a late response.
    /// Like `bot`, `messages` and `transcript`, it follows its own key alone (`ObservedByKey`), so it is read from the
    /// storage: `entries` itself would tell the view of every chat.
    public func chat(_ botId: String) -> [Entry] { chatEntries.read(botId, in: _entries) }

    /// The chat's messages: `chat` without the steps between them, so a turn's steps don't draw them again.
    func messages(_ botId: String) -> [Entry] { chatRows.read(botId, in: _entries) }

    /// A thread's transcript as it came in so far.
    func transcript(_ threadId: String) -> [Entry] { transcripts.read(threadId, in: _threadEntries) }

    public func bot(_ id: String) -> Bot? { botsById.read(id, in: _bots) }

    /// Not while everything is fetched again (`refetchAll`): a page would sit below entries about to go.
    public func canLoadOlder(_ botId: String) -> Bool {
        refetched == nil && !historyComplete.contains(botId) && chatPages.read(botId, in: _entries)
    }

    /// The bots that take part in `group`, those of other computers last.
    public func members(of group: Bot) -> [Bot] {
        group.members.compactMap(bot) + group.facesElsewhere
    }

    /// The bot `id` names: one here, or one of another computer in a group.
    func side(_ id: String) -> Bot? {
        if let here = bot(id) { return here }
        guard id.contains("@") else { return nil }
        return bots.values.lazy.flatMap(\.remoteMembers).first { $0.id == id }?.bot.face
    }

    /// The conversations between two bots: in no list, but their waiting cards still count.
    public var conversations: [Bot] { bots.values.filter(\.isConversation) }

    /// Display name of an entry's author; one that isn't this computer's is the other side of a conversation.
    public func authorName(_ id: String?) -> String {
        guard let id else { return L10n.tr("A deleted bot") }
        // One of another computer that left the group goes by its address.
        return side(id)?.name ?? conversations.lazy.compactMap(\.conversation?.peer).first { $0.id == id }?.name
            ?? (id.contains("@") ? id : L10n.tr("A deleted bot"))
    }

    /// The model list `login` offers as this computer gave it last.
    func models(for login: AgentLogin) -> AgentModels? { modelLists[Self.listed(login)] }

    /// The model `pick` runs on, as its chip says it: its name and effort level, as the desktop's chip.
    func chipName(_ pick: ThreadPick) -> String {
        AgentModels.chipText(models(for: pick.login), model: pick.model.id, options: pick.model.options, default: L10n.tr("Default"))
    }

    func keepModels(_ list: AgentModels, for login: AgentLogin) { modelLists[Self.listed(login)] = list }

    /// The MCP servers `login` reaches as this computer gave them last.
    func agentMcp(for login: AgentLogin) -> AgentMcp? { agentMcpCache[Self.listed(login)] }

    func keepAgentMcp(_ answer: AgentMcp, for login: AgentLogin) { agentMcpCache[Self.listed(login)] = answer }

    /// An empty login profile is the default login.
    private static func listed(_ login: AgentLogin) -> AgentLogin {
        AgentLogin(backend: login.backend, loginProfile: login.loginProfile.flatMap { $0.isEmpty ? nil : $0 })
    }

    func updateComputer(_ change: (inout Computer) -> Void) {
        var c = computer
        change(&c)
        guard c != computer else { return }
        computer = c
        onComputerChanged?(c)
    }
}
