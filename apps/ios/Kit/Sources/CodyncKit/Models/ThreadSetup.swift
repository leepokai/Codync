import Foundation

/// Where in a git project a thread works: in the project itself, or in a worktree of its own.
public enum ThreadPlace: String, Codable, Hashable, Sendable {
    case here, worktree
}

/// What a thread the user starts runs on instead of its bot's setup (`startThread`'s `setup`, the desktop's
/// `ThreadSetup`): what it leaves out is the bot's. A thread without a bot names all of it: there is no bot's setup to
/// fall back on.
public struct ThreadSetup: Codable, Hashable, Sendable {
    /// A model with its own settings (effort…): a thread's own, as it starts (`setup.model`) and after
    /// (`WorkTask.model`, `setThreadModel`).
    public struct Model: Codable, Hashable, Sendable {
        /// Nil: the agent's default.
        public var id: String?
        public var options: [String: String]

        public init(id: String?, options: [String: String] = [:]) {
            self.id = id.flatMap { $0.isEmpty ? nil : $0 }
            self.options = options
        }

        /// Lenient: a model with no settings, or settings this app can't read, reads as the model alone.
        public init(from decoder: Decoder) throws {
            let c = try decoder.container(keyedBy: CodingKeys.self)
            self.init(id: try? c.decodeIfPresent(String.self, forKey: .id),
                      options: (try? c.decodeIfPresent([String: String].self, forKey: .options)) ?? [:])
        }

        /// The model `agent` runs on, with its settings.
        public init(of agent: BotFallback) {
            self.init(id: agent.model, options: agent.modelOptions)
        }
    }

    /// The mode it works in (`ModeChoice`).
    public struct Approval: Codable, Hashable, Sendable {
        /// Nil: the agent's default mode.
        public var mode: String?

        public init(mode: String?) { self.mode = mode }
    }

    /// The agent: a thread without a bot names it.
    public var backend: String?
    /// The agent's login profile; "" its default login.
    public var loginProfile: String?
    /// The folder it works in, a full path on the computer.
    public var cwd: String?
    public var model: Model?
    public var approval: Approval?
    /// A folder on another computer it works in (with the remote tools); the thread itself still runs here.
    public var remote: RemoteFolder?
    /// With a bot, where in its git project; nil: as the bot's worktree mode says.
    public var place: ThreadPlace?

    public init(backend: String? = nil, loginProfile: String? = nil, cwd: String? = nil, model: Model? = nil, approval: Approval? = nil,
                remote: RemoteFolder? = nil, place: ThreadPlace? = nil) {
        self.backend = backend
        self.loginProfile = loginProfile
        self.cwd = cwd
        self.model = model
        self.approval = approval
        self.remote = remote
        self.place = place
    }

    /// A thread without a bot on `login`'s agent, in `home`, on `model`, in `approval`'s mode (the last one's); nil: the
    /// agent's Auto mode, as a new bot (the desktop's `PLAIN_APPROVAL`).
    public static func plain(_ login: AgentLogin, home: String?, model: String?, options: [String: String],
                             approval: Approval? = nil) -> ThreadSetup {
        ThreadSetup(backend: login.backend, loginProfile: login.loginProfile ?? "", cwd: home,
                    model: Model(id: model, options: options), approval: approval ?? Approval(mode: AgentMode.auto))
    }

    /// A thread with a bot, changing from its setup only the folder, place and model picked (nil: the bot's), or working in a
    /// folder on another computer (`remote`, in place of a folder here); nil when it changes nothing.
    public static func withBot(cwd: String?, model: Model?, remote: RemoteFolder? = nil, place: ThreadPlace? = nil) -> ThreadSetup? {
        if let remote { return ThreadSetup(model: model, remote: RemoteFolder(computer: remote.computer, path: remote.path), place: place) }
        return cwd == nil && model == nil && place == nil ? nil : ThreadSetup(cwd: cwd, model: model, place: place)
    }
}

extension Bot {
    /// What its threads start on, as the host starts them (`fallback::threads`): with Thread settings on its threads' agent,
    /// else its own; with that agent's login and model.
    public var threadsAgent: BotFallback {
        threadAgent ?? BotFallback(backend: backend, loginProfile: loginProfile, model: model, modelOptions: modelOptions)
    }
}

/// What a thread runs on as its model chip picks it: the agent and login, and the model with its settings.
public struct ThreadPick: Codable, Hashable, Sendable {
    public var login: AgentLogin
    public var model: ThreadSetup.Model

    public init(login: AgentLogin, model: ThreadSetup.Model) {
        self.login = login
        self.model = model
    }

    /// `task`'s thread as its row says, on `agent`.
    public init(_ task: WorkTask, agent: String) {
        login = AgentLogin(backend: agent, loginProfile: task.loginProfile)
        model = task.model ?? ThreadSetup.Model(id: nil)
    }

    /// The last thread without a bot's setup (`lastPlainThread`) as a pick; nil without an agent.
    public init?(last setup: ThreadSetup) {
        guard let backend = setup.backend, !backend.isEmpty else { return nil }
        login = AgentLogin(backend: backend, loginProfile: setup.loginProfile.flatMap { $0.isEmpty ? nil : $0 })
        model = setup.model ?? ThreadSetup.Model(id: nil)
    }
}
