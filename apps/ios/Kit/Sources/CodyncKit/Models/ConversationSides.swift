/// A side of a conversation as its page names it. `bot`: whose avatar marks it (a thread's is its bot's); nil for one
/// that isn't on this computer.
public struct ConversationSide: Equatable, Sendable {
    public let name: String
    public let bot: String?
}

public extension Bot {
    /// The bot of the side `id` of this conversation: itself, or a thread's.
    func sideBot(_ id: String) -> String {
        conversation?.threads?.first { $0.id == id }?.botId ?? id
    }

    /// Whether the sides are of two bots, so a thread's title alone doesn't say whose it is. A group's members always are.
    var hasTwoBots: Bool {
        guard let conversation, conversation.peer == nil else { return true }
        return Set(members.map(sideBot)).count > 1
    }

    /// Both sides of a conversation, named as each may be seen by the other (a title the host hides never shows); nil for
    /// a host before 2.65, which only names the pair. `botName`: a bot's of this computer.
    func sides(botName: (String) -> String?) -> [ConversationSide]? {
        guard let conversation, let first = members.first else { return nil }
        if let peer = conversation.peer {
            guard let name = botName(first) ?? conversation.threads?.first(where: { $0.id == first })?.title else { return nil }
            return [ConversationSide(name: name, bot: sideBot(first)), ConversationSide(name: peer.name, bot: nil)]
        }
        guard members.count == 2, let left = conversation.counterparts?[members[1]], let right = conversation.counterparts?[first] else { return nil }
        return [ConversationSide(name: left, bot: sideBot(first)), ConversationSide(name: right, bot: sideBot(members[1]))]
    }
}
