import Foundation

/// What a task was handed out with and what was said about it since (the host's `taskWords`,
/// host/src/chat/work/details.rs): its details on every client, the desktop's `task-words.ts`.
public struct TaskWords: Decodable, Equatable, Sendable {
    /// Something said about a task: who, when, and the words.
    public struct Said: Equatable, Sendable {
        /// One this app doesn't know reads as the task's bot.
        public enum Who: String, Decodable, Sendable { case user, bot, app, routine }

        public var by: Who
        /// The outside app's name.
        public var name: String?
        /// When (ms); nil for what a computer kept before it kept that.
        public var at: Int64?
        public var text: String

        /// Who said it: `bot` is the task's bot's name.
        public func who(bot: String) -> String {
            switch by {
            case .user: L10n.tr("You")
            case .routine: L10n.tr("Routine")
            case .app: name ?? bot
            case .bot: bot
            }
        }
    }

    public var brief: Said
    /// Oldest first.
    public var later: [Said]

    private enum Keys: String, CodingKey { case by, name, at, text, brief, later }

    private struct Later: Decodable {
        var said: Said
        init(from decoder: Decoder) throws { said = try TaskWords.said(decoder.container(keyedBy: Keys.self), .text) }
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: Keys.self)
        brief = Self.said(c, .brief)
        later = ((try? c.decodeIfPresent([Later].self, forKey: .later)) ?? []).map(\.said).filter { !$0.text.isEmpty }
    }

    private static func said(_ c: KeyedDecodingContainer<Keys>, _ text: Keys) -> Said {
        Said(
            by: (try? c.decode(Said.Who.self, forKey: .by)) ?? .bot,
            name: (try? c.decodeIfPresent(String.self, forKey: .name)).flatMap { $0?.isEmpty == false ? $0 : nil },
            at: (try? c.decodeIfPresent(Int64.self, forKey: .at)).flatMap { $0 }.flatMap { $0 > 0 ? $0 : nil },
            text: (try? c.decode(String.self, forKey: text)) ?? ""
        )
    }
}
