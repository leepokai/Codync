import Foundation

/// A login of a bot's chain: an agent on one of its login profiles, or (no login profile) on the login the computer already has.
/// Two steps are the same when they run the same agent on the same login.
public struct AgentLogin: Hashable, Sendable {
    public var backend: String
    public var loginProfile: String?

    public init(backend: String, loginProfile: String? = nil) {
        self.backend = backend
        self.loginProfile = loginProfile
    }
}

public extension BotFallback {
    var login: AgentLogin { AgentLogin(backend: backend, loginProfile: loginProfile) }

    /// A step on `agent`: `own` (the step before it changed agent) when it's on that agent and its login isn't elsewhere in
    /// the chain (`taken`), else the agent's first free login with its default model.
    static func on(_ agent: Backend, taken: [AgentLogin], own: BotFallback? = nil) -> BotFallback {
        if let own, own.backend == agent.id, !taken.contains(own.login) { return own }
        return BotFallback(backend: agent.id, loginProfile: agent.freeLogins(taken: taken).first ?? nil)
    }
}

public extension BotDraft {
    /// The bot's own login.
    var login: AgentLogin { AgentLogin(backend: backend, loginProfile: loginProfile) }
}

public extension AgentRest {
    var login: AgentLogin { AgentLogin(backend: agent, loginProfile: loginProfile) }
}

public extension [AgentRest] {
    /// `login`'s rest while it lasts: one whose time has passed is over, whatever the host last said. A model resting
    /// on it alone (`AgentRest.model`) doesn't rest the login.
    func rest(of login: AgentLogin, now: Date = .now) -> AgentRest? {
        first { $0.login == login && $0.model == nil && Date(milliseconds: $0.until) > now }
    }

    /// The rest of `model`'s family on `login` while it lasts ("opus" for `claude-opus-4-5`); nil when that model runs.
    func rest(of login: AgentLogin, model: String?, now: Date = .now) -> AgentRest? {
        guard let model = model?.lowercased() else { return nil }
        return first { rest in
            guard let family = rest.model?.lowercased(), !family.isEmpty else { return false }
            return rest.login == login && model.contains(family) && Date(milliseconds: rest.until) > now
        }
    }
}

/// A sentence before it's translated: the phrase, and the names to put in once it's read in the app's language.
public struct FallbackPhrase: Sendable, Hashable {
    public let key: String
    public let values: [String: String]

    public init(key: String, values: [String: String]) {
        self.key = key
        self.values = values
    }
}

public extension Bot {
    /// The bot's own login.
    var login: AgentLogin { AgentLogin(backend: backend, loginProfile: loginProfile) }

    /// The step the bot runs on right now, as a login; nil on its own agent.
    var stepLogin: AgentLogin? { agentStep.map { AgentLogin(backend: $0.agent, loginProfile: $0.loginProfile) } }

    /// `login`'s rest while it lasts (`[AgentRest].rest(of:)`).
    func rest(of login: AgentLogin, now: Date = .now) -> AgentRest? { resting.rest(of: login, now: now) }

    /// The Agent card's first line while the bot runs on a fallback, as a phrase and its names; nil on its own agent.
    /// `name` says what to call a login ("Claude Code (Work)" on a login profile); `own` asks for the computer's own
    /// login by its login profile too, which tells two logins of one agent apart. Translating the phrase before the
    /// names go in keeps a name that holds " while " from being read as the sentence's own word.
    func stepBannerPhrase(now: Date = .now, name: (AgentLogin, _ own: Bool) -> String) -> FallbackPhrase? {
        guard let step = stepLogin else { return nil }
        let same = step.backend == backend
        let to = name(step, same), own = name(login, same)
        guard let rest = rest(of: login, now: now) else {
            return FallbackPhrase(key: "Using {to} while {own} can't answer", values: ["to": to, "own": own])
        }
        // A reset time is real only for a usage limit; another rest names what it is (signed out, rate limited…).
        guard rest.reason == "usageLimit" else {
            return FallbackPhrase(key: "Using {to} while {own} \(rest.phrase)", values: ["to": to, "own": own])
        }
        return FallbackPhrase(
            key: "Using {to} until {own} resets at {time}",
            values: ["to": to, "own": own, "time": RelativeTime.clock(Date(milliseconds: rest.until))]
        )
    }
}

public extension Backend {
    /// The logins a new step can still take: the computer's own (nil, first) and the login profiles that are signed in,
    /// without the ones the chain has.
    func freeLogins(taken: [AgentLogin]) -> [String?] {
        let all: [String?] = [nil] + (loginProfiles ?? []).filter(\.signedIn).map(\.id)
        return all.filter { !taken.contains(AgentLogin(backend: id, loginProfile: $0)) }
    }

    /// The fallbacks the editor's + suggests first when this is the chain's own agent: its other signed-in logins the
    /// chain doesn't have (`taken`). Another login of the same agent picks up the same session, so nothing is lost.
    func suggestedLogins(taken: [AgentLogin]) -> [String?] {
        guard available else { return [] }
        return freeLogins(taken: taken).filter { $0 != nil || signedIn != false }
    }

    /// The logins a chat's box can switch to (the desktop's `readySeats`): a default login still waiting on a sign-in is
    /// left out, unless it's the one in use. Nil: the usual ones.
    func readyLogins(on: AgentLogin) -> [String?]? {
        guard signedIn == false, on != AgentLogin(backend: id) else { return nil }
        return loginProfileChoices(picked: on.backend == id ? on.loginProfile : nil).map(\.id)
    }

    /// The logins `step` can pick on this agent: the free ones, and its own, even one that has signed out since.
    func logins(for step: AgentLogin, taken: [AgentLogin]) -> [String?] {
        let free = freeLogins(taken: taken)
        return free.contains(step.loginProfile) ? free : free + [step.loginProfile]
    }
}

/// One row of an agent picker: an agent on one of its logins, named by the agent ("Claude Code") and, where it has
/// several, the login ("Work"); `name` joins them ("Claude Code · Work").
public struct LoginSeat: Hashable, Sendable, Identifiable {
    public let login: AgentLogin
    public let agent: String
    public let account: String?
    public var id: AgentLogin { login }
    public var name: String { account.map { "\(agent) · \($0)" } ?? agent }

    public init(login: AgentLogin, agent: String, account: String? = nil) {
        self.login = login
        self.agent = agent
        self.account = account
    }
}

public extension Backend {
    /// This agent once per login, named after `label`: its default login, then its login profiles. `logins`: the ones
    /// that can be picked (nil: the default login), when not all can; by default the default login and the signed-in
    /// profiles, with the one `on` is on. The default login is named only beside login profiles.
    func loginSeats(label: String, on: AgentLogin, logins: [String?]? = nil) -> [LoginSeat] {
        let current = on.backend == id ? on.loginProfile : nil
        let ids: [String?] = logins ?? [nil] + loginProfileChoices(picked: current).map(\.id)
        return ids.map { profile in
            LoginSeat(login: AgentLogin(backend: id, loginProfile: profile), agent: label, account: loginName(profile))
        }
    }

    /// What a login of this agent is called (nil: the default one); none for the default login of an agent without
    /// login profiles.
    private func loginName(_ profile: String?) -> String? {
        guard let profile else { return loginProfiles == nil ? nil : defaultLoginProfile?.name ?? L10n.tr("Default login profile") }
        return loginProfiles?.first { $0.id == profile }?.name ?? L10n.tr("New login profile")
    }
}

public extension [Backend] {
    /// The agents a step can use: each with a login the rest of the chain (`taken`) doesn't have, and the ones `keep` is on
    /// while no other step has that login (a step keeps its own login, even one that has signed out since).
    func usable(taken: [AgentLogin], keeping keep: [AgentLogin] = []) -> [Backend] {
        filter { backend in
            keep.contains { $0.backend == backend.id && !taken.contains($0) } || !backend.freeLogins(taken: taken).isEmpty
        }
    }
}
