import CodyncKit
import Foundation

enum ThreadSendEvidence: Equatable {
    case history
    case live(thread: String, entryId: String, revision: Int64)
    case removed
}

private struct ThreadRetryLink {
    let client: HostClient
    let stream: UUID
    let epoch: Int
    let generation: Int?
}

private enum ThreadDelivery {
    case new, retry, checkRemoval
}

/// Writing to a task's thread: its messages are entries of the thread's transcript (`threadEntries`), never a chat's.
extension BotStore {
    @discardableResult
    func putThreadEntry(_ entry: Entry, thread: String) -> Bool {
        var rows = threadEntries[thread] ?? []
        if let index = rows.firstIndex(where: { $0.id == entry.id }) {
            guard entry.rev >= rows[index].rev else { return false }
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
        guard !localIds.isEmpty else { return }
        for row in rows where row.botId == thread {
            guard let nonce = row.threadReceiptNonce, threadSendEvidence[nonce] == nil,
                  localIds.contains(Entry.localId(nonce)) else { continue }
            threadSendEvidence[nonce] = .history
        }
    }

    func receiveLiveThreadEntry(_ entry: Entry, thread: String) {
        guard entry.botId == thread, !threadEntryWasRemoved(entry) else { return }
        if entry.data.removed == true {
            recordThreadSendRemoval(entry)
            return
        }
        guard putThreadEntry(entry, thread: thread), let nonce = entry.threadReceiptNonce,
              let local = threadEntries[thread]?.first(where: { $0.id == Entry.localId(nonce) && $0.botId == thread }) else { return }
        if case let .live(owner, _, revision) = threadSendEvidence[nonce], owner == thread, revision > entry.rev { return }
        if local.data.status == "sending" {
            // Keep the retry copy if a reset overtakes the outstanding send reply.
            threadSendEvidence[nonce] = .live(thread: thread, entryId: entry.id, revision: entry.rev)
        } else {
            confirmThreadSend(local, nonce: nonce)
        }
    }

    private func recordThreadSendRemoval(_ entry: Entry) {
        // Removals can omit the nonce; the ledger keeps the identity even if the transcript was pruned.
        let thread = entry.botId
        let receipt = threadSendEvidence.lazy.compactMap { nonce, evidence -> (nonce: String, revision: Int64)? in
            guard case let .live(owner, id, revision) = evidence, owner == thread, id == entry.id else { return nil }
            return (nonce, revision)
        }.first
        if entry.isThreadRecall, let receipt, receipt.revision >= entry.rev { return }
        guard putThreadEntry(entry, thread: thread) else { return }
        if threadEntries[thread]?.contains(where: { $0.id.hasPrefix("local-") }) == true {
            threadSendRemovals[thread, default: [:]][entry.id] = entry.rev
            threadHistoryRevision = max(threadHistoryRevision, entry.rev)
        }
        if let receipt, receipt.revision < entry.rev {
            let nonce = receipt.nonce
            if entry.isThreadRecall, entry.data.clientNonce == nil || entry.data.clientNonce == nonce,
               let local = threadEntries[thread]?.first(where: { $0.id == Entry.localId(nonce) && $0.botId == thread }) {
                confirmThreadSend(local, nonce: nonce)
                return
            }
            threadSendEvidence[nonce] = .removed
            captureAnalytics(.threadSendReceiptRevoked)
        } else if let nonce = entry.data.clientNonce, entry.matchesThreadSend(thread: thread, nonce: nonce),
                  threadEntries[thread]?.contains(where: { $0.id == Entry.localId(nonce) }) == true {
            if case .live = threadSendEvidence[nonce] { return }
            threadSendEvidence[nonce] = .removed
        }
    }

    func dropThreadEntry(_ id: String, thread: String) {
        let local = threadEntries[thread]?.first(where: { $0.id == id })?.data.clientNonce
        threadEntries[thread]?.removeAll { $0.id == id }
        if let nonce = local, id == Entry.localId(nonce) {
            threadSendEvidence[nonce] = nil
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

    /// A message for a task's thread, with its files as in the chat: in its transcript at once, then as the computer
    /// holds it (waiting behind the thread's turn, or starting one). A refusal leaves it failed and says why.
    func send(_ text: String, to thread: WorkThread, files: [OutgoingFile] = [], nonce: String = UUID().uuidString) {
        let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty || !files.isEmpty, !retired else { return }
        var data = EntryData(text: trimmed, clientNonce: nonce)
        if !files.isEmpty {
            data.attachments = files.map { Attachment(id: $0.id.uuidString, name: $0.name, size: $0.byteCount) }
            outgoingFiles[nonce] = files
        }
        let local = Entry(id: Entry.localId(nonce), seq: .max, botId: thread.threadId, rev: 0, kind: "user", turn: 0,
                          data: data, createdAt: Int64(Date.now.timeIntervalSince1970 * 1000), updatedAt: 0)
        deliver(local, to: thread, nonce: nonce, delivery: .new)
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
                    let link = try await readyForThreadRetry()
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
                    confirmThreadSend(local, nonce: nonce)
                    putThreadEntry(e, thread: thread.threadId)
                } else {
                    if removed && e.data.removed == true { receiveLiveThreadEntry(e, thread: thread.threadId) }
                    guard holdsThreadSend(local), !confirmLiveThreadReceipt(local, nonce: nonce) else { return }
                    if removed { threadSendEvidence[nonce] = .removed }
                    local.data.status = "failed"
                    putThreadEntry(local, thread: thread.threadId)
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
                local.data.status = "failed"
                putThreadEntry(local, thread: thread.threadId)
                guard epoch == threadHistoryEpoch else { return }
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

    private func readyForThreadRetry() async throws -> ThreadRetryLink {
        let deadline = ContinuousClock.now + Self.actionPatience
        while ContinuousClock.now < deadline {
            _ = try await ready(until: deadline)
            if let client = live, let historyStream {
                return ThreadRetryLink(client: client, stream: historyStream, epoch: threadHistoryEpoch, generation: historyLinkGeneration)
            }
            try await Task.sleep(for: .milliseconds(100))
        }
        throw HostError.unreachable
    }

    private func sendThreadEntry(_ entry: Entry, to thread: WorkThread, nonce: String, epoch: Int, retry: Bool) async throws -> Entry {
        var guardNextAttempt = retry
        return try await withLink(replay: true) { client in
            guard epoch == self.threadHistoryEpoch, self.holdsThreadSend(entry) else { throw CancellationError() }
            let guarded = guardNextAttempt
            guardNextAttempt = true
            let ids = try await self.uploadOutgoing(nonce, botId: thread.botId, taskId: thread.taskId,
                                                    expectedThreadId: thread.threadId, guarded: guarded, with: client)
            guard epoch == self.threadHistoryEpoch, self.holdsThreadSend(entry) else { throw CancellationError() }
            return try await client.send(botId: thread.botId, text: entry.data.text ?? "", clientNonce: nonce, attachments: ids,
                                         taskId: thread.taskId, expectedThreadId: thread.threadId, guarded: guarded)
        }
    }

    private func replaceThreadNonce(_ entry: Entry, with nonce: String) -> Entry {
        var updated = entry
        updated.id = Entry.localId(nonce)
        updated.data.clientNonce = nonce
        if let previous = entry.data.clientNonce { outgoingFiles[nonce] = outgoingFiles.removeValue(forKey: previous) }
        putThreadEntry(updated, thread: entry.botId)
        dropThreadEntry(entry.id, thread: entry.botId)
        lastSentNonce = nonce
        return updated
    }

    private func holdsThreadSend(_ local: Entry) -> Bool {
        !retired && threadEntries[local.botId]?.contains(where: { $0.id == local.id && $0.data.status == "sending" }) == true
    }

    private func confirmLiveThreadReceipt(_ local: Entry, nonce: String) -> Bool {
        guard case let .live(thread, _, _) = threadSendEvidence[nonce], thread == local.botId else { return false }
        confirmThreadSend(local, nonce: nonce)
        return true
    }

    private func confirmThreadSend(_ local: Entry, nonce: String) {
        outgoingFiles[nonce] = nil
        dropThreadEntry(local.id, thread: local.botId)
    }

    /// Resend on a message that failed here, with the `files` this app still holds for it; one the computer failed (a
    /// restart) goes again as a new message.
    func resend(_ entry: Entry, to thread: WorkThread) {
        guard !retired else { return }
        guard let nonce = entry.data.clientNonce, Entry.localId(nonce) == entry.id else {
            guard let files = filesForRetry(entry) else { return }
            return send(entry.data.text ?? "", to: thread, files: files)
        }
        guard let held = threadEntries[entry.botId]?.first(where: { $0.id == entry.id && $0.data.status == "failed" }),
              filesForRetry(held) != nil else { return }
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

private extension Entry {
    var isThreadRecall: Bool {
        guard kind == "user", case .number? = data.recalled else { return false }
        return true
    }

    func matchesThreadSend(thread: String, nonce: String) -> Bool {
        botId == thread && kind == "user" && !nonce.isEmpty && data.clientNonce == nonce && id != Self.localId(nonce)
    }
}
