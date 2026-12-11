/// The line a request between two bots leaves in a chat: it opens their conversation (the group `id`).
public struct ConversationLink: Codable, Hashable, Sendable {
    public var id: String
    /// Who this chat's bot is talking with.
    public var name: String
    /// queued | sent | completed | failed | cancelled
    public var status: String
    /// The other bot asked; this chat's bot got the request.
    public var incoming: Bool?

    public init(id: String, name: String, status: String, incoming: Bool? = nil) {
        self.id = id
        self.name = name
        self.status = status
        self.incoming = incoming
    }

    public var isOpen: Bool { status == "queued" || status == "sent" }
    public var failed: Bool { status == "failed" || status == "cancelled" }
}

/// A run of requests in one conversation, shown as one line.
public extension [ConversationLink] {
    /// What the line says before the other bot's name, a phrase to fill with `count`.
    var lead: String {
        count > 1 ? "{count} messages with" : first?.incoming == true ? "Message from" : "Messaged"
    }

    /// What the line still has to show, a phrase to look up; nil once nothing is open. `waiting`: a card in the
    /// conversation waits on the user.
    func state(waiting: Bool) -> String? {
        contains(where: \.isOpen) ? waiting ? "Waiting for you" : "Working" : nil
    }

    var failed: Bool { contains(where: \.failed) }
}
