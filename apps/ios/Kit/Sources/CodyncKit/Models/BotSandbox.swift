import Foundation

/// A bot's sandbox, as the host says in `Bot.sandbox` (docs/features/codync-sandbox.md): what the user chose, what
/// holds it now and what it may change. Only `setBotSandbox` changes it: `updateBot` ignores it.
public struct BotSandbox: Codable, Hashable, Sendable {
    /// The user's choice, `off` or `codync`, kept while the agent's own sandbox takes its place.
    public var hold: Holder
    /// Threads outside apps start on it, at a level below Allow, run isolated.
    public var isolateApps: Bool
    /// What holds it now: `agent` whenever the agent's own is on, whatever the choice.
    public var inEffect: Holder
    /// The agent's own sandbox; nil for an agent without one.
    public var own: Own?
    /// Why Codync's can't be chosen for it here.
    public var unavailable: Unavailable?
    /// Why it can't hold an outside app's thread on it.
    public var appsUnavailable: String?
    public var folders: [Folder]
    /// Where it may connect to in Codync's sandbox; nil from a host that can't limit it yet.
    public var network: Network?
    /// On `allowlist`: what it may reach without asking (`example.com`, `*.example.com`).
    public var domains: [String]?
    /// This computer's ports it may connect to where the network isn't `open`.
    public var localPorts: [Int]?
    /// Why this computer can't limit the network.
    public var networkUnavailable: String?

    /// Anywhere, its model and a list (it asks about the rest), or its model alone.
    public enum Network: String, Codable, Sendable, CaseIterable {
        case open, allowlist, modelOnly
    }

    public enum Holder: String, Codable, Sendable {
        case off, codync, agent
    }

    public struct Own: Codable, Hashable, Sendable {
        /// `on`, `off`, or `unknown` when its settings couldn't be read.
        public var state: String
        /// What turned it on: the bot's `mode`, or the agent's `settings`.
        public var by: String?

        public init(state: String, by: String? = nil) {
            self.state = state
            self.by = by
        }
    }

    public struct Unavailable: Codable, Hashable, Sendable {
        public var reason: String
        public var text: String

        public init(reason: String, text: String) {
            self.reason = reason
            self.text = text
        }
    }

    /// A folder it may change in Codync's sandbox.
    public struct Folder: Codable, Hashable, Sendable, Identifiable {
        public var path: String
        /// `own` (the bot's), `project`, or `added` by the user.
        public var kind: String
        /// Why the sandbox keeps it read only all the same.
        public var refused: String?

        public var id: String { path }

        public init(path: String, kind: String, refused: String? = nil) {
            self.path = path
            self.kind = kind
            self.refused = refused
        }
    }

    public init(hold: Holder = .off, isolateApps: Bool = true, inEffect: Holder = .off, own: Own? = nil,
                unavailable: Unavailable? = nil, appsUnavailable: String? = nil, folders: [Folder] = [],
                network: Network? = nil, domains: [String]? = nil, localPorts: [Int]? = nil, networkUnavailable: String? = nil) {
        self.hold = hold
        self.isolateApps = isolateApps
        self.inEffect = inEffect
        self.own = own
        self.unavailable = unavailable
        self.appsUnavailable = appsUnavailable
        self.folders = folders
        self.network = network
        self.domains = domains
        self.localPorts = localPorts
        self.networkUnavailable = networkUnavailable
    }
}

/// What the sandbox asks on an approval card (`EntryData.network`): may `bot` connect to `host`.
public struct NetworkRequest: Codable, Hashable, Sendable {
    public var host: String
    public var bot: String

    public init(host: String, bot: String) {
        self.host = host
        self.bot = bot
    }
}

/// What a client changes of it (`setBotSandbox`); a nil field stays.
public struct SandboxChange: Encodable, Hashable, Sendable {
    public var hold: BotSandbox.Holder?
    public var writable: [String]?
    public var isolateApps: Bool?
    public var network: BotSandbox.Network?
    public var domains: [String]?
    public var localPorts: [Int]?

    public init(hold: BotSandbox.Holder? = nil, writable: [String]? = nil, isolateApps: Bool? = nil,
                network: BotSandbox.Network? = nil, domains: [String]? = nil, localPorts: [Int]? = nil) {
        self.hold = hold
        self.writable = writable
        self.isolateApps = isolateApps
        self.network = network
        self.domains = domains
        self.localPorts = localPorts
    }
}

/// What this computer's sandbox can enforce (`Hello.sandbox`); `gaps` says what it can't.
public struct HostSandbox: Codable, Hashable, Sendable {
    public var support: String
    public var gaps: [String]?
    public var reason: String?
}

/// What the Sandbox section shows, the same on every client.
public extension BotSandbox {
    /// A phrase of the catalog and what fills it: translated first, then filled.
    struct Phrase: Hashable, Sendable {
        public var text: String
        public var values: [String: String]

        public init(_ text: String, _ values: [String: String] = [:]) {
            self.text = text
            self.values = values
        }

        /// In the app's language. Filled in first: the computer's reason in it is looked up with its sentence.
        public var shown: String { L10n.tr(values.isEmpty ? text : L10n.fill(text, values)) }
    }

    struct Choice: Hashable, Sendable, Identifiable {
        public var id: Holder
        public var label: Phrase
        public var caption: Phrase
        public var disabled: Bool
    }

    /// What may hold the bot, on the agent named `agent`: each choice with what it does, or why it can't be picked.
    /// The agent's own is never picked here: it is on or off in the agent.
    func choices(agent: String) -> [Choice] {
        let ownOn = own?.state == "on"
        let values = ["agent": agent]
        let turnOff = own?.by == "mode"
            ? Phrase("Change this bot's mode first: in this one, {agent}'s own sandbox is on.", values)
            : Phrase("Turn off {agent}'s own sandbox in its settings first.", values)
        let codync: Phrase = if ownOn {
            hold == .codync ? Phrase("Used again once {agent}'s own sandbox is off.", values) : turnOff
        } else if let unavailable {
            Phrase("Not available here: {reason}", ["reason": unavailable.text])
        } else {
            Phrase("Holds the whole agent, its edit tools and MCP servers included. It can change only the folders below.")
        }
        var choices = [
            Choice(id: .off, label: Phrase("Off"), caption: ownOn ? turnOff : Phrase("Can change every file your account can."), disabled: ownOn),
            Choice(id: .codync, label: Phrase("Codync sandbox"), caption: codync, disabled: ownOn || (unavailable != nil && hold != .codync)),
        ]
        if let own {
            choices.append(Choice(id: .agent, label: Phrase("{agent}'s own sandbox", values), caption: own.caption(values), disabled: !ownOn))
        }
        return choices
    }

    /// Always on while Codync's sandbox holds the bot itself.
    var appsLocked: Bool { inEffect == .codync }
    var appsIsolated: Bool { appsLocked || isolateApps }

    var appsCaption: Phrase {
        if appsLocked { return Phrase("This bot is in the Codync sandbox, so they always are too.") }
        if !isolateApps { return Phrase("They can read every file your account can, Codync's sign-in files included.") }
        if let appsUnavailable { return Phrase("Threads at Auto ask before every action instead: {reason}", ["reason": appsUnavailable]) }
        return Phrase("At levels below Allow, they can change only their own folder.")
    }

    /// The folders the user added.
    var added: [String] { folders.filter { $0.kind == "added" }.map(\.path) }

    /// As it shows while `change` is being saved. A folder taken out goes at once, so a second change made before the
    /// host answers doesn't send it back; one added shows once the host has checked it.
    func whileSaving(_ change: SandboxChange) -> BotSandbox {
        var shown = self
        if let isolateApps = change.isolateApps { shown.isolateApps = isolateApps }
        if let hold = change.hold {
            shown.hold = hold
            if inEffect != .agent { shown.inEffect = hold }
        }
        if let writable = change.writable {
            shown.folders.removeAll { $0.kind == "added" && !writable.contains($0.path) }
        }
        if let network = change.network { shown.network = network }
        if let domains = change.domains { shown.domains?.removeAll { !domains.contains($0) } }
        if let localPorts = change.localPorts { shown.localPorts?.removeAll { !localPorts.contains($0) } }
        return shown
    }

    /// What its network setting means, or why this computer can't limit it.
    var networkCaption: Phrase {
        if let networkUnavailable { return Phrase("Not available here: {reason}", ["reason": networkUnavailable]) }
        return switch network ?? .open {
        case .open: Phrase("It can connect anywhere.")
        case .allowlist: Phrase("Only its model and the domains below. It asks you about any other.")
        case .modelOnly: Phrase("Only its model. The commands it runs can't connect anywhere else.")
        }
    }

    /// The picker can change: the computer can limit the network, or the bot is already limited and can be let go.
    var networkPicks: Bool { networkUnavailable == nil || (network ?? .open) != .open }

    /// A typed port the host takes (1024 to 65535); nil for anything else.
    static func typedPort(_ text: String) -> Int? {
        Int(text.trimmingCharacters(in: .whitespaces)).flatMap { (1024...65_535).contains($0) ? $0 : nil }
    }
}

public extension BotSandbox.Network {
    /// As the Network picker names it.
    var label: String {
        switch self {
        case .open: "Anywhere"
        case .allowlist: "Allowlist"
        case .modelOnly: "Model only"
        }
    }
}

private extension BotSandbox.Own {
    func caption(_ values: [String: String]) -> BotSandbox.Phrase {
        switch (state, by) {
        case ("on", "mode"): .init("In use, from this bot's mode. It holds the commands {agent} runs, not its MCP servers.", values)
        case ("on", _): .init("In use, from {agent}'s settings. It usually holds only the commands it runs, not its edit tools.", values)
        case ("off", _): .init("Off. Turn it on in {agent} to use it.", values)
        default: .init("Codync couldn't read {agent}'s settings, so it can't tell whether this is on.", values)
        }
    }
}
