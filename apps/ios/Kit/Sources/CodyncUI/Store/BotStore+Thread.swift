import CodyncKit
import Foundation
import OSLog

private let log = Logger(subsystem: "com.pokai.Codync", category: "BotStore")

enum ThreadSendEvidence: Equatable {
    case history
    case live(thread: String, entryId: String, revision: Int64, stamp: ThreadDraftStamp?)
    case removed
}

struct ThreadRecallSend {
    let entryId: String
    var deferredConfirmationEpoch: Int?
}

struct ThreadWriteLink {
    let client: HostClient
    let stream: UUID
    let epoch: Int
    let generation: Int?

    var draftStamp: ThreadDraftStamp { ThreadDraftStamp(stream: stream, epoch: epoch) }
}

struct ThreadDraftStamp: Equatable {
    let stream: UUID
    let epoch: Int
}

struct ThreadQueueRemoval {
    let thread: WorkThread
    let entry: Entry
    let computer: ComputerID
    let host: String
    let sentOn: ThreadDraftStamp
    var checkedOn: ThreadDraftStamp?
    var absentRevision: Int64?

    func matches(_ row: Entry) -> Bool {
        row.id == entry.id && row.botId == thread.threadId && row.seq == entry.seq
            && row.kind == "user" && !row.isToldToThread && row.rev >= entry.rev
    }
}

private enum ThreadDelivery {
    case new, retry, checkRemoval
}

/// Writing to a task's thread: its messages are entries of the thread's transcript (`threadEntries`), never a chat's.
extension BotStore {
    @discardableResult
    func putThreadEntry(_ entry: Entry, thread: String) -> Bool {
        guard mergeThreadEntry(entry, thread: thread) else { return false }
        if (!entry.isQueued || entry.data.removed == true), let removal = pendingThreadRemovals[entry.id],
           removal.matches(entry), thread == entry.botId, matchesRemovalScope(removal) {
            pendingThreadRemovals[entry.id] = nil
        }
        return true
    }

    private func mergeThreadEntry(_ entry: Entry, thread: String) -> Bool {
        var rows = threadEntries[thread] ?? []
        if let index = rows.firstIndex(where: { $0.id == entry.id }) {
            let previous = rows[index]
            guard entry.rev >= previous.rev,
                  entry.rev != previous.rev || previous.data.removed != true || entry.data.removed == true else { return false }
            rows[index] = entry
        } else {
            rows.append(entry)
        }
        threadEntries[thread] = rows.sorted { ($0.seq, $0.id) < ($1.seq, $1.id) }
        return true
    }

    /// History can replace the bubble, not the retry payload.
    func observeThreadHistory(_ rows: [Entry], thread: String) {
        let localIds = Set((threadEntries[thread] ?? []).filter { $0.botId == thread && $0.id.hasPrefix("local-") }.map(\.id))
        guard !localIds.isEmpty || !pendingThreadRemovals.isEmpty else { return }
        for row in rows where row.botId == thread {
            observeQueueRemovalHistory(row)
            guard let nonce = row.threadReceiptNonce, threadSendEvidence[nonce] == nil,
                  localIds.contains(Entry.localId(nonce)) else { continue }
            threadSendEvidence[nonce] = .history
        }
    }

    private func observeQueueRemovalHistory(_ row: Entry) {
        guard let removal = pendingThreadRemovals[row.id], removal.matches(row), matchesRemovalScope(removal) else { return }
        let held = threadEntries[row.botId]?.first { $0.id == row.id }
        guard row.rev > max(held?.rev ?? 0, removal.absentRevision ?? 0, removal.entry.rev) else { return }
        putThreadEntry(row, thread: row.botId)
    }

    func receiveLiveThreadEntry(_ entry: Entry, thread: String) {
        guard entry.botId == thread, !threadEntryWasRemoved(entry) else { return }
        if entry.data.removed == true {
            recordThreadSendRemoval(entry)
            return
        }
        if entry.data.status == "failed", ownsEditedSend(entry),
           threadEntries[thread]?.contains(where: { $0.id == entry.id && $0.rev == entry.rev && $0.data != entry.data }) == true { return }
        guard putThreadEntry(entry, thread: thread), let nonce = entry.threadReceiptNonce else { return }
        receiveEditRetryRow(entry, nonce: nonce)
        guard let local = localThreadSend(nonce, thread: thread) else { return }
        if case let .live(owner, _, revision, _) = threadSendEvidence[nonce], owner == thread, revision > entry.rev { return }
        let stamp: ThreadDraftStamp?
        if let attempt = recalledThreadSends[nonce] {
            guard let stream = eventStream, attempt.recalls.allSatisfy({ matchesRecallScope($0, thread: attempt.thread) }),
                  attempt.thread.threadId == thread else { return }
            stamp = ThreadDraftStamp(stream: stream, epoch: threadHistoryEpoch)
        } else {
            stamp = nil
        }
        if stamp != nil || local.data.status == "sending" || threadRecallSends[nonce] != nil {
            threadSendEvidence[nonce] = .live(thread: thread, entryId: entry.id, revision: entry.rev, stamp: stamp)
            if stamp != nil { settleRecalledThreadReceipts() }
        } else {
            confirmThreadSend(local, nonce: nonce)
        }
    }

    private func liveThreadReceipt(for entry: Entry) -> (nonce: String, revision: Int64)? {
        threadSendEvidence.lazy.compactMap { nonce, evidence -> (nonce: String, revision: Int64)? in
            guard case let .live(owner, id, revision, _) = evidence, owner == entry.botId, id == entry.id else { return nil }
            return (nonce, revision)
        }.first
    }

    private func recordThreadSendRemoval(_ entry: Entry) {
        // Removals can omit the nonce; the ledger keeps the identity even if the transcript was pruned.
        let thread = entry.botId
        let receipt = liveThreadReceipt(for: entry)
        if entry.isThreadRecall, let receipt, receipt.revision >= entry.rev { return }
        guard putThreadEntry(entry, thread: thread) else { return }
        if threadEntries[thread]?.contains(where: { $0.id.hasPrefix("local-") }) == true {
            threadSendRemovals[thread, default: [:]][entry.id] = entry.rev
            threadHistoryRevision = max(threadHistoryRevision, entry.rev)
        }
        if let receipt, receipt.revision < entry.rev {
            let nonce = receipt.nonce
            guard acceptsThreadSendRemoval(entry, nonce: nonce) else { return }
            if entry.isThreadRecall, entry.data.clientNonce == nil || entry.data.clientNonce == nonce,
               let local = localThreadSend(nonce, thread: thread) {
                if threadRecallSends[nonce] == nil, recalledThreadSends[nonce] == nil {
                    confirmThreadSend(local, nonce: nonce)
                } else {
                    // The tombstone can't say which device recalled it. Only our reply can replace the draft.
                    threadSendEvidence[nonce] = .removed
                    recalledThreadSends[nonce]?.removedEntryId = entry.id
                    if recalledThreadSends[nonce] == nil { failThreadSend(local) }
                }
                return
            }
            threadSendEvidence[nonce] = .removed
            recalledThreadSends[nonce]?.removedEntryId = entry.id
            captureAnalytics(.threadSendReceiptRevoked)
        } else if let nonce = entry.data.clientNonce, entry.matchesThreadSend(thread: thread, nonce: nonce),
                  threadEntries[thread]?.contains(where: { $0.id == Entry.localId(nonce) }) == true {
            guard acceptsThreadSendRemoval(entry, nonce: nonce) else { return }
            if case .live = threadSendEvidence[nonce] { return }
            threadSendEvidence[nonce] = .removed
            recalledThreadSends[nonce]?.removedEntryId = entry.id
        }
    }

    func dropThreadEntry(_ id: String, thread: String, localNonce: String? = nil) {
        let local = localNonce ?? threadEntries[thread]?.first(where: { $0.id == id })?.data.clientNonce
        threadEntries[thread]?.removeAll { $0.id == id }
        if let nonce = local, id == Entry.localId(nonce) {
            if let attempt = recalledThreadSends[nonce] { clearRecalledOutbox(attempt) }
            threadSendEvidence[nonce] = nil
            threadRecallSends[nonce] = nil
            recalledThreadSends[nonce] = nil
            if threadEntries[thread]?.contains(where: { $0.id.hasPrefix("local-") }) != true {
                threadSendRemovals[thread] = nil
            }
        }
    }

    func threadEntryWasRemoved(_ entry: Entry) -> Bool {
        if let revision = threadSendRemovals[entry.botId]?[entry.id],
           revision > entry.rev || (revision == entry.rev && entry.data.removed != true) { return true }
        return threadEntries[entry.botId]?.contains {
            $0.id == entry.id && $0.botId == entry.botId && $0.data.removed == true && $0.rev > entry.rev
        } == true
    }

    func removeQueuedThreadEntry(_ entry: Entry, in thread: WorkThread, host: String, epoch: Int) async throws {
        let computerId = computer.id
        let link = try await readyForThreadWrite()
        let removal = ThreadQueueRemoval(thread: thread, entry: entry, computer: computerId, host: host, sentOn: link.draftStamp)
        guard link.epoch == epoch, acceptedDraftStamp == link.draftStamp, matchesRemovalScope(removal) else {
            throw HostError.unreachable
        }
        guard entry.seq > 0, entry.seq < .max, entry.rev > 0, queuedRow(for: removal) != nil else { return }
        do {
            try await link.client.unqueue(botId: thread.botId, entryId: entry.id, taskId: thread.taskId)
        } catch let error as HostError where error.isTransient {
            rememberThreadQueueRemoval(removal)
            throw error
        }
        rememberThreadQueueRemoval(removal)
    }

    private func rememberThreadQueueRemoval(_ removal: ThreadQueueRemoval) {
        guard matchesRemovalScope(removal), queuedRow(for: removal) != nil else { return }
        pendingThreadRemovals[removal.entry.id] = removal
        reconcileThreadQueueRemovals()
    }

    func reconcileThreadQueueRemovals() {
        guard !pendingThreadRemovals.isEmpty, !unreadable, let stamp = acceptedDraftStamp, let client = live else { return }
        let link = ThreadWriteLink(client: client, stream: stamp.stream, epoch: stamp.epoch, generation: historyLinkGeneration)
        for (id, removal) in pendingThreadRemovals {
            guard matchesRemovalScope(removal) else {
                pendingThreadRemovals[id] = nil
                continue
            }
            guard stamp != removal.sentOn, stamp != removal.checkedOn, let queued = queuedRow(for: removal) else { continue }
            pendingThreadRemovals[id]?.checkedOn = stamp
            Task { await reconcileThreadQueueRemoval(removal, queued: queued, on: link) }
        }
    }

    private func reconcileThreadQueueRemoval(_ removal: ThreadQueueRemoval, queued: Entry, on link: ThreadWriteLink) async {
        let id = queued.id
        let thread = removal.thread.threadId
        let rows: [Entry]
        do {
            rows = try await link.client.history(botId: thread, beforeSeq: queued.seq + 1, limit: 1, threadWriteLink: link.generation)
            guard try await link.client.threadWriteGeneration() == link.generation else { return }
            try Task.checkCancellation()
        } catch is CancellationError {
            return
        } catch {
            log.debug("Couldn't confirm the thread removal: \(String(describing: type(of: error)))")
            return
        }
        guard !unreadable, acceptedDraftStamp == link.draftStamp, historyLinkGeneration == link.generation,
              pendingThreadRemovals[id]?.checkedOn == link.draftStamp,
              matchesRemovalScope(removal), queuedRow(for: removal) == queued, !threadEntryWasRemoved(queued) else { return }
        guard rows.count <= 1 else { return }
        if let row = rows.first {
            guard row.botId == thread, !row.id.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty,
                  !row.id.hasPrefix("local-"), !row.kind.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty,
                  row.seq > 0, row.seq <= queued.seq, row.rev > 0, (row.seq == queued.seq) == (row.id == id) else { return }
            if row.id == id {
                guard removal.matches(row), row.rev >= queued.rev else { return }
                if row.rev > queued.rev {
                    putThreadEntry(row, thread: thread)
                    threadHistoryRevision = max(threadHistoryRevision, row.rev)
                }
                return
            }
        }
        // Hide only this copy; a delayed page can still bring back a higher queued revision.
        var removed = queued
        removed.data.removed = true
        if mergeThreadEntry(removed, thread: thread) {
            pendingThreadRemovals[id]?.absentRevision = queued.rev
        }
    }

    private func matchesRemovalScope(_ removal: ThreadQueueRemoval) -> Bool {
        !retired && computer.id == removal.computer && hostId == removal.host && threadHistoryEpoch == removal.sentOn.epoch
            && currentDraftTask(removal.thread)?.thread == removal.thread.threadId
    }

    private func queuedRow(for removal: ThreadQueueRemoval) -> Entry? {
        let row = threadEntries[removal.thread.threadId]?.first { $0.id == removal.entry.id && $0.rev >= removal.entry.rev }
            ?? removal.entry
        guard row.rev > (removal.absentRevision ?? 0), removal.matches(row), row.isQueued, row.data.removed != true else { return nil }
        return row
    }

    /// A message for a task's thread, with its files as in the chat: in its transcript at once, then as the computer
    /// holds it (waiting behind the thread's turn, or starting one). A refusal leaves it failed and says why.
    func send(_ text: String, to thread: WorkThread, files: [OutgoingFile] = [], nonce: String = UUID().uuidString,
              recalledDraft: RecalledDraftSubmission? = nil) {
        let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty || !files.isEmpty, !retired else { return }
        if !files.isEmpty { outgoingFiles[nonce] = files }
        let local = threadSendEntry(trimmed, thread: thread, nonce: nonce, files: files)
        if let recalledDraft {
            deliverRecalledThreadSend(local, thread: thread, nonce: nonce, draft: recalledDraft)
        } else {
            deliver(local, to: thread, nonce: nonce, delivery: .new)
        }
    }

    func threadSendEntry(_ text: String, thread: WorkThread, nonce: String, files: [OutgoingFile]) -> Entry {
        var data = EntryData(text: text, clientNonce: nonce)
        if !files.isEmpty { data.attachments = files.map { Attachment(id: $0.id.uuidString, name: $0.name, size: $0.byteCount) } }
        return Entry(id: Entry.localId(nonce), seq: .max, botId: thread.threadId, rev: 0, kind: "user", turn: 0,
                     data: data, createdAt: Int64(Date.now.timeIntervalSince1970 * 1000), updatedAt: 0)
    }

    private func deliver(_ entry: Entry, to thread: WorkThread, nonce: String, delivery: ThreadDelivery) {
        lastSentNonce = nonce
        let startingEpoch = threadHistoryEpoch
        var local = entry
        local.data.status = "sending"
        putThreadEntry(local, thread: thread.threadId)
        Task {
            var nonce = nonce
            var epoch = startingEpoch
            var replaced: Entry?
            do {
                let e: Entry
                if delivery == .checkRemoval {
                    let link = try await readyForThreadWrite()
                    epoch = link.epoch
                    let ids = try await uploadOutgoing(nonce, botId: thread.botId, taskId: thread.taskId,
                                                       expectedThreadId: thread.threadId, guarded: true,
                                                       threadWriteLink: link.generation, with: link.client)
                    guard live != nil, historyStream == link.stream, threadHistoryEpoch == epoch,
                          holdsThreadSend(local) else { throw HostError.unreachable }
                    if threadSendEvidence[nonce] == .removed {
                        replaced = local
                        let fresh = UUID().uuidString
                        local = replaceThreadNonce(local, with: fresh)
                        nonce = fresh
                        captureAnalytics(.threadResendAfterRemoval)
                    }
                    e = try await link.client.send(botId: thread.botId, text: entry.data.text ?? "", clientNonce: nonce,
                                                   attachments: ids, taskId: thread.taskId, expectedThreadId: thread.threadId,
                                                   guarded: true, threadWriteLink: link.generation)
                } else {
                    e = try await sendThreadEntry(entry, to: thread, nonce: nonce, epoch: epoch, retry: delivery == .retry)
                }
                guard holdsThreadSend(local) else { return }
                let reset = epoch != threadHistoryEpoch
                let matches = e.matchesThreadSend(thread: local.botId, nonce: nonce)
                let removed = !reset && matches && (e.data.removed == true || threadEntryWasRemoved(e))
                if !reset && matches && !removed {
                    if !confirmThreadSend(local, nonce: nonce) { failThreadSend(local) }
                    putThreadEntry(e, thread: thread.threadId)
                } else {
                    if removed && e.data.removed == true { receiveLiveThreadEntry(e, thread: thread.threadId) }
                    guard holdsThreadSend(local), !confirmLiveThreadReceipt(local, nonce: nonce) else { return }
                    if removed { threadSendEvidence[nonce] = .removed }
                    failThreadSend(local)
                    if reset { captureAnalytics(.threadSendReplyDiscardedAfterReset) }
                    else if removed { captureAnalytics(.threadSendReplySupersededByRemoval) }
                }
            } catch {
                if error is ThreadWriteLinkChanged, let replaced, let oldNonce = replaced.data.clientNonce, holdsThreadSend(local) {
                    local = replaceThreadNonce(local, with: oldNonce)
                    nonce = oldNonce
                    if threadHistoryEpoch == epoch, threadEntries[local.botId]?.contains(where: { $0.threadReceiptNonce == nonce }) != true {
                        threadSendEvidence[nonce] = .removed
                    }
                }
                guard holdsThreadSend(local), !confirmLiveThreadReceipt(local, nonce: nonce) else { return }
                failThreadSend(local)
                guard epoch == threadHistoryEpoch, threadRecallSends[nonce] == nil else { return }
                if error is ThreadWriteLinkChanged { return }
                switch error as? HostError {
                case .http(404, "unknown method"):
                    Analytics.shared.capture(.threadResendUnsupported)
                    lastError = L10n.tr(UpdateNeededText.how(os: hello?.os, cloud: cloudHosting != nil))
                case let error? where error.isTransient: break
                default: lastError = error.localizedDescription
                }
            }
        }
    }

    func readyForThreadWrite() async throws -> ThreadWriteLink {
        let deadline = ContinuousClock.now + Self.actionPatience
        while ContinuousClock.now < deadline {
            _ = try await ready(until: deadline)
            if let client = live, let stream = historyStream {
                do {
                    let generation = try await client.threadWriteGeneration()
                    if live != nil, historyStream == stream, historyLinkGeneration == generation {
                        return ThreadWriteLink(client: client, stream: stream, epoch: threadHistoryEpoch, generation: generation)
                    }
                } catch is ThreadWriteLinkChanged {
                    // The transport dropped before the store saw the stream end.
                }
            }
            try await Task.sleep(for: .milliseconds(100))
        }
        throw HostError.unreachable
    }

    private func sendThreadEntry(_ entry: Entry, to thread: WorkThread, nonce: String, epoch: Int, retry: Bool) async throws -> Entry {
        var guardNextAttempt = retry
        return try await withLink(replay: true) { client in
            guard epoch == self.threadHistoryEpoch, self.holdsThreadSend(entry), self.threadRecallSends[nonce] == nil else {
                throw CancellationError()
            }
            let guarded = guardNextAttempt
            guardNextAttempt = true
            let ids = try await self.uploadOutgoing(nonce, botId: thread.botId, taskId: thread.taskId,
                                                    expectedThreadId: thread.threadId, guarded: guarded, with: client)
            guard epoch == self.threadHistoryEpoch, self.holdsThreadSend(entry), self.threadRecallSends[nonce] == nil else {
                throw CancellationError()
            }
            return try await client.send(botId: thread.botId, text: entry.data.text ?? "", clientNonce: nonce, attachments: ids,
                                         taskId: thread.taskId, expectedThreadId: thread.threadId, guarded: guarded)
        }
    }

    func replaceThreadNonce(_ entry: Entry, with nonce: String) -> Entry {
        var updated = entry
        updated.id = Entry.localId(nonce)
        updated.data.clientNonce = nonce
        if let previous = entry.data.clientNonce {
            outgoingFiles[nonce] = outgoingFiles.removeValue(forKey: previous)
            recalledThreadSends[nonce] = recalledThreadSends.removeValue(forKey: previous)
        }
        putThreadEntry(updated, thread: entry.botId)
        dropThreadEntry(entry.id, thread: entry.botId)
        lastSentNonce = nonce
        return updated
    }

    func holdsThreadSend(_ local: Entry) -> Bool {
        !retired && threadEntries[local.botId]?.contains(where: { $0.id == local.id && $0.data.status == "sending" }) == true
    }

    func localThreadSend(_ nonce: String, thread: String) -> Entry? {
        threadEntries[thread]?.first { $0.id == Entry.localId(nonce) && $0.botId == thread }
    }

    func failThreadSend(_ entry: Entry) {
        var failed = entry
        failed.data.status = "failed"
        putThreadEntry(failed, thread: failed.botId)
    }

    private func confirmLiveThreadReceipt(_ local: Entry, nonce: String) -> Bool {
        guard case let .live(thread, _, _, nil) = threadSendEvidence[nonce], thread == local.botId else { return false }
        return confirmThreadSend(local, nonce: nonce)
    }

    @discardableResult
    func confirmThreadSend(_ local: Entry, nonce: String) -> Bool {
        if threadRecallSends[nonce] != nil {
            threadRecallSends[nonce]?.deferredConfirmationEpoch = threadHistoryEpoch
            return false
        }
        if let attempt = recalledThreadSends[nonce] { releaseRecalledComposer(attempt) }
        outgoingFiles[nonce] = nil
        dropThreadEntry(local.id, thread: local.botId)
        return true
    }

    func holdThreadSendForRecall(_ entry: Entry) -> (nonce: String, previouslyHeld: Bool)? {
        let nonce = entry.data.clientNonce == nil ? liveThreadReceipt(for: entry)?.nonce : entry.threadReceiptNonce
        guard let nonce, localThreadSend(nonce, thread: entry.botId) != nil else { return nil }
        let previouslyHeld = threadRecallSends[nonce] != nil
        if !previouslyHeld { threadRecallSends[nonce] = ThreadRecallSend(entryId: entry.id) }
        return (nonce, previouslyHeld)
    }

    func releaseRefusedThreadRecall(_ local: Entry, nonce: String) {
        let held = threadRecallSends.removeValue(forKey: nonce)
        guard threadSendEvidence[nonce] != .removed else { return }
        if held?.deferredConfirmationEpoch == threadHistoryEpoch {
            confirmThreadSend(local, nonce: nonce)
        } else if local.data.status == "failed" {
            _ = confirmLiveThreadReceipt(local, nonce: nonce)
        }
    }

    func settleThreadRecall(_ local: Entry, nonce: String, entryId: String) {
        if var queued = threadEntries[local.botId]?.first(where: { $0.id == entryId }), queued.isQueued, queued.data.removed != true {
            queued.data.removed = true
            putThreadEntry(queued, thread: local.botId)
        }
        threadRecallSends[nonce] = nil
        confirmThreadSend(local, nonce: nonce)
    }

    /// Resend on a message that failed here, with the `files` this app still holds for it; one the computer failed (a
    /// restart) goes again as a new message.
    func resend(_ entry: Entry, to thread: WorkThread) {
        guard !retired else { return }
        guard let nonce = entry.data.clientNonce, Entry.localId(nonce) == entry.id else {
            guard !ownsEditedSend(entry),
                  let files = filesForRetry(entry) else { return }
            return send(entry.data.text ?? "", to: thread, files: files)
        }
        guard let held = threadEntries[entry.botId]?.first(where: { $0.id == entry.id && $0.data.status == "failed" }),
              filesForRetry(held) != nil else { return }
        if let attempt = recalledThreadSends[nonce] {
            return retryRecalledThreadSend(held, thread: thread, nonce: nonce, attempt: attempt)
        }
        if let recall = threadRecallSends[nonce] {
            guard answering[recall.entryId] == nil else { return }
            threadRecallSends[nonce] = nil
        }
        var destination = thread
        destination.threadId = held.botId
        deliver(held, to: destination, nonce: nonce, delivery: threadSendEvidence[nonce] == .removed ? .checkRemoval : .retry)
    }

    /// Whether this computer starts a thread the user asks for; false before hello or on older hosts.
    public var startsThreads: Bool { hello?.startThread == true }

    /// Whether a thread may start here without a bot; false before hello or on older hosts.
    public var startsThreadsWithoutBot: Bool { startsThreads && hello?.threadsWithoutBot == true }

    /// A thread the user starts, opened by `text`: with `botId` on its settings, or with none on `setup`. The bot it went to and its task's id. Not replayed: a retry could start two.
    public func startThread(botId: String?, text: String, setup: ThreadSetup? = nil) async throws -> (botId: String, taskId: String) {
        try await withLink {
            try await $0.startThread(botId: botId, text: text.trimmingCharacters(in: .whitespacesAndNewlines), setup: setup)
        }
    }

    /// What the last thread without a bot started on here, for the next one to start on; nil when there was none or it
    /// can't run now. A host before it doesn't know the call: the app's own default then.
    public func lastPlainThread() async -> ThreadSetup? {
        (try? await withLink { try await $0.lastPlainThread() }) ?? nil
    }

    /// Whether a thread's model can be switched here (`setThreadModel`); false before hello or on older hosts.
    public var switchesThreadModels: Bool { hello?.threadModel == true }

    /// Whether a thread's agent and login can be switched here too (`setThreadModel` with `backend`).
    public var switchesThreadAgents: Bool { hello?.threadAgent == true }

    /// Switches the model `botId`'s task `taskId` runs on, and with `login` its agent and login; sync brings its row with
    /// it. Not replayed: the next pick sends its own.
    public func setThreadModel(botId: String, taskId: String, model: ThreadSetup.Model, login: AgentLogin? = nil) async throws {
        try await withLink { try await $0.setThreadModel(botId: botId, taskId: taskId, model: model, login: login) }
    }

    /// Whether a thread's permissions, Fast mode and compaction change in its model panel, and Thread settings carry
    /// their own (`setThreadOptions`); false before hello or on older hosts.
    public var changesThreadOptions: Bool { hello?.threadOptions == true }

    /// Changes `botId`'s task `taskId`'s footer as `options` name it; sync brings its row (and with Thread settings on,
    /// its bot) with it. Not replayed: the next change sends its own.
    public func setThreadOptions(botId: String, taskId: String, _ options: ThreadOptions) async throws {
        try await withLink { try await $0.setThreadOptions(botId: botId, taskId: taskId, options: options) }
    }

    /// Whether a thread can be renamed here (`renameWork`); false before hello or on older hosts.
    public var renamesThreads: Bool { hello?.renameThreads == true }

    /// Whether a routine's run takes messages here like any thread (`hello.routineRunsTalk`).
    public var routineRunsTalk: Bool { hello?.routineRunsTalk == true }

    /// Names `botId`'s task `taskId` `title`; sync brings a recent row with it, and an older thread's is named here.
    public func renameWork(botId: String, taskId: String, title: String) async throws {
        try await withLink { try await $0.renameWork(botId: botId, taskId: taskId, title: title) }
        olderThreads.retitle(taskId, of: botId, to: title)
    }

    /// `taskId`'s task once sync brings it with a thread, or nil when it has none within `wait` (it waits behind
    /// others, or never came). Android's `startThread` waits as long.
    public func threadStarted(botId: String, taskId: String, wait: Duration = .seconds(10)) async -> WorkTask? {
        let deadline = ContinuousClock.now + wait
        while ContinuousClock.now < deadline {
            if let task = bots[botId]?.work.first(where: { $0.id == taskId }), task.thread != nil { return task }
            // ponytail: polls the roster; an observation stream if this ever needs to be instant.
            guard (try? await Task.sleep(for: .milliseconds(250))) != nil else { return nil }
        }
        return nil
    }
}

extension Entry {
    fileprivate var isThreadRecall: Bool {
        guard kind == "user", case .number? = data.recalled else { return false }
        return true
    }

    func matchesThreadSend(thread: String, nonce: String) -> Bool {
        botId == thread && kind == "user" && !nonce.isEmpty && data.clientNonce == nonce && id != Self.localId(nonce)
    }
}
