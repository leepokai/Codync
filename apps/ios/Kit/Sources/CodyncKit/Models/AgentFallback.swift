import Foundation

// A bot's fallback agents: when its own agent can't answer (out of usage, rate limited, signed out, won't start),
// the next one carries the same turn on in the same chat (docs/features/agent-fallback.md). Reasons on the wire:
// usageLimit, outOfCredits, rateLimited, overloaded, signedOut, notStarting, modelMissing, modeMissing.

/// One step of a bot's fallback chain: another agent (or the bot's own on another login profile) and the model to use on it.
public struct BotFallback: Codable, Hashable, Sendable {
    /// Most fallbacks a bot has; the host refuses more.
    public static let limit = 3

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
        return FallbackRun(on: AgentLogin(backend: step.agent, loginProfile: step.loginProfile), head: login,
                           headRest: rest(of: login).map { HeadRest(until: $0.until, reason: $0.reason) }, headBack: step.headBack)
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

    public init(on: AgentLogin, head: AgentLogin, headRest: HeadRest? = nil, headBack: Bool = false) {
        self.on = on
        self.head = head
        self.headRest = headRest
        self.headBack = headBack
    }

    /// The status row over a message box's model list: "Using Codex: Claude Code reached its usage limit, resets 3:00 PM",
    /// or once the head recovered, "Claude Code has recovered; your next message goes back to it". `name` says what to
    /// call a login, `own` naming the computer's own login by its login profile too (two logins of one agent).
    public func status(now: Date = .now, name: (AgentLogin, _ own: Bool) -> String) -> FallbackPhrase {
        let same = on.backend == head.backend
        let to = name(on, same), own = name(head, same)
        let rest = headRest.flatMap { Date(milliseconds: $0.until) > now ? $0 : nil }
        if headBack || (headRest != nil && rest == nil) {
            return FallbackPhrase(key: "{own} has recovered; your next message goes back to it", values: ["own": own])
        }
        guard let rest else { return FallbackPhrase(key: "Using {to} while {own} can't answer", values: ["to": to, "own": own]) }
        guard rest.reason == "usageLimit" else {
            let phrase = AgentRest(agent: head.backend, until: rest.until, reason: rest.reason).phrase
            return FallbackPhrase(key: "Using {to} while {own} \(phrase)", values: ["to": to, "own": own])
        }
        return FallbackPhrase(key: "Using {to}: {own} reached its usage limit, resets {time}",
                              values: ["to": to, "own": own, "time": RelativeTime.clock(Date(milliseconds: rest.until))])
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
}

/// notice: the bot moved to another agent (`back`: to its own), with what the new one was told (`carried`).
/// Lenient: a field it can't read is left out, so the line (and the chat) always decodes.
/// A switch the user made: its next message hasn't gone yet, it carried the conversation, or nothing.
public enum UserSwitchState: String, Codable, Hashable, Sendable {
    case pending, handedOff, switched
}

public struct AgentSwitch: Codable, Hashable, Sendable {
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
        fromName = try? c.decodeIfPresent(String.self, forKey: .fromName)
        toName = try? c.decodeIfPresent(String.self, forKey: .toName)
    }
}

/// notice: when every agent of a chain is out of usage, the message waits and goes out again at `at` (ms), unless
/// cancelled (`cancelResend`). Lenient: a field it can't read is left out, so the notice (and the chat) always decodes;
/// one without a time shows as a plain notice.
public struct Resend: Codable, Hashable, Sendable {
    public enum State: String, Codable, Sendable { case pending, sent, cancelled }

    public var at: Int64?
    /// Nil for a state this app doesn't know: no Cancel.
    public var state: State?

    public init(at: Int64, state: State) {
        self.at = at
        self.state = state
    }

    public init(from decoder: any Decoder) throws {
        guard let c = try? decoder.container(keyedBy: CodingKeys.self) else { return }
        at = (try? c.decodeIfPresent(Int64.self, forKey: .at)) ?? nil
        state = (try? c.decodeIfPresent(State.self, forKey: .state)) ?? nil
    }

    /// "Will resend at 3:00 PM", "Resent at 3:00 PM", "Resend cancelled"; nil without a time.
    public func line(_ tr: (String) -> String = { L10n.tr($0) }) -> String? {
        guard let at else { return nil }
        let time = RelativeTime.clock(Date(milliseconds: at))
        return switch state {
        case .pending, nil: L10n.fill(tr("Will resend at {time}"), ["time": time])
        case .sent: L10n.fill(tr("Resent at {time}"), ["time": time])
        case .cancelled: tr("Resend cancelled")
        }
    }
}

/// notice: on one login, `from` (a model family, "Fable") reached its own weekly limit and `to` ("Opus") carries on.
/// Lenient, as `Resend` is; one without both names shows as a plain notice.
public struct ModelFallback: Codable, Hashable, Sendable {
    public var agent: String?
    public var from: String?
    public var to: String?
    public var resetsAt: Int64?

    public init(agent: String? = nil, from: String, to: String, resetsAt: Int64? = nil) {
        self.agent = agent
        self.from = from
        self.to = to
        self.resetsAt = resetsAt
    }

    public init(from decoder: any Decoder) throws {
        guard let c = try? decoder.container(keyedBy: CodingKeys.self) else { return }
        agent = (try? c.decodeIfPresent(String.self, forKey: .agent)) ?? nil
        from = (try? c.decodeIfPresent(String.self, forKey: .from)) ?? nil
        to = (try? c.decodeIfPresent(String.self, forKey: .to)) ?? nil
        resetsAt = (try? c.decodeIfPresent(Int64.self, forKey: .resetsAt)) ?? nil
    }

    /// "Fable reached its weekly limit; Opus carries on"; nil without both models.
    public func line(_ tr: (String) -> String = { L10n.tr($0) }) -> String? {
        guard let from, let to, !from.isEmpty, !to.isEmpty else { return nil }
        return L10n.fill(tr("{from} reached its weekly limit; {to} carries on"), ["from": from, "to": to])
    }
}

public extension BotDraft {
    /// The bot on `login` (an agent on one of its logins): a fallback on that login goes (a login is in the chain once,
    /// as the host keeps it). Another agent starts on its default model and keeps the picked mode, which one that lacks
    /// it runs in its freest mode no freer than that (the host's stand-in).
    mutating func setAgent(_ login: AgentLogin) {
        guard self.login != login else { return }
        loginProfile = login.loginProfile
        fallbacks?.removeAll { $0.login == login }
        guard backend != login.backend else { return }
        backend = login.backend
        model = nil
        modelOptions = [:]
    }

    /// Advisor mode on: its threads start on the bot's own agent, model and fallbacks, for the user to change (on a
    /// custom command, which the threads' picker doesn't offer, on the first installed agent); off: none.
    mutating func setAdvisor(_ on: Bool, backends: [Backend]) {
        guard on else {
            threadAgent = nil
            threadFallbacks = []
            return
        }
        guard backend == "custom" else {
            threadAgent = BotFallback(backend: backend, loginProfile: loginProfile, model: model, modelOptions: modelOptions)
            threadFallbacks = fallbacks ?? []
            return
        }
        guard let first = backends.first(where: \.available) ?? backends.first else { return }
        threadAgent = BotFallback.on(first, taken: [])
        threadFallbacks = []
    }

    /// Its threads on `login`, as `setAgent` puts the bot on one: a threads' fallback on that login goes.
    mutating func setThreadAgent(_ login: AgentLogin) {
        guard threadAgent?.login != login else { return }
        if threadAgent?.backend == login.backend { threadAgent?.loginProfile = login.loginProfile }
        else { threadAgent = BotFallback(backend: login.backend, loginProfile: login.loginProfile) }
        threadFallbacks?.removeAll { $0.login == login }
    }
}

extension HostClient {
    /// The head of the chain again (the bot's own agent, or with `taskId` that thread's): now when idle, otherwise for
    /// its next turn. The host posts the chat line.
    public func switchBack(_ botId: String, taskId: String? = nil) async throws {
        var body = ["botId": botId]
        body["taskId"] = taskId
        let _: Empty = try await call("switchBack", body)
    }

    /// The bot chat's message box pick (`hello.chatModel`): it becomes the bot's own agent, login and model, the one it
    /// ran on moves to the front of its fallbacks, the picked login's rest ends, and an idle bot moves to it now.
    public func setChatModel(botId: String, pick: ThreadPick) async throws -> Bot {
        struct Req: Encodable {
            var botId: String
            var backend: String
            var loginProfile: String?
            var model: ThreadSetup.Model

            func encode(to encoder: any Encoder) throws {
                var c = encoder.container(keyedBy: CodingKeys.self)
                try c.encode(botId, forKey: .botId)
                try c.encode(backend, forKey: .backend)
                // Null for the computer's own login.
                try c.encode(loginProfile, forKey: .loginProfile)
                try c.encode(model, forKey: .model)
            }

            enum CodingKeys: String, CodingKey { case botId, backend, loginProfile, model }
        }
        struct Res: Decodable { var bot: Bot }
        let req = Req(botId: botId, backend: pick.login.backend, loginProfile: pick.login.loginProfile, model: pick.model)
        let res: Res = try await call("setChatModel", req)
        return res.bot
    }

    /// The resend scheduled for when a limit resets (`Resend`) doesn't go.
    public func cancelResend(_ botId: String) async throws {
        let _: Empty = try await call("cancelResend", ["botId": botId])
    }

    /// Whether a message every agent was out of usage for goes out again on its own once one resets (per computer).
    public func setAutoResend(_ enabled: Bool) async throws {
        let _: Empty = try await call("setAutoResend", ["enabled": enabled])
    }
}
