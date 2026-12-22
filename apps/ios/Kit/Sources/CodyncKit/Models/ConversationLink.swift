/// The row a message of a conversation leaves in a chat or thread that is one of its sides: it opens the conversation
/// (the group `id`).
public struct ConversationLink: Codable, Hashable, Sendable {
    /// What it was when not just a message.
    public enum Lead: String, Codable, Sendable {
        /// A thread asked its bot.
        case asked
        /// The bot handed the thread its task.
        case handedOut
    }

    public var id: String
    /// The other side.
    public var name: String
    /// queued | sent | completed | failed | cancelled
    public var status: String
    /// The other side began it.
    public var incoming: Bool?
    public var lead: Lead?
    /// The outside app whose thread the other side is.
    public var app: MCPSender?

    public init(id: String, name: String, status: String, incoming: Bool? = nil, lead: Lead? = nil) {
        self.id = id
        self.name = name
        self.status = status
        self.incoming = incoming
        self.lead = lead
    }

    public var isOpen: Bool { status == "queued" || status == "sent" }
    public var failed: Bool { status == "failed" || status == "cancelled" }
}

/// What a conversation settled on, under its capsule. `conversation` is empty for a report that came home alone.
public struct Conclusion: Codable, Hashable, Sendable {
    public var conversation: String
    public var from: String
    public var text: String
    public var level: String

    public init(conversation: String, from: String, text: String, level: String) {
        self.conversation = conversation
        self.from = from
        self.text = text
        self.level = level
    }
}

/// The level held in a conversation, in the pickers' word and symbol.
public enum ConversationLevel: String, Sendable {
    case allow, auto, ask

    public var label: String {
        switch self {
        case .allow: "Allow"
        case .auto: "Auto"
        case .ask: "Ask"
        }
    }

    public var symbol: String {
        switch self {
        case .allow: "lock.open"
        case .auto: "checkmark.shield"
        case .ask: "hand.raised"
        }
    }
}

public extension Entry {
    /// The conversation this entry leads to: a message of it, or what it settled on; nil for one that isn't a notice or
    /// words the host put in a thread.
    var conversationId: String? {
        (kind == "notice" || (kind == "user" && data.from == "host")) ? data.conversation?.id ?? data.conclusion?.conversation : nil
    }
}

/// What the capsule of a run of notices says: who, the level and how it stands, never what was said; and what it
/// settled on.
public struct ConversationCapsule: Equatable, Sendable {
    /// What it says before the name, a phrase to fill with `count`.
    public let lead: String
    public let count: Int
    /// The other side, apart from `place`.
    public let name: String
    /// The computer it is on, when not this one.
    public let place: String?
    public let app: String?
    /// How it stands, a phrase to look up; nil when there is nothing to say.
    public let state: String?
    public let attention: Bool
    /// A side works, with nothing waiting on the user: drawn as the orb, `state` its name.
    public let working: Bool
    public let failed: Bool
    public let level: ConversationLevel?
    public let conclusion: Conclusion?

    /// `entries`: oldest first. `conversation`: the conversation itself, for its level and a card waiting on the user.
    public init(_ entries: [Entry], conversation: Bot?) {
        let links = entries.compactMap(\.data.conversation)
        let handed = links.first { $0.lead == .handedOut }
        let open = links.contains(where: \.isOpen)
        let one = links.count == 1 ? links.first : nil
        let asked = one?.lead == .asked
        let incoming = one?.incoming ?? (one == nil)
        conclusion = entries.last?.data.conclusion
        count = links.count
        let peer = conversation?.conversation?.peer
        let other = entries.first.flatMap { conversation?.conversation?.counterparts?[$0.botId] }
        name = peer?.label ?? other ?? links.last?.name ?? conclusion?.from ?? ""
        place = peer?.place
        app = links.last?.app?.label
        attention = open && (conversation?.waiting ?? 0) > 0
        working = open && !attention
        // Handed out work stands as its task does; else one message that failed is worth a look.
        failed = handed?.failed ?? links.contains(where: \.failed)
        lead = if handed != nil { "Handed out" } else if links.count > 1 { "{count} messages with" } else if asked {
            incoming ? "Asked by" : "Asked"
        } else { incoming ? "From" : "Messaged" }
        state = if attention { "Waiting for you" } else if open { "Working" } else if failed { "Failed" } else if conclusion != nil {
            "Settled"
        } else if asked, !incoming, one?.status == "completed" { "Answered" } else { nil }
        level = (conclusion?.level ?? conversation?.conversation?.level).flatMap(ConversationLevel.init)
    }

    /// Whether `entry` goes into the capsule `run` ends with: the same conversation's, until what it settled on closes it.
    public static func joins(_ run: [Entry], _ entry: Entry) -> Bool {
        guard let id = entry.conversationId, !id.isEmpty else { return false }
        return run.first?.conversationId == id && run.last?.data.conclusion == nil
    }

    /// The side the capsule of `entries` names, whose mark it shows; nil for one that isn't on this computer. `owner`:
    /// the bot whose chat or thread it is in. A thread that isn't a side itself is there through its bot: what it asked
    /// in that bot's conversation the bot answered, and what the bot wrote for it went to the other side.
    public static func otherSide(_ entries: [Entry], in conversation: Bot, owner: String) -> String? {
        let lane = entries.first?.botId ?? owner
        let side = conversation.members.contains(lane) ? lane : owner
        let answered = side != lane && conversation.conversation?.peer == nil
            && entries.contains { $0.data.conversation?.incoming == true || $0.data.conversation?.lead == .asked }
        return answered ? owner : conversation.members.first { $0 != side }
    }
}

/// A local side's report at the end of one exchange.
public struct RoundReport: Codable, Hashable, Sendable {
    public var delivery: String?
    public let home: String
    public let to: String
    public let text: String
    public let level: String?
    public let through: Int64
}
