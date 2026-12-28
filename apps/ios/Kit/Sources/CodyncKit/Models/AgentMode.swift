import Foundation

/// One of the modes an agent works in (Claude's Manual / Accept edits / Plan / Auto, Codex's Read-only / Auto review…),
/// as `agentModels` lists them: its Auto mode first and listed as `auto`. An agent without modes of its own lists
/// Codync's two instead: `ask` and `approveAll`.
public struct AgentMode: Decodable, Hashable, Sendable {
    /// Codync's id for the agent's Auto mode, whatever the agent calls it: new bots start there.
    public static let auto = "auto"
    /// Codync's own modes, for an agent without modes: ask about every request, or approve them all.
    public static let ask = "ask" // interface-text-ok: the mode's id; people read "Ask me"
    public static let approveAll = "approveAll"

    public let id: String
    public let name: String
    public let description: String?
}

/// What a running turn still works in while the mode the user picked waits for the next turn (`Bot.modeWaits`, a thread's
/// `permissions.waits`): `name` is the agent's own of the one it works in, `next` the id of the one that waits (nil: the
/// agent's default).
public struct ModeWaits: Codable, Hashable, Sendable {
    public let name: String
    public let next: String?

    public init(name: String, next: String?) {
        self.name = name
        self.next = next
    }
}

/// A mode the permission control offers (the desktop's `ModeChoice`). `label` and `note` are the agent's words,
/// untranslated, unless `codync` (Codync's own Ask me / Approve automatically / Auto, to translate). An unlisted one
/// only shows what the bot runs in: picking it changes nothing.
public struct ModeChoice: Identifiable, Hashable, Sendable {
    public let id: String
    public let label: String
    public let note: String?
    public let codync: Bool
    public let listed: Bool

    static func unlisted(_ id: String, _ label: String, codync: Bool) -> ModeChoice {
        ModeChoice(id: id, label: label, note: nil, codync: codync, listed: false)
    }

    static let askMe = unlisted(AgentMode.ask, "Ask me", codync: true)

    /// A mode the list lacks: Codync's own by its name, any other by its id.
    static func unlisted(_ id: String) -> ModeChoice {
        switch id {
        case AgentMode.ask: askMe
        case AgentMode.approveAll: unlisted(id, "Approve automatically", codync: true)
        default: unlisted(id, id, codync: false)
        }
    }

    /// The permission choices for a bot's `mode` and the one it shows as: the agent's modes as its model list gives
    /// them (for an agent without modes, Codync's Ask me and Approve automatically). A bot without a mode, or in Auto on
    /// an agent that lacks it, works in the agent's default and asks: Ask me (an unlisted one where the list has none);
    /// one in Codync's own the list lacks shows as that one, and an unsupported id as Not available. While the list loads (`catalog` nil), only the current one.
    /// `name`: what the agent calls a mode its list may lack.
    public static func choices(mode: String?, catalog: AgentModels?, name: String? = nil) -> (all: [ModeChoice], selected: ModeChoice) {
        let named = mode.flatMap { mode in name.map { unlisted(mode, $0, codync: false) } }
        guard let modes = catalog?.modes else {
            let own = mode.map { $0 == AgentMode.auto ? unlisted($0, "Auto", codync: true) : unlisted($0) } ?? askMe
            let current = own.codync ? own : named ?? own
            return ([current], current)
        }
        var all = modes.map {
            ModeChoice(id: $0.id, label: $0.name, note: $0.description, codync: [AgentMode.ask, AgentMode.approveAll].contains($0.id), listed: true)
        }
        let asks = mode == nil || (mode == AgentMode.auto && !all.contains { $0.id == AgentMode.auto })
        if let found = all.first(where: { $0.id == mode }) ?? (asks ? all.first(where: { $0.id == AgentMode.ask }) : nil) {
            return (all, found)
        }
        let shown = asks ? askMe : unlisted(mode ?? "")
        if !shown.codync, let named { return (all, named) }
        guard shown.codync || all.allSatisfy(\.codync) else { return (all, unlisted(shown.id, "Not available", codync: true)) }
        all.append(shown)
        return (all, shown)
    }

    /// The mode as an SF Symbol: asking, approving everything, or the agent's own mode read from its name.
    public var icon: String {
        func names(_ words: String...) -> Bool { words.contains { label.localizedCaseInsensitiveContains($0) } }
        return switch id {
        case AgentMode.ask: "hand.raised"
        case AgentMode.approveAll: "checkmark.shield"
        default:
            names("plan") ? "list.bullet.clipboard"
                : names("read") ? "eye"
                : names("edit") ? "pencil"
                : names("bypass", "full", "danger", "yolo", "turbo") ? "exclamationmark.shield"
                : "shield"
        }
    }
}
