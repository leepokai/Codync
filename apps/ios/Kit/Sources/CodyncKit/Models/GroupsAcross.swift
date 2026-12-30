import Foundation

// Groups with bots of several of the user's computers (docs/plans/remote-computers-and-groups/groups.md). One computer has
// the group; the ones whose bots take part show it as a row of their own, read from that one.

/// The computer that has a group, on the row of one whose bots take part.
public struct GroupOwner: Codable, Hashable, Sendable {
    /// Whether that computer can be read from the one this row is on.
    public enum Reach: String, Codable, Sendable {
        case connecting, here, away, refused
    }

    public var computer: String
    public var reach: Reach
    /// The group's id there.
    public var group: String

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        computer = try c.decode(String.self, forKey: .computer)
        reach = (try? c.decodeIfPresent(Reach.self, forKey: .reach)) ?? .connecting
        group = try c.decodeIfPresent(String.self, forKey: .group) ?? ""
    }

    /// Why the group can't be read now; nil while it can.
    public func unreadable(_ tr: (String) -> String = { L10n.tr($0) }) -> String? {
        switch reach {
        case .here: nil
        case .connecting: L10n.fill(tr("Connecting to {name}…"), ["name": computer])
        case .away: L10n.fill(tr("{computer} has this group and is away. Its messages show again once it's back, and what you write goes then."), ["computer": computer])
        case .refused: L10n.fill(tr("{computer} has this group and doesn't share it now. Update Codync there, and sign in to the same account on both."), ["computer": computer])
        }
    }
}

/// A bot of another computer, by the address a group knows it by (`name@computer`).
public struct RemoteBot: Codable, Hashable, Sendable, Identifiable {
    /// It as the views draw and name any other.
    public var face: Bot
    public var computer: String
    public var id: String { face.id }

    private enum CodingKeys: String, CodingKey { case about, computer }

    public init(from decoder: any Decoder) throws {
        face = try Bot(from: decoder)
        let c = try decoder.container(keyedBy: CodingKeys.self)
        face.description = try c.decodeIfPresent(String.self, forKey: .about) ?? face.description
        computer = try c.decodeIfPresent(String.self, forKey: .computer) ?? String(face.id.split(separator: "@").last ?? "")
    }

    public func encode(to encoder: any Encoder) throws {
        try face.encode(to: encoder)
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(computer, forKey: .computer)
    }
}

/// One in a group.
public struct RemoteMember: Codable, Hashable, Sendable, Identifiable {
    /// `asking`: its computer hasn't heard of it yet; `pending`: the user has yet to allow it there.
    public enum State: String, Codable, Sendable {
        case asking, pending, allowed

        /// What the row of a bot on `computer` says of it.
        public func line(on computer: String, _ tr: (String) -> String = { L10n.tr($0) }) -> String {
            let words = switch self {
            case .asking: "Asked once {computer} is back"
            case .pending: "Allow it on {computer}"
            case .allowed: "On {computer}"
            }
            return L10n.fill(tr(words), ["computer": computer])
        }
    }

    public var bot: RemoteBot
    public var state: State
    public var id: String { bot.id }

    private enum CodingKeys: String, CodingKey { case state }

    public init(from decoder: any Decoder) throws {
        bot = try RemoteBot(from: decoder)
        state = (try? decoder.container(keyedBy: CodingKeys.self).decodeIfPresent(State.self, forKey: .state)) ?? .asking
    }

    public func encode(to encoder: any Encoder) throws {
        try bot.encode(to: encoder)
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(state, forKey: .state)
    }

    /// What its row says of it.
    public func line(_ tr: (String) -> String = { L10n.tr($0) }) -> String { state.line(on: bot.computer, tr) }
}

/// One a group could take in (`groupBots`).
public struct GroupCandidate: Decodable, Hashable, Sendable, Identifiable {
    public var bot: RemoteBot
    public var online: Bool
    /// Its computer is a cloud one, whose provider can read what the group says.
    public var cloud: Bool
    public var id: String { bot.id }

    private enum CodingKeys: String, CodingKey { case online, cloud }

    public init(from decoder: any Decoder) throws {
        bot = try RemoteBot(from: decoder)
        let c = try decoder.container(keyedBy: CodingKeys.self)
        online = try c.decodeIfPresent(Bool.self, forKey: .online) ?? false
        cloud = try c.decodeIfPresent(Bool.self, forKey: .cloud) ?? false
    }

    /// `bots` by the computer they are on, in the order they come.
    public static func byComputer(_ bots: [GroupCandidate]) -> [(computer: String, bots: [GroupCandidate])] {
        bots.reduce(into: []) { all, one in
            if let i = all.firstIndex(where: { $0.computer == one.bot.computer }) { all[i].bots.append(one) } else { all.append((one.bot.computer, [one])) }
        }
    }
}

public extension Bot {
    /// How many bots take part in a group, wherever they are.
    var memberCount: Int { members.count + remoteMembers.count }

    /// The bots of other computers that take part in a group, as the views draw them.
    var facesElsewhere: [Bot] { remoteMembers.filter { $0.state == .allowed }.map(\.bot.face) }

    /// What a bot of another computer goes by in a group; nil for one here.
    var address: String? { id.contains("@") ? id : nil }

    /// It as this device may keep it: what is said in a group stays on the computer that has it.
    var kept: Bot {
        guard ownedBy != nil else { return self }
        var bot = self
        bot.lastMessage = nil
        return bot
    }
}

public extension Array where Element == Bot {
    /// `member` as a message mentions it: by its address where another of these has its name.
    func mention(_ member: Bot) -> String {
        guard let address = member.address,
              contains(where: { $0.id != member.id && $0.name.lowercased() == member.name.lowercased() }) else { return member.name }
        return address
    }
}

public extension Entry {
    /// A message that has yet to reach the computer that has its group, or that one refused (`error`).
    var isUndelivered: Bool {
        data.waitsFor != nil && data.removed != true && (data.status == "queued" || data.status == "failed")
    }
}
