/// Where a round of a conversation, or work that was handed out, stands: one set of words on every client.
public enum RoundState: String, Sendable {
    case waiting, answered, passed, failed, done, stopped

    /// A phrase to look up.
    public var label: String {
        switch self {
        case .waiting: "Waiting"
        case .answered: "Answered"
        case .passed: "Nothing to add"
        case .failed: "Failed"
        case .done: "Done"
        case .stopped: "Stopped"
        }
    }
}

/// notice: where a round of a page begins, as its divider says it. A `state` or `level` is the host's word
/// (`RoundState`, `HeldLevel`); one this app doesn't know isn't shown.
public struct RoundInfo: Codable, Hashable, Sendable {
    /// An earlier round, as the line of its record says it.
    public struct Record: Codable, Hashable, Sendable {
        public var n: Int64
        public var topic: String?
        public var state: String?
    }

    /// The rounds whose records it began with, oldest first.
    public var carries: [Record]
    public var topic: String?
    public var state: String?
    public var level: String?
}

/// notice: what a side of a page handed on to its own chat or thread, where it did.
public struct Conclusion: Codable, Hashable, Sendable {
    /// Its side, by name; nil when the host doesn't say.
    public var to: String?
    public var text: String
    /// allow | auto | ask
    public var level: String
    /// Long enough to fold.
    public var foldable: Bool?
    /// From a host before 2.66.0, on one in the chat or thread it came home to (`cameHome`).
    var conversation: String?
    var from: String?
    var topic: String?
    var failed: Bool?
}
