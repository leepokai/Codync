import Foundation

/// The computer's networks of the user's computers (`networkView`, and the `network` event): read-only
/// on phones, since who is in is decided at a computer. Hosts before it answer "unknown method".
public struct NetworkView: Codable, Hashable, Sendable {
    public var joined: Bool
    /// Every network the computer is in, the default first.
    public var networks: [Network]?
    /// The user's cloud assistant may message this computer's bots.
    public var assistants: Bool?
    /// Cloud assistants can reach this computer at all: it's in a Codync account.
    public var assistantsAvailable: Bool?
    /// This computer's coding agents' sessions with a Network address; hosts before them send none.
    public var sessions: [Session]?
    /// The account's cloud assistant apps (ChatGPT, Claude, …), the same on every computer; hosts before them send none.
    public var cloudAssistants: [CloudAssistant]?
    /// Who may reach this computer's bots and how far, as one table; hosts before it send none.
    public var accessRules: AccessRules?
    /// The computer's limit on a session's wakes by push, off by default; hosts before it send none.
    public var sessionWakes: Limit?

    /// One of the account's cloud assistant apps, with its address on the account.
    public struct CloudAssistant: Codable, Hashable, Sendable, Identifiable {
        /// Its OAuth client, as the cloud names it.
        public var clientId: String
        /// Its address name: `chatgpt` is `chatgpt@cloud`.
        public var address: String
        /// Its name, always shown beside its domain (the label is its own claim, the domain isn't).
        public var label: String
        public var domain: String?
        /// Its last call (Unix ms).
        public var lastSeenAt: Double?
        /// Letters waiting for it on this computer (a count, never their text); hosts before mailboxes send none.
        public var unread: Int?

        public var id: String { clientId }

        public init(clientId: String, address: String, label: String, domain: String?, lastSeenAt: Double? = nil, unread: Int? = nil) {
            self.clientId = clientId
            self.address = address
            self.label = label
            self.domain = domain
            self.lastSeenAt = lastSeenAt
            self.unread = unread
        }

        /// Under its name: its address and the domain it comes from.
        public var detail: String {
            ["\(address)@cloud", domain].compactMap { $0 }.joined(separator: " · ")
        }
    }

    /// A coding agent's session on the computer (`codync-host mcp network`). `kind` and `tier` stay
    /// strings: a newer host may send ones this app doesn't know.
    public struct Session: Codable, Hashable, Sendable, Identifiable {
        /// What bots and other agents message it at.
        public var address: String
        /// The agent's own title for it; display only.
        public var title: String?
        public var kind: String
        /// The ACP registry id of its logo.
        public var registry: String?
        /// How it gets its mail: `pull` (it checks); later `turn` and `push`.
        public var tier: String
        /// Whether its agent runs now (`working`, `idle`, `online`, `offline`); nil where nothing can tell.
        public var state: String?
        /// Running now, as far as the computer can tell.
        public var runs: Bool?
        /// Folded under the older ones: neither running nor called in the last day. The host lists
        /// running ones first, then the most recent.
        public var older: Bool?
        /// Its last call (Unix ms).
        public var seen: Double?

        public var id: String { address }

        /// What its agent does, untranslated, where it says; the dot alone shows online or offline.
        public var stateTitle: String? {
            switch state {
            case "working": "Working"
            case "idle": "Idle"
            default: nil
            }
        }

        /// What the dot says to a screen reader, untranslated, where no word shows (online or
        /// offline); with no state, there is no dot.
        public var dotTitle: String? {
            switch state {
            case "online": "Online"
            case "offline": "Offline"
            default: nil
            }
        }

        /// How it gets its mail, untranslated; nil for a tier this app doesn't know.
        public var tierTitle: String? {
            switch tier {
            case "pull": "Checks its mail"
            case "turn": "Told of mail at its next step"
            case "push": "Told of mail as it comes"
            default: nil
            }
        }
    }

    public struct Network: Codable, Hashable, Sendable, Identifiable {
        public var id: String
        /// The network's own id, the same on every computer in it; hosts before 2.29.0 send none.
        public var key: String?
        /// What the user calls it (`home`).
        public var name: String
        /// This computer's name in it.
        public var computer: String?
        public var role: Role?
        public var computers: [Computer]?
        /// Who on its other computers may message this computer's bots, the first match deciding.
        public var rules: [Rule]?
        /// What a computer no rule matches gets; hosts before 2.49.0 send none and let it in at allow.
        public var defaultAccess: Rule.Access?

        /// It as this device keeps it for while the computer is away: with that computer's own row alone.
        public var kept: Network {
            var network = self
            network.computers = computers?.filter(\.me)
            network.rules = nil
            return network
        }

        /// The rules' footer, translated: what decides, and what a computer no rule matches gets.
        /// `listed`: the default has a row of its own, which says it.
        public func rulesFooter(listed: Bool) -> String {
            if listed { return L10n.tr("The first rule that matches decides. Answers to this computer's own messages always get in.") }
            return (defaultAccess ?? .allow) == .allow
                ? L10n.tr("The first rule that matches decides. Without rules, every computer in the network may message every bot here. Answers to this computer's own messages always get in.")
                : L10n.fill(
                    L10n.tr("The first rule that matches decides. A computer no rule matches gets {level}. Answers to this computer's own messages always get in."),
                    ["level": L10n.tr((AccessLevel(rawValue: (defaultAccess ?? .deny).rawValue) ?? .deny).title)])
        }

        /// "Deny: any bot on laptop → Reviewer", names from what each computer offers.
        public func text(of rule: Rule) -> String {
            let agents = { (me: Bool, computer: String?) in
                (computers ?? []).first { $0.me == me && (me || $0.name.caseInsensitiveCompare(computer ?? "") == .orderedSame) }?.agents ?? []
            }
            let named = { (id: String, among: [Agent]) in among.first { $0.id == id }?.name ?? id }
            // `lead@*` (only from the command line) reads "lead on any computer": never wider than it is.
            let from = rule.fromComputer == Rule.any && rule.fromAgent == Rule.any
                ? L10n.tr("any bot on any computer")
                : rule.fromComputer == Rule.any
                ? L10n.tr("{bot} on any computer").replacingOccurrences(of: "{bot}", with: rule.fromAgent)
                : rule.fromAgent == Rule.any
                ? L10n.tr("any bot on {computer}").replacingOccurrences(of: "{computer}", with: rule.fromComputer)
                : L10n.fill(L10n.tr("{bot} on {computer}"), ["bot": named(rule.fromAgent, agents(false, rule.fromComputer)), "computer": rule.fromComputer])
            let to = rule.toAgent == Rule.any ? L10n.tr("any bot here") : named(rule.toAgent, agents(true, nil))
            return L10n.fill(L10n.tr(rule.access.template), ["from": from, "to": to])
        }
    }

    public struct Rule: Codable, Hashable, Sendable {
        public static let any = "*"
        public var fromComputer: String
        public var fromAgent: String
        public var toAgent: String
        public var access: Access
        /// The part of it that names nobody now, as the computer finds it (`fromComputer`, `fromAgent`, `toAgent`); nil while
        /// every part names someone, and from hosts before 2.68.0.
        public var missing: String?

        /// What it says of that part, translated: with its computer or its bot here gone it has no effect; a bot its
        /// computer doesn't offer may still write. Nil for a part this app doesn't know.
        public var note: String? {
            let template: String? = switch missing {
            case "fromComputer": "No effect: {computer} isn't in this network."
            case "toAgent": "No effect: no bot here is called {bot}."
            case "fromAgent": "{computer} offers no bot called {bot}."
            default: nil
            }
            let bot = missing == "toAgent" ? toAgent : fromAgent
            return template.map { L10n.fill(L10n.tr($0), ["computer": fromComputer, "bot": bot]) }
        }

        public enum Access: String, Codable, Hashable, Sendable {
            /// The most trusted first; `auto` and `ask` are ceilings on how the bot works for the sender.
            case allow, auto, ask, deny
            /// Anything a newer host adds reads as a refusal: showing more access than there is would mislead.
            public init(from decoder: any Decoder) throws {
                self = Access(rawValue: try decoder.singleValueContainer().decode(String.self)) ?? .deny
            }

            var template: String {
                switch self {
                case .allow: "Allow: {from} → {to}"
                case .auto: "Auto: {from} → {to}"
                case .ask: "Ask: {from} → {to}"
                case .deny: "Deny: {from} → {to}"
                }
            }
        }
    }

    public enum Role: String, Codable, Hashable, Sendable {
        case owner, admin, member
        /// Any role a newer host adds reads as a plain member.
        public init(from decoder: any Decoder) throws {
            self = Role(rawValue: try decoder.singleValueContainer().decode(String.self)) ?? .member
        }

        public var title: String {
            switch self {
            case .owner: "Owner"
            case .admin: "Admin"
            case .member: "Member"
            }
        }
    }

    public struct Computer: Codable, Hashable, Sendable, Identifiable {
        public var name: String
        public var role: Role
        public var me: Bool
        public var online: Bool
        /// One of the user's own, as this computer checks it for a group both take part in; hosts before those send none.
        public var own: Bool?
        /// The bots it offers, by address name and display name.
        public var agents: [Agent]?

        public var id: String { name }
    }

    public struct Agent: Codable, Hashable, Sendable, Identifiable {
        public var id: String
        public var name: String
        /// `codync` for a bot; hosts before other agents had addresses send none.
        public var kind: String?
        /// Which of this computer's own bots it is, on its own row; hosts before 2.68.0 send none.
        public var bot: String?
    }

    /// Worth showing: in a network, cloud assistants can reach this computer's bots, it has coding agents' sessions,
    /// the account has cloud assistant apps, or the access rules hold a rule of the user's.
    public var hasContent: Bool {
        joined || (assistantsAvailable == true && assistants == true) || !(sessions ?? []).isEmpty
            || !(cloudAssistants ?? []).isEmpty || accessRules?.hasRules == true
    }
}
