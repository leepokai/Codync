import CodyncKit
import Foundation
import os

private let log = Logger(subsystem: "com.pokai.Codync", category: "BotStore")

/// The ended threads older than the bots' `work` carries, read a page at a time for the Threads list
/// (`olderThreads`), on a computer that keeps them (`hello.threadKeepDays`).
public extension BotStore {
    /// This computer lists its older threads now.
    var listsOlderThreads: Bool { hello?.threadKeepDays != nil && connection == .online }

    /// The first page, unless the list has one (stale rows, shown meanwhile, don't count).
    func loadFirstOlderThreads() {
        if olderThreads.wantsFirstPage { loadOlderThreads() }
    }

    /// The next page while there is one, one request at a time.
    func loadOlderThreads() {
        guard listsOlderThreads, olderThreads.more, !loadingOlderThreads, let client else { return }
        let (generation, before) = (olderThreadsGeneration, olderThreads.cursor)
        loadingOlderThreads = true
        Task {
            defer { if generation == olderThreadsGeneration { loadingOlderThreads = false } }
            do {
                let page = try await client.olderThreads(before: before)
                guard generation == olderThreadsGeneration else { return }
                // The first page since launch onto a list that had none: the Threads list grows under the user.
                if let move = AnalyticsEvent.ThreadListMove.older(
                    opening: !olderThreadsOpened, listed: !olderThreads.shown.isEmpty, paged: !page.threads.isEmpty) {
                    Analytics.shared.capture(.threadListMovedOnOpen(move))
                }
                olderThreadsOpened = true
                Motion.animate { olderThreads.add(page) }
                scheduleSave()
            } catch {
                // The list's end asks again when it shows next.
                log.error("older threads: \(error.localizedDescription, privacy: .public)")
            }
        }
    }

    /// What was paged may be stale: the Threads list asks for the first page again, and shows the rows it had until
    /// that page replaces them, so it doesn't shrink and grow back on every reconnect. `forget`: another computer's
    /// database, whose rows go at once.
    internal func resetOlderThreads(forget: Bool = false) {
        olderThreadsGeneration += 1
        if forget { olderThreads = OlderThreadList() } else { olderThreads.restart() }
        loadingOlderThreads = false
    }
}

extension BotStore {
    func refreshOlderThread(_ thread: WorkThread, endedAt: Int64) async throws {
        guard listsOlderThreads, let stamp = acceptedDraftStamp, currentDraftTask(thread) == nil else { return }
        let generation = olderThreadsGeneration
        let link = try await readyForThreadWrite()
        guard link.draftStamp == stamp, endedAt < Int64.max else { return }
        let page = try await link.client.olderThreads(before: endedAt + 1, botId: thread.botId, threadWriteLink: link.generation)
        try Task.checkCancellation()
        guard acceptedDraftStamp == stamp, generation == olderThreadsGeneration, currentDraftTask(thread) == nil,
              bots[thread.botId] != nil,
              let row = page.threads.first(where: { $0.botId == thread.botId && $0.task.id == thread.taskId }) else { return }
        olderThreads.rememberRefreshed(row)
        releaseReplacedThreadComposers()
        settleRecalledThreadReceipts()
        if isCurrentDraftTarget(thread) { captureAnalytics(.archivedThreadComposerRecovered) }
    }
}
