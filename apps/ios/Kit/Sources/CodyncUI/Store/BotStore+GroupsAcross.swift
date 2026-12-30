import CodyncKit
import Foundation
import os

private let log = Logger(subsystem: "com.pokai.Codync", category: "GroupsAcross")

extension Collection where Element == BotStore {
    /// Whether one of these computers has the group `bot` stands for itself: a list of them shows it there alone.
    @MainActor func repeats(_ bot: Bot) -> Bool { contains { $0.has(bot.ownedBy?.group) } }
}

/// The groups with bots of several computers. One of them has the group: this device reads its messages from there and
/// keeps none.
extension BotStore {
    /// Whether this computer has the group `id` itself.
    func has(_ id: String?) -> Bool { id.map { bots[$0] != nil } ?? false }

    /// The groups other computers have, by their ids here.
    var groupsElsewhere: Set<String> { Set(bots.values.filter { $0.ownedBy != nil }.map(\.id)) }

    /// Whether the newest messages of the group `botId`, which another computer has, are to be read now (`readGroup`).
    func needsRead(_ botId: String) -> Bool {
        streamCaughtUp && groupsToRead.contains(botId) && bot(botId)?.ownedBy?.reach == .here
    }

    /// Reads them: after each catch-up, and once that computer is back. One that failed waits for the next of those.
    func readGroup(_ botId: String) async {
        guard needsRead(botId), let client else { return }
        let asked = rev
        do {
            let page = try await client.history(botId: botId, beforeSeq: .max, limit: 100)
            guard !Task.isCancelled, !retired else { return }
            groupsToRead.remove(botId)
            // Taken in while it was asked, or not there yet.
            entries[botId]?.removeAll { !($0.rev > asked || $0.id.hasPrefix("local-") || $0.isUndelivered) }
            if page.count < 100 { historyComplete.insert(botId) } else { historyComplete.remove(botId) }
            upsert(page, of: botId)
        } catch {
            log.error("group history failed: \(error.localizedDescription)")
        }
    }

    /// The bots of the user's other computers that a group here can take in. None on a computer that takes none, or while
    /// it doesn't say.
    func groupCandidates() async -> [GroupCandidate] {
        guard hello?.groupsAcross == true, let client else { return [] }
        do {
            return try await client.groupBots()
        } catch {
            log.error("groupBots failed: \(error.localizedDescription)")
            return []
        }
    }
}
