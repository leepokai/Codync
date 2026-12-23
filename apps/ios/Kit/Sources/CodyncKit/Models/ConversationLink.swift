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
    public var failed: Bool { status == "failed" }
    public var stopped: Bool { status == "cancelled" }
}

/// What a conversation settled on, which its capsule says. `conversation` is empty for a report that came home alone.
public struct Conclusion: Codable, Hashable, Sendable {
    public var conversation: String
    public var from: String
    /// Whose it is, as its card names them.
    public var to: String?
    /// What it was about, when its side said.
    public var topic: String?
    /// The words, cut short where the conversation's page has them all.
    public var text: String
    public var level: String
    /// The task it reports didn't finish.
    public var failed: Bool?
}

/// What a conversation or a turn is held to, in the pickers' word and symbol. None at Allow, the normal level, which is
/// never written out, and for a word this app doesn't know.
public enum HeldLevel: String, Sendable {
    case auto, ask

    public var label: String {
        switch self {
        case .auto: "Auto"
        case .ask: "Ask"
        }
    }

    public var symbol: String {
        switch self {
        case .auto: "checkmark.shield"
        case .ask: "hand.raised"
        }
    }

    /// `phrase` with the level's word in place of `{level}`.
    public func fill(_ phrase: String) -> String {
        L10n.fill(L10n.tr(phrase), ["level": L10n.tr(label)])
    }
}

public extension Entry {
    /// The conversation this entry leads to: a message of it, or what it settled on; nil for one that isn't a notice or
    /// words the host put in a thread.
    var conversationId: String? {
        (kind == "notice" || (kind == "user" && data.from == "host")) ? data.conversation?.id ?? data.conclusion?.conversation : nil
    }
}

/// What the capsule of a run of notices says: who, how it stands and what it is held to, then what it was about, never
/// what was said; and what it settled on.
public struct ConversationCapsule: Equatable, Sendable {
    /// What it says before the name, a phrase to fill with `count`; nil once it settled.
    public let lead: String?
    public let count: Int
    /// The other side, apart from `place`.
    public let name: String
    /// The computer it is on, when not this one.
    public let place: String?
    public let app: String?
    /// What it was about, once it settled; nil when its side didn't say, and for handed out work, named by its task.
    public let topic: String?
    /// How it stands, a phrase to look up; nil when there is nothing to say.
    public let state: String?
    public let attention: Bool
    /// A side works, with nothing waiting on the user: drawn as the orb, `state` its name.
    public let working: Bool
    public let failed: Bool
    public let level: HeldLevel?
    public let conclusion: Conclusion?
    /// The message of its page it opens at: the one that has what it settled on, else where its run begins there.
    public let anchor: String?

    /// `entries`: oldest first. `conversation`: the conversation itself, for its level and a card waiting on the user.
    public init(_ entries: [Entry], conversation: Bot?) {
        let links = entries.compactMap(\.data.conversation)
        let handed = links.first { $0.lead == .handedOut }
        let open = links.contains(where: \.isOpen)
        let one = links.count == 1 ? links.first : nil
        let asked = one?.lead == .asked
        let incoming = one?.incoming ?? (one == nil)
        let conclusion = entries.last?.data.conclusion
        // A report that came home alone is of handed out work too.
        let work = handed != nil || conclusion?.conversation.isEmpty == true
        let settled = conclusion != nil && !open
        self.conclusion = conclusion
        anchor = (conclusion == nil ? nil : entries.last?.data.conversationAnchor) ?? entries.lazy.compactMap(\.data.conversationAnchor).first
        count = links.count
        let peer = conversation?.conversation?.peer
        let other = entries.first.flatMap { conversation?.conversation?.counterparts?[$0.botId] }
        name = peer?.label ?? other ?? links.last?.name ?? conclusion?.from ?? ""
        place = peer?.place
        app = links.last?.app?.label
        topic = settled && !work ? conclusion?.topic : nil
        attention = open && (conversation?.waiting ?? 0) > 0
        working = open && !attention
        // Handed out work stands as its task does; else one message that failed is worth a look.
        failed = handed?.failed ?? (links.contains(where: \.failed) || conclusion?.failed == true)
        let stopped = handed?.stopped ?? (!failed && conclusion == nil && links.contains(where: \.stopped))
        lead = if settled { nil } else if handed != nil { "Handed out" } else if links.count > 1 { "{count} messages with" } else if asked {
            incoming ? "Asked by" : "Asked"
        } else { incoming ? "From" : "Messaged" }
        state = if attention { "Waiting for you" } else if open { "Working" } else if failed { "Failed" } else if stopped { "Stopped" } else if conclusion != nil {
            work ? "Done" : "Settled"
        } else if asked, !incoming, one?.status == "completed" { "Answered" } else { nil }
        level = (conclusion?.level ?? conversation?.conversation?.level).flatMap(HeldLevel.init)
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
