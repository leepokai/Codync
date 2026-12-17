import Foundation

/// How far a sender may go, on one scale for every path: refused, lists and reads only, every request asked,
/// held to Auto, or as the bot is set.
public enum AccessLevel: String, Codable, Hashable, Sendable {
    case deny, read, ask, auto, allow

    /// A level a newer host adds reads as a refusal: showing more access than there is would mislead.
    public init(from decoder: any Decoder) throws {
        self = AccessLevel(rawValue: try decoder.singleValueContainer().decode(String.self)) ?? .deny
    }

    /// Its name, untranslated, as the computer's settings say it.
    public var title: String {
        switch self {
        case .deny: "Deny"
        case .read: "Read only"
        case .ask: "Ask for every request"
        case .auto: "Auto"
        case .allow: "Allow"
        }
    }
}

/// The computer's one access rules table (`networkView`'s `accessRules`), read-only on phones: it is changed at the
/// computer. Groups in the host's order; a group or row this app can't read is left out, never the whole view.
public struct AccessRules: Codable, Hashable, Sendable {
    public var groups: [Group]

    public init(groups: [Group]) { self.groups = groups }

    public init(from decoder: any Decoder) throws {
        groups = ((try? decoder.singleValueContainer().decode([Lossy<Group>].self)) ?? []).compactMap(\.value)
    }

    public func encode(to encoder: any Encoder) throws {
        var c = encoder.singleValueContainer()
        try c.encode(groups)
    }

    /// The cloud, session and app rows, in the host's order; each network's computers are in its own rules card.
    private var ownRows: [Row] {
        groups.filter { $0.kind != .computer }.flatMap(\.rows)
    }

    /// The rows the Network page's "Who may do what here" card lists: the user's own rules, then the defaults they come
    /// before. An app that follows the default isn't listed, nor the default between apps while there is one app alone.
    /// From a host whose defaults don't change, every row in its order.
    public var listedRows: [Row] {
        let severalApps = groups.contains { ($0.targets ?? []).count > 1 }
        let rows = ownRows.filter { row in
            row.inherited != true && (severalApps || row.defaultLevel == nil || !row.goesToApp || row.access != row.defaultLevel)
        }
        return rows.filter { $0.defaultLevel == nil } + rows.filter { $0.defaultLevel != nil }
    }

    /// This computer's own row, between its threads and bots; nil from a host without it.
    public var local: Default? {
        groups.first { $0.kind == .local }.flatMap { Default(level: $0.access, defaultLevel: $0.defaultLevel, detail: $0.detail) }
    }

    /// What a computer no rule matches gets in `network`; nil from a host that can't change it.
    public func networkDefault(_ network: String) -> Default? {
        groups.first { $0.kind == .computer && $0.network == network }
            .flatMap { Default(level: $0.defaultAccess, defaultLevel: $0.defaultLevel) }
    }

    /// Any rule the user (or the migration) set: every row but a catch-all the host marks as its default.
    public var hasRules: Bool {
        ownRows.contains { $0.isDefault != true } || local.map { $0.level != $0.defaultLevel } == true
    }

    /// A default that isn't a row of the table: its level, and the one it comes with.
    public struct Default: Hashable, Sendable {
        public var level: AccessLevel
        public var defaultLevel: AccessLevel
        /// What it covers, in English.
        public var detail: String?

        init?(level: AccessLevel?, defaultLevel: AccessLevel?, detail: String? = nil) {
            guard let level, let defaultLevel else { return nil }
            (self.level, self.defaultLevel, self.detail) = (level, defaultLevel, detail)
        }

        /// "Default", or "Default: Auto" once changed, translated.
        public var note: String { AccessRules.note(level: level, defaultLevel: defaultLevel) { $0.title } }
    }

    /// What a default says under its name, translated: "Default", or the level it comes with once changed.
    static func note(level: AccessLevel, defaultLevel: AccessLevel, title: (AccessLevel) -> String) -> String {
        level == defaultLevel ? L10n.tr("Default") : L10n.fill(L10n.tr("Default: {level}"), ["level": L10n.tr(title(defaultLevel))])
    }

    public struct Group: Codable, Hashable, Sendable {
        public enum Kind: String, Codable, Hashable, Sendable {
            case cloud, session, app, computer, local
        }

        /// A kind this app doesn't know fails to decode, so its group is skipped.
        public var kind: Kind
        /// Computer groups: the network they belong to, and its name.
        public var network: String?
        public var name: String?
        public var rows: [Row]
        /// Apps: the ones a rule from one app to another can name.
        public var targets: [Target]?
        /// This computer's own row: its level, and what it covers (English).
        public var access: AccessLevel?
        public var detail: String?
        /// Computers: what one no rule matches gets.
        public var defaultAccess: AccessLevel?
        /// The level `access` or `defaultAccess` comes with; hosts whose defaults don't change send none.
        public var defaultLevel: AccessLevel?

        public struct Target: Codable, Hashable, Sendable { public var id: String }

        public init(from decoder: any Decoder) throws {
            let c = try decoder.container(keyedBy: CodingKeys.self)
            kind = try c.decode(Kind.self, forKey: .kind)
            network = try? c.decodeIfPresent(String.self, forKey: .network)
            name = try? c.decodeIfPresent(String.self, forKey: .name)
            rows = ((try? c.decodeIfPresent([Lossy<Row>].self, forKey: .rows)) ?? []).compactMap(\.value)
            targets = try? c.decodeIfPresent([Target].self, forKey: .targets)
            access = try? c.decodeIfPresent(AccessLevel.self, forKey: .access)
            detail = try? c.decodeIfPresent(String.self, forKey: .detail)
            defaultAccess = try? c.decodeIfPresent(AccessLevel.self, forKey: .defaultAccess)
            defaultLevel = try? c.decodeIfPresent(AccessLevel.self, forKey: .defaultLevel)
        }
    }

    public struct Row: Codable, Hashable, Sendable {
        public var from: String
        public var to: String
        public var access: AccessLevel
        /// The levels this row can take; `deny`/`allow` alone is a session's mailbox.
        public var levels: [AccessLevel]?
        /// Whom `from` names, as the apps show it (`chatgpt@cloud`, an app's name).
        public var label: String?
        /// The bot's or the app's name when `to` names one.
        public var toLabel: String?
        /// `app`: `to` is an outside app, whose threads this sender writes to.
        public var toKind: String?
        /// A group's catch-all at its default, as the host says: no rule of the user's.
        public var isDefault: Bool?
        /// Only on Codync's own defaults, from a host that lets them change: the level each comes with.
        public var defaultLevel: AccessLevel?
        /// The host filled it in for an app that has no row and follows the Any app default.
        public var inherited: Bool?

        enum CodingKeys: String, CodingKey {
            case from, to, access, levels, label, toLabel, toKind, defaultLevel, inherited
            case isDefault = "default"
        }

        /// "Any assistant → any bot", translated.
        public var text: String {
            let from: String = switch from {
            case "cloud:*": L10n.tr("Any assistant")
            case "session:*": L10n.tr("Any session")
            case "app:*": L10n.tr("Any app")
            default: label ?? Self.unprefixed(from)
            }
            let to = switch to {
            case "*": L10n.tr("any bot")
            case "app:*": L10n.tr("Any app")
            default: toLabel ?? to
            }
            return "\(from) → \(to)"
        }

        /// Whether it goes from one outside app to another: the row says so, beside a bot of the same name.
        public var goesToApp: Bool { toKind == "app" }

        /// Its level's name, untranslated: `allow` on a mailbox row only says the letter is delivered, and between apps
        /// that it is no freer than the app that sends.
        public var levelTitle: String { title(of: access) }

        private func title(of level: AccessLevel) -> String {
            guard level == .allow else { return level.title }
            return goesToApp ? "As the sending app" : levels == [.deny, .allow] ? "Delivered" : level.title
        }

        /// On a default, "Default", or "Default: Deny" once changed, translated; nil on the user's own rule.
        public var defaultNote: String? {
            defaultLevel.map { AccessRules.note(level: access, defaultLevel: $0, title: title) }
        }

        private static func unprefixed(_ from: String) -> String {
            for prefix in ["cloud:", "session:", "app:"] where from.hasPrefix(prefix) {
                return String(from.dropFirst(prefix.count))
            }
            return from
        }
    }
}

/// One element read on its own: what fails to decode becomes nil instead of failing the list.
struct Lossy<T: Decodable>: Decodable {
    let value: T?
    init(from decoder: any Decoder) throws { value = try? T(from: decoder) }
}
