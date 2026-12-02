import Foundation

/// What a rewind (`rewind`) did: the message's text, for the message box, and what became of the bot's folder.
public struct Rewound: Decodable, Sendable, Equatable {
    public enum Folder: String, Decodable, Sendable {
        case kept, restored, unavailable, failed
    }

    public var text: String
    public var folder: Folder

    public init(text: String, folder: Folder) {
        self.text = text
        self.folder = folder
    }

    public init(from decoder: Decoder) throws {
        enum Key: String, CodingKey { case text, folder }
        let c = try decoder.container(keyedBy: Key.self)
        text = try c.decodeIfPresent(String.self, forKey: .text) ?? ""
        // A newer host's word for the folder reads as left alone.
        folder = (try? c.decode(Folder.self, forKey: .folder)) ?? .kept
    }
}

public extension Entry {
    /// One of the user's own messages that went out: a rewind can go back to it.
    var isRewindable: Bool {
        kind == "user" && data.from != "host" && data.removed != true
            && !["queued", "sending", "failed"].contains(data.status ?? "sent")
    }
}

/// The first host that rewinds a chat (`rewind`, `rewindPoint`).
public let rewindHost = "2.57.2"
