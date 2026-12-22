import Foundation

/// One side's conclusion of an exchange, on the message that exchange ended with.
public struct RoundReport: Codable, Hashable, Sendable {
    /// `history`: kept there, never told to its side.
    public var delivery: String?
    public var home: String
    /// Its side, and the other one, by name.
    public var to: String?
    public var from: String?
    public var topic: String?
    public var text: String
    public var level: String?
    /// The exchange: both sides' conclusions of one share it.
    public var through: Int64
    public var failed: Bool?
    /// Long enough to fold.
    public var foldable: Bool?
}

/// What one exchange came to: both sides' conclusions of it on one card, as its title and each part's own line read.
public struct ConclusionCard: Hashable, Identifiable, Sendable {
    public struct Part: Hashable, Identifiable, Sendable {
        public let report: RoundReport
        /// Said again under the first part only where they differ from it.
        public let topic: String?
        public let level: ConversationLevel?
        /// Its words are those of the message above it.
        public let same: Bool

        public var id: String { report.home }
    }

    /// Nil: the card is called Conclusion.
    public let topic: String?
    public let failed: Bool
    public let parts: [Part]

    public var id: Int64 { parts.first?.report.through ?? 0 }

    /// `round`: the conclusions of one exchange. `above`: the text of the message it ended with.
    private init(_ round: [RoundReport], above: String?) {
        let topic = round.lazy.compactMap(\.topic).first
        let above = above?.trimmingCharacters(in: .whitespacesAndNewlines)
        self.topic = topic
        failed = round.contains { $0.failed == true }
        parts = round.enumerated().map { i, report in
            Part(report: report,
                 topic: report.topic == topic ? nil : report.topic,
                 level: i > 0 && report.level == round[0].level ? nil : report.level.flatMap(ConversationLevel.init),
                 same: report.text.trimmingCharacters(in: .whitespacesAndNewlines) == above)
        }
    }

    /// The cards of the conclusions kept on a message (`above`: its text), one for each exchange.
    public static func cards(_ reports: [RoundReport], above: String?) -> [ConclusionCard] {
        var rounds: [[RoundReport]] = []
        for report in reports {
            if let i = rounds.firstIndex(where: { $0[0].through == report.through }) {
                rounds[i].append(report)
            } else {
                rounds.append([report])
            }
        }
        return rounds.map { ConclusionCard($0, above: above) }
    }

    /// The card of a conclusion with no page to open, which its capsule shows in place.
    public init(_ conclusion: Conclusion, failed: Bool) {
        self.init([RoundReport(home: "", to: conclusion.to, from: conclusion.from, topic: conclusion.topic, text: conclusion.text,
                               level: conclusion.level, through: 0, failed: failed)], above: nil)
    }
}
