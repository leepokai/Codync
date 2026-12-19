import CodyncKit
import Foundation
import os

private let log = Logger(subsystem: "com.pokai.Codync", category: "RecalledThreadSend")

struct RecalledThreadSend {
    enum State {
        case writing
        case reply(Entry)
        case failed
        case restored
    }

    let thread: WorkThread
    let recalls: [ThreadDraftRecall]
    let outboxKey: String
    var retry: SavedThreadEditRetry
    var proof: SavedThreadEditProof?
    var removedEntryId: String?
    // The original composer copy, if it has not been handed off to the outbox alone.
    var snapshot: RecalledDraftSnapshot?
    var checkedOn: ThreadDraftStamp?
    var sentOn: ThreadDraftStamp?
    var state: State = .writing
    var missingFiles: Set<UUID> = []
    var repairableOn: ThreadDraftStamp?
}

struct MovedThreadEdit: Identifiable {
    let original: WorkThread
    let entry: Entry
    let text: String
    let files: [OutgoingFile]

    var id: String { entry.id }
}

private let outboxPrefix = SharedStore.recalledThreadSendPrefix

private struct SavedMovedThreadRecall: Codable {
    let source: ThreadDraftRecall
    let entry: Entry
    var snapshots: [String: DraftFileSnapshot]? = nil
}

private struct EditedRetryRotation {
    let freshNonce: String
    let previous: RecalledThreadSend
    let evidence: ThreadSendEvidence?
}

extension BotStore {
    static func isRecalledOutboxKey(_ key: String) -> Bool { key.hasPrefix(outboxPrefix) }
    static func isMovedThreadRecallKey(_ key: String) -> Bool { key.hasPrefix(SharedStore.movedThreadRecallPrefix) }

    func restoreRecalledThreadOutbox(incomplete: [String: Set<UUID>], savedDraftFiles: [String: [SavedDraftFile]]) {
        let saved = storage.threadEditRetries[computer.id] ?? [:]
        for (key, recalls) in composerDraftRecalls where Self.isRecalledOutboxKey(key) && !Self.isMovedThreadRecallKey(key) {
            let retry = saved[key] ?? SavedThreadEditRetry(nonce: String(key.dropFirst(outboxPrefix.count)))
            let nonce = retry.nonce
            guard UUID(uuidString: nonce) != nil, let original = recalls.first,
                  recalls.allSatisfy({ $0.thread == original.thread && $0.computerId == computer.id && $0.hostId == original.hostId }) else { continue }
            let thread = original.thread
            let files = composerFiles(for: key)
            let text = composerDraft(for: key).trimmingCharacters(in: .whitespacesAndNewlines)
            guard !text.isEmpty || !files.isEmpty else { continue }
            let local = threadSendEntry(text, thread: thread, nonce: nonce, files: files)
            let missing = incomplete[key] ?? []
            let proof = threadEditProofs[key]
            if missing.isEmpty { outgoingFiles[nonce] = files }
            recalledThreadSends[nonce] = RecalledThreadSend(thread: thread, recalls: recalls, outboxKey: key, retry: retry, proof: proof,
                                                          state: .restored, missingFiles: missing)
            let draft = thread.draftKey
            if retry.shadowsComposer, composerDraftRecalls[draft] == recalls, composerDraft(for: draft) == composerDraft(for: key),
               threadEditProofs[draft]?.repaired == proof?.repaired,
               savedDraftFiles[draft, default: []].map(\.id) == savedDraftFiles[key, default: []].map(\.id) {
                clearComposerDraft(draft)
            }
            failThreadSend(local)
            captureAnalytics(.threadEditOutboxRestored)
        }
    }

    func clearRecalledOutbox(_ attempt: RecalledThreadSend) {
        clearRecalledOutbox(attempt.outboxKey)
        for nonce in attempt.retry.prior.keys { threadSendEvidence[nonce] = nil }
    }

    private func clearRecalledOutbox(_ key: String) {
        if composerDraftRecalls[key] != nil {
            removeDraftRecalls { $0 == key }
            clearComposerDraft(key)
        }
        storage.threadEditRetries[computer.id]?[key] = nil
    }

    func removeRecalledOutboxes(for botId: String) {
        let keys = Set(composerDraftRecalls.compactMap { (key, recalls) -> String? in
            guard Self.isRecalledOutboxKey(key), let thread = recalls.first?.thread, thread.botId == botId,
                  recalls.allSatisfy({ matchesRecallScope($0, thread: thread) }) else { return nil }
            return key
        })
        for (nonce, attempt) in recalledThreadSends where keys.contains(attempt.outboxKey) {
            outgoingFiles[nonce] = nil
            dropThreadEntry(Entry.localId(nonce), thread: attempt.thread.threadId, localNonce: nonce)
        }
        for key in keys where composerDraftRecalls[key] != nil { clearRecalledOutbox(key) }
        let moved = composerDrafts.compactMap { key, saved -> String? in
            guard let recall = savedMovedThreadRecall(key, saved), recall.source.thread.botId == botId,
                  matchesRecallScope(recall.source, thread: recall.source.thread) else { return nil }
            return key
        }
        for key in moved { clearComposerDraft(key) }
    }

    private func persistRetry(_ attempt: RecalledThreadSend) {
        guard composerDraftRecalls[attempt.outboxKey] != nil else { return }
        saveThreadEditProof(attempt.proof, for: attempt.outboxKey)
        storage.threadEditRetries[computer.id, default: [:]][attempt.outboxKey] = attempt.retry
    }

    private func saveRecalledOutbox(_ attempt: RecalledThreadSend) {
        let key = attempt.outboxKey
        composerDrafts[key] = composerDrafts[attempt.thread.draftKey]
        persistComposerDrafts()
        copyComposerFiles(from: attempt.thread.draftKey, to: key)
        saveThreadEditProof(attempt.proof, for: key)
        storage.threadEditRetries[computer.id, default: [:]][key] = attempt.retry
        composerDraftRecalls[key] = attempt.recalls
        storage.composerDraftRecalls[computer.id] = composerDraftRecalls
    }

    func keepMovedThreadRecall(_ answer: RecallAnswer, source: ThreadDraftRecall, original: Entry) throws -> String {
        let uploadIds = answer.attachments.map(\.id)
        guard !answer.text.isEmpty || !uploadIds.isEmpty,
              original.data.text?.isEmpty != false || !answer.text.isEmpty,
              original.data.attachments.map({ $0.map(\.id) == uploadIds }) != false,
              Set(uploadIds.compactMap(UUID.init(uuidString:))).count == uploadIds.count,
              answer.attachments.allSatisfy({ $0.size >= 0 }) else {
            throw DecodingError.dataCorrupted(.init(codingPath: [], debugDescription: "Incomplete recalled draft"))
        }
        let key = SharedStore.movedThreadRecallPrefix + UUID().uuidString
        var data = EntryData(text: answer.text)
        data.replyTo = answer.replyTo
        data.attachments = answer.attachments
        data.pasted = answer.pasted
        let entry = Entry(id: key, seq: source.seq, botId: source.thread.threadId, rev: 0, kind: "user", turn: 0,
                          data: data, createdAt: Int64(Date.now.timeIntervalSince1970 * 1000), updatedAt: 0)
        let saved = SavedMovedThreadRecall(source: source, entry: entry)
        try persistMovedThreadRecall(saved)
        composerDraftRecalls[key] = [source]
        storage.composerDraftRecalls[computer.id] = composerDraftRecalls
        return key
    }

    private func persistMovedThreadRecall(_ saved: SavedMovedThreadRecall) throws {
        composerDrafts[saved.entry.id] = String(decoding: try JSONEncoder().encode(saved), as: UTF8.self)
        persistComposerDrafts()
    }

    func snapshotMovedThreadRecallFiles(_ key: String, link: ThreadWriteLink) async {
        guard let encoded = composerDrafts[key], var saved = savedMovedThreadRecall(key, encoded) else { return }
        for attachment in saved.entry.data.attachments ?? [] {
            let expected = saved
            let requireCurrent: @MainActor () async throws -> Void = {
                try await self.requireMovedThreadRecall(expected, attachment: attachment, link: link)
            }
            do {
                try await requireCurrent()
                let bytes = try await readMovedThreadRecallUpload(attachment, saved: expected, link: link)
                try await requireCurrent()
                let snapshot = try await keepDraftFileSnapshot(bytes, name: attachment.name, for: key, requireCurrent: requireCurrent)
                if saved.snapshots == nil { saved.snapshots = [:] }
                saved.snapshots?[attachment.id] = snapshot
                try persistMovedThreadRecall(saved)
            } catch is CancellationError {
                return
            } catch is ThreadWriteLinkChanged {
                return
            } catch {
                log.info("Couldn't keep a recalled attachment: \(error.localizedDescription, privacy: .private)")
            }
        }
    }

    private func preserveRecalledComposer(_ attempt: RecalledThreadSend, nonce: String) {
        if releaseRecalledComposer(attempt) { recalledThreadSends[nonce]?.snapshot = nil }
    }

    func hasHeldEdit(forDraftKey key: String) -> Bool {
        recalledThreadSends.values.contains { $0.thread.draftKey == key }
    }

    func threadDraftBusy(_ thread: WorkThread) -> Bool {
        submittingThreadDrafts.contains(thread) || recalledThreadSends.values.contains {
            $0.thread == thread && !canRepairIncompleteEdit($0)
        }
    }

    func visibleThreadEntries(in thread: String?, fetched: [Entry]) -> [Entry] {
        let synced = thread.flatMap { threadEntries[$0] } ?? []
        let keep: (Entry) -> Bool = { !self.ownsEditedSend($0) }
        return fetched.filter(keep).mergingThreadEntries(synced.filter(keep))
    }

    func ownsEditedSend(_ row: Entry) -> Bool {
        guard let nonce = row.threadReceiptNonce else { return false }
        if recalledThreadSends[nonce]?.thread.threadId == row.botId { return true }
        return row.data.status == "failed" && recalledThreadSends.values.contains {
            $0.thread.threadId == row.botId && $0.retry.prior[nonce] != nil
        }
    }

    func reconcileRestoredThreadSends(_ rows: [Entry], botId: String, thread: String, on stamp: ThreadDraftStamp) {
        guard acceptedDraftStamp == stamp else { return }
        for (nonce, attempt) in recalledThreadSends {
            guard case .restored = attempt.state, attempt.thread.botId == botId, attempt.thread.threadId == thread,
                  holdsRecalledTarget(attempt.thread, recalls: attempt.recalls),
                  let local = localThreadSend(nonce, thread: thread), local.data.status == "failed" else { continue }
            if !attempt.missingFiles.isEmpty {
                guard validEditPage(rows, thread: thread) else { continue }
                let knownIds = Array(attempt.retry.prior.values) + [attempt.retry.failure?.entryId].compactMap { $0 }
                if knownIds.contains(where: { id in !rows.contains(where: { $0.id == id && $0.data.removed != true }) }) {
                    checkIncompleteEdit(nonce, on: stamp, recent: rows)
                } else {
                    recoverIncompleteEdit(attempt, local: local, rows: rows, on: stamp)
                }
                continue
            }
            let scoped = rows.filter { $0.botId == thread && !threadEntryWasRemoved($0) }
            if recoverEditedReceipt(scoped, local: local, attempt: attempt, on: stamp) {
                captureAnalytics(.threadEditOutboxReceiptRecovered)
                continue
            }
            if let failed = confirmedEditFailure(scoped, attempt: attempt) { rememberEditFailure(failed, nonce: nonce) }
        }
    }

    private func canRepairIncompleteEdit(_ attempt: RecalledThreadSend) -> Bool {
        guard let stamp = attempt.repairableOn, acceptedDraftStamp == stamp, !unreadable else { return false }
        return holdsRecalledTarget(attempt.thread, recalls: attempt.recalls)
    }

    private func recoverIncompleteEdit(_ attempt: RecalledThreadSend, local: Entry, rows: [Entry], on stamp: ThreadDraftStamp) {
        let nonce = attempt.retry.nonce
        guard !unreadable, !Task.isCancelled, acceptedDraftStamp == stamp, threadRecallSends[nonce] == nil,
              let source = attempt.recalls.first, let prior = verifiedEditAncestry(attempt) else { return }
        let thread = attempt.thread.threadId
        let failed: Entry
        do {
            _ = try exactEditRow(nonce, id: attempt.retry.failure?.entryId, thread: thread, rows: rows)
            for (nonce, id) in prior { _ = try exactEditRow(nonce, id: id, thread: thread, rows: rows) }
            if recoverEditedReceipt(rows, local: local, attempt: attempt, on: stamp) {
                captureAnalytics(.threadEditOutboxReceiptRecovered)
                return
            }
            guard let row = confirmedEditFailure(rows, attempt: attempt) else { return }
            try requireInactiveEdits(prior, removed: attempt.proof?.removed ?? [:], thread: attempt.thread, rows: rows)
            failed = row
        } catch { return }

        let key = attempt.thread.draftKey
        let kept = composerDraft(for: attempt.outboxKey)
        let available = availableEditFiles(attempt)
        let notice = L10n.tr("Some draft files are missing. Attach them again before sending.")
        if composerDrafts[key] == nil, composerFiles(for: key).isEmpty, composerDraftRecalls[key] == nil, threadEditProofs[key] == nil,
           !kept.isEmpty || !available.isEmpty {
            var proof = attempt.proof ?? SavedThreadEditProof(source: source)
            var repaired = prior
            repaired[nonce] = failed.id
            guard validEditIdentities(repaired) else { return }
            proof.repaired = repaired
            saveThreadEditProof(proof, for: key)
            for recall in attempt.recalls { rememberDraftRecall(recall, verifiedOn: nil) }
            copyComposerFiles(from: attempt.outboxKey, to: key, excluding: attempt.missingFiles)
            setComposerDraft(kept, for: key)
            dropThreadEntry(local.id, thread: thread)
            reportRecalledDraftFeedback(notice, for: key)
        } else {
            guard attempt.repairableOn != stamp else { return }
            recalledThreadSends[attempt.retry.nonce]?.repairableOn = stamp
            lastError = notice
        }
    }

    private func checkIncompleteEdit(_ nonce: String, on stamp: ThreadDraftStamp, recent: [Entry]? = nil) {
        guard let client = live, let attempt = recalledThreadSends[nonce], case .restored = attempt.state,
              !attempt.missingFiles.isEmpty else { return }
        let thread = attempt.thread
        let link = ThreadWriteLink(client: client, stream: stamp.stream, epoch: stamp.epoch, generation: historyLinkGeneration)
        Task {
            let requireCurrent: @MainActor () throws -> Void = {
                guard !self.unreadable, self.holdsRecalledWriteScope(link, thread: thread, recalls: attempt.recalls),
                      let current = self.recalledThreadSends[nonce], case .restored = current.state,
                      !Task.isCancelled else { throw CancellationError() }
            }
            do {
                try requireCurrent()
                let rows = try await editedRetryRows(attempt, link: link, exact: true, recent: recent, requireCurrent: requireCurrent)
                guard let current = recalledThreadSends[nonce],
                      let local = localThreadSend(nonce, thread: thread.threadId), local.data.status == "failed" else { return }
                guard current.retry.prior == attempt.retry.prior, current.retry.failure?.entryId == attempt.retry.failure?.entryId,
                      current.proof == attempt.proof else { return }
                recoverIncompleteEdit(current, local: local, rows: rows, on: stamp)
            } catch {
                // A failed read leaves delivery unconfirmed and the outbox intact.
            }
        }
    }

    private func availableEditFiles(_ attempt: RecalledThreadSend) -> [OutgoingFile] {
        composerFiles(for: attempt.outboxKey).filter { !attempt.missingFiles.contains($0.id) }
    }

    func noteRecalledDraftChange(_ key: String) {
        if composerDraftRecalls[key] != nil { recalledDraftVersions[key] = UUID() }
        for (nonce, var attempt) in recalledThreadSends where attempt.thread.draftKey == key && attempt.retry.shadowsComposer {
            attempt.retry.shadowsComposer = false
            recalledThreadSends[nonce] = attempt
            persistRetry(attempt)
        }
    }

    @discardableResult
    func releaseRecalledComposer(_ attempt: RecalledThreadSend) -> Bool {
        let key = attempt.thread.draftKey
        guard let snapshot = attempt.snapshot, matchesDraftSnapshot(snapshot, recalls: attempt.recalls, key: key) else { return false }
        clearComposerDraft(key)
        return true
    }

    func releaseReplacedThreadComposers() {
        guard acceptedDraftStamp != nil else { return }
        // The exact attempted copy is already in the outbox; only that copy can vacate the shared draft slot.
        for (nonce, attempt) in recalledThreadSends {
            let thread = attempt.thread
            guard let replacement = currentDraftTask(thread)?.thread, replacement != thread.threadId,
                  attempt.recalls.allSatisfy({ matchesRecallScope($0, thread: thread) }) else { continue }
            preserveRecalledComposer(attempt, nonce: nonce)
        }
    }

    func movedThreadEdits(for replacement: WorkThread) -> [MovedThreadEdit] {
        guard acceptedDraftStamp != nil, currentDraftTask(replacement)?.thread == replacement.threadId else { return [] }
        let failedSends = recalledThreadSends.compactMap { nonce, attempt -> MovedThreadEdit? in
            let original = attempt.thread
            guard original.botId == replacement.botId, original.taskId == replacement.taskId,
                  original.threadId != replacement.threadId || canRepairIncompleteEdit(attempt),
                  attempt.recalls.allSatisfy({ matchesRecallScope($0, thread: original) }),
                  let local = localThreadSend(nonce, thread: original.threadId), local.data.status == "failed" else { return nil }
            let key = attempt.outboxKey
            return MovedThreadEdit(original: original, entry: local, text: composerDrafts[key] ?? local.data.text ?? "",
                                   files: composerFiles[key] == nil ? outgoingFiles[nonce] ?? [] : availableEditFiles(attempt))
        }
        return (failedSends + keptThreadRecalls(for: replacement)).sorted { ($0.entry.createdAt, $0.id) < ($1.entry.createdAt, $1.id) }
    }

    private func keptThreadRecalls(for target: WorkThread) -> [MovedThreadEdit] {
        composerDrafts.compactMap { key, saved in
            guard let recall = savedMovedThreadRecall(key, saved),
                  recall.source.thread.botId == target.botId, recall.source.thread.taskId == target.taskId,
                  matchesRecallScope(recall.source, thread: recall.source.thread) else { return nil }
            let entry = recall.entry
            let files = (entry.data.attachments ?? []).compactMap { attachment -> OutgoingFile? in
                guard let id = UUID(uuidString: attachment.id) else { return nil }
                return OutgoingFile(id: id, name: attachment.name, data: Data(), uploaded: true, size: attachment.size)
            }
            return MovedThreadEdit(original: recall.source.thread, entry: entry, text: entry.data.text ?? "", files: files)
        }
    }

    private func savedMovedThreadRecall(_ key: String, _ saved: String) -> SavedMovedThreadRecall? {
        guard Self.isMovedThreadRecallKey(key),
              let recall = try? JSONDecoder().decode(SavedMovedThreadRecall.self, from: Data(saved.utf8)),
              recall.entry.id == key, recall.entry.botId == recall.source.thread.threadId,
              recall.entry.seq == recall.source.seq else { return nil }
        return recall
    }

    func discardMovedThreadEdit(_ id: String, for replacement: WorkThread) {
        guard let edit = movedThreadEdits(for: replacement).first(where: { $0.id == id }) else { return }
        if Self.isMovedThreadRecallKey(id) { return clearComposerDraft(id) }
        discard(edit.entry, in: edit.original)
    }

    func movedThreadEditFile(_ id: UUID, edit editId: String, for replacement: WorkThread) async throws -> Data {
        guard let stamp = acceptedDraftStamp,
              let edit = movedThreadEdits(for: replacement).first(where: { $0.id == editId }),
              let file = edit.files.first(where: { $0.id == id }) else { throw CancellationError() }
        if Self.isMovedThreadRecallKey(editId) {
            return try await keptThreadRecallFile(id, key: editId, for: replacement, on: stamp)
        }
        if !file.uploaded || !file.data.isEmpty || file.size == 0 { return file.data }
        let link = try await readyForThreadWrite()
        guard link.draftStamp == stamp else { throw CancellationError() }
        let uploadId = edit.entry.data.attachments?.first { UUID(uuidString: $0.id) == id }?.id ?? id.uuidString
        let data = try await link.client.readUpload(botId: edit.original.threadId, id: uploadId, threadWriteLink: link.generation)
        guard await stillHasThreadWriteGeneration(link), acceptedDraftStamp == stamp,
              movedThreadEdits(for: replacement).contains(where: { $0.id == editId }) else { throw CancellationError() }
        guard file.size.map({ $0 == Int64(data.count) }) ?? !data.isEmpty else { throw FileDownloadError.invalidChunk }
        return data
    }

    private func keptThreadRecallFile(_ id: UUID, key: String, for replacement: WorkThread, on stamp: ThreadDraftStamp) async throws -> Data {
        guard let encoded = composerDrafts[key], let saved = savedMovedThreadRecall(key, encoded) else { throw CancellationError() }
        let matches = saved.entry.data.attachments?.filter { UUID(uuidString: $0.id) == id }
        guard let matches, matches.count == 1, let attachment = matches.first else { throw CancellationError() }
        let snapshot = saved.snapshots?[attachment.id]
        let link = try await readyForThreadWrite()
        guard link.draftStamp == stamp else { throw CancellationError() }
        @MainActor func requireCurrent() async throws {
            try await requireMovedThreadRecall(saved, attachment: attachment, link: link)
            guard currentDraftTask(replacement)?.thread == replacement.threadId else { throw CancellationError() }
        }
        try await requireCurrent()
        if attachment.size == 0 { return Data() }
        if let snapshot {
            let bytes = await draftFileSnapshotData(snapshot, size: attachment.size, for: key)
            try await requireCurrent()
            if let bytes, composerFiles(for: key).contains(where: { $0.id == snapshot.id }) { return bytes }
        }
        let bytes = try await readMovedThreadRecallUpload(attachment, saved: saved, link: link)
        if let snapshot {
            guard await Task.detached(priority: .utility, operation: { snapshot.matches(bytes) }).value else {
                throw FileDownloadError.integrity
            }
        }
        try await requireCurrent()
        return bytes
    }

    private func requireMovedThreadRecall(_ saved: SavedMovedThreadRecall, attachment: Attachment, link: ThreadWriteLink) async throws {
        try Task.checkCancellation()
        let key = saved.entry.id
        guard await stillHasThreadWriteGeneration(link), !Task.isCancelled, !unreadable, acceptedDraftStamp == link.draftStamp,
              historyLinkGeneration == link.generation, matchesRecallScope(saved.source, thread: saved.source.thread),
              let encoded = composerDrafts[key], let current = savedMovedThreadRecall(key, encoded),
              current.source == saved.source, current.entry == saved.entry,
              current.snapshots?[attachment.id] == saved.snapshots?[attachment.id] else { throw CancellationError() }
    }

    private func readMovedThreadRecallUpload(_ attachment: Attachment, saved: SavedMovedThreadRecall, link: ThreadWriteLink) async throws -> Data {
        try await link.client.readUpload(botId: saved.source.thread.threadId, id: attachment.id,
                                         threadWriteLink: link.generation, expectedSize: attachment.size)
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
                submittingThreadDrafts.remove(thread)
                if localThreadSend(nonce, thread: thread.threadId) == nil { outgoingFiles[nonce] = nil }
            }
            let link = draft.link
            do {
                try requireCurrentDraft(draft, thread: thread)
                let ids = try await uploadEditedFiles(nonce, thread: thread, link: link) {
                    try self.requireCurrentDraft(draft, thread: thread)
                }
                do {
                    if let files = outgoingFiles[nonce], files.contains(where: { !$0.uploaded }) {
                        try await saveOutboxFiles(files)
                    }
                } catch {
                    throw RecalledDraftBlock.uploadFailed
                }
                try requireCurrentDraft(draft, thread: thread)
                try await checkRepairedDraft(draft, thread: thread)
                try requireCurrentDraft(draft, thread: thread)
                guard holdsThreadSend(local) else { return }
                var retry = SavedThreadEditRetry(nonce: nonce)
                retry.prior = draft.snapshot.editProof?.repaired ?? [:]
                retry.shadowsComposer = true
                let attempt = RecalledThreadSend(thread: thread, recalls: draft.recalls, outboxKey: outboxPrefix + nonce,
                                                 retry: retry, proof: draft.snapshot.editProof, snapshot: draft.snapshot,
                                                 checkedOn: link.draftStamp, sentOn: link.draftStamp)
                saveRecalledOutbox(attempt)
                recalledThreadSends[nonce] = attempt
                try await writeEditedMessage(local, thread: thread, nonce: nonce, attachments: ids, link: link)
            } catch {
                guard holdsThreadSend(local) else { return }
                if let reason = initialEditRefusal(error) {
                    let transferred = recalledThreadSends[nonce].map { $0.snapshot == nil } == true
                    if transferred {
                        markEditedSendFailed(local, nonce: nonce)
                    } else {
                        if let attempt = recalledThreadSends.removeValue(forKey: nonce) { clearRecalledOutbox(attempt) }
                        discard(local, in: thread)
                    }
                    if !transferred || isCurrentDraftTarget(thread) {
                        blockRecalledDraft(reason, draftKey: transferred ? nil : thread.draftKey)
                    }
                } else {
                    let timedOut = (error as? HostError)?.isTransient == true
                    await failEditedWrite(local, thread: thread, nonce: nonce, link: link, transferDraft: timedOut)
                    if !timedOut, recalledThreadSends[nonce] != nil, isCurrentDraftTarget(thread) { blockRecalledWriteRetry() }
                }
            }
        }
    }

    func retryRecalledThreadSend(_ entry: Entry, thread: WorkThread, nonce: String, attempt: RecalledThreadSend) {
        guard thread == attempt.thread, !submittingThreadDrafts.contains(thread), !checkingRecalledThreadReplies.contains(nonce) else { return }
        guard let stamp = acceptedDraftStamp, holdsRecalledTarget(thread, recalls: attempt.recalls) else { return blockRecalledWriteRetry() }
        submittingThreadDrafts.insert(thread)
        let local = beginRecalledThreadSend(entry, nonce: nonce)
        Task {
            defer { submittingThreadDrafts.remove(thread) }
            do {
                let link = try await readyForThreadWrite()
                guard link.draftStamp == stamp else { throw RecalledDraftBlock.unconfirmed }
                try await retryEditedMessage(local, thread: thread, nonce: nonce, attempt: attempt, link: link)
            } catch {
                guard holdsThreadSend(local) else { return }
                failThreadSend(local)
                if isCurrentDraftTarget(thread) {
                    if (error as? RecalledDraftBlock) == .hostNeedsUpdate { blockRecalledDraft(.hostNeedsUpdate) }
                    else { blockRecalledWriteRetry() }
                }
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
        let repaired = attempt.proof?.repaired != nil
        if repaired {
            let rows = try await editedRetryRows(attempt, link: link, exact: true, requireCurrent: requireCurrent)
            try requireInactiveEdits(attempt, rows: rows)
        } else if !attempt.retry.prior.isEmpty {
            let rows = try await editedRetryRows(attempt, link: link, requireCurrent: requireCurrent)
            if recoverEditedReceipt(rows, local: local, attempt: attempt, on: link.draftStamp) { return }
        }
        if attempt.checkedOn != link.draftStamp {
            var takenBack = false
            for recall in attempt.recalls {
                if try await checkOriginalRecall(recall, link: link, exact: repaired, requireCurrent: requireCurrent) { takenBack = true }
            }
            recalledThreadSends[nonce]?.checkedOn = link.draftStamp
            if takenBack {
                failThreadSend(local)
                captureAnalytics(.restoredThreadDraftDeliveryBlocked)
                lastError = L10n.tr("The original message was taken back again. Tap Resend to send your edits.")
                return
            }
        }

        let ids = try await uploadEditedFiles(nonce, thread: thread, link: link, requireCurrent: requireCurrent)
        try requireCurrent()
        if confirmAcceptedEditEvent(local, nonce: nonce, stamp: link.draftStamp) { return }
        let current = recalledThreadSends[nonce] ?? attempt
        let rows = try await editedRetryRows(current, link: link, exact: repaired, requireCurrent: requireCurrent)
        if repaired {
            try requireInactiveEdits(current, rows: rows)
            if let row = try exactEditRow(nonce, id: current.retry.failure?.entryId ?? current.removedEntryId,
                                          thread: thread.threadId, rows: rows),
               !row.confirmsEditedThreadSend(thread: thread.threadId, nonce: nonce),
               !row.isTerminalEditFailure, row.data.removed != true {
                throw RecalledDraftBlock.unconfirmed
            }
        }
        if recoverEditedReceipt(rows, local: local, attempt: attempt, on: link.draftStamp) { return }
        try requireCurrent()
        try Task.checkCancellation()
        if confirmAcceptedEditEvent(local, nonce: nonce, stamp: link.draftStamp) { return }
        let rotation = prepareEditedRetry(rows, nonce: nonce)
        let sending = rotation.map { replaceThreadNonce(local, with: $0.freshNonce) } ?? local
        let sendingNonce = rotation?.freshNonce ?? nonce
        recalledThreadSends[sendingNonce]?.state = .writing
        do {
            try await writeEditedMessage(sending, thread: thread, nonce: sendingNonce, attachments: ids, link: link)
            if let rotation {
                captureAnalytics(rotation.evidence == .removed ? .threadResendAfterRemoval : .threadEditResendAfterFailure)
            }
        } catch is ThreadWriteLinkChanged {
            if let rotation, holdsThreadSend(sending) {
                recalledThreadSends[sendingNonce] = rotation.previous
                persistRetry(rotation.previous)
                _ = replaceThreadNonce(sending, with: nonce)
                if threadHistoryEpoch == link.epoch { threadSendEvidence[nonce] = rotation.evidence }
            }
            recalledThreadSends[nonce]?.state = .failed
            throw RecalledDraftBlock.unconfirmed
        } catch HostError.http(404, "unknown method") {
            recalledThreadSends[sendingNonce]?.state = .failed
            if holdsThreadSend(sending) { failThreadSend(sending) }
            if isCurrentDraftTarget(thread) { blockRecalledDraft(.hostNeedsUpdate) }
        } catch {
            await failEditedWrite(sending, thread: thread, nonce: sendingNonce, link: link, transferDraft: false)
        }
    }

    private func editedRetryRows(_ attempt: RecalledThreadSend, link: ThreadWriteLink, exact: Bool = false, recent: [Entry]? = nil,
                                 requireCurrent: @MainActor () throws -> Void) async throws -> [Entry] {
        let thread = attempt.thread
        let ids = Set(Array(attempt.retry.prior.values) + [attempt.retry.failure?.entryId, attempt.removedEntryId].compactMap { $0 })
        return try await editedRetryRows(thread, ids: ids, link: link, exact: exact, recent: recent, requireCurrent: requireCurrent)
    }

    private func editedRetryRows(_ thread: WorkThread, ids: Set<String>, link: ThreadWriteLink, exact: Bool, recent: [Entry]? = nil,
                                 requireCurrent: @MainActor () throws -> Void) async throws -> [Entry] {
        var rows = if let recent { recent } else {
            try await link.client.threadEntries(botId: thread.botId, threadId: thread.threadId, threadWriteLink: link.generation)
        }
        try requireCurrent()
        if exact, !validEditPage(rows, thread: thread.threadId) { throw RecalledDraftBlock.unconfirmed }
        for id in ids.sorted() where !rows.contains(where: { $0.id == id && $0.botId == thread.threadId && (!exact || $0.data.removed != true) }) {
            let found = try await link.client.history(botId: thread.threadId, entryId: id, threadWriteLink: link.generation)
            try requireCurrent()
            if exact, found.count > 1 || found.contains(where: { $0.id != id || $0.botId != thread.threadId }) {
                throw RecalledDraftBlock.unconfirmed
            }
            rows += found.filter { $0.id == id }
        }
        guard await stillHasThreadWriteGeneration(link) else { throw RecalledDraftBlock.unconfirmed }
        try requireCurrent()
        return rows
    }

    func checkRepairedDraft(_ draft: RecalledDraftSubmission, thread: WorkThread) async throws {
        guard let proof = draft.snapshot.editProof else { return }
        guard let ids = proof.repaired, !ids.isEmpty, draft.recalls.contains(proof.source), validEditIdentities(ids) else {
            throw RecalledDraftBlock.unconfirmed
        }
        let requireCurrent: @MainActor () throws -> Void = { try self.requireCurrentDraft(draft, thread: thread) }
        try requireCurrent()
        let rows = try await editedRetryRows(thread, ids: Set(ids.values), link: draft.link, exact: true, requireCurrent: requireCurrent)
        try requireInactiveEdits(ids, removed: proof.removed, thread: thread, rows: rows)
    }

    private func requireInactiveEdits(_ attempt: RecalledThreadSend, rows: [Entry]) throws {
        guard !unreadable, let ids = verifiedEditAncestry(attempt) else { throw RecalledDraftBlock.unconfirmed }
        try Task.checkCancellation()
        try requireInactiveEdits(ids, removed: attempt.proof?.removed ?? [:], thread: attempt.thread, rows: rows)
    }

    private func requireInactiveEdits(_ ids: [String: String], removed: [String: String], thread: WorkThread, rows: [Entry]) throws {
        for (nonce, id) in ids {
            let row = try exactEditRow(nonce, id: id, thread: thread.threadId, rows: rows)
            if row?.confirmsEditedThreadSend(thread: thread.threadId, nonce: nonce) == true { throw RecalledDraftBlock.alreadySent }
            if let row, row.isTerminalEditFailure, planFeedbackHasEnded(row, thread: thread) { continue }
            // Exact history omits removed rows; an empty result never establishes a removal by itself.
            guard removed[nonce] == id, row == nil || row?.data.removed == true else { throw RecalledDraftBlock.unconfirmed }
        }
    }

    private func verifiedEditAncestry(_ attempt: RecalledThreadSend) -> [String: String]? {
        let ids = attempt.retry.prior
        guard validEditIdentities(ids), ids[attempt.retry.nonce] == nil else { return nil }
        if let proof = attempt.proof {
            guard attempt.recalls.contains(proof.source),
                  proof.repaired.map({ !$0.isEmpty && $0.allSatisfy { ids[$0.key] == $0.value } }) != false else { return nil }
        }
        return ids
    }

    private func validEditIdentities(_ ids: [String: String]) -> Bool {
        Set(ids.values).count == ids.count && ids.allSatisfy {
            !$0.key.isEmpty && !$0.value.isEmpty && !$0.value.hasPrefix("local-")
        }
    }

    private func validEditPage(_ rows: [Entry], thread: String) -> Bool {
        rows.count <= 500 && Set(rows.map(\.id)).count == rows.count && rows.allSatisfy {
            $0.botId == thread && !$0.id.isEmpty && !$0.id.hasPrefix("local-") && $0.seq > 0 && $0.seq < Int64.max && $0.rev > 0
        }
    }

    private func exactEditRow(_ nonce: String, id: String?, thread: String, rows: [Entry]) throws -> Entry? {
        let matching: (Entry) -> Bool = { row in row.id == id || row.data.clientNonce == nonce }
        let candidates = rows.filter(matching)
        let mirror = (threadEntries[thread] ?? []).filter { !$0.id.hasPrefix("local-") && matching($0) }
        guard candidates.count <= 1 else { throw RecalledDraftBlock.unconfirmed }
        guard let row = candidates.first else {
            guard mirror.allSatisfy({ $0.id == id && $0.data.removed == true && ($0.data.clientNonce == nil || $0.data.clientNonce == nonce) }) else {
                throw RecalledDraftBlock.unconfirmed
            }
            return nil
        }
        guard row.matchesEditedThreadSend(thread: thread, nonce: nonce), row.rev > 0, id.map({ $0 == row.id }) != false,
              mirror.allSatisfy({ $0.id == row.id }), currentEditedRow(row, against: rows),
              !threadEntryWasRemoved(row) else { throw RecalledDraftBlock.unconfirmed }
        return row
    }

    private func prepareEditedRetry(_ rows: [Entry], nonce: String) -> EditedRetryRotation? {
        guard var previous = recalledThreadSends[nonce], let id = retryRowId(rows, attempt: previous) else { return nil }
        if let row = confirmedEditFailure(rows, attempt: previous) {
            previous.retry.failure = SavedThreadEditRetry.Failure(entryId: row.id, revision: row.rev)
        }

        let fresh = UUID().uuidString
        var rotated = previous
        rotated.retry.nonce = fresh
        rotated.retry.prior[nonce] = id
        if threadSendEvidence[nonce] == .removed, previous.removedEntryId == id, let source = previous.recalls.first,
           (threadSendRemovals[previous.thread.threadId]?[id] ?? 0) > 0 {
            var proof = previous.proof ?? SavedThreadEditProof(source: source)
            proof.removed[nonce] = id
            rotated.proof = proof
        }
        rotated.retry.failure = nil
        rotated.removedEntryId = nil
        persistRetry(rotated)
        recalledThreadSends[nonce] = rotated
        return EditedRetryRotation(freshNonce: fresh, previous: previous, evidence: threadSendEvidence[nonce])
    }

    private func retryRowId(_ rows: [Entry], attempt: RecalledThreadSend) -> String? {
        if threadSendEvidence[attempt.retry.nonce] == .removed, let id = attempt.removedEntryId { return id }
        return confirmedEditFailure(rows, attempt: attempt)?.id
    }

    private func confirmedEditFailure(_ rows: [Entry], attempt: RecalledThreadSend) -> Entry? {
        let thread = attempt.thread.threadId
        let nonce = attempt.retry.nonce
        let saved = attempt.retry.failure
        return rows.first { row in
            row.matchesEditedThreadSend(thread: thread, nonce: nonce) && row.rev > 0 && row.isTerminalEditFailure
                && planFeedbackHasEnded(row, thread: attempt.thread)
                && !threadEntryWasRemoved(row)
                && (saved.map { $0.entryId == row.id && $0.revision <= row.rev } ?? true)
                && currentEditedRow(row, against: rows)
                && !(rows + (threadEntries[thread] ?? [])).contains {
                    $0.matchesEditedThreadSend(thread: thread, nonce: nonce) && $0.seq > row.seq
                }
        }
    }

    private func planFeedbackHasEnded(_ row: Entry, thread: WorkThread) -> Bool {
        guard let feedback = row.data.planFeedback else { return true }
        // A fallback can pick up failed plan feedback while its task is still active.
        guard case let .object(scope) = feedback, scope["botId"]?.string == thread.botId, scope["taskId"]?.string == thread.taskId,
              let task = currentDraftTask(thread), task.status.hasEnded, let endedAt = task.endedAt else { return false }
        return row.updatedAt > 0 && endedAt >= row.updatedAt
    }

    private func currentEditedRow(_ row: Entry, against rows: [Entry]) -> Bool {
        !(rows + (threadEntries[row.botId] ?? [])).contains { other in
            other.botId == row.botId && other.id == row.id && (other.rev > row.rev ||
                other.rev == row.rev && (other.kind != row.kind || other.seq != row.seq || other.data != row.data))
        }
    }

    private func recoverEditedReceipt(_ rows: [Entry], local: Entry, attempt: RecalledThreadSend, on stamp: ThreadDraftStamp) -> Bool {
        let nonce = attempt.retry.nonce
        guard let row = rows.first(where: { row in
            guard let observed = row.data.clientNonce, observed == nonce || attempt.retry.prior[observed] != nil else { return false }
            return matchesEditedReceiptId(row.id, nonce: observed, attempt: attempt)
                && acceptsEditedThreadReceipt(row, thread: local.botId, nonce: observed) && currentEditedRow(row, against: rows)
        }), confirmRecalledThreadSend(local, nonce: nonce, on: stamp) else { return false }
        putThreadEntry(row, thread: row.botId)
        return true
    }

    private func rememberEditFailure(_ row: Entry, nonce: String, revision: Int64? = nil) {
        guard var attempt = recalledThreadSends[nonce] else { return }
        attempt.retry.failure = SavedThreadEditRetry.Failure(entryId: row.id, revision: revision ?? row.rev)
        recalledThreadSends[nonce] = attempt
        persistRetry(attempt)
    }

    func receiveEditRetryRow(_ row: Entry, nonce: String) {
        if let attempt = recalledThreadSends[nonce], let stamp = acceptedDraftStamp,
           holdsRecalledTarget(attempt.thread, recalls: attempt.recalls),
           confirmedEditFailure([row], attempt: attempt) != nil {
            rememberEditFailure(row, nonce: nonce)
            checkIncompleteEdit(nonce, on: stamp)
        }
        guard let stream = eventStream, row.confirmsEditedThreadSend(thread: row.botId, nonce: nonce),
              recalledThreadSends.values.contains(where: { attempt in
                  attempt.thread.threadId == row.botId && attempt.retry.prior[nonce] != nil
                      && attempt.recalls.allSatisfy { matchesRecallScope($0, thread: attempt.thread) }
              }) else { return }
        threadSendEvidence[nonce] = .live(thread: row.botId, entryId: row.id, revision: row.rev,
                                          stamp: ThreadDraftStamp(stream: stream, epoch: threadHistoryEpoch))
        settleRecalledThreadReceipts()
    }

    private func uploadEditedFiles(_ nonce: String, thread: WorkThread, link: ThreadWriteLink,
                                   requireCurrent: @escaping @MainActor @Sendable () throws -> Void) async throws -> [String]? {
        do {
            return try await uploadOutgoing(nonce, botId: thread.botId, taskId: thread.taskId, expectedThreadId: thread.threadId,
                                            guarded: true, threadWriteLink: link.generation, with: link.client, beforeChunk: requireCurrent)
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
                                    link: ThreadWriteLink) async throws {
        recalledThreadSends[nonce]?.sentOn = link.draftStamp
        let reply = try await link.client.send(botId: thread.botId, text: local.data.text ?? "", clientNonce: nonce,
                                               attachments: attachments, taskId: thread.taskId, expectedThreadId: thread.threadId,
                                               guarded: true, threadWriteLink: link.generation)
        guard holdsThreadSend(local) else { return }
        recalledThreadSends[nonce]?.state = .reply(reply)
        if let stamp = acceptedDraftStamp { await settleRecalledThreadReceipt(nonce, on: stamp) }
    }

    private func failEditedWrite(_ local: Entry, thread: WorkThread, nonce: String, link: ThreadWriteLink, transferDraft: Bool) async {
        let currentLink = await stillHasThreadWriteGeneration(link)
        guard holdsThreadSend(local), let attempt = recalledThreadSends[nonce] else { return }
        if currentLink, holdsRecalledWriteScope(link, thread: thread, recalls: attempt.recalls) {
            if confirmAcceptedEditEvent(local, nonce: nonce, stamp: link.draftStamp) { return }
            if transferDraft { preserveRecalledComposer(attempt, nonce: nonce) }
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
        if attempt.retry.prior.keys.contains(where: { acceptedEditEvent($0, attempt: attempt, stamp: stamp) }) {
            return true
        }
        return switch attempt.state {
        case .writing: false
        case .reply: true
        case .failed, .restored:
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
            failEditedConfirmation(local, nonce: nonce)
            return
        }
        let generation: Int?
        do { generation = try await client.threadWriteGeneration() }
        catch { return }
        let link = ThreadWriteLink(client: client, stream: stamp.stream, epoch: stamp.epoch, generation: generation)
        guard acceptedDraftStamp == stamp, historyLinkGeneration == generation, recalledThreadSends[nonce] != nil else { return }
        guard holdsRecalledTarget(thread, recalls: attempt.recalls) else {
            failEditedConfirmation(local, nonce: nonce)
            return
        }
        if confirmAcceptedEditEvent(local, nonce: nonce, stamp: stamp) { return }
        guard case let .reply(reply) = attempt.state else { return }
        do {
            let row = try await checkedEditReply(reply, sentOn: attempt.sentOn, link: link, nonce: nonce, thread: thread)
            if attempt.sentOn != stamp {
                guard await stillHasThreadWriteGeneration(link) else { return }
            }
            guard holdsThreadSend(local), acceptedDraftStamp == stamp else { return }
            guard holdsRecalledWriteScope(link, thread: thread, recalls: attempt.recalls) else {
                failEditedConfirmation(local, nonce: nonce)
                return
            }
            if confirmAcceptedEditEvent(local, nonce: nonce, stamp: stamp) { return }
            if let row, matchesEditedReceiptId(row.id, nonce: nonce, attempt: attempt),
               acceptsEditedThreadReceipt(row, thread: thread.threadId, nonce: nonce) {
                if confirmRecalledThreadSend(local, nonce: nonce, on: stamp) { putThreadEntry(row, thread: thread.threadId) }
            } else {
                if let row, let current = recalledThreadSends[nonce], confirmedEditFailure([row], attempt: current) != nil {
                    rememberEditFailure(row, nonce: nonce, revision: max(row.rev, reply.rev))
                }
                if let row, row.data.removed == true, !threadEntryWasRemoved(row) {
                    receiveLiveThreadEntry(row, thread: thread.threadId)
                }
                failEditedConfirmation(local, nonce: nonce)
            }
        } catch is ThreadWriteLinkChanged {
            // The next accepted stream may still be able to verify the reply.
        } catch {
            guard await stillHasThreadWriteGeneration(link), acceptedDraftStamp == stamp, holdsThreadSend(local) else { return }
            failEditedConfirmation(local, nonce: nonce)
        }
    }

    private func checkedEditReply(_ reply: Entry, sentOn: ThreadDraftStamp?, link: ThreadWriteLink, nonce: String,
                                  thread: WorkThread) async throws -> Entry? {
        guard reply.matchesEditedThreadSend(thread: thread.threadId, nonce: nonce) else { return nil }
        if sentOn == link.draftStamp { return reply }
        let rows = try await link.client.history(botId: thread.threadId, beforeSeq: reply.seq + 1, limit: 1, threadWriteLink: link.generation)
        guard rows.count == 1, let row = rows.first, row.id == reply.id, row.seq == reply.seq,
              row.matchesEditedThreadSend(thread: thread.threadId, nonce: nonce) else { return nil }
        return row
    }

    private func confirmAcceptedEditEvent(_ local: Entry, nonce: String, stamp: ThreadDraftStamp) -> Bool {
        guard let attempt = recalledThreadSends[nonce],
              ([nonce] + attempt.retry.prior.keys).contains(where: { acceptedEditEvent($0, attempt: attempt, stamp: stamp) }) else { return false }
        return confirmRecalledThreadSend(local, nonce: nonce, on: stamp)
    }

    private func matchesEditedReceiptId(_ id: String, nonce: String, attempt: RecalledThreadSend) -> Bool {
        let known = nonce == attempt.retry.nonce ? attempt.retry.failure?.entryId : attempt.retry.prior[nonce]
        return known.map { $0 == id } ?? true
    }

    private func acceptedEditEvent(_ nonce: String, attempt: RecalledThreadSend, stamp: ThreadDraftStamp) -> Bool {
        let thread = attempt.thread.threadId
        guard case let .live(owner, id, _, observed) = threadSendEvidence[nonce], observed == stamp, owner == thread,
              matchesEditedReceiptId(id, nonce: nonce, attempt: attempt),
              let row = threadEntries[thread]?.first(where: { $0.id == id }),
              acceptsEditedThreadReceipt(row, thread: thread, nonce: nonce) else { return false }
        return true
    }

    private func acceptsEditedThreadReceipt(_ row: Entry, thread: String, nonce: String) -> Bool {
        guard row.confirmsEditedThreadSend(thread: thread, nonce: nonce),
              threadSendEvidence[nonce] != .removed, !threadEntryWasRemoved(row) else { return false }
        let newer = threadEntries[thread]?.first { $0.id == row.id && $0.rev > row.rev }
        return newer?.confirmsEditedThreadSend(thread: thread, nonce: nonce) ?? true
    }

    private func confirmRecalledThreadSend(_ local: Entry, nonce: String, on stamp: ThreadDraftStamp) -> Bool {
        guard acceptedDraftStamp == stamp, let attempt = recalledThreadSends[nonce],
              holdsRecalledTarget(attempt.thread, recalls: attempt.recalls),
              localThreadSend(nonce, thread: attempt.thread.threadId) != nil,
              confirmThreadSend(local, nonce: nonce) else { return false }
        if let sentOn = attempt.sentOn, sentOn.stream != stamp.stream { captureAnalytics(.threadEditSendRecoveredAfterReconnect) }
        return true
    }

    private func stillHasThreadWriteGeneration(_ link: ThreadWriteLink) async -> Bool {
        do { return try await link.client.threadWriteGeneration() == link.generation }
        catch { return false }
    }

    private func markEditedSendFailed(_ local: Entry, nonce: String) {
        guard recalledThreadSends[nonce] != nil, localThreadSend(nonce, thread: local.botId) != nil else { return }
        recalledThreadSends[nonce]?.state = .failed
        failThreadSend(local)
    }

    private func failEditedConfirmation(_ local: Entry, nonce: String) {
        guard let thread = recalledThreadSends[nonce]?.thread else { return }
        markEditedSendFailed(local, nonce: nonce)
        if isCurrentDraftTarget(thread) { blockRecalledWriteRetry() }
    }

    private func blockRecalledWriteRetry() {
        captureAnalytics(.restoredThreadDraftDeliveryBlocked)
        lastError = L10n.tr("Couldn't confirm the original message. Your message was kept.")
    }
}

private extension Entry {
    var isTerminalEditFailure: Bool {
        data.status == "failed" && data.removed != true && data.steering != true && data.planFeedbackSending != true
    }

    func matchesEditedThreadSend(thread: String, nonce: String) -> Bool {
        matchesThreadSend(thread: thread, nonce: nonce) && seq > 0 && seq < Int64.max
            && !id.isEmpty && !id.hasPrefix("local-") && !isToldToThread
    }

    func confirmsEditedThreadSend(thread: String, nonce: String) -> Bool {
        guard matchesEditedThreadSend(thread: thread, nonce: nonce), data.removed != true else { return false }
        switch data.status {
        case nil, "queued", "sent", "completed": return true // Older persisted messages can omit status.
        default: return false
        }
    }
}
