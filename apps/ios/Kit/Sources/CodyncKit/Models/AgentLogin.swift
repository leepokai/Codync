import Foundation

/// A login of a bot's chain: an agent on one of its login profiles, or (no login profile) on the login the computer already has.
/// Two steps on one login are the same when they run the same model (`BotFallback.sameStep`).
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

    /// A step on `agent`: `own` (the step before it changed agent) when it's on that agent, else the agent's first login
    /// the chain (`taken`) doesn't have (else its first: the user picks another model there) with its default model.
    static func on(_ agent: Backend, taken: [AgentLogin], own: BotFallback? = nil) -> BotFallback {
        if let own, own.backend == agent.id { return own }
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
    /// The same words as the message box's status row (`FallbackRun.status`), so every client says one thing.
    func stepBannerPhrase(now: Date = .now, name: (AgentLogin, _ own: Bool) -> String) -> FallbackPhrase? {
        fallbackRun?.status(now: now, name: name)
    }
}

public extension Backend {
    /// Agent rows allowed by Extensions' current view: disabled and uninstalled entries require the explicit switch.
    static func visibleMarketplaceAgents(_ agents: [Backend], query: String, showHidden: Bool) -> [Backend] {
        let needle = query.trimmingCharacters(in: .whitespacesAndNewlines)
        return agents.filter { backend in
            (showHidden || (backend.installed == true && backend.isEnabled))
                && (needle.isEmpty || backend.name.localizedCaseInsensitiveContains(needle))
        }
    }

    /// Whether the default login (the one the computer already has) is there to run on, so the agent pickers list it: the
    /// host says; an older one doesn't, so any not known to be signed out is.
    var hasDefaultLogin: Bool { defaultLogin ?? (signedIn != false) }

    /// The logins a step can run on: the computer's own while it's there (nil, first) and the login profiles that are
    /// signed in. Empty: nothing to run the agent on, so no picker lists it.
    var stepLogins: [String?] { (hasDefaultLogin ? [nil] : []) + (loginProfiles ?? []).filter(\.signedIn).map(\.id) }

    /// The logins the chain (`taken`) doesn't have yet. A login it has comes again only on another model.
    func freeLogins(taken: [AgentLogin]) -> [String?] {
        stepLogins.filter { !taken.contains(AgentLogin(backend: id, loginProfile: $0)) }
    }

    /// The fallbacks the editor's + suggests first when this is the chain's own agent: its other signed-in logins the
    /// chain doesn't have (`taken`). Another login of the same agent picks up the same session, so nothing is lost.
    func suggestedLogins(taken: [AgentLogin]) -> [String?] {
        available ? freeLogins(taken: taken) : []
    }

    /// The logins `step` can pick on this agent: every signed-in one (one the chain has, on another model), and its own,
    /// even one that has signed out since.
    func logins(for step: AgentLogin) -> [String?] {
        stepLogins.contains(step.loginProfile) ? stepLogins : stepLogins + [step.loginProfile]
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
    /// that can be picked (nil: the default login), when not all can; by default the default login while it's there
    /// (`hasDefaultLogin`) and the signed-in profiles, with the one `on` is on. An agent without a login has no row:
    /// Extensions lists it, to sign in to. The default login is named only beside login profiles.
    func loginSeats(label: String, on: AgentLogin, logins: [String?]? = nil) -> [LoginSeat] {
        let current = on.backend == id ? on.loginProfile : nil
        let own: [String?] = hasDefaultLogin || on == AgentLogin(backend: id) ? [nil] : []
        let ids: [String?] = logins ?? own + loginProfileChoices(picked: current).map(\.id)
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

/// What a login makes of a fallback step (the desktop's `freeStep`): a step on it, or none because the chain runs every
/// model it lists (`used`), or none yet because its list hasn't come or is empty (`unknown`).
public enum FallbackLanding: Equatable, Sendable {
    case step(BotFallback)
    case used
    case unknown
}

/// One choice of the fallback editor's + (the desktop's `AddChoice`): the step it adds, whether it's suggested (another
/// login of the head's agent: the same session carries on), and `unknown` while its login's list hasn't come.
public struct FallbackChoice: Equatable, Sendable {
    public var step: BotFallback
    public var suggested: Bool
    public var unknown: Bool
}

public extension BotFallback {
    /// The step `login` can take in a chain that has `taken`: `keep` there (its model and settings) where no step has
    /// that model, else the agent's default on a login the chain doesn't have, else the first listed model it doesn't
    /// run yet (the default last).
    static func landing(on login: AgentLogin, taken: [BotFallback], models: AgentModels?, keep: BotFallback? = nil) -> FallbackLanding {
        var on = keep ?? BotFallback(backend: login.backend)
        on.backend = login.backend
        on.loginProfile = login.loginProfile
        func free(_ model: String?) -> Bool {
            var step = on
            step.model = model
            return !taken.contains(where: step.sameStep)
        }
        if keep != nil, free(on.model) { return .step(on) }
        let listed = (models?.models ?? []).map(\.id).filter { $0 != models?.agentDefault?.id }
        let used = taken.contains { $0.login == login }
        let model: String?? = used ? (listed.map(Optional.some) + [nil]).first(where: free) : .some(nil)
        guard let model else { return listed.isEmpty ? .unknown : .used }
        var step = BotFallback(backend: login.backend, loginProfile: login.loginProfile, model: model)
        step.command = on.command
        return .step(step)
    }

    /// What the fallback editor's + offers (the desktop's `addChoices`): the head's agent on its other signed-in logins
    /// the chain doesn't have, on the head's model; then that agent's logins the chain has, each on a model it doesn't
    /// run yet; then every other installed agent's, the logins the chain doesn't have first. A login that runs all its
    /// models already isn't offered; one whose list hasn't come comes last.
    static func addChoices(_ backends: [Backend], head: BotFallback, taken: [BotFallback], models: (AgentLogin) -> AgentModels?) -> [FallbackChoice] {
        let logins = taken.map(\.login)
        let own = backends.find { $0.id == head.backend && $0.id != "custom" && $0.isEnabled }
        let suggested = (own?.suggestedLogins(taken: logins) ?? []).map {
            FallbackChoice(step: BotFallback(backend: head.backend, loginProfile: $0, model: head.model, modelOptions: head.modelOptions), suggested: true, unknown: false)
        }
        func on(_ backend: String, _ profile: String?) -> [FallbackChoice] {
            let login = AgentLogin(backend: backend, loginProfile: profile)
            switch landing(on: login, taken: taken, models: models(login)) {
            case .used: return []
            case .unknown: return [FallbackChoice(step: BotFallback(backend: backend, loginProfile: profile), suggested: false, unknown: true)]
            case let .step(step): return [FallbackChoice(step: step, suggested: false, unknown: false)]
            }
        }
        func again(_ b: Backend, _ all: [String?]) -> [String?] { all.filter { !b.freeLogins(taken: logins).contains($0) } }
        let ownAgain = own.map { b in again(b, b.logins(for: head.login)).flatMap { on(b.id, $0) } } ?? []
        let others = backends.filter { $0.id != head.backend && $0.available && $0.isEnabled }.flatMap { b in
            (b.freeLogins(taken: logins) + again(b, b.stepLogins)).flatMap { on(b.id, $0) }
        }
        // The ones that can't be added yet go last.
        let rest = ownAgain + others
        return suggested + rest.filter { !$0.unknown } + rest.filter(\.unknown)
    }
}
