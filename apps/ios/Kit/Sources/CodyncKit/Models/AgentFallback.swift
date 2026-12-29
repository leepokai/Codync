import Foundation

// A bot's fallback agents: when its own agent can't answer (out of usage, rate limited, signed out, won't start),
// the next one carries the same turn on in the same chat (docs/features/agent-fallback.md). Reasons on the wire:
// usageLimit, outOfCredits, rateLimited, overloaded, signedOut, providerAuth, notStarting, modelMissing, optionRefused, modeMissing.

/// One step of a bot's fallback chain: another agent (or the bot's own on another login profile) and the model to use on it.
public struct BotFallback: Codable, Hashable, Sendable {
    public var backend: String
    /// Only on a step the host or the bot set up with a custom command; the app never offers one.
    public var command: String?
    /// The login profile the step runs on; nil for the login the computer already has.
    public var loginProfile: String?
    public var model: String?
    public var modelOptions: [String: String] = [:]

    public init(backend: String, loginProfile: String? = nil, model: String? = nil, modelOptions: [String: String] = [:]) {
        self.backend = backend
        self.loginProfile = loginProfile
        self.model = model
        self.modelOptions = modelOptions
    }

    private enum CodingKeys: String, CodingKey { case backend, command, loginProfile, model, modelOptions }

    /// A model as the chain compares it: nil, empty and `default` are all the agent's default (the host's `step_key`).
    public static func chainModel(_ model: String?) -> String? {
        model.flatMap { $0.isEmpty || $0 == "default" ? nil : $0 }
    }

    /// Whether `other` is the same step: the same login on the same model. One login comes again on another model.
    public func sameStep(_ other: BotFallback) -> Bool {
        login == other.login && Self.chainModel(model) == Self.chainModel(other.model)
    }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        backend = try c.decode(String.self, forKey: .backend)
        command = try c.decodeIfPresent(String.self, forKey: .command)
        loginProfile = try? c.decodeIfPresent(String.self, forKey: .loginProfile)
        model = try c.decodeIfPresent(String.self, forKey: .model)
        modelOptions = try c.decodeIfPresent([String: String].self, forKey: .modelOptions) ?? [:]
    }

    public func encode(to encoder: any Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(backend, forKey: .backend)
        try c.encodeIfPresent(command, forKey: .command)
        // Always sent, null for the computer's own login: the host keeps the saved login profile of a step sent without
        // one (an app from before fallbacks had login profiles).
        try c.encode(loginProfile, forKey: .loginProfile)
        try c.encodeIfPresent(model, forKey: .model)
        try c.encode(modelOptions, forKey: .modelOptions)
    }
}

/// The fallback a bot runs on right now (`agentStep`); none while it's on its own agent.
public struct AgentStep: Codable, Hashable, Sendable {
    /// 1 for the first fallback.
    public var step: Int
    public var agent: String
    /// The login profile the step runs on; nil for the computer's own login.
    public var loginProfile: String?
    public var model: String?
    /// The step's model settings (effort…); empty from an older host.
    public var modelOptions: [String: String]
    public var since: Int64
    public var reason: String?
    /// The bot's own login rests no more: its next message goes back to it. False from an older host.
    public var headBack: Bool
    /// How the bot's own agent rests: its login, or its own model on it. Nil once it doesn't, and from an older host
    /// (`hostSaysHeadRest` false), which says only the login's in `resting`.
    public var headRest: HeadRest?
    public var hostSaysHeadRest = false

    /// The step as the chain lists it, to tell which of its rows is in use.
    public var fallback: BotFallback { BotFallback(backend: agent, loginProfile: loginProfile, model: model, modelOptions: modelOptions) }

    public init(step: Int, agent: String, loginProfile: String? = nil, model: String? = nil, modelOptions: [String: String] = [:],
                since: Int64 = 0, reason: String? = nil, headBack: Bool = false) {
        self.step = step
        self.agent = agent
        self.loginProfile = loginProfile
        self.model = model
        self.modelOptions = modelOptions
        self.since = since
        self.reason = reason
        self.headBack = headBack
    }

    /// Lenient past which step and agent it is: a field it can't read is left out.
    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        step = try c.decode(Int.self, forKey: .step)
        agent = try c.decode(String.self, forKey: .agent)
        loginProfile = (try? c.decodeIfPresent(String.self, forKey: .loginProfile)).flatMap { $0?.isEmpty == false ? $0 : nil }
        model = (try? c.decodeIfPresent(String.self, forKey: .model)) ?? nil
        modelOptions = (try? c.decodeIfPresent([String: String].self, forKey: .modelOptions)) ?? [:]
        since = (try? c.decodeIfPresent(Int64.self, forKey: .since)) ?? 0
        reason = (try? c.decodeIfPresent(String.self, forKey: .reason)) ?? nil
        headBack = (try? c.decodeIfPresent(Bool.self, forKey: .headBack)) ?? false
        hostSaysHeadRest = c.contains(.headRest)
        headRest = (try? c.decodeIfPresent(HeadRest.self, forKey: .headRest)) ?? nil
    }

    private enum CodingKeys: String, CodingKey {
        case step, agent, loginProfile, model, modelOptions, since, reason, headBack, headRest
    }

    public func encode(to encoder: any Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(step, forKey: .step)
        try c.encode(agent, forKey: .agent)
        try c.encodeIfPresent(loginProfile, forKey: .loginProfile)
        try c.encodeIfPresent(model, forKey: .model)
        try c.encode(modelOptions, forKey: .modelOptions)
        try c.encode(since, forKey: .since)
        try c.encodeIfPresent(reason, forKey: .reason)
        try c.encode(headBack, forKey: .headBack)
        if hostSaysHeadRest { try c.encode(headRest, forKey: .headRest) }
    }
}

extension Bot {
    /// The agent the bot runs on right now: its fallback's while it's on one.
    public var runningAgent: String { agentStep?.agent ?? backend }

    /// What its chat runs on now, as its message box shows and picks it: the fallback's login and model while on one,
    /// else its own.
    public var chatPick: ThreadPick {
        guard let step = agentStep else {
            return ThreadPick(login: login, model: ThreadSetup.Model(id: model, options: modelOptions))
        }
        return ThreadPick(login: AgentLogin(backend: step.agent, loginProfile: step.loginProfile),
                          model: ThreadSetup.Model(id: step.model, options: step.modelOptions))
    }

    /// Its chat on a fallback, for the message box's ↪, dot and status row; nil on its own agent.
    public var fallbackRun: FallbackRun? {
        guard let step = agentStep else { return nil }
        // The host says how the head rests, its own model's rest included; an older host, the login's alone.
        let headRest = step.hostSaysHeadRest ? step.headRest : rest(of: login).map { HeadRest(until: $0.until, reason: $0.reason) }
        return FallbackRun(on: AgentLogin(backend: step.agent, loginProfile: step.loginProfile), head: login,
                           headRest: headRest, headBack: step.headBack, models: (step.model, model))
    }
}

/// Why the head of a chain (what a chat or thread goes back to) rests, and until when (ms).
public struct HeadRest: Codable, Hashable, Sendable {
    public var until: Int64
    public var reason: String

    public init(until: Int64, reason: String) {
        self.until = until
        self.reason = reason
    }
}

/// A chat or a thread on a fallback step (`on`), away from the head of its chain (`head`): the bot's own login, or a
/// thread's pick. `headBack`: the head rests no more, so the next message goes back to it.
public struct FallbackRun: Hashable, Sendable {
    public var on: AgentLogin
    public var head: AgentLogin
    public var headRest: HeadRest?
    public var headBack: Bool
    /// The step's model and the head's: what tells two steps on one login apart.
    public var onModel: String?
    public var headModel: String?

    public init(on: AgentLogin, head: AgentLogin, headRest: HeadRest? = nil, headBack: Bool = false,
                models: (on: String?, head: String?) = (nil, nil)) {
        self.on = on
        self.head = head
        self.headRest = headRest
        self.headBack = headBack
        onModel = models.on
        headModel = models.head
    }

    /// The status row over a message box's model list: "Using Codex: Claude Code reached its usage limit, resets 3:00 PM",
    /// or once the head recovered, "Claude Code has recovered; your next message goes back to it". `name` says what to
    /// call a login, `own` naming the computer's own login by its login profile too (two logins of one agent).
    public func status(now: Date = .now, name: (AgentLogin, _ own: Bool) -> String) -> FallbackPhrase {
        let (to, own) = names(name)
        if isBack(now: now) { return FallbackPhrase(key: "{own} has recovered; your next message goes back to it", values: ["own": own]) }
        guard let rest = headRest else { return FallbackPhrase(key: "Using {to} while {own} can't answer", values: ["to": to, "own": own]) }
        guard rest.reason == "usageLimit" else {
            let phrase = AgentRest(agent: head.backend, until: rest.until, reason: rest.reason).phrase
            return FallbackPhrase(key: "Using {to} while {own} \(phrase)", values: ["to": to, "own": own])
        }
        return FallbackPhrase(key: "Using {to}: {own} reached its usage limit, resets {time}",
                              values: ["to": to, "own": own, "time": RelativeTime.clock(Date(milliseconds: rest.until))])
    }

    /// The head can answer again: the host says so, or the rest it named is over.
    public func isBack(now: Date = .now) -> Bool {
        headBack || headRest.map { Date(milliseconds: $0.until) <= now } == true
    }

    /// The status row's short words (the whole sentence is `status`): the head's model where the step runs the head's
    /// login on another, why it can't answer ("Usage limit", "Signed out"; keys), and when it resets or that it is back.
    /// The login it stands in for shows as its icon, not its name.
    public func shortStatus(now: Date = .now) -> (model: String?, reason: String, detail: FallbackPhrase?) {
        let model = on == head ? BotFallback.chainModel(headModel) ?? L10n.tr("Default") : nil
        if isBack(now: now) { return (model, "Recovered", FallbackPhrase(key: "Your next message goes back to it", values: [:])) }
        guard let rest = headRest else { return (model, "Can't answer", nil) }
        let reason = AgentRest(agent: head.backend, until: rest.until, reason: rest.reason).shortReason
        guard rest.reason == "usageLimit" else { return (model, reason, nil) }
        return (model, reason, FallbackPhrase(key: "Resets {time}", values: ["time": RelativeTime.clock(Date(milliseconds: rest.until))]))
    }

    /// What the lines call the step and the head: their logins (`name`; `own` names the computer's own login too when
    /// both are one agent's), and two models of one login by their models ("Claude Code · opus").
    public func names(_ name: (AgentLogin, _ own: Bool) -> String) -> (to: String, own: String) {
        guard on == head else {
            let same = on.backend == head.backend
            return (name(on, same), name(head, same))
        }
        let login = name(on, false), fallback = L10n.tr("Default")
        return ("\(login) · \(BotFallback.chainModel(onModel) ?? fallback)", "\(login) · \(BotFallback.chainModel(headModel) ?? fallback)")
    }
}

extension Sequence<Bot> {
    /// The bots run more than one agent, so the roster marks each with its agent's logo.
    public var mixesAgents: Bool { Set(filter { !$0.isGroup }.map(\.runningAgent)).count > 1 }
}

/// An agent of the bot's chain (its own included) resting after it couldn't answer, until `until` (ms).
public struct AgentRest: Codable, Hashable, Sendable {
    public var agent: String
    /// The login profile that rests; nil for the computer's own login.
    public var loginProfile: String?
    public var until: Int64
    public var reason: String
    /// A model family ("opus") resting on that login alone, after its own weekly limit; nil: the whole login rests.
    public var model: String?

    public init(agent: String, loginProfile: String? = nil, until: Int64, reason: String, model: String? = nil) {
        self.agent = agent
        self.loginProfile = loginProfile
        self.until = until
        self.reason = reason
        self.model = model
    }

    /// "Resets 3:00 PM": beside a resting login or model in a message box's list.
    public var resetsLine: String { L10n.fill(L10n.tr("Resets {time}"), ["time": RelativeTime.clock(Date(milliseconds: until))]) }

    /// "Usage resets 3:00 PM" / "Resting until 3:00 PM".
    public var line: String {
        let time = RelativeTime.clock(Date(milliseconds: until))
        return reason == "usageLimit" ? "Usage resets \(time)" : "Resting until \(time)"
    }

    /// "Resets 3:00 PM", or why it rests where no time says it better ("Signed out"): beside an agent's name.
    public var shortLine: String { reason == "usageLimit" ? resetsLine : L10n.tr(shortReason) }

    /// Why it rests, in the banner's words: "is signed out", "is rate limited"…
    /// A usage limit says when it resets instead, and a missing model or mode never rests an agent (`rest::record`).
    var phrase: String {
        switch reason {
        case "outOfCredits": "is out of credits"
        case "rateLimited": "is rate limited"
        case "overloaded": "is overloaded"
        case "signedOut": "is signed out"
        case "notStarting": "couldn't start"
        default: "can't answer"
        }
    }

    /// Why it rests, in a word or two: "Usage limit", "Signed out"… (the status row's).
    var shortReason: String {
        switch reason {
        case "usageLimit": "Usage limit"
        case "outOfCredits": "Out of credits"
        case "rateLimited": "Rate limited"
        case "overloaded": "Overloaded"
        case "signedOut": "Signed out"
        case "notStarting": "Couldn't start"
        default: "Can't answer"
        }
    }
}

/// notice: the bot moved to another agent (`back`: to its own), with what the new one was told (`carried`).
/// Lenient: a field it can't read is left out, so the line (and the chat) always decodes.
/// A switch the user made: its next message hasn't gone yet, it carried the conversation, or nothing.
public enum UserSwitchState: String, Codable, Hashable, Sendable {
    case pending, handedOff, switched
}

public struct AgentSwitch: Codable, Hashable, Sendable {
    public var label: String?

    public var switchNote: String? {
        guard let label, fromName != nil, toName != nil else { return nil }
        let reasonLabel = L10n.tr(label)
        guard back != true, reason == "usageLimit", let resetsAt else { return reasonLabel }
        let time = RelativeTime.clock(Date(milliseconds: resetsAt))
        return reasonLabel + " · " + L10n.fill(L10n.tr("Resets {time}"), ["time": time])
    }

    public var from: String?
    public var to: String?
    public var back: Bool?
    public var reason: String?
    public var resetsAt: Int64?
    public var carried: String?
    /// The user made the switch (another agent or login profile): the next message carries the conversation.
    public var manual: Bool?
    /// Where a switch the user made is (nil from an older host, or a state this app doesn't know).
    public var state: UserSwitchState?
    /// Switched to another login of the same agent, which reopened the session it was in: nothing was carried.
    public var resumed: Bool?
    /// What the chat calls each side: the agent, with its login profile ("Claude Code (Work)").
    public var fromName: String?
    public var toName: String?

    public init(from decoder: any Decoder) throws {
        guard let c = try? decoder.container(keyedBy: CodingKeys.self) else { return }
        from = try? c.decodeIfPresent(String.self, forKey: .from)
        to = try? c.decodeIfPresent(String.self, forKey: .to)
        back = try? c.decodeIfPresent(Bool.self, forKey: .back)
        reason = try? c.decodeIfPresent(String.self, forKey: .reason)
        resetsAt = try? c.decodeIfPresent(Int64.self, forKey: .resetsAt)
        carried = try? c.decodeIfPresent(String.self, forKey: .carried)
        manual = try? c.decodeIfPresent(Bool.self, forKey: .manual)
        state = try? c.decodeIfPresent(UserSwitchState.self, forKey: .state)
        resumed = try? c.decodeIfPresent(Bool.self, forKey: .resumed)
        label = try? c.decodeIfPresent(String.self, forKey: .label)
        fromName = try? c.decodeIfPresent(String.self, forKey: .fromName)
        toName = try? c.decodeIfPresent(String.self, forKey: .toName)
    }
}

public extension [BotFallback] {
    /// The chain behind a head now on `head`, as the host's `chain::behind` keeps it: its steps on the head's login go,
    /// but a login it has more than once (the user's steps from one model to another) keeps its steps on other models.
    func behind(_ head: BotFallback) -> [BotFallback] {
        let onLogin = filter { $0.login == head.login }.count
        return filter { $0.login != head.login || (onLogin > 1 && !$0.sameStep(head)) }
    }
}

public extension BotDraft {
    /// The bot on `login` (an agent on one of its logins): a fallback on that login goes (`behind`; a login and model are
    /// in the chain once, as the host keeps them). Another agent starts on its default model and keeps the picked mode,
    /// which one that lacks it runs in its freest mode no freer than that (the host's stand-in).
    mutating func setAgent(_ login: AgentLogin) {
        guard self.login != login else { return }
        loginProfile = login.loginProfile
        if backend != login.backend {
            backend = login.backend
            model = nil
            modelOptions = [:]
        }
        fallbacks = fallbacks?.behind(BotFallback(backend: backend, loginProfile: loginProfile, model: model))
    }

    /// Thread settings on: its threads start on the bot's own agent, model and fallbacks, for the user to change (on a
    /// custom command, which the threads' picker doesn't offer, on the first installed agent), and with `options` (a
    /// host with `threadOptions`) on the chat's permissions, compaction and Fast mode (off on another agent); off: none.
    mutating func setThreadSettings(_ on: Bool, backends: [Backend], options: Bool = true) {
        guard on else {
            threadAgent = nil
            threadFallbacks = []
            (threadMode, threadFastMode, threadCompaction) = (nil, nil, nil)
            return
        }
        if backend == "custom" {
            guard let first = backends.first(where: { $0.available && !$0.stepLogins.isEmpty }) ?? backends.first else { return }
            threadAgent = BotFallback.on(first, taken: [])
            threadFallbacks = []
        } else {
            threadAgent = BotFallback(backend: backend, loginProfile: loginProfile, model: model, modelOptions: modelOptions)
            threadFallbacks = fallbacks ?? []
        }
        guard options else { return }
        threadMode = mode
        threadFastMode = threadAgent?.backend == backend && fastMode == true
        threadCompaction = compaction
    }

    /// The threads' permissions as Thread settings show them: their own, else the chat's.
    var threadsMode: String? { threadMode ?? mode }
    /// The threads' Fast mode as Thread settings show it: their own, else the chat's on the chat's agent.
    var threadsFastMode: Bool { threadFastMode ?? (threadAgent?.backend == backend && fastMode == true) }
    /// When the threads' conversations are summarized: their own, else as the chat's.
    var threadsCompaction: CompactionThreshold? { threadCompaction ?? compaction }

    /// Its threads on `login`, as `setAgent` puts the bot on one: a threads' fallback on that login goes (`behind`).
    mutating func setThreadAgent(_ login: AgentLogin) {
        guard threadAgent?.login != login else { return }
        if threadAgent?.backend == login.backend { threadAgent?.loginProfile = login.loginProfile }
        else { threadAgent = BotFallback(backend: login.backend, loginProfile: login.loginProfile) }
        if let head = threadAgent { threadFallbacks = threadFallbacks?.behind(head) }
    }
}
