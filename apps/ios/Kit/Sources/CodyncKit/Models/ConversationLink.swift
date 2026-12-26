/// One round of a conversation, or work handed out, in a chat or thread that is a side of it: what its capsule says.
public struct ConversationLink: Codable, Hashable, Sendable {
    /// Whose mark its capsule shows.
    public enum Mark: Equatable, Sendable {
        case thread
        case bot(String)
    }

    /// The page it opens; nil for work whose page is gone or never was.
    public var id: String?
    /// The other side's name; the title of handed out work.
    public var name: String
    /// The bot on this computer whose mark the other side shows (a thread's is its bot's).
    public var bot: String?
    /// Each of the others on a page of three or more.
    public var with: [Asked]?
    /// The page is a group the user made: `name` is the group's.
    public var group: Bool?
    /// The outside app whose thread the other side is.
    public var app: MCPSender?
    public var topic: String?
    /// The host's word (`RoundState`); one this app doesn't know isn't shown.
    public var state: String?
    /// allow | auto | ask
    public var level: String?
    /// Handed out work, not a talk.
    public var work: Bool?
    /// It brought a conclusion or an outcome here.
    public var brought: Bool?
    /// What came of it, when it has no page to open.
    public var words: String?
    /// From a host before 2.66.0: only such a host says it (`told`).
    var incoming: Bool?

    public init(id: String?, name: String, bot: String? = nil, state: String? = nil, work: Bool? = nil, brought: Bool? = nil) {
        self.id = id
        self.name = name
        self.bot = bot
        self.state = state
        self.work = work
        self.brought = brought
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        let old = OldHostLink(from: decoder)
        id = try c.decodeIfPresent(String.self, forKey: .id)
        name = try c.decode(String.self, forKey: .name)
        bot = try c.decodeIfPresent(String.self, forKey: .bot)
        with = try c.decodeIfPresent([Asked].self, forKey: .with)
        group = try c.decodeIfPresent(Bool.self, forKey: .group)
        app = try c.decodeIfPresent(MCPSender.self, forKey: .app)
        topic = try c.decodeIfPresent(String.self, forKey: .topic)
        state = try c.decodeIfPresent(String.self, forKey: .state) ?? old.state?.rawValue
        level = try c.decodeIfPresent(String.self, forKey: .level)
        work = try c.decodeIfPresent(Bool.self, forKey: .work) ?? old.work
        brought = try c.decodeIfPresent(Bool.self, forKey: .brought)
        words = try c.decodeIfPresent(String.self, forKey: .words)
        incoming = try c.decodeIfPresent(Bool.self, forKey: .incoming)
    }

    /// A talk that is over and brought nothing here goes into the one line such talks in a row fold into.
    public var foldsAway: Bool { work != true && brought != true && state != RoundState.waiting.rawValue }

    /// The mark of the other side in a chat or thread of the bot `owner`: its bot's, or a thread's own where that bot is
    /// the reader's, whose mark is all over the chat already. Nil for one that isn't on this computer. `botName`: a
    /// bot's of this computer.
    public func mark(owner: String, botName: (String) -> String?) -> Mark? {
        let known = bot.flatMap(botName)
        if work == true || (bot == owner && known != name) { return .thread }
        return known == nil ? nil : bot.map(Mark.bot)
    }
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
    /// The conversation this entry is the capsule of; nil for one that isn't a notice or words the host put in a thread.
    var conversationLink: ConversationLink? {
        let told = kind == "user" && data.from == "host"
        guard kind == "notice" || told else { return nil }
        return data.conclusion?.cameHome ?? (told ? data.conversation?.told(at: data.conversationAnchor) : data.conversation)
    }
}

/// What a capsule says: who, what it is about, how it stands and what it is held to, never what was said.
public struct ConversationCapsule: Equatable, Sendable {
    /// The other side, apart from `place`.
    public let name: String
    /// The computer it is on, when not this one.
    public let place: String?
    public let app: String?
    /// Those it names on a page of three or more, each with how it stands, and how many more there are.
    public let several: [Asked]
    public let more: Int
    /// "3/5" where not all are named: how many have answered.
    public let count: String?
    public let topic: String?
    /// How it stands, a phrase to look up.
    public let state: String?
    /// A card on its page waits on the user.
    public let attention: Bool
    /// The other side is at it, with nothing waiting on the user.
    public let waiting: Bool
    public let failed: Bool
    public let level: HeldLevel?

    /// The most it names.
    private static let names = 3

    /// `page`: the conversation itself, for a card there that waits on the user.
    public init(_ link: ConversationLink, page: Bot?) {
        let round = link.state.flatMap(RoundState.init)
        let peer = page?.conversation?.peer
        name = peer?.label ?? link.name
        place = peer?.place
        app = link.app?.label
        topic = link.topic
        attention = round == .waiting && (page?.waiting ?? 0) > 0
        let with = link.with ?? []
        several = Array(with.prefix(Self.names))
        more = max(0, with.count - Self.names)
        let answered = with.count { $0.stands != nil && $0.stands != .waiting }
        count = more > 0 ? "\(answered)/\(with.count)" : nil
        // Each of several says how it stands, so of all of them only what none of them says.
        let said = !with.isEmpty && round != .stopped
        waiting = round == .waiting && !attention && !said
        failed = round == .failed
        state = attention ? "Waiting for you" : said ? nil : round?.label
        level = link.level.flatMap(HeldLevel.init)
    }
}
