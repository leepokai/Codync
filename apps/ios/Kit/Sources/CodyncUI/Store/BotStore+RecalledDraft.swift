import CodyncKit
import Foundation

enum RecalledDraftBlock: Error, Equatable {
    case unconfirmed
    case alreadySent
    case missingFiles([String])
    case uploadFailed
    case hostNeedsUpdate
}

enum RecalledDraftEvidence: Equatable {
    case ready(ThreadDraftStamp)
    case delivered(ThreadDraftStamp)
}

struct RecalledDraftSubmission {
    let link: ThreadWriteLink
    let recalls: [ThreadDraftRecall]
    let snapshot: RecalledDraftSnapshot
}

struct RecalledDraftSnapshot {
    let text: String
    let fileIds: [UUID]
    let version: UUID?
    let editProof: SavedThreadEditProof?
}

struct RepairedComposerDiscard {
    let thread: WorkThread
    let snapshot: RecalledDraftSnapshot
    let recalls: [ThreadDraftRecall]?
}

extension BotStore {
    var acceptedDraftStamp: ThreadDraftStamp? {
        guard live != nil, let stream = historyStream, stream == eventStream else { return nil }
        return ThreadDraftStamp(stream: stream, epoch: threadHistoryEpoch)
    }

    func isCurrentDraftTarget(_ thread: WorkThread) -> Bool {
        let task = currentDraftTask(thread)
        return task?.thread == thread.threadId && task?.talk == true
    }

    func currentDraftTask(_ thread: WorkThread) -> WorkTask? {
        guard let bot = bots[thread.botId] else { return nil }
        return bot.work.first { $0.id == thread.taskId }
            ?? olderThreads.currentTask(thread.taskId, of: thread.botId)
    }

    func matchesRecallScope(_ recall: ThreadDraftRecall, thread: WorkThread) -> Bool {
        !recall.hostId.isEmpty && recall.computerId == computer.id && recall.hostId == hostId && recall.thread == thread
    }

    func holdsRecalledWriteScope(_ link: ThreadWriteLink, thread: WorkThread, recalls: [ThreadDraftRecall]) -> Bool {
        acceptedDraftStamp == link.draftStamp && historyLinkGeneration == link.generation
            && holdsRecalledTarget(thread, recalls: recalls)
    }

    func holdsRecalledTarget(_ thread: WorkThread, recalls: [ThreadDraftRecall]) -> Bool {
        !recalls.isEmpty && recalls.allSatisfy { matchesRecallScope($0, thread: thread) } && isCurrentDraftTarget(thread)
    }

    func saveThreadEditProof(_ proof: SavedThreadEditProof?, for key: String) {
        threadEditProofs[key] = proof
        storage.threadEditProofs[computer.id] = threadEditProofs.isEmpty ? nil : threadEditProofs
    }

    func rememberDraftRecall(_ recall: ThreadDraftRecall, verifiedOn stamp: ThreadDraftStamp?) {
        let key = recall.thread.draftKey
        if composerDraftRecalls[key]?.contains(recall) != true {
            composerDraftRecalls[key, default: []].append(recall)
            noteRecalledDraftChange(key)
            storage.composerDraftRecalls[computer.id] = composerDraftRecalls
        }
        checkedDraftRecalls[recall] = stamp.map(RecalledDraftEvidence.ready)
    }

    func isRepairedComposerDraft(_ key: String) -> Bool {
        !Self.isRecalledOutboxKey(key) && threadEditProofs[key]?.repaired != nil
    }

    func canDiscardRepairedComposerDraft(in thread: WorkThread) -> Bool {
        let key = thread.draftKey
        return !retired && isCurrentDraftTarget(thread) && isRepairedComposerDraft(key)
            && !submittingThreadDrafts.contains(where: { $0.draftKey == key })
            && !recalledThreadSends.values.contains(where: { $0.thread.draftKey == key && $0.retry.shadowsComposer })
    }

    func repairedComposerDiscard(in thread: WorkThread) -> RepairedComposerDiscard? {
        guard canDiscardRepairedComposerDraft(in: thread) else { return nil }
        let key = thread.draftKey
        let snapshot = draftSnapshot(composerDraft(for: key), files: composerFiles(for: key), key: key)
        return RepairedComposerDiscard(thread: thread, snapshot: snapshot, recalls: composerDraftRecalls[key])
    }

    func discardRepairedComposerDraft(_ discard: RepairedComposerDiscard) -> Bool {
        let key = discard.thread.draftKey
        guard canDiscardRepairedComposerDraft(in: discard.thread),
              matchesDraftSnapshot(discard.snapshot, recalls: discard.recalls, key: key) else { return false }
        clearComposerDraft(key)
        if recalledDraftErrorKey == key { lastError = nil }
        return true
    }

    func pruneEmptyDraftRecalls(_ key: String) {
        // An empty repaired composer may still be waiting for replacement files.
        guard composerDrafts[key] == nil, composerFiles[key] == nil,
              !isRepairedComposerDraft(key),
              composerDraftRecalls[key] != nil || threadEditProofs[key] != nil else { return }
        removeDraftRecalls { $0 == key }
    }

    func removeDraftRecalls(where gone: (String) -> Bool) {
        let keys = Set(composerDraftRecalls.keys).union(threadEditProofs.keys).filter(gone)
        guard !keys.isEmpty else { return }
        for key in keys {
            for recall in composerDraftRecalls.removeValue(forKey: key) ?? [] { checkedDraftRecalls[recall] = nil }
            recalledDraftVersions[key] = nil
            threadEditProofs[key] = nil
        }
        storage.composerDraftRecalls[computer.id] = composerDraftRecalls.isEmpty ? nil : composerDraftRecalls
        storage.threadEditProofs[computer.id] = threadEditProofs.isEmpty ? nil : threadEditProofs
    }

    func submitRecalledDraft(_ text: String, files: [OutgoingFile], thread: WorkThread, recalls: [ThreadDraftRecall]) {
        let key = thread.draftKey
        guard !threadDraftBusy(thread) else { return }
        if let missing = missingRepairedDraftFiles[key] {
            return blockRecalledDraft(.missingFiles(missing.values.map(\.name).sorted()), draftKey: key)
        }
        guard let stamp = acceptedDraftStamp, holdsRecalledTarget(thread, recalls: recalls) else {
            return blockRecalledDraft(.unconfirmed, draftKey: key)
        }
        let snapshot = draftSnapshot(text, files: files, key: key)
        submittingThreadDrafts.insert(thread)
        Task {
            var transferred = false
            defer { if !transferred { submittingThreadDrafts.remove(thread) } }
            do {
                let link = try await readyForThreadWrite()
                guard link.draftStamp == stamp else { throw RecalledDraftBlock.unconfirmed }
                let draft = RecalledDraftSubmission(link: link, recalls: recalls, snapshot: snapshot)
                try requireCurrentDraft(draft, thread: thread)
                try await checkRepairedDraft(draft, thread: thread)
                guard !recalls.contains(where: { checkedDraftRecalls[$0] == .delivered(stamp) }) else {
                    throw RecalledDraftBlock.alreadySent
                }
                let unchecked = recalls.filter { checkedDraftRecalls[$0] != .ready(stamp) }
                if !unchecked.isEmpty {
                    var takenBack = false
                    for recall in unchecked {
                        do {
                            if try await checkOriginalRecall(recall, link: link, exact: snapshot.editProof != nil, requireCurrent: {
                                try self.requireCurrentDraft(draft, thread: thread)
                            }) { takenBack = true }
                            checkedDraftRecalls[recall] = .ready(stamp)
                        } catch RecalledDraftBlock.alreadySent {
                            checkedDraftRecalls[recall] = .delivered(stamp)
                            throw RecalledDraftBlock.alreadySent
                        }
                    }
                    if takenBack {
                        captureAnalytics(.restoredThreadDraftDeliveryBlocked)
                        reportRecalledDraftFeedback(L10n.tr("The original message was taken back again. Tap Send to send your edits."), for: key)
                    } else {
                        reportRecalledDraftFeedback(L10n.tr("Original message checked. Tap Send to send your edits."), for: key)
                    }
                    return
                }
                send(text, to: thread, files: files, recalledDraft: draft)
                transferred = true
            } catch {
                blockRecalledDraft(error as? RecalledDraftBlock ?? .unconfirmed, draftKey: key)
            }
        }
    }

    private func draftSnapshot(_ text: String, files: [OutgoingFile], key: String) -> RecalledDraftSnapshot {
        RecalledDraftSnapshot(text: text, fileIds: files.map(\.id), version: recalledDraftVersions[key], editProof: threadEditProofs[key])
    }

    func matchesDraftSnapshot(_ snapshot: RecalledDraftSnapshot, recalls: [ThreadDraftRecall]?, key: String) -> Bool {
        composerDraftRecalls[key] == recalls && recalledDraftVersions[key] == snapshot.version && threadEditProofs[key] == snapshot.editProof
            && composerDraft(for: key) == snapshot.text && composerFiles(for: key).map(\.id) == snapshot.fileIds
    }

    func requireCurrentDraft(_ draft: RecalledDraftSubmission, thread: WorkThread) throws {
        let key = thread.draftKey
        guard holdsRecalledWriteScope(draft.link, thread: thread, recalls: draft.recalls),
              draft.snapshot.editProof == nil || (!unreadable && !Task.isCancelled),
              matchesDraftSnapshot(draft.snapshot, recalls: draft.recalls, key: key) else {
            throw RecalledDraftBlock.unconfirmed
        }
    }

    func reportRecalledDraftFeedback(_ message: String, for key: String?) {
        lastError = message
        recalledDraftErrorKey = key
    }

    func blockRecalledDraft(_ reason: RecalledDraftBlock, draftKey: String? = nil) {
        guard !retired else { return }
        switch reason {
        case .unconfirmed, .alreadySent, .missingFiles: captureAnalytics(.restoredThreadDraftDeliveryBlocked)
        case .uploadFailed, .hostNeedsUpdate: break
        }
        let message = switch reason {
        case .unconfirmed: L10n.tr("Couldn't confirm the original message. Your draft was kept.")
        case .alreadySent: L10n.tr("The original message was already sent. Your draft was kept.")
        case let .missingFiles(names):
            L10n.tr("Some draft files are missing. Attach them again before sending.") + "\n\n" + names.joined(separator: "\n")
        case .uploadFailed: L10n.tr("Couldn't send the files. Your draft was kept.")
        case .hostNeedsUpdate: L10n.tr(UpdateNeededText.how(os: hello?.os, cloud: cloudHosting != nil))
        }
        reportRecalledDraftFeedback(message, for: draftKey)
    }

    func checkOriginalRecall(_ recall: ThreadDraftRecall, link: ThreadWriteLink, exact: Bool = false,
                             requireCurrent: @MainActor () throws -> Void) async throws -> Bool {
        let thread = recall.thread
        try requireCurrent()
        guard recall.seq > 0, recall.seq < Int64.max, !recall.entryId.isEmpty else { throw RecalledDraftBlock.unconfirmed }
        let known = recalledMirrorRow(recall)
        let rows = if exact {
            try await link.client.history(botId: thread.threadId, entryId: recall.entryId, threadWriteLink: link.generation)
        } else {
            try await link.client.history(botId: thread.threadId, beforeSeq: recall.seq + 1, limit: 1, threadWriteLink: link.generation)
        }
        try requireCurrent()
        guard known == recalledMirrorRow(recall), rows.count <= 1 else { throw RecalledDraftBlock.unconfirmed }
        if let row = rows.first, row.botId != thread.threadId || row.id.isEmpty || row.seq <= 0 || row.seq > recall.seq
            || (exact && (row.id != recall.entryId || row.rev <= 0)) {
            throw RecalledDraftBlock.unconfirmed
        }
        guard let row = rows.first, row.id == recall.entryId else {
            if let known, known.id == recall.entryId, known.data.removed != true { throw RecalledDraftBlock.unconfirmed }
            return false
        }
        guard row.seq == recall.seq, row.kind == "user", !row.isToldToThread, !threadEntryWasRemoved(row),
              known.map({ $0.rev < row.rev || ($0.id == row.id && $0.data.status == row.data.status
                                              && $0.data.removed == row.data.removed) }) != false else {
            throw RecalledDraftBlock.unconfirmed
        }
        threadHistoryRevision = max(threadHistoryRevision, row.rev)
        if row.data.removed == true { return false }
        switch row.data.status {
        case "queued":
            try await takeBackOriginalRecall(recall, link: link, requireCurrent: requireCurrent)
            return true
        case nil, "sent", "completed":
            throw RecalledDraftBlock.alreadySent
        default:
            throw RecalledDraftBlock.unconfirmed
        }
    }

    private func recalledMirrorRow(_ recall: ThreadDraftRecall) -> Entry? {
        threadEntries[recall.thread.threadId]?.filter { $0.id == recall.entryId || $0.seq == recall.seq }.max { $0.rev < $1.rev }
    }

    func recallThreadForEdit(_ thread: WorkThread, entryId: String, draftMerged: Bool, link: ThreadWriteLink) async throws -> RecallAnswer {
        do {
            return try await link.client.recallQueuedForEdit(thread, entryId: entryId, draftMerged: draftMerged,
                                                            threadWriteLink: link.generation)
        } catch HostError.http(404, "unknown method") {
            throw RecalledDraftBlock.hostNeedsUpdate
        }
    }

    private func takeBackOriginalRecall(_ recall: ThreadDraftRecall, link: ThreadWriteLink,
                                        requireCurrent: @MainActor () throws -> Void) async throws {
        let thread = recall.thread
        guard answering[recall.entryId] == nil else { throw RecalledDraftBlock.unconfirmed }
        Motion.animate { answering[recall.entryId] = "edit" }
        defer { Motion.animate { answering[recall.entryId] = nil } }
        let answer = try await recallThreadForEdit(thread, entryId: recall.entryId, draftMerged: true, link: link)
        try requireCurrent()
        if answer.refused == .sent { throw RecalledDraftBlock.alreadySent }
        guard answer.refused == nil, answer.hasPayload else { throw RecalledDraftBlock.unconfirmed }
    }
}
