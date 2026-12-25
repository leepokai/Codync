// Hosts before 2.66.0: goes when VersionMismatch.minHost reaches 2.66.0, with `ConversationLink.init(from:)` and
// `EntryData.reports`.

import Foundation

/// What such a host's capsule says, in the words of today (`ConversationLink`): how its message stands comes as `status`,
/// and that it is work as its `lead`. Read by shape, so a copy the app kept from before the update reads the same; both
/// are nil for a capsule of today.
struct OldHostLink {
    private(set) var state: RoundState?
    private(set) var work: Bool?

    private enum CodingKeys: String, CodingKey { case status, lead }

    init(from decoder: Decoder) {
        guard let c = try? decoder.container(keyedBy: CodingKeys.self),
              let status = try? c.decodeIfPresent(String.self, forKey: .status) else { return }
        let handedOut = (try? c.decodeIfPresent(String.self, forKey: .lead)) == "handedOut"
        work = handedOut ? true : nil
        state = switch status {
        case "queued", "sent": .waiting
        case "completed": handedOut ? .done : .answered
        case "failed": .failed
        case "cancelled": .stopped
        default: nil
        }
    }
}

/// What one side of an exchange came to, on the message the exchange ended with: such a host has no entry of its own for it.
struct OldHostReport: Codable, Hashable, Sendable {
    /// `history`: kept there, never handed on.
    var delivery: String?
    var to: String?
    var text: String?
    var level: String?
    var foldable: Bool?
}

public extension EntryData {
    /// What the exchange that ended with this message came to, from such a host. One that was never handed on goes to nobody,
    /// and words the message says itself aren't said again.
    var conclusionsOn: [Conclusion] {
        let said = text?.trimmingCharacters(in: .whitespacesAndNewlines)
        return (reports ?? []).compactMap { report in
            guard let words = report.text, words.trimmingCharacters(in: .whitespacesAndNewlines) != said else { return nil }
            return Conclusion(to: report.delivery == "history" ? nil : report.to, text: words, level: report.level ?? "allow", foldable: report.foldable)
        }
    }
}
