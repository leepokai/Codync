import CodyncKit
import Foundation

struct RecalledThreadSend {
    enum State {
        case writing
        case reply(Entry, ThreadDraftStamp)
        case failed
    }

    let thread: WorkThread
    let recalls: [ThreadDraftRecall]
    // The original composer copy, if it has not been handed off to the outbox alone.
    var snapshot: RecalledDraftSnapshot?
    var checkedOn: ThreadDraftStamp
    var state: State = .writing
}

extension BotStore {
    func hasAttemptedThreadDraft(_ key: String) -> Bool {
        recalledThreadSends.values.contains { $0.thread.draftKey == key }
    }

    func threadDraftBusy(_ key: String) -> Bool {
        submittingThreadDrafts.contains(key) || hasAttemptedThreadDraft(key)
    }

    func visibleThreadEntries(in thread: String?, fetched: [Entry]) -> [Entry] {
        let synced = thread.flatMap { threadEntries[$0] } ?? []
        let keep: (Entry) -> Bool = { row in
            guard let nonce = row.threadReceiptNonce, let attempt = self.recalledThreadSends[nonce] else { return true }
            return attempt.thread.threadId != row.botId
        }
        return fetched.filter(keep).mergingThreadEntries(synced.filter(keep))
    }

    func noteRecalledDraftChange(_ key: String) {
        if threadDraftBusy(key) { recalledDraftVersions[key] = UUID() }
    }

    func releaseRecalledComposer(_ attempt: RecalledThreadSend) {
        let key = attempt.thread.draftKey
        if let snapshot = attempt.snapshot, matchesDraftSnapshot(snapshot, recalls: attempt.recalls, key: key) {
            clearComposerDraft(key)
        }
    }

    func acceptsThreadSendRemoval(_ entry: Entry, nonce: String) -> Bool {
        guard let attempt = recalledThreadSends[nonce] else { return true }
        return acceptedDraftStamp != nil && holdsRecalledTarget(attempt.thread, recalls: attempt.recalls)
            && entry.botId == attempt.thread.threadId && entry.kind == "user" && !entry.isToldToThread
            && entry.seq > 0 && entry.seq < Int64.max && !entry.id.isEmpty && !entry.id.hasPrefix("local-")
            && (entry.data.clientNonce == nil || entry.data.clientNonce == nonce)
    }

    func deliverRecalledThreadSend(_ entry: Entry, thread: WorkThread, nonce: String, draft: RecalledDraftSubmission) {
        let local = beginRecalledThreadSend(entry, nonce: nonce)
        Task {
            defer {
                submittingThreadDrafts.remove(thread.draftKey)
                if localThreadSend(nonce, thread: thread.threadId) == nil { outgoingFiles[nonce] = nil }
            }
            let link = draft.link
            do {
                try requireCurrentDraft(draft, thread: thread)
                let ids = try await uploadEditedFiles(nonce, thread: thread, guarded: draft.guarded, link: link) {
                    try self.requireCurrentDraft(draft, thread: thread)
                }
                try requireCurrentDraft(draft, thread: thread)
                guard holdsThreadSend(local) else { return }
                recalledThreadSends[nonce] = RecalledThreadSend(thread: thread, recalls: draft.recalls, snapshot: draft.snapshot,
                                                               checkedOn: link.draftStamp)
                try await writeEditedMessage(local, thread: thread, nonce: nonce, attachments: ids, guarded: draft.guarded, link: link)
            } catch {
                guard holdsThreadSend(local) else { return }
                if let reason = initialEditRefusal(error) {
                    recalledThreadSends[nonce] = nil
                    discard(local, in: thread)
                    blockRecalledDraft(reason)
                } else {
                    let timedOut = (error as? HostError)?.isTransient == true
                    await failEditedWrite(local, thread: thread, nonce: nonce, link: link, transferDraft: timedOut)
                    if !timedOut, recalledThreadSends[nonce] != nil { blockRecalledWriteRetry() }
                }
            }
        }
    }

    func retryRecalledThreadSend(_ entry: Entry, thread: WorkThread, nonce: String, attempt: RecalledThreadSend) {
        guard !submittingThreadDrafts.contains(thread.draftKey), !checkingRecalledThreadReplies.contains(nonce) else { return }
        guard let stamp = acceptedDraftStamp, holdsRecalledTarget(thread, recalls: attempt.recalls) else { return blockRecalledWriteRetry() }
        submittingThreadDrafts.insert(thread.draftKey)
        let local = beginRecalledThreadSend(entry, nonce: nonce)
        Task {
            defer { submittingThreadDrafts.remove(thread.draftKey) }
            do {
                let link = try await readyForThreadWrite()
                guard link.draftStamp == stamp else { throw RecalledDraftBlock.unconfirmed }
                try await retryEditedMessage(local, thread: thread, nonce: nonce, attempt: attempt, link: link)
            } catch {
                guard holdsThreadSend(local) else { return }
                failThreadSend(local)
                blockRecalledWriteRetry()
            }
        }
    }

    private func beginRecalledThreadSend(_ entry: Entry, nonce: String) -> Entry {
        var local = entry
        local.data.status = "sending"
        lastSentNonce = nonce
        putThreadEntry(local, thread: local.botId)
        return local
    }

    private func retryEditedMessage(_ local: Entry, thread: WorkThread, nonce: String, attempt: RecalledThreadSend,
                                    link: ThreadWriteLink) async throws {
        let requireCurrent: @MainActor @Sendable () throws -> Void = {
            guard self.holdsRecalledWriteScope(link, thread: thread, recalls: attempt.recalls), self.holdsThreadSend(local),
                  self.recalledThreadSends[nonce] != nil else { throw RecalledDraftBlock.unconfirmed }
        }
        try requireCurrent()
        if attempt.checkedOn != link.draftStamp {
            var takenBack = false
            for recall in attempt.recalls {
                if try await checkOriginalRecall(recall, link: link, requireCurrent: requireCurrent) { takenBack = true }
            }
            recalledThreadSends[nonce]?.checkedOn = link.draftStamp
            if takenBack {
                failThreadSend(local)
                captureAnalytics(.restoredThreadDraftDeliveryBlocked)
                lastError = L10n.tr("The original message was taken back again. Tap Resend to send your edits.")
                return
            }
        }

        let ids: [String]?
        do {
            ids = try await uploadEditedFiles(nonce, thread: thread, guarded: true, link: link, requireCurrent: requireCurrent)
        } catch RecalledDraftBlock.hostNeedsUpdate {
            failThreadSend(local)
            blockRecalledDraft(.hostNeedsUpdate)
            return
        }
        try requireCurrent()
        if confirmAcceptedEditEvent(local, nonce: nonce, stamp: link.draftStamp) { return }

        // Only an observed removal releases the old nonce; a missing or uncertain receipt does not.
        let replacement = threadSendEvidence[nonce] == .removed ? UUID().uuidString : nil
        let sending = replacement.map { replaceThreadNonce(local, with: $0) } ?? local
        let sendingNonce = replacement ?? nonce
        recalledThreadSends[sendingNonce]?.state = .writing
        do {
            try await writeEditedMessage(sending, thread: thread, nonce: sendingNonce, attachments: ids, guarded: true, link: link)
            if replacement != nil { captureAnalytics(.threadResendAfterRemoval) }
        } catch is ThreadWriteLinkChanged {
            if replacement != nil, holdsThreadSend(sending) {
                _ = replaceThreadNonce(sending, with: nonce)
                if threadHistoryEpoch == link.epoch, threadEntries[thread.threadId]?.contains(where: { $0.threadReceiptNonce == nonce }) != true {
                    threadSendEvidence[nonce] = .removed
                }
            }
            recalledThreadSends[nonce]?.state = .failed
            throw RecalledDraftBlock.unconfirmed
        } catch HostError.http(404, "unknown method") {
            recalledThreadSends[sendingNonce]?.state = .failed
            if holdsThreadSend(sending) { failThreadSend(sending) }
            blockRecalledDraft(.hostNeedsUpdate)
        } catch {
            await failEditedWrite(sending, thread: thread, nonce: sendingNonce, link: link, transferDraft: false)
        }
    }

    private func uploadEditedFiles(_ nonce: String, thread: WorkThread, guarded: Bool, link: ThreadWriteLink,
                                   requireCurrent: @escaping @MainActor @Sendable () throws -> Void) async throws -> [String]? {
        do {
            return try await uploadOutgoing(nonce, botId: thread.botId, taskId: thread.taskId, expectedThreadId: thread.threadId,
                                            guarded: guarded, threadWriteLink: link.generation, with: link.client, beforeChunk: requireCurrent)
        } catch let reason as RecalledDraftBlock {
            throw reason
        } catch HostError.http(404, "unknown method") {
            throw RecalledDraftBlock.hostNeedsUpdate
        } catch is ThreadWriteLinkChanged {
            throw RecalledDraftBlock.unconfirmed
        } catch {
            throw RecalledDraftBlock.uploadFailed
        }
    }

    private func initialEditRefusal(_ error: Error) -> RecalledDraftBlock? {
        switch error {
        case let blocked as RecalledDraftBlock: blocked
        case is ThreadWriteLinkChanged: .unconfirmed
        case HostError.http(404, "unknown method"): .hostNeedsUpdate
        default: nil
        }
    }

    private func writeEditedMessage(_ local: Entry, thread: WorkThread, nonce: String, attachments: [String]?,
                                    guarded: Bool, link: ThreadWriteLink) async throws {
        let reply = try await link.client.send(botId: thread.botId, text: local.data.text ?? "", clientNonce: nonce,
                                               attachments: attachments, taskId: thread.taskId, expectedThreadId: thread.threadId,
                                               guarded: guarded, threadWriteLink: link.generation)
        guard holdsThreadSend(local) else { return }
        recalledThreadSends[nonce]?.state = .reply(reply, link.draftStamp)
        if let stamp = acceptedDraftStamp { await settleRecalledThreadReceipt(nonce, on: stamp) }
    }

    private func failEditedWrite(_ local: Entry, thread: WorkThread, nonce: String, link: ThreadWriteLink, transferDraft: Bool) async {
        let currentLink = await stillHasThreadWriteGeneration(link)
        guard holdsThreadSend(local), let attempt = recalledThreadSends[nonce] else { return }
        if currentLink, holdsRecalledWriteScope(link, thread: thread, recalls: attempt.recalls) {
            if confirmAcceptedEditEvent(local, nonce: nonce, stamp: link.draftStamp) { return }
            if transferDraft {
                releaseRecalledComposer(attempt)
                recalledThreadSends[nonce]?.snapshot = nil
            }
        }
        markEditedSendFailed(local, nonce: nonce)
        settleRecalledThreadReceipts()
    }

    func settleRecalledThreadReceipts() {
        guard let stamp = acceptedDraftStamp else { return }
        for (nonce, attempt) in recalledThreadSends where hasEditReceipt(nonce, attempt: attempt, on: stamp) {
            Task { await settleRecalledThreadReceipt(nonce, on: stamp) }
        }
    }

    private func hasEditReceipt(_ nonce: String, attempt: RecalledThreadSend, on stamp: ThreadDraftStamp) -> Bool {
        switch attempt.state {
        case .writing: false
        case .reply: true
        case .failed:
            if case let .live(_, _, _, observed) = threadSendEvidence[nonce] { observed == stamp } else { false }
        }
    }

    private func settleRecalledThreadReceipt(_ nonce: String, on stamp: ThreadDraftStamp) async {
        guard acceptedDraftStamp == stamp, let client = live, let attempt = recalledThreadSends[nonce],
              let local = localThreadSend(nonce, thread: attempt.thread.threadId), hasEditReceipt(nonce, attempt: attempt, on: stamp),
              checkingRecalledThreadReplies.insert(nonce).inserted else { return }
        defer {
            checkingRecalledThreadReplies.remove(nonce)
            if acceptedDraftStamp != stamp { settleRecalledThreadReceipts() }
        }
        let thread = attempt.thread
        guard holdsRecalledTarget(thread, recalls: attempt.recalls) else {
            markEditedSendFailed(local, nonce: nonce)
            blockRecalledWriteRetry()
            return
        }
        let generation: Int?
        do { generation = try await client.threadWriteGeneration() }
        catch { return }
        let link = ThreadWriteLink(client: client, stream: stamp.stream, epoch: stamp.epoch, generation: generation)
        guard acceptedDraftStamp == stamp, historyLinkGeneration == generation else { return }
        guard holdsRecalledTarget(thread, recalls: attempt.recalls) else {
            markEditedSendFailed(local, nonce: nonce)
            blockRecalledWriteRetry()
            return
        }
        if confirmAcceptedEditEvent(local, nonce: nonce, stamp: stamp) { return }
        guard case let .reply(reply, sentOn) = attempt.state else { return }
        do {
            let row = try await checkedEditReply(reply, sentOn: sentOn, link: link, nonce: nonce, thread: thread)
            if sentOn != stamp {
                guard await stillHasThreadWriteGeneration(link) else { return }
            }
            guard holdsThreadSend(local), acceptedDraftStamp == stamp else { return }
            guard holdsRecalledWriteScope(link, thread: thread, recalls: attempt.recalls) else {
                markEditedSendFailed(local, nonce: nonce)
                blockRecalledWriteRetry()
                return
            }
            if confirmAcceptedEditEvent(local, nonce: nonce, stamp: stamp) { return }
            if let row, row.data.removed != true, !threadEntryWasRemoved(row), threadSendEvidence[nonce] != .removed {
                if confirmThreadSend(local, nonce: nonce) { putThreadEntry(row, thread: thread.threadId) }
            } else {
                if let row, row.data.removed == true, !threadEntryWasRemoved(row) {
                    receiveLiveThreadEntry(row, thread: thread.threadId)
                }
                markEditedSendFailed(local, nonce: nonce)
                blockRecalledWriteRetry()
            }
        } catch is ThreadWriteLinkChanged {
            // The next accepted stream may still be able to verify the reply.
        } catch {
            guard await stillHasThreadWriteGeneration(link), acceptedDraftStamp == stamp, holdsThreadSend(local) else { return }
            markEditedSendFailed(local, nonce: nonce)
            blockRecalledWriteRetry()
        }
    }

    private func checkedEditReply(_ reply: Entry, sentOn: ThreadDraftStamp, link: ThreadWriteLink, nonce: String,
                                  thread: WorkThread) async throws -> Entry? {
        guard reply.matchesEditedThreadSend(thread: thread.threadId, nonce: nonce) else { return nil }
        if sentOn == link.draftStamp { return reply }
        let rows = try await link.client.history(botId: thread.threadId, beforeSeq: reply.seq + 1, limit: 1, threadWriteLink: link.generation)
        guard rows.count == 1, let row = rows.first, row.id == reply.id, row.seq == reply.seq,
              row.matchesEditedThreadSend(thread: thread.threadId, nonce: nonce) else { return nil }
        return row
    }

    private func confirmAcceptedEditEvent(_ local: Entry, nonce: String, stamp: ThreadDraftStamp) -> Bool {
        guard case let .live(thread, id, _, observed) = threadSendEvidence[nonce], observed == stamp, thread == local.botId,
              let row = threadEntries[thread]?.first(where: { $0.id == id }), row.data.removed != true,
              row.matchesEditedThreadSend(thread: thread, nonce: nonce), !threadEntryWasRemoved(row) else { return false }
        return confirmThreadSend(local, nonce: nonce)
    }

    private func stillHasThreadWriteGeneration(_ link: ThreadWriteLink) async -> Bool {
        do { return try await link.client.threadWriteGeneration() == link.generation }
        catch { return false }
    }

    private func markEditedSendFailed(_ local: Entry, nonce: String) {
        recalledThreadSends[nonce]?.state = .failed
        failThreadSend(local)
    }

    private func blockRecalledWriteRetry() {
        captureAnalytics(.restoredThreadDraftDeliveryBlocked)
        lastError = L10n.tr("Couldn't confirm the original message. Your message was kept.")
    }
}

private extension Entry {
    func matchesEditedThreadSend(thread: String, nonce: String) -> Bool {
        matchesThreadSend(thread: thread, nonce: nonce) && seq > 0 && seq < Int64.max
            && !id.isEmpty && !id.hasPrefix("local-") && !isToldToThread
    }
}
