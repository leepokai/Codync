// Hosts before 2.66.0: goes when VersionMismatch.minHost reaches 2.66.0, with `ConversationLink.init(from:)` and
// `EntryData.reports`, `ConversationLink.incoming` and what `Conclusion` has for it.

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

extension ConversationLink {
    /// On what a thread was told: an answer, at the message it answers (`anchor`), or its bot's words, which nobody answers.
    /// One of today stays as it is.
    func told(at anchor: String?) -> ConversationLink {
        guard incoming != nil else { return self }
        var link = self
        link.brought = true
        if anchor?.hasPrefix("exchange:") != false { link.state = nil }
        return link
    }
}

extension Conclusion {
    /// One in the chat or thread it came home to, which has whom it is `from`: whose it is, held to what, and its words where
    /// no page has them. Nil for one of today.
    var cameHome: ConversationLink? {
        guard let from else { return nil }
        let page = conversation.flatMap { $0.isEmpty ? nil : $0 }
        var link = ConversationLink(id: page, name: from, state: (failed == true ? RoundState.failed : .answered).rawValue, brought: true)
        link.topic = topic
        link.level = level
        link.words = text
        return link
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
