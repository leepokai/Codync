import Foundation

/// One piece of work in a bot's box (the host's `chat/work/`), as its bot carries it (`bot.work`): the live and
/// waiting tasks in dispatch order, then the ones that ended in the last day. A thread (with its own session) works it;
/// `thread` names it, for its transcript (`threadEntries`). What the words say is decided here, the same on Android
/// and the desktop.
public struct WorkTask: Codable, Identifiable, Hashable, Sendable {
    public enum Status: String, Codable, Sendable {
        case waiting, working, needsYou, done, failed, stopped

        /// A thread has it now.
        public var isLive: Bool { self == .working || self == .needsYou }
        public var hasEnded: Bool { self == .done || self == .failed || self == .stopped }

        /// The status in words: a phrase to look up.
        public var word: String {
            switch self {
            case .waiting: "Waiting"
            case .working: "Working"
            case .needsYou: "Needs you"
            case .done: "Done"
            case .failed: "Failed"
            case .stopped: "Stopped"
            }
        }
    }

    /// Why a waiting task waits. One that doesn't read (a kind a newer host adds) is left out.
    public struct Wait: Codable, Hashable, Sendable {
        public enum Kind: String, Codable, Sendable {
            /// It starts when a thread is free.
            case next
            /// `ahead` tasks start before it.
            case behind
            /// It follows a task a thread still works on.
            case after
            /// The agent is near its usage limit.
            case usage
            /// Every agent of its chain is out of usage: its messages go out again when the first limit resets (`at`).
            case limitReset
        }

        public var kind: Kind
        public var ahead: Int
        /// For `usage`: the agent near its limit, by name (`Claude Code`). Nil from an older host.
        public var agent: String?
        /// For `limitReset`: when the limit resets and the messages go again (ms).
        public var at: Int64?

        public init(_ kind: Kind, ahead: Int = 0, agent: String? = nil, at: Int64? = nil) {
            self.kind = kind
            self.ahead = ahead
            self.agent = agent
            self.at = at
        }

        public init(from decoder: Decoder) throws {
            let c = try decoder.container(keyedBy: CodingKeys.self)
            kind = try c.decode(Kind.self, forKey: .kind)
            ahead = (try? c.decodeIfPresent(Int.self, forKey: .ahead)) ?? 0
            agent = (try? c.decodeIfPresent(String.self, forKey: .agent)).flatMap { $0.isEmpty ? nil : $0 }
            at = (try? c.decodeIfPresent(Int64.self, forKey: .at)) ?? nil
        }
    }

    /// The fallback step its thread runs on (`runsOn`, `loginProfile` and `model` are already that step's), and the head of
    /// its chain it goes back to: the thread's pick, else its bot's own agent.
    public struct Fallback: Codable, Hashable, Sendable {
        public struct Head: Codable, Hashable, Sendable {
            public var agent: String
            public var loginProfile: String?
            /// Its model; nil from an older host.
            public var model: String?

            public init(agent: String, loginProfile: String? = nil, model: String? = nil) {
                self.agent = agent
                self.loginProfile = loginProfile
                self.model = model
            }
        }

        /// 1 for the first fallback.
        public var step: Int
        public var agent: String
        public var loginProfile: String?
        public var model: String?
        public var head: Head
        /// Why the head rests and until when; nil once it doesn't.
        public var headRest: HeadRest?
        /// The head rests no more: the thread's next message goes back to it.
        public var headBack: Bool

        public init(step: Int, agent: String, loginProfile: String? = nil, model: String? = nil, head: Head,
                    headRest: HeadRest? = nil, headBack: Bool = false) {
            self.step = step
            self.agent = agent
            self.loginProfile = loginProfile
            self.model = model
            self.head = head
            self.headRest = headRest
            self.headBack = headBack
        }

        /// Lenient past which agent it runs and goes back to.
        public init(from decoder: Decoder) throws {
            let c = try decoder.container(keyedBy: CodingKeys.self)
            step = (try? c.decodeIfPresent(Int.self, forKey: .step)) ?? 1
            agent = try c.decode(String.self, forKey: .agent)
            loginProfile = (try? c.decodeIfPresent(String.self, forKey: .loginProfile)).flatMap { $0?.isEmpty == false ? $0 : nil }
            model = (try? c.decodeIfPresent(String.self, forKey: .model)) ?? nil
            head = try c.decode(Head.self, forKey: .head)
            headRest = (try? c.decodeIfPresent(HeadRest.self, forKey: .headRest)) ?? nil
            headBack = (try? c.decodeIfPresent(Bool.self, forKey: .headBack)) ?? false
        }
    }

    /// Where a task came from when the bot didn't add it itself: a run of the routine `id`, or a request from the
    /// bot `id` (nil when the asking bot isn't one of this computer's). One of a kind this app doesn't know reads
    /// as the bot's own.
    public struct Source: Codable, Hashable, Sendable {
        public enum Kind: String, Codable, Sendable { case routine, request }

        public var kind: Kind
        public var id: String?

        public init(_ kind: Kind, id: String? = nil) {
            self.kind = kind
            self.id = id
        }

        public init(from decoder: Decoder) throws {
            let c = try decoder.container(keyedBy: CodingKeys.self)
            kind = try c.decode(Kind.self, forKey: .kind)
            id = try? c.decodeIfPresent(String.self, forKey: .id)
        }
    }

    /// The outside app that started a thread over MCP, as the host names it (its `client` and `level` aren't shown).
    public struct StartedBy: Codable, Hashable, Sendable {
        public var label: String

        public init(label: String) { self.label = label }
    }

    /// The group chat a member bot started it from (`add_task` in its reply there); only its name shows.
    public struct FromGroup: Codable, Hashable, Sendable {
        public var id: String
        public var name: String

        public init(id: String, name: String) {
            self.id = id
            self.name = name
        }
    }

    /// Who started it: the user (a thread started with a bot or without one), or its bot (its own task, a routine's
    /// run, another bot's request). Only the user's notify.
    public enum ThreadOrigin: String, Codable, Sendable { case user, bot }

    /// A git worktree of the task's own: its branch, and its folder on the computer.
    public struct Worktree: Codable, Hashable, Sendable {
        public var branch: String
        public var path: String

        public init(branch: String, path: String = "") {
            self.branch = branch
            self.path = path
        }

        /// Only one without a branch is unreadable.
        public init(from decoder: Decoder) throws {
            let c = try decoder.container(keyedBy: CodingKeys.self)
            branch = try c.decode(String.self, forKey: .branch)
            path = (try? c.decodeIfPresent(String.self, forKey: .path)) ?? ""
        }
    }

    /// A piece of work its thread's agent reports running in the background: a command, a workflow, a monitor.
    public struct BackgroundTask: Codable, Hashable, Sendable, Identifiable {
        public var id: String
        /// What the agent calls it: a workflow's name, a command's description.
        public var name: String
        /// What it does now, when the agent says (a workflow's phase and agent).
        public var activity: String?
        public var startedAt: Int64

        public init(id: String, name: String, activity: String? = nil, startedAt: Int64 = 0) {
            self.id = id
            self.name = name
            self.activity = activity
            self.startedAt = startedAt
        }

        /// Only one without an id is unreadable.
        public init(from decoder: Decoder) throws {
            let c = try decoder.container(keyedBy: CodingKeys.self)
            id = try c.decode(String.self, forKey: .id)
            name = (try? c.decodeIfPresent(String.self, forKey: .name)) ?? ""
            activity = (try? c.decodeIfPresent(String.self, forKey: .activity)).flatMap { $0.isEmpty ? nil : $0 }
            startedAt = (try? c.decodeIfPresent(Int64.self, forKey: .startedAt)) ?? 0
        }
    }

    /// How full its thread's conversation is, as its agent last said (ACP `usage_update`): shown in its Usage sheet,
    /// under the plan. The host sends only a reading with a window.
    public struct Context: Codable, Hashable, Sendable {
        /// Tokens in the context, and the window's size.
        public var used: Int64
        public var size: Int64

        public init(used: Int64, size: Int64) {
            self.used = used
            self.size = size
        }

        /// The share of the window in use, 0 to 100.
        public var percent: Int { Int(min(100, max(0, used * 100 / max(size, 1)))) }

        /// `176k of 200k tokens`.
        public func line(_ tr: (String) -> String = { L10n.tr($0) }) -> String {
            L10n.fill(tr("{used} of {size} tokens"), ["used": compactCount(used), "size": compactCount(size)])
        }
    }

    public var id: String
    public var title: String
    public var status: Status
    /// What its thread is doing now; empty until it says.
    public var activity: String
    /// The thread that has or had it; nil before one took it.
    public var thread: String?
    public var wait: Wait?
    /// It gave way to a task that cut in, and starts again from its brief.
    public var cutIn: Bool
    public var createdAt: Int64
    public var startedAt: Int64?
    /// Since when it does what `activity` says (its turn's start, or its background work's), the working line's clock:
    /// not `startedAt`, which counts the task's whole time (#1592). Nil while nothing runs, and from an older host.
    public var activeSince: Int64?
    public var endedAt: Int64?
    /// What its thread reported, or why it could not finish; empty until it ended.
    public var result: String
    /// Nil for one the bot added.
    public var source: Source?
    /// The git worktree its thread works in, while it is still there.
    public var worktree: Worktree?
    /// Its thread takes the user's messages (`WorkThread.swift`). False from an older host.
    public var talk: Bool
    /// Its thread takes files with the user's messages too. False from a host before them, where the composer has no +.
    public var talkFiles: Bool
    /// The folder its thread works in on the computer; nil before a thread took it, and from an older host.
    public var folder: String?
    /// `folder` is the one Codync made for a thread without a bot, which reads "Own folder". False from an older host.
    public var ownFolder: Bool
    /// How often something was said about it since it was handed out: its words (`taskWords`) are read again as it grows.
    public var later: Int
    /// A folder on another computer its thread works in; nil for one here, and from an older host.
    public var remote: RemoteFolder?
    /// It takes one of the bot's seats, as the host says (a thread the user started takes none); nil from an
    /// older host, where every live task takes one (`takesSeat`).
    public var seat: Bool?
    /// The agent a thread the user started runs on, where it isn't its bot's (always without a bot); nil for the bot's.
    public var agent: String?
    /// The agent its thread runs on now, or ran on last (a backend id); nil before a thread took it, and from an older host.
    public var runsOn: String?
    /// The login profile of the fallback its thread runs on, from an older host, whose `loginProfile` left a fallback
    /// out (a newer one puts the step's login there); nil otherwise.
    public var runsOnLogin: String?
    /// The outside app that started it over MCP (docs/features/mcp-access.md); nil for the user's own, and from an older host.
    public var startedBy: StartedBy?
    /// The group chat its bot started it from; nil for any other, and from an older host.
    public var group: FromGroup?
    /// The model its thread runs on with its settings, or the one it will start on (`setThreadModel` switches it); nil
    /// from a host before `threadModel`.
    public var model: ThreadSetup.Model?
    /// The login of the agent its thread runs on; nil for that agent's default login.
    public var loginProfile: String?
    /// What its thread's agent runs in the background, oldest first: the task waits on it. Empty from an older host,
    /// and for an agent that doesn't say.
    public var background: [BackgroundTask]
    /// The pull request its thread is tied to, as its host last looked it up; nil for none, and from an older host.
    public var pr: PullRequest?
    /// How full its thread's conversation is; nil until its agent says (and for an agent that never does), and from an
    /// older host.
    public var context: Context?
    /// How much of its plan the account its thread runs on has used: its header's ring. Nil without a reading of that
    /// plan, and from an older host.
    public var plan: PlanRing?
    /// Who started it; nil from a host before dots, where no thread notifies.
    public var origin: ThreadOrigin?
    /// Its row's dot as the host says, which the tab and headings over it count; nil for none, and always for a
    /// thread a bot started.
    public var dot: NotificationDot?
    /// Its thread runs on an agent, login or model the user picked for it (`setThreadModel`), not its bot's: it can
    /// follow the bot again. False from an older host.
    public var pinned: Bool
    /// How its thread is approved, the mode its model panel's footer shows and changes (`setThreadOptions`); nil from
    /// an older host.
    public var permissions: Permissions?
    /// Its thread asks for Fast mode, as it works now. False from an older host.
    public var fastMode: Bool
    /// When its thread's conversation is summarized, as it works now; nil from an older host.
    public var compaction: CompactionThreshold?
    /// The fallback step its thread runs on; nil on the head of its chain, and from an older host.
    public var fallback: Fallback?
    /// What its thread does while the task works, as its host decides; nil otherwise, and from an older host.
    public var phase: Phase?
    /// Whom its thread waits on while `phase` is `awaiting`.
    public var awaiting: Awaiting?

    /// How a thread is approved: the mode it works in on the agent it runs on (its bot's, or that agent's stand-in for
    /// it; nil: the agent's default), and whether the thread keeps any of its mode, Fast mode or compaction of its own
    /// (picked when it started or in its model panel) rather than its bot's threads'.
    public struct Permissions: Codable, Hashable, Sendable {
        public var mode: String?
        public var own: Bool
        /// Its running turn works in `mode` while another one, picked since, waits for the next.
        public var waits: ModeWaits?
        /// The mode picked for it: the one that waits, else the one it works in.
        public var picked: String? { waits.map(\.next) ?? mode }

        public init(mode: String?, own: Bool = false, waits: ModeWaits? = nil) {
            self.mode = mode
            self.own = own
            self.waits = waits
        }

        public init(from decoder: Decoder) throws {
            let c = try decoder.container(keyedBy: CodingKeys.self)
            mode = (try? c.decodeIfPresent(String.self, forKey: .mode)).flatMap { $0?.isEmpty == false ? $0 : nil }
            own = (try? c.decodeIfPresent(Bool.self, forKey: .own)).flatMap { $0 } ?? false
            waits = try? c.decodeIfPresent(ModeWaits.self, forKey: .waits)
        }
    }

    /// What a working task's thread does (docs/features/work.md#phases-and-whose-move-it-is): whose move it is.
    public enum Phase: String, Codable, Hashable, Sendable {
        /// A turn runs.
        case turn
        /// Work its turn left runs in the background (a build, CI): never taken for stuck.
        case background
        /// It waits on someone (`awaiting`).
        case awaiting
        /// Nothing runs: the host asked it for its report.
        case settling
    }

    /// Whom a thread in `Phase.awaiting` waits on.
    public enum Awaiting: String, Codable, Hashable, Sendable {
        case user, chat, thread, bot, resend
    }
    /// A plan thread's (`PlanThread.swift`), or ordinary work; work from an older host.
    public var kind: Kind
    /// A plan's latest saved version; nil before its first save, and for work.
    public var planDoc: PlanVersion?
    /// A plan's working threads started from it (task ids), in the order they started.
    public var started: [String]
    /// A working task started from a plan: that plan and the version.
    public var fromPlan: FromPlan?
    /// What holds a plan's agent read only, the host's word as sent (`planHoldExplanation` reads it); nil for work.
    public var hold: String?
    /// A plan's start card is open (its status then reads `needsYou`).
    public var startCard: Bool
    /// A plan whose turn ended with no work started from it yet: still open, never done (the host's `planOpen`).
    public var planOpen: Bool

    /// Its thread on a fallback, for its message box's ↪, dot and status row, and its row's ↪; nil on the head.
    public var fallbackRun: FallbackRun? {
        guard let fallback else { return nil }
        return FallbackRun(on: AgentLogin(backend: fallback.agent, loginProfile: fallback.loginProfile),
                           head: AgentLogin(backend: fallback.head.agent, loginProfile: fallback.head.loginProfile),
                           headRest: fallback.headRest, headBack: fallback.headBack, models: (fallback.model, fallback.head.model))
    }

    /// The agent its thread runs on, or will: its own, else the one it was started on, else `bot`'s (none for the box
    /// of threads without a bot).
    public func agent(of bot: Bot) -> String? { runsOn ?? agent ?? (bot.plain ? nil : bot.backend) }

    /// The login profile its thread runs on now, whose plan its usage reads: the fallback's while on one (an older
    /// host's `runsOnLogin`), else `loginProfile`.
    public var runningLogin: String? { runsOnLogin ?? loginProfile }

    /// A card a task waits on, and what it asks: one of an agent to sign in to, an approval's tool sentence
    /// (translated here) or the card's own words.
    public struct Card: Codable, Hashable, Sendable {
        public var id: String
        public var agent: String?
        public var tool: String?
        public var title: String?

        public init(id: String, agent: String? = nil, tool: String? = nil, title: String? = nil) {
            self.id = id
            self.agent = agent
            self.tool = tool
            self.title = title
        }

        public var ask: String? {
            if let agent { return L10n.fill(L10n.tr("Needs {agent} sign-in"), ["agent": agent]) }
            if let tool { return L10n.tr(tool) }
            return title
        }
    }

    /// The card in its bot's chat it waits on, as its host says; nil when none does, and from an older host.
    public var card: Card?

    /// Where its thread works: on another computer `computer:/path`, else its folder here, else its worktree's; nil
    /// when the host names none.
    public var wherePath: String? { [remote?.named, folder, worktree?.path].compactMap(\.self).first { !$0.isEmpty } }

    public init(id: String, title: String, status: Status, activity: String = "", thread: String? = nil, wait: Wait? = nil,
                cutIn: Bool = false, createdAt: Int64 = 0, startedAt: Int64? = nil, activeSince: Int64? = nil, endedAt: Int64? = nil, result: String = "",
                source: Source? = nil, worktree: Worktree? = nil, talk: Bool = false, talkFiles: Bool = false, folder: String? = nil, ownFolder: Bool = false, later: Int = 0, seat: Bool? = nil, agent: String? = nil, runsOn: String? = nil,
                startedBy: StartedBy? = nil, group: FromGroup? = nil, model: ThreadSetup.Model? = nil, loginProfile: String? = nil, background: [BackgroundTask] = [], pr: PullRequest? = nil,
                context: Context? = nil, origin: ThreadOrigin? = nil, dot: NotificationDot? = nil, pinned: Bool = false,
                permissions: Permissions? = nil, fastMode: Bool = false, compaction: CompactionThreshold? = nil, fallback: Fallback? = nil, phase: Phase? = nil, awaiting: Awaiting? = nil, kind: Kind = .work,
                planDoc: PlanVersion? = nil, started: [String] = [], fromPlan: FromPlan? = nil,
                hold: String? = nil, startCard: Bool = false, planOpen: Bool = false, card: Card? = nil, remote: RemoteFolder? = nil) {
        self.id = id
        self.remote = remote
        self.title = title
        self.status = status
        self.activity = activity
        self.thread = thread
        self.wait = wait
        self.cutIn = cutIn
        self.createdAt = createdAt
        self.startedAt = startedAt
        self.activeSince = activeSince
        self.endedAt = endedAt
        self.result = result
        self.source = source
        self.worktree = worktree
        self.talk = talk
        self.talkFiles = talkFiles
        self.folder = folder
        self.ownFolder = ownFolder
        self.later = later
        self.seat = seat
        self.agent = agent
        self.runsOn = runsOn
        self.startedBy = startedBy
        self.group = group
        self.model = model
        self.loginProfile = loginProfile
        self.background = background
        self.pr = pr
        self.context = context
        self.origin = origin
        self.dot = origin == .user ? dot : nil
        self.pinned = pinned
        self.permissions = permissions
        self.fastMode = fastMode
        self.compaction = compaction
        self.fallback = fallback
        self.phase = phase
        self.awaiting = awaiting
        self.kind = kind
        self.planDoc = planDoc
        self.started = started
        self.fromPlan = fromPlan
        self.hold = hold
        self.startCard = startCard
        self.planOpen = planOpen
        self.card = card
    }

    /// Lenient, but for what says which task it is and where it stands: one without an id, or with a status this
    /// app doesn't know (a newer host's), is unreadable, and `WorkList` leaves it out.
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(String.self, forKey: .id)
        title = (try? c.decodeIfPresent(String.self, forKey: .title)) ?? ""
        status = try c.decode(Status.self, forKey: .status)
        activity = (try? c.decodeIfPresent(String.self, forKey: .activity)) ?? ""
        thread = try? c.decodeIfPresent(String.self, forKey: .thread)
        wait = try? c.decodeIfPresent(Wait.self, forKey: .wait)
        cutIn = (try? c.decodeIfPresent(Bool.self, forKey: .cutIn)) ?? false
        createdAt = (try? c.decodeIfPresent(Int64.self, forKey: .createdAt)) ?? 0
        startedAt = try? c.decodeIfPresent(Int64.self, forKey: .startedAt)
        activeSince = try? c.decodeIfPresent(Int64.self, forKey: .activeSince)
        endedAt = try? c.decodeIfPresent(Int64.self, forKey: .endedAt)
        result = (try? c.decodeIfPresent(String.self, forKey: .result)) ?? ""
        source = try? c.decodeIfPresent(Source.self, forKey: .source)
        worktree = try? c.decodeIfPresent(Worktree.self, forKey: .worktree)
        talk = (try? c.decodeIfPresent(Bool.self, forKey: .talk)) ?? false
        talkFiles = (try? c.decodeIfPresent(Bool.self, forKey: .talkFiles)) ?? false
        folder = try? c.decodeIfPresent(String.self, forKey: .folder)
        ownFolder = (try? c.decodeIfPresent(Bool.self, forKey: .ownFolder)) ?? false
        later = (try? c.decodeIfPresent(Int.self, forKey: .later)) ?? 0
        remote = (try? c.decodeIfPresent(RemoteFolder.self, forKey: .remote)) ?? nil
        seat = try? c.decodeIfPresent(Bool.self, forKey: .seat)
        agent = try? c.decodeIfPresent(String.self, forKey: .agent)
        runsOn = (try? c.decodeIfPresent(String.self, forKey: .runsOn)).flatMap { $0.isEmpty ? nil : $0 }
        runsOnLogin = (try? c.decodeIfPresent(String.self, forKey: .runsOnLogin)).flatMap { $0.isEmpty ? nil : $0 }
        startedBy = (try? c.decodeIfPresent(StartedBy.self, forKey: .startedBy)).flatMap { $0?.label.isEmpty == false ? $0 : nil }
        // One without a name (or that doesn't read) says nothing rather than failing the row.
        group = (try? c.decodeIfPresent(FromGroup.self, forKey: .group)).flatMap { $0?.name.isEmpty == false ? $0 : nil }
        model = try? c.decodeIfPresent(ThreadSetup.Model.self, forKey: .model)
        loginProfile = (try? c.decodeIfPresent(String.self, forKey: .loginProfile)).flatMap { $0.isEmpty ? nil : $0 }
        background = (try? c.decodeIfPresent([Lenient<BackgroundTask>].self, forKey: .background))?.compactMap(\.value) ?? []
        pr = try? c.decodeIfPresent(PullRequest.self, forKey: .pr)
        context = (try? c.decodeIfPresent(Context.self, forKey: .context)).flatMap { $0 }.flatMap { $0.size > 0 ? $0 : nil }
        // One this app can't read (a level a newer host adds) shows no ring rather than failing the row.
        plan = (try? c.decodeIfPresent(PlanRing.self, forKey: .plan)).flatMap { $0 }
        origin = try? c.decodeIfPresent(ThreadOrigin.self, forKey: .origin)
        dot = origin == .user ? try? c.decodeIfPresent(NotificationDot.self, forKey: .dot) : nil
        pinned = (try? c.decodeIfPresent(Bool.self, forKey: .pinned)) ?? false
        permissions = (try? c.decodeIfPresent(Permissions.self, forKey: .permissions)) ?? nil
        fastMode = (try? c.decodeIfPresent(Bool.self, forKey: .fastMode)).flatMap { $0 } ?? false
        compaction = (try? c.decodeIfPresent(CompactionThreshold.self, forKey: .compaction)).flatMap { $0 }
        card = (try? c.decodeIfPresent(Card.self, forKey: .card)) ?? nil
        fallback = (try? c.decodeIfPresent(Fallback.self, forKey: .fallback)) ?? nil
        // One this app doesn't know (a newer host's) reads as none: the row says what it did before.
        phase = (try? c.decodeIfPresent(Phase.self, forKey: .phase)) ?? nil
        awaiting = (try? c.decodeIfPresent(Awaiting.self, forKey: .awaiting)) ?? nil
        // A kind this app doesn't know (a newer host's) is ordinary work.
        kind = (try? c.decodeIfPresent(Kind.self, forKey: .kind)).flatMap { $0 } ?? .work
        planDoc = (try? c.decodeIfPresent(PlanVersion.self, forKey: .planDoc)).flatMap { $0 }
        started = (try? c.decodeIfPresent([String].self, forKey: .started)).flatMap { $0 } ?? []
        fromPlan = (try? c.decodeIfPresent(FromPlan.self, forKey: .fromPlan)).flatMap { $0 }
        hold = (try? c.decodeIfPresent(String.self, forKey: .hold)).flatMap { $0 }
        startCard = (try? c.decodeIfPresent(Bool.self, forKey: .startCard)).flatMap { $0 } ?? false
        planOpen = (try? c.decodeIfPresent(Bool.self, forKey: .planOpen)).flatMap { $0 } ?? false
    }

    /// The capsule over its thread's composer while its agent runs work in the background: what the one piece does,
    /// or the names of several, since the oldest began. Nil while nothing runs there. Work its agent gives no name has
    /// the host's words for one.
    public func backgroundLabel(_ tr: (String) -> String = { L10n.tr($0) }) -> (text: String, since: Int64)? {
        guard let first = background.first else { return nil }
        let text = background.count == 1
            // interface-text-ok: the activity is the agent's own words
            ? [tr(first.name), first.activity ?? ""].filter { !$0.isEmpty }.joined(separator: " · ")
            : background.map { tr($0.name) }.joined(separator: ", ")
        return (text, first.startedAt)
    }

    /// The user may rename it: any thread but another bot's request, whose owner named it. A routine's run only where
    /// the host's routine runs take messages (`routineRunsTalk`): an older host refuses to rename one.
    public func canRename(routineRunsTalk: Bool) -> Bool {
        switch source?.kind {
        case .routine: routineRunsTalk
        case .request: false
        case nil: true
        }
    }

    /// It waits on a card in its bot's chat: it needs the user, but not only for a usage limit to reset, which has no card.
    public var asksInChat: Bool { status == .needsYou && wait?.kind != .limitReset }

    /// It takes one of the bot's seats (`maxThreads`): the host's word, else a live task.
    public var takesSeat: Bool { seat ?? status.isLive }

    /// Try again is offered on a task that failed or was stopped, unless another bot asked for it: that bot has
    /// its answer already. A routine's task runs the routine again.
    public var canRetry: Bool { (status == .failed || status == .stopped) && source?.kind != .request }

    /// A thread has it and it may give way to a task that cuts in: only work the bot added that holds a seat. A
    /// routine's run or another bot's request is stopped, never set aside, and a thread the user started never holds
    /// a seat (`seat`).
    public var givesWay: Bool { status.isLive && takesSeat && source == nil }
}

/// One item of a list that is left out when it doesn't read.
struct Lenient<Value: Decodable>: Decodable {
    var value: Value?
    init(from decoder: Decoder) throws { value = try? Value(from: decoder) }
}

/// A bot's `work` as the host sent it, each task that doesn't read left out.
struct WorkList: Decodable {
    var tasks: [WorkTask]

    init(from decoder: Decoder) throws {
        tasks = try decoder.singleValueContainer().decode([Lenient<WorkTask>].self).compactMap(\.value)
    }
}

public extension WorkTask {
    /// What a live task is doing, in a few words.
    func what(_ tr: (String) -> String = { L10n.tr($0) }) -> String {
        if status == .needsYou { return tr("Needs you") }
        if let phase = phaseLine(tr) { return phase }
        return activity.isEmpty ? title : tr(activity)
    }

    /// What a working task's thread does between turns, as its host's `phase` says: a phrase to look up. Nil during a
    /// turn (its activity says more), and from an older host.
    var phaseWords: String? {
        switch (phase, awaiting) {
        case (.background, _): "In the background"
        case (.awaiting, .user): "Needs you"
        case (.awaiting, .chat): "Waiting for the chat's answer"
        case (.awaiting, .thread): "Waiting for another thread"
        case (.awaiting, .bot): "Waiting for another bot"
        case (.awaiting, .resend): "Waiting to resend"
        case (.settling, _): "Writing its report"
        case (.turn, _), (.awaiting, nil), (nil, _): nil
        }
    }

    /// `phaseWords`, translated.
    func phaseLine(_ tr: (String) -> String = { L10n.tr($0) }) -> String? { phaseWords.map(tr) }

    /// Which outside app started it, under the thread's title; nil for the user's own.
    func startedByLine(_ tr: (String) -> String = { L10n.tr($0) }) -> String? {
        startedBy.map { L10n.fill(tr("Started by {name} (MCP)"), ["name": $0.label]) }
    }

    /// The group chat its bot started it from, under the thread's title; nil for any other. `conversation`: that
    /// chat is a conversation between two bots.
    func groupLine(conversation: Bool = false, _ tr: (String) -> String = { L10n.tr($0) }) -> String? {
        group.map { L10n.fill(tr(conversation ? "From conversation {name}" : "From group {name}"), ["name": $0.name]) }
    }

    /// Why a waiting task waits.
    func waitLine(_ tr: (String) -> String = { L10n.tr($0) }) -> String {
        if cutIn { return tr("Was cut in on; starts again") }
        switch wait?.kind {
        case .behind where (wait?.ahead ?? 0) > 0: return L10n.fill(tr("{count} ahead"), ["count": String(wait?.ahead ?? 0)])
        case .next, .behind: return tr("Next up")
        case .after: return tr("Follows what it works on")
        case .usage: return wait?.agent.map { L10n.fill(tr("Waiting: {agent} usage near limit"), ["agent": $0]) } ?? tr("Waiting: usage near limit")
        case .limitReset:
            return wait?.at.map { L10n.fill(tr("Waiting: resends at {time}"), ["time": RelativeTime.clock(Date(milliseconds: $0))]) }
                ?? tr("Waiting for a usage limit to reset")
        case nil: return tr("Waiting")
        }
    }

    /// How an ended task ended: what it reported, else the status in words.
    func endLine(_ tr: (String) -> String = { L10n.tr($0) }) -> String {
        if planOpen { return tr(Self.planOpenLine) }
        return tr(status == .done || result.isEmpty ? status.word : result)
    }

    /// A task's second line: why it waits, what its thread does, or how it ended.
    func line(_ tr: (String) -> String = { L10n.tr($0) }) -> String {
        switch status {
        case .needsYou: tr("Needs you")
        case .working: phaseLine(tr) ?? tr(activity.isEmpty ? "Working" : activity)
        case .waiting: waitLine(tr)
        case .done, .failed, .stopped: endLine(tr)
        }
    }

    /// How long its thread had it, once it ended.
    var timeTaken: Duration? {
        guard let startedAt, let endedAt else { return nil }
        return .milliseconds(max(0, endedAt - startedAt))
    }
}

/// What the user can do to a task from its row.
public enum WorkAction: String, Sendable {
    /// `startAnyway` starts a task that waits for usage now, past one at a time; `settings` opens the bot's settings,
    /// where that slowing down is turned off.
    case stop, first, cutIn, startAnyway, settings, drop, retry

    /// A phrase to look up.
    public var title: String {
        switch self {
        case .stop: "Stop"
        case .first: "First"
        case .cutIn: "Cut in"
        case .startAnyway: "Start anyway"
        case .settings: "Slow down near usage limit"
        case .drop: "Drop"
        case .retry: "Try again"
        }
    }

    public var symbol: String {
        switch self {
        case .stop: "stop.fill"
        case .first: "arrow.up.to.line"
        case .cutIn: "arrow.turn.right.up"
        case .startAnyway: "play.fill"
        case .settings: "gearshape"
        case .drop: "xmark"
        case .retry: "arrow.clockwise"
        }
    }

    /// It ends or takes away what the task did so far: shown in red.
    public var destructive: Bool { self == .stop || self == .drop }
}

/// A bot's tasks as its details list them: Threads (what needs the user, then what is worked on, in its seats, then
/// in a card of their own the same taking no seat), the event box (what waits), Recent.
public struct WorkSections: Equatable, Sendable {
    public var needsYou: [WorkTask]
    public var working: [WorkTask]
    public var waiting: [WorkTask]
    public var recent: [WorkTask]
    /// Plans not started yet: they stay in Threads' second card, after `live`'s rows, never in Recent.
    public var openPlans: [WorkTask]

    /// Each group keeps the order the host sent.
    public init(_ tasks: [WorkTask]) {
        needsYou = tasks.filter { $0.status == .needsYou }
        working = tasks.filter { $0.status == .working }
        waiting = tasks.filter { $0.status == .waiting }
        recent = tasks.filter { $0.status.hasEnded && !$0.planOpen }
        openPlans = tasks.filter(\.planOpen)
    }

    /// The tasks a thread has now: each has one of the bot's threads.
    public var live: [WorkTask] { needsYou + working }
    /// The live tasks in the bot's seats, in `live`'s order: Threads' first card, with its free seats.
    public var seated: [WorkTask] { live.filter(\.takesSeat) }
    /// The live tasks that take no seat, as the host says (one the user or an outside app started), in `live`'s
    /// order, then `openPlans`: Threads' second card, rows outside the limit, with the bot's group chats.
    public var outside: [WorkTask] { live.filter { !$0.takesSeat } + openPlans }
    /// Nothing live or waiting: no capsule.
    public var isIdle: Bool { live.isEmpty && waiting.isEmpty }
    /// The one working task with nothing else going on: the capsule says what it does, and since when.
    public var solo: WorkTask? { needsYou.isEmpty && waiting.isEmpty && working.count == 1 ? working[0] : nil }
    /// The one live task: the capsule's Stop is for it.
    public var stoppable: WorkTask? { live.count == 1 ? live[0] : nil }

    /// How many more threads the bot may run (none to show with no ceiling). A host that doesn't say how many it
    /// runs at once: three.
    public func free(maxThreads: ThreadLimit?) -> Int {
        ThreadLimit.atOnce(maxThreads).map { max(0, $0 - inUse) } ?? 0
    }

    /// The seats taken, as the host says: a thread the user started takes none.
    public var inUse: Int { seated.count }

    /// Every thread is busy: a task starts now only when a live one gives way.
    public func isFull(maxThreads: ThreadLimit?) -> Bool {
        maxThreads != .unlimited && !live.isEmpty && free(maxThreads: maxThreads) == 0
    }

    /// The live tasks that may give way to one that cuts in: what the cut-in dialog lists.
    public var givingWay: [WorkTask] { live.filter(\.givesWay) }

    /// Whether the first waiting task may cut in: every thread is busy, a task may give way, and a freed thread
    /// would start it (not one that follows unfinished work, or waits for usage).
    public func canCutIn(maxThreads: ThreadLimit?) -> Bool {
        guard let first = waiting.first else { return false }
        return isFull(maxThreads: maxThreads) && !givingWay.isEmpty && ![.after, .usage, .limitReset].contains(first.wait?.kind)
    }

    /// Whether the details show Threads: while the bot has work or a group chat (`replying`), and only with a
    /// row to show; threads that take no seat alone leave an unlimited bot no free row.
    public func showsThreads(maxThreads: ThreadLimit?, replying: Bool) -> Bool {
        (!isIdle || replying) && (!live.isEmpty || replying || free(maxThreads: maxThreads) > 0)
    }

    /// The Threads heading's `2 / 3`: the seats taken, of the most allowed (`2 / ∞` with no ceiling).
    public func threadsCount(maxThreads: ThreadLimit?) -> String {
        "\(inUse) / \(ThreadLimit.atOnce(maxThreads).map(String.init) ?? "∞")"
    }

    /// What a task's row offers, the one that shows on the row first. `slowNearLimit`: the bot's setting, nil from a
    /// host without it, which has no Start anyway.
    public func actions(for task: WorkTask, maxThreads: ThreadLimit?, slowNearLimit: Bool? = nil) -> [WorkAction] {
        switch task.status {
        case .working, .needsYou: [.stop]
        case .waiting where task.wait?.kind == .usage && slowNearLimit != nil:
            [.startAnyway, .settings] + (task.id == waiting.first?.id ? [] : [.first]) + [.drop]
        case .waiting where task.id == waiting.first?.id: canCutIn(maxThreads: maxThreads) ? [.cutIn, .drop] : [.drop]
        case .waiting: [.first, .drop]
        case .failed, .stopped: task.canRetry ? [.retry, .drop] : [.drop]
        case .done: [.drop]
        }
    }

    /// The one action a thread's header keeps a tap away beside its ⋯, by how it stands: Try again once it failed or
    /// was stopped. Stop is the composer's, and the rest wait in the menu (Android `quickAction`).
    public func quickAction(for task: WorkTask, maxThreads: ThreadLimit?) -> WorkAction? {
        actions(for: task, maxThreads: maxThreads).contains(.retry) ? .retry : nil
    }

    /// `2 working · 3 waiting`, a part with none left out.
    public func counts(_ tr: (String) -> String = { L10n.tr($0) }) -> String {
        [("{count} working", working.count), ("{count} waiting", waiting.count)]
            .filter { $0.1 > 0 }
            .map { L10n.fill(tr($0.0), ["count": String($0.1)]) }
            .joined(separator: " · ")
    }

    /// The capsule's line above the composer.
    public func capsuleLabel(_ tr: (String) -> String = { L10n.tr($0) }) -> String {
        let said = needsYou.isEmpty ? [solo?.what(tr) ?? counts(tr)] : [tr("Needs you"), counts(tr)]
        return ([tr("Work")] + said).filter { !$0.isEmpty }.joined(separator: " · ")
    }

    /// The capsule's time: since when the one task does what the line says, not the task's whole time. Nil while
    /// nothing of it runs, and when the line counts tasks.
    public var capsuleSince: Int64? { solo?.activeSince }
}

public extension [WorkTask] {
    /// The host holds the box to one thread at a time because its agent is near a usage limit: a task waits for that.
    var heldByUsage: Bool { contains { $0.status == .waiting && $0.wait?.kind == .usage } }
}

public extension Bot {
    /// The count Specific number starts at; a host that doesn't say its limit takes up to `olderMaxThreads`.
    static let defaultMaxThreads = 3
    static let olderMaxThreads = 6
    static let maxThreadsRange = 1...99
    /// The usage percents a usage brake may start at (the host's `BRAKE_PERCENTS`), in steps of `brakeStep`.
    static let brakePercents = 50...95
    static let brakeStep = 5

    /// What a roster row says under the bot's name, the most pressing thing first.
    enum RosterLine: Equatable, Sendable {
        /// The chat or one of its tasks waits on the user.
        case needsYou
        /// The chat's own turn.
        case activity
        /// Its work: `WorkSections.counts`.
        case work
        /// Its chat's last turn didn't finish.
        case failed
        /// Nobody has written in its chat yet.
        case fresh
    }

    /// What the row says when `rosterLine` is `.needsYou` (a phrase to look up): the chat's own request, else that
    /// a task waits on the user.
    var needsYouLine: String {
        guard needsYou else { return "Needs you" }
        return activity.isEmpty ? "Needs approval" : activity
    }

    /// How a bot stands outside its chat (the Live Activity, the widgets): it needs the user while the chat or one
    /// of its tasks waits on them, and works while the chat works or its box holds anything that isn't over.
    struct Outside: Codable, Hashable, Sendable {
        /// idle | working | needsYou | failed, or a newer one (`Bot.status(wire:)`).
        public var status: String
        /// The chat turn's start, else the earliest open task's.
        public var startedAt: Int64?

        public init(status: String, startedAt: Int64? = nil) {
            self.status = status
            self.startedAt = startedAt
        }

        /// Only one without a status is unreadable.
        public init(from decoder: Decoder) throws {
            let c = try decoder.container(keyedBy: CodingKeys.self)
            status = Bot.status(wire: try c.decode(String.self, forKey: .status))
            startedAt = try? c.decodeIfPresent(Int64.self, forKey: .startedAt)
        }
    }

    /// `outside`, or the chat's own from a host that doesn't send it.
    var outsideStatus: String { outside?.status ?? status }
    var outsideStartedAt: Int64? { outside == nil ? startedAt : outside?.startedAt }
    var needsYouOutside: Bool { outsideStatus == "needsYou" }
    /// Something goes on, in its chat or its box: what keeps its Live Activity up.
    var isBusyOutside: Bool { outsideStatus == "working" || needsYouOutside }

    /// The one line beside the bot outside its chat, in the app's language: `Needs you` when a task waits on the
    /// user, else what its chat does, else how many tasks work and wait. Empty when nothing goes on.
    func outsideLine(_ tr: (String) -> String = { L10n.tr($0) }) -> String {
        let work = WorkSections(work)
        switch rosterLine {
        case .needsYou where !work.needsYou.isEmpty: return tr("Needs you")
        case .needsYou, .activity: return tr(activity)
        case .work: return work.counts(tr)
        case .failed, .fresh, nil: return ""
        }
    }

    /// Nil while its name is enough: the chat has the rest.
    var rosterLine: RosterLine? {
        let work = WorkSections(work)
        if needsYou || !work.needsYou.isEmpty { return .needsYou }
        if isWorking { return .activity }
        if !work.isIdle { return .work }
        if status == "failed" { return .failed }
        return lastMessage == nil ? .fresh : nil
    }

    /// Its place in the Bots list's Group by status (the desktop's `botStatusGroup`): it or one of its threads needs the
    /// user, its chat has something unread (a failed turn too), it works (its chat or its box), else idle. The first
    /// that holds.
    var statusGroup: StatusGroup {
        if needsYouOutside || dot == .needsYou || work.contains(where: { $0.status == .needsYou }) { return .needsYou }
        if dot == .unread || dot == .failed { return .unread }
        return outsideStatus == "working" || work.contains(where: \.status.isLive) ? .working : .rest
    }
}

/// Group by status's groups, in the order they show (the desktop's `StatusGroup`): what needs the user, something
/// unseen (a failed turn too), working, waiting for a seat (threads only), then the rest. The Bots list groups by
/// `Bot.statusGroup`, the Threads list by `WorkTask.statusGroup`, under its own Needs you section.
public enum StatusGroup: String, CaseIterable, Sendable {
    case needsYou, unread, working, waiting, rest

    /// Its heading (a phrase to look up): the rest are idle bots, or done threads.
    public func title(bots: Bool) -> String {
        switch self {
        case .needsYou: "Needs you"
        case .unread: "Unread"
        case .working: "Working"
        case .waiting: "Waiting"
        case .rest: bots ? "Idle" : "Done"
        }
    }
}

/// The thread a permission card is for (`data.thread`). Anything else in its place reads as no thread.
public struct ThreadRef: Codable, Hashable, Sendable {
    public var id: String
    public var title: String

    public init(from decoder: Decoder) throws {
        let c = try? decoder.container(keyedBy: CodingKeys.self)
        id = (try? c?.decodeIfPresent(String.self, forKey: .id)) ?? ""
        title = (try? c?.decodeIfPresent(String.self, forKey: .title)) ?? ""
    }
}

/// The task a permission card is for (`data.task`). Anything else in its place reads as no task.
public struct TaskRef: Codable, Hashable, Sendable {
    public var id: String

    public init(from decoder: Decoder) throws {
        id = (try? decoder.singleValueContainer().decode(String.self)) ?? ""
    }

    /// As it came, so the app's own copy reads back.
    public func encode(to encoder: Encoder) throws {
        var value = encoder.singleValueContainer()
        try value.encode(id)
    }
}

public extension Array where Element == Entry {
    /// A thread's transcript with more of its entries, oldest first: each entry once, the higher `rev` kept. The
    /// computer's copy of a message sent from here (the same `clientNonce`) replaces the one shown at once.
    func mergingThreadEntries(_ incoming: [Entry]) -> [Entry] {
        var byId = Dictionary(map { ($0.id, $0) }, uniquingKeysWith: { a, b in b.rev >= a.rev ? b : a })
        for e in incoming where e.rev >= (byId[e.id]?.rev ?? .min) { byId[e.id] = e }
        for e in byId.values where e.kind == "user" {
            guard let nonce = e.data.clientNonce, !nonce.isEmpty, e.id != Entry.localId(nonce) else { continue }
            byId[Entry.localId(nonce)] = nil
        }
        return byId.values.sorted { ($0.seq, $0.id) < ($1.seq, $1.id) }
    }

    /// The card in a bot's chat that a task waits on (`WorkTask.card`), once this chat holds it.
    func card(for task: WorkTask) -> Entry? {
        guard let id = task.card?.id else { return nil }
        return first { $0.id == id }
    }
}

/// How many threads a bot runs at once (`maxThreads`): 1 to 99, or no ceiling, `null` on the wire
/// (`hello.unlimitedThreads`, the default).
public enum ThreadLimit: Codable, Hashable, Sendable, ExpressibleByIntegerLiteral {
    case count(Int)
    case unlimited

    public init(integerLiteral count: Int) { self = .count(count) }

    /// How many may run at once (a host that doesn't say: three, as before the box); nil with no ceiling.
    public static func atOnce(_ limit: ThreadLimit?) -> Int? {
        switch limit ?? .count(Bot.defaultMaxThreads) {
        case .count(let count): count
        case .unlimited: nil
        }
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.singleValueContainer()
        self = c.decodeNil() ? .unlimited : .count(try c.decode(Int.self))
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.singleValueContainer()
        switch self {
        case .count(let count): try c.encode(count)
        case .unlimited: try c.encodeNil()
        }
    }
}
