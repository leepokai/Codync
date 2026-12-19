import CodyncKit
import Foundation

struct CardRequest {
    let id = UUID()
    let botId: String
    let task: WorkTask

    struct Lookup: Hashable {
        let requestId: UUID
        let stream: UUID?
        let epoch: Int
    }
}

struct ThreadCardLookup: Hashable {
    let botId: String
    let taskId: String
    let threadId: String?
    let cardId: String
    let stream: UUID
}

extension BotStore {
    /// Has the bot's conversation show the card `task` waits on once it is on screen.
    public func requestCard(of botId: String, task: WorkTask) {
        cardRequest = CardRequest(botId: botId, task: task)
    }

    func cardRequestLookup(for botId: String) -> CardRequest.Lookup? {
        guard let request = cardRequest, request.botId == botId, !retired, refetched == nil else { return nil }
        // A hit already in the mirror (or no named card) needs no connection.
        guard historyStream != nil || request.task.card == nil || chat(botId).card(for: request.task) != nil else { return nil }
        return CardRequest.Lookup(requestId: request.id, stream: historyStream, epoch: threadHistoryEpoch)
    }

    /// Only the current search may consume the jump; a new stream retries the original card.
    func resolveCardRequest(_ lookup: CardRequest.Lookup, for botId: String, resolved: (Entry?) -> Void) async {
        func current() -> Bool { !Task.isCancelled && cardRequestLookup(for: botId) == lookup }
        guard current(), let request = cardRequest else { return }
        let card = await card(for: request.task, in: botId, whileCurrent: current)
        guard current() else { return }
        cardRequest = nil
        resolved(card)
    }

    func threadCardLookup(botId: String, taskId: String) -> ThreadCardLookup? {
        guard let historyStream, let task = bots[botId]?.work.first(where: { $0.id == taskId }),
              task.status == .needsYou, !task.isPlan, let cardId = task.card?.id else { return nil }
        return ThreadCardLookup(botId: botId, taskId: taskId, threadId: task.thread, cardId: cardId, stream: historyStream)
    }

    func findThreadCard(_ lookup: ThreadCardLookup) async {
        guard let task = bots[lookup.botId]?.work.first(where: { $0.id == lookup.taskId }) else { return }
        _ = await card(for: task, in: lookup.botId) {
            !Task.isCancelled && threadCardLookup(botId: lookup.botId, taskId: lookup.taskId) == lookup
        }
    }

    /// The card in the bot's chat that `task` waits on, paging up to five times when this device doesn't hold it.
    private func card(for task: WorkTask, in botId: String, whileCurrent: () -> Bool) async -> Entry? {
        guard task.card != nil else { return nil }
        for _ in 0..<5 {
            guard whileCurrent() else { return nil }
            if let card = chat(botId).card(for: task) { return card }
            // A rewind can leave no synced rows to page from; a named card still warrants a read.
            guard !historyComplete.contains(botId) else { return nil }
            _ = await loadOlder(botId, whileCurrent: whileCurrent)
        }
        return whileCurrent() ? chat(botId).card(for: task) : nil
    }
}
