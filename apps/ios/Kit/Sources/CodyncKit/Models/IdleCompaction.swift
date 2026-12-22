import Foundation

/// *Compact while idle*'s time (minutes) or size (tokens) as a draft holds it: the recommended one, sent as null, or
/// the user's own.
public enum IdleChoice: Codable, Hashable, Sendable {
    case recommended
    case own(Int)

    /// As the bot has it: nil is the recommended one.
    public init(_ value: Int?) { self = value.map(Self.own) ?? .recommended }

    public var value: Int? {
        if case .own(let value) = self { value } else { nil }
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.singleValueContainer()
        self = c.decodeNil() ? .recommended : .own(try c.decode(Int.self))
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.singleValueContainer()
        if let value { try c.encode(value) } else { try c.encodeNil() }
    }
}

/// What the host says of *Compact while idle*'s time and size (`Bot.idleCompactionAdvice`), in English: each phrase is
/// looked up where it shows.
public struct IdleAdvice: Codable, Hashable, Sendable {
    /// What waiting `minutes` or longer costs.
    public struct Cost: Codable, Hashable, Sendable {
        public var minutes: Int
        public var note: String
    }

    public struct Time: Codable, Hashable, Sendable {
        /// The recommended time ("55 minutes", "When you come back"), and why.
        public var text: String
        public var reason: String
        /// What later ones cost, soonest first: the last one a time reaches holds.
        public var past: [Cost]
    }

    /// What a size smaller than `tokens` costs.
    public struct Under: Codable, Hashable, Sendable {
        public var tokens: Int
        public var note: String
    }

    public struct Size: Codable, Hashable, Sendable {
        /// The recommended size, and why; nil while it follows a window not known yet.
        public var tokens: Int?
        public var reason: String
        public var under: Under
    }

    /// The times the user may pick: the few a menu lists, and the bounds of one they type.
    public struct Minutes: Codable, Hashable, Sendable {
        public var min: Int
        public var max: Int
        public var presets: [Int]

        /// What the user typed, held to the bounds; nil for anything that isn't a time.
        public func typed(_ text: String) -> Int? {
            // Past a billion minutes, Int(_:) could trap.
            guard let minutes = Double(text.trimmingCharacters(in: .whitespaces)), minutes > 0, minutes < 1e9 else { return nil }
            return Swift.min(Swift.max(Int(minutes.rounded()), min), max)
        }
    }

    public var time: Time
    public var size: Size
    public var minutes: Minutes
}

public extension IdleAdvice {
    /// What a time, or a size, of the user's own costs, a phrase to look up; nil where nothing.
    func cost(minutes: Int) -> String? { time.past.last { minutes >= $0.minutes }?.note }
    func cost(tokens: Int) -> String? { tokens < size.under.tokens ? size.under.note : nil }

    /// `minutes` in the app's language: "90 minutes", whole hours as "2 hours".
    static func label(minutes: Int) -> String {
        let (count, one, more) = minutes.isMultiple(of: 60) ? (minutes / 60, "1 hour", "{count} hours") : (minutes, "1 minute", "{count} minutes")
        return count == 1 ? L10n.tr(one) : L10n.fill(L10n.tr(more), ["count": "\(count)"])
    }

    /// A choice as its row shows it, in the app's language: "Recommended · 55 minutes", or the user's own with what it costs.
    func timeText(_ choice: IdleChoice) -> String {
        switch choice {
        case .recommended: Self.recommended(L10n.tr(time.text))
        case .own(let minutes): Self.own(Self.label(minutes: minutes), cost: cost(minutes: minutes))
        }
    }

    func sizeText(_ choice: IdleChoice) -> String {
        switch choice {
        case .recommended: size.tokens.map { Self.recommended(CompactionThreshold.size($0)) } ?? L10n.tr("Recommended")
        case .own(let tokens): Self.own(CompactionThreshold.size(tokens), cost: cost(tokens: tokens))
        }
    }

    private static func recommended(_ value: String) -> String { L10n.fill(L10n.tr("Recommended · {value}"), ["value": value]) }
    private static func own(_ value: String, cost: String?) -> String { cost.map { "\(value) · \(L10n.tr($0))" } ?? value }
}
