/// The line a request between two bots leaves in a chat: it opens their conversation (the group `id`).
public struct ConversationLink: Codable, Hashable, Sendable {
    public var id: String
    /// Who this chat's bot is talking with.
    public var name: String
    /// queued | sent | completed | failed | cancelled
    public var status: String

    public init(id: String, name: String, status: String) {
        self.id = id
        self.name = name
        self.status = status
    }

    public var isOpen: Bool { status == "queued" || status == "sent" }

    /// The row's title, a phrase to fill with `name`.
    public var title: String { isOpen ? "Talking with {name}" : "Conversation with {name}" }

    /// How the request stands, a phrase to look up. `waiting`: a card in the conversation waits on the user.
    public func state(waiting: Bool) -> String {
        switch status {
        case "completed": "Replied"
        case "failed": "Didn't complete"
        case "cancelled": "Cancelled"
        default: waiting ? "Waiting for you" : "Working"
        }
    }
}
