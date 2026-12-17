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

    /// The cloud, session and app rows, in order, as the Network page's "Who may do what here" card lists them; each
    /// network's computers are in its own rules card.
    public var ownRows: [Row] {
        groups.filter { $0.kind != .computer }.flatMap(\.rows)
    }

    /// Any rule the user (or the migration) set: every row but a catch-all the host marks as its default.
    public var hasRules: Bool {
        ownRows.contains { $0.isDefault != true }
    }

    public struct Group: Codable, Hashable, Sendable {
        public enum Kind: String, Codable, Hashable, Sendable {
            case cloud, session, app, computer
        }

        /// A kind this app doesn't know fails to decode, so its group is skipped.
        public var kind: Kind
        /// Computer groups: the network they belong to, and its name.
        public var network: String?
        public var name: String?
        public var rows: [Row]

        public init(from decoder: any Decoder) throws {
            let c = try decoder.container(keyedBy: CodingKeys.self)
            kind = try c.decode(Kind.self, forKey: .kind)
            network = try? c.decodeIfPresent(String.self, forKey: .network)
            name = try? c.decodeIfPresent(String.self, forKey: .name)
            rows = ((try? c.decodeIfPresent([Lossy<Row>].self, forKey: .rows)) ?? []).compactMap(\.value)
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

        enum CodingKeys: String, CodingKey {
            case from, to, access, levels, label, toLabel, toKind
            case isDefault = "default"
        }

        /// "Any assistant → any bot", translated.
        public var text: String {
            let from: String = switch from {
            case "cloud:*": L10n.tr("Any assistant")
            case "session:*": L10n.tr("Any session")
            default: label ?? Self.unprefixed(from)
            }
            let to = to == "*" ? L10n.tr("any bot") : toLabel ?? to
            return "\(from) → \(to)"
        }

        /// Whether it goes from one outside app to another: the row says so, beside a bot of the same name.
        public var goesToApp: Bool { toKind == "app" }

        /// Its level's name, untranslated: `allow` on a mailbox row only says the letter is delivered.
        public var levelTitle: String {
            access == .allow && levels == [.deny, .allow] ? "Delivered" : access.title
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
