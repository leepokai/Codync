/// A side of a conversation or a member of a group, named as the others there may see it (a title the host hides never
/// shows). `bot`: whose avatar marks it (a thread's is its bot's); nil for one that isn't on this computer.
public struct Party: Codable, Hashable, Sendable, Identifiable {
    public let id: String
    public let name: String
    public let bot: String?

    public init(id: String, name: String, bot: String? = nil) {
        self.id = id
        self.name = name
        self.bot = bot
    }
}

/// One that was asked, by a message or in a round a capsule leads to.
public struct Asked: Codable, Hashable, Sendable, Identifiable {
    public let id: String
    public let name: String
    public let bot: String?
    /// The host's word for where its answer stands (`RoundState`); nil for a side that wasn't asked.
    public let state: String?

    public var stands: RoundState? { state.flatMap(RoundState.init) }

    public init(id: String, name: String, bot: String? = nil, state: String? = nil) {
        self.id = id
        self.name = name
        self.bot = bot
        self.state = state
    }

    /// The computer has no name for one that is gone.
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        try self.init(id: c.decode(String.self, forKey: .id),
                      name: c.decodeIfPresent(String.self, forKey: .name) ?? L10n.tr("A deleted bot"),
                      bot: c.decodeIfPresent(String.self, forKey: .bot),
                      state: c.decodeIfPresent(String.self, forKey: .state))
    }
}

/// `data.request` of a message that asks others there. Lenient: on an agent's own question card it is that request's key,
/// not whom anyone asks, and the card must decode all the same.
public struct AskRequest: Codable, Hashable, Sendable {
    public var to: [Asked]?

    public init(to: [Asked]? = nil) { self.to = to }

    public init(from decoder: Decoder) throws {
        to = try? decoder.container(keyedBy: CodingKeys.self).decodeIfPresent([Asked].self, forKey: .to)
    }
}

/// One with a turn in a group or a conversation now (`working`), or still to answer there.
public struct Answering: Codable, Hashable, Sendable, Identifiable {
    public let id: String
    public let name: String
    public let bot: String?
    public let working: Bool
    /// It answers last, once it has read the others.
    public let sumsUp: Bool
    public let activity: String?
    public let startedAt: Int64?
    public let needsYou: Bool?
}

public extension Bot {
    /// Everyone who talks in this conversation, in order. Empty for a group, which has its own name.
    var sides: [Party] { conversation?.sides ?? [] }

    /// A conversation in one piece: two sides face each other, more are a list. Any other bot's name.
    var talkName: String {
        sides.count < 2 ? name : sides.map(\.name).joined(separator: sides.count == 2 ? " ⇄ " : ", ")
    }

    /// Whether the sides are of two bots, so a thread's title alone doesn't say whose it is. A group's members always are.
    var hasTwoBots: Bool {
        guard let conversation, conversation.peer == nil else { return true }
        return Set(members.map { id in conversation.threads?.first { $0.id == id }?.botId ?? id }).count > 1
    }

    /// Whom a message here asks: nobody to name on a page of two, where it is the other one.
    func asked(by data: EntryData) -> [Asked] {
        isConversation && sides.count < 3 ? [] : data.request?.to ?? []
    }
}
