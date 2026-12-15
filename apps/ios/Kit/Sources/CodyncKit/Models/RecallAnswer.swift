import Foundation

/// `recallQueued`'s answer: a queued message for the message box (its files still on the computer), or why it stays.
public struct RecallAnswer: Decodable, Sendable, Equatable {
    /// Why the computer kept it: it went to the agent, Send now still waits on the agent, or it isn't there.
    public enum Refused: String, Decodable, Sendable {
        case sent, sending, gone

        /// What the user reads; the box stays as it was.
        public var message: String {
            switch self {
            case .sent: L10n.tr("Already handed to the bot, too late to edit.")
            case .sending: L10n.tr("Handing it to the bot. Try again in a moment.")
            case .gone: L10n.tr("That message isn't waiting anymore.")
            }
        }
    }

    public var text: String
    public var attachments: [Attachment]
    public var replyTo: ReplyQuote?
    public var pasted: [String]
    public var refused: Refused?
    public private(set) var hasPayload: Bool

    public init(text: String = "", attachments: [Attachment] = [], replyTo: ReplyQuote? = nil, pasted: [String] = [],
                refused: Refused? = nil) {
        self.text = text
        self.attachments = attachments
        self.replyTo = replyTo
        self.pasted = pasted
        self.refused = refused
        hasPayload = refused == nil
    }

    public init(from decoder: Decoder) throws {
        enum Key: String, CodingKey { case text, attachments, replyTo, pasted, refused }
        let c = try decoder.container(keyedBy: Key.self)
        let text = try c.decodeIfPresent(String.self, forKey: .text)
        let attachments = try c.decodeIfPresent([Attachment].self, forKey: .attachments)
        self.text = text ?? ""
        self.attachments = attachments ?? []
        hasPayload = text != nil && attachments != nil
        replyTo = try? c.decodeIfPresent(ReplyQuote.self, forKey: .replyTo)
        pasted = try c.decodeIfPresent([String].self, forKey: .pasted) ?? []
        // A newer host's reason reads as gone: the box stays either way.
        refused = try c.decodeIfPresent(String.self, forKey: .refused).map { Refused(rawValue: $0) ?? .gone }
    }

    /// The files for the message box: on the computer, sent again by their ids (one whose id isn't a UUID can't be).
    public func files(cached: (String) -> Data?) -> [OutgoingFile] {
        attachments.compactMap { a in
            UUID(uuidString: a.id).map { OutgoingFile(id: $0, name: a.name, data: cached(a.id) ?? Data(), uploaded: true, size: a.size) }
        }
    }
}

/// The first host that brings a queued message back to the message box (`recallQueued`).
public let recallHost = "2.59.1"
