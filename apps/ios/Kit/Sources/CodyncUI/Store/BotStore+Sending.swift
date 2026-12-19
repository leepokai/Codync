import CodyncKit
import Foundation
import os

private let log = Logger(subsystem: "com.pokai.Codync", category: "BotStore")

extension BotStore {
    func composerDraft(for botId: String) -> String {
        composerDrafts[botId] ?? ""
    }

    func setComposerDraft(_ text: String, for botId: String) {
        guard !retired else { return }
        if text != composerDraft(for: botId) { noteRecalledDraftChange(botId) }
        if text.isEmpty {
            composerPasted[botId] = nil
        } else if let pasted = pastedInsertion(from: composerDrafts[botId] ?? "", to: text) {
            composerPasted[botId, default: []].append(pasted)
        }
        composerDrafts[botId] = text.isEmpty ? nil : text
        persistComposerDrafts()
        pruneEmptyDraftRecalls(botId)
    }

    /// Drafts saved before 2.20.1 were keyed `["<bot>",null]`; a thread's (`["<bot>","<root>"]`) is dropped.
    static func chatDrafts(_ saved: [String: String]) -> [String: String] {
        saved.reduce(into: [:]) { drafts, row in
            guard let old = try? JSONDecoder().decode([String?].self, from: Data(row.key.utf8)) else {
                drafts[row.key] = row.value
                return
            }
            if old.count == 2, let bot = old[0], old[1] == nil { drafts[bot] = row.value }
        }
    }

    func persistComposerDrafts() {
        storage.composerDrafts[computer.id] = composerDrafts.isEmpty ? nil : composerDrafts
    }

    /// The chat's draft, and the drafts of its artifacts (`artifactDraftKey`) and threads, files included.
    func removeComposerDrafts(for botId: String) {
        removeRecalledOutboxes(for: botId)
        let gone = { (key: String) in
            (key == botId || key.hasPrefix("\(botId)/"))
                && !self.hasHeldEdit(forDraftKey: key)
                && self.composerDraftRecalls[key]?.contains { $0.hostId != self.hostId || $0.computerId != self.computer.id } != true
        }
        composerDrafts = composerDrafts.filter { !gone($0.key) }
        persistComposerDrafts()
        removeComposerFiles(where: gone)
        removeDraftRecalls(where: gone)
    }

    /// An artifact viewer's message box keeps its own draft, apart from the chat's.
    static func artifactDraftKey(_ artifact: Artifact) -> String { "\(artifact.botId)/artifact/\(artifact.id)" }

    /// Transfer to the outbox now; an eventual acknowledgement must not erase a newer draft.
    /// `draft`: whose draft it is (the chat's when nil). `replyTo`: the chat message it quotes. `thread`: the task's
    /// thread it goes to instead of the chat.
    /// The draft's files go with it.
    @discardableResult
    func sendComposerDraft(to botId: String, draft key: String? = nil, replyTo: ReplyQuote? = nil,
                           thread: WorkThread? = nil) -> Bool {
        let key = key ?? botId
        guard !retired else { return false }
        if let thread, botId != thread.botId || key != thread.draftKey || threadDraftBusy(thread) { return false }
        let text = composerDraft(for: key)
        let files = composerFiles(for: key)
        guard !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || !files.isEmpty else { return false }
        let recalls = composerDraftRecalls[key] ?? []
        if !recalls.isEmpty || threadEditProofs[key] != nil {
            if let thread, !recalls.isEmpty {
                submitRecalledDraft(text, files: files, thread: thread, recalls: recalls)
            } else {
                blockRecalledDraft(.unconfirmed)
            }
            return false
        }
        let pasted = composerPasted[key] ?? []
        if let thread {
            guard isCurrentDraftTarget(thread) else { return false }
            send(text, to: thread, files: files)
        } else {
            send(text, to: botId, replyTo: replyTo, nonce: UUID().uuidString, files: files, pasted: pasted)
        }
        clearComposerDraft(key)
        return true
    }

    func clearComposerDraft(_ key: String) {
        setComposerDraft("", for: key)
        removeComposerFiles { $0 == key }
    }

    public func send(_ text: String, to botId: String, files: [OutgoingFile] = []) {
        send(text, to: botId, replyTo: nil, nonce: UUID().uuidString, files: files)
    }

    /// Said on voice call `call` (on-device or speech to text): the chat shows it in the call's conversation.
    public func send(_ text: String, to botId: String, call: String) {
        send(text, to: botId, replyTo: nil, nonce: UUID().uuidString, call: call)
    }

    @discardableResult
    func send(_ text: String, to botId: String, replyTo: ReplyQuote?, nonce: String, files: [OutgoingFile] = [],
              pasted: [String] = [], call: String? = nil) -> Task<SendProgress, Never>? {
        let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty || !files.isEmpty, !retired else { return nil }
        lastSentNonce = nonce
        var data = EntryData(text: trimmed, status: "sending", clientNonce: nonce)
        data.call = call
        data.pasted = pasted.isEmpty ? nil : pasted
        // Shown at once; the computer's own quote replaces it.
        data.replyTo = replyTo
        if !files.isEmpty {
            data.attachments = files.map { Attachment(id: $0.id.uuidString, name: $0.name, size: $0.byteCount) }
            outgoingFiles[nonce] = files
        }
        let local = Entry(
            id: "local-\(nonce)", seq: Int64.max, botId: botId, rev: 0, kind: "user",
            turn: 0, data: data, createdAt: Int64(Date.now.timeIntervalSince1970 * 1000), updatedAt: 0
        )
        upsert(local)
        storage.lastComputerId = computer.id
        if let bot = bots[botId] { onSent?(bot, .sending) }
        // The relay mailbox holds text only: files, and the call a message was said in, wait for the computer.
        if canQueue, files.isEmpty, call == nil, let remote = transport as? any RemoteTransport {
            return enqueue(remote, text: trimmed, botId: botId, replyTo: replyTo, nonce: nonce, pasted: pasted)
        }
        return deliver(trimmed, botId: botId, replyTo: replyTo, nonce: nonce, pasted: pasted, call: call)
    }

    private func deliver(_ text: String, botId: String, replyTo: ReplyQuote?, nonce: String, pasted: [String] = [],
                         call: String? = nil) -> Task<SendProgress, Never> {
        Task {
            do {
                // Safe to repeat: the computer skips a nonce it already has.
                let e = try await withLink(replay: true) { client in
                    let ids = try await self.uploadOutgoing(nonce, botId: botId, with: client)
                    try Task.checkCancellation()
                    return try await client.send(botId: botId, text: text, clientNonce: nonce, replyTo: replyTo?.id,
                                                 replyPart: replyTo?.selectedPart, attachments: ids, pasted: pasted, call: call)
                }
                outgoingFiles[nonce] = nil
                upsert(e)
                // Only once it arrived, so a resend counts once.
                if call == nil { onPromptSent() }
                if let bot = bots[botId] { onSent?(bot, .delivered) }
                return .delivered
            } catch {
                if outgoingFiles[nonce] != nil { lastError = "Couldn't send the files: \(error.localizedDescription)" }
                // With no relay holding it, a message waits here until the computer can be reached (`sendHeld`).
                let holds = computer.cloud == nil && (error as? HostError)?.isTransient == true
                markLocal(nonce: nonce, botId: botId, status: holds ? "held" : "failed")
                return holds ? .queued : .failed
            }
        }
    }

    /// The computer is offline: the message waits, sealed for it, in the relay mailbox.
    private func enqueue(_ remote: any RemoteTransport, text: String, botId: String, replyTo: ReplyQuote?, nonce: String,
                         pasted: [String]) -> Task<SendProgress, Never> {
        markLocal(nonce: nonce, botId: botId, status: "waiting")
        saveCache()
        return Task {
            defer { saveCache() }
            do {
                try Task.checkCancellation()
                try await remote.enqueue(botId: botId, text: text, clientNonce: nonce, replyTo: replyTo?.id,
                                         replyPart: replyTo?.selectedPart, pasted: pasted)
                onPromptSent()
                if let bot = bots[botId] { onSent?(bot, .queued) }
                return .queued
            } catch MailboxError.hostOnline {
                // Presence can race the stream state. Wait for the host's events channel
                // before trying the normal API, instead of turning that race into a failure.
                markLocal(nonce: nonce, botId: botId, status: "sending")
                return await deliverWhenOnline(text, botId: botId, replyTo: replyTo, nonce: nonce, pasted: pasted)
            } catch is CancellationError {
                // The shortcut that sent it was cancelled: the failed message says enough.
                markLocal(nonce: nonce, botId: botId, status: "failed")
                return .failed
            } catch {
                // A dropped relay link: the message's own "Failed to send" and Resend say enough.
                if (error as? HostError)?.isTransient != true { lastError = error.localizedDescription }
                markLocal(nonce: nonce, botId: botId, status: "failed")
                return .failed
            }
        }
    }

    private func deliverWhenOnline(_ text: String, botId: String, replyTo: ReplyQuote?, nonce: String, pasted: [String]) async -> SendProgress {
        let deadline = ContinuousClock.now + .seconds(30)
        while !retired, !Task.isCancelled, connection != .online, ContinuousClock.now < deadline {
            try? await Task.sleep(for: .milliseconds(200))
        }
        guard !retired, !Task.isCancelled else {
            markLocal(nonce: nonce, botId: botId, status: "failed")
            return .failed
        }
        guard connection == .online else {
            lastError = "The computer came online, but the message couldn't be sent. Retry it when the connection is ready."
            markLocal(nonce: nonce, botId: botId, status: "failed")
            saveCache()
            return .failed
        }
        let delivery = deliver(text, botId: botId, replyTo: replyTo, nonce: nonce, pasted: pasted)
        return await withTaskCancellationHandler {
            await delivery.value
        } onCancel: {
            delivery.cancel()
        }
    }

    /// Takes a waiting message back out of the mailbox, unless the computer already has it.
    public func cancelQueued(_ entry: Entry) {
        if computer.cloud == nil || entry.data.status == "held" {
            // No relay holds it: it only waits on this phone.
            discard(entry)
            if let bot = bots[entry.botId] { onSent?(bot, .cancelled) }
            saveCache()
            return
        }
        guard let nonce = entry.data.clientNonce, let remote = transport as? any RemoteTransport else { return }
        Task {
            switch await remote.cancelQueued(clientNonce: nonce) {
            case .cancelled:
                discard(entry)
                if let bot = bots[entry.botId] { onSent?(bot, .cancelled) }
            case .delivering:
                markLocal(nonce: nonce, botId: entry.botId, status: "delivering")
            case .unknown:
                lastError = "Couldn't take the message back. It may have been delivered already."
            }
            saveCache()
        }
    }

    func applyMailbox(_ event: MailboxEvent) {
        guard let entry = entries.values.lazy.flatMap({ $0 }).first(where: { $0.id == "local-\(event.nonce)" }) else { return }
        switch event {
        // The events stream's own copy replaces it (matched by clientNonce).
        case .delivered: markLocal(nonce: event.nonce, botId: entry.botId, status: "delivering")
        case .failed, .expired: markLocal(nonce: event.nonce, botId: entry.botId, status: "failed")
        }
        saveCache()
    }

    /// Messages the relay no longer holds were delivered, refused or expired while we were away.
    /// "Failed" is safe even if one was delivered: the events catch-up replaces it by clientNonce,
    /// and a resend reuses that nonce, so the computer never runs it twice.
    func reconcileQueued(_ remote: any RemoteTransport) async {
        let local = entries.values.flatMap { $0 }
        // What waits on this phone goes now, also when the computer has joined an account since. With no relay
        // now, what a relay held can't be asked about: it goes with the same nonce too.
        sendHeld(local.filter { $0.data.status == "held" || ($0.data.status == "waiting" && computer.cloud == nil) })
        let waiting = local.filter { $0.data.status == "waiting" }
        guard computer.cloud != nil, !waiting.isEmpty else { return }
        let relayItems: [QueuedItem]
        do {
            relayItems = try await remote.listQueued()
        } catch {
            log.debug("mailbox reconciliation deferred: \(error.localizedDescription)")
            return
        }
        let inRelay = Dictionary(relayItems.map { ($0.nonce, $0.state) }, uniquingKeysWith: { a, _ in a })
        guard !retired else { return }
        for e in waiting {
            guard let nonce = e.data.clientNonce else { continue }
            switch inRelay[nonce] {
            case "queued": break
            case .some: markLocal(nonce: nonce, botId: e.botId, status: "delivering")
            case nil: markLocal(nonce: nonce, botId: e.botId, status: "failed")
            }
        }
        saveCache()
    }

    /// The computer is back: what waited on this phone goes now, with the same nonces.
    private func sendHeld(_ held: [Entry]) {
        guard !held.isEmpty else { return }
        for entry in held.sorted(by: { $0.createdAt < $1.createdAt }) {
            if filesGone(entry), let nonce = entry.data.clientNonce {
                markLocal(nonce: nonce, botId: entry.botId, status: "failed")
            } else {
                retry(entry)
            }
        }
        saveCache()
    }

    /// Uploads the files kept for the message `nonce` (to the thread of `taskId` when given), each cached as sent: their
    /// upload ids, nil for a message without files.
    func uploadOutgoing(_ nonce: String, botId: String, taskId: String? = nil, expectedThreadId: String? = nil,
                        guarded: Bool = false, threadWriteLink: Int? = nil, with client: HostClient,
                        beforeChunk: (@MainActor @Sendable () throws -> Void)? = nil) async throws -> [String]? {
        guard let files = outgoingFiles[nonce] else { return nil }
        let ids = try await client.upload(botId: botId, taskId: taskId, expectedThreadId: expectedThreadId, files: files,
                                          guarded: guarded, threadWriteLink: threadWriteLink, beforeChunk: beforeChunk)
        // A recalled message's file stayed on the computer: this device may not have its bytes.
        for (id, file) in zip(ids, files) where !file.uploaded { Self.cacheAttachment(id, file.data) }
        return ids
    }

    /// A retry must have every attachment, even after reopening a saved thread edit.
    private func filesGone(_ entry: Entry) -> Bool {
        entry.data.attachments?.isEmpty == false && entry.data.clientNonce.flatMap { outgoingFiles[$0] } == nil
    }

    func filesForRetry(_ entry: Entry) -> [OutgoingFile]? {
        guard !filesGone(entry) else {
            lastError = "This message's files aren't on this device anymore. Delete it and attach them again."
            return nil
        }
        return entry.data.clientNonce.flatMap { outgoingFiles[$0] } ?? []
    }

    public func retry(_ entry: Entry, in thread: WorkThread? = nil) {
        if let thread { return resend(entry, to: thread) }
        guard let files = filesForRetry(entry), let text = entry.data.text, !text.isEmpty || !files.isEmpty else { return }
        entries[entry.botId]?.removeAll { $0.id == entry.id }
        // The same clientNonce: if the computer got it after all, it won't run twice (the host
        // skips a nonce it has). Every seal still takes a fresh encapsulation (§6.4).
        send(text, to: entry.botId, replyTo: entry.data.replyTo, nonce: entry.data.clientNonce ?? UUID().uuidString,
             files: files, pasted: entry.data.pasted ?? [], call: entry.data.call)
    }

    /// A sent file's bytes: on disk after the first fetch (sent files never change).
    public func attachmentData(_ file: Attachment, bot botId: String) async -> Data? {
        guard let url = Self.attachmentCache(file.id) else { return nil }
        if let data = try? Data(contentsOf: url) { return data }
        guard let client = live, let data = try? await client.readUpload(botId: botId, id: file.id) else { return nil }
        Self.cacheAttachment(file.id, data)
        return data
    }

    /// A file a bot shared, read whole and checked: on disk after the first fetch (shared files never change).
    public func sharedFileData(_ file: SharedFile, entryId: String) async -> Data? {
        guard let url = Self.attachmentCache(file.id) else { return nil }
        if let data = try? Data(contentsOf: url) { return data }
        guard let client = live, let data = try? await FileDownload().data(client: client, entryId: entryId, file: file) else { return nil }
        Self.cacheAttachment(file.id, data)
        return data
    }

    /// A sent file's bytes when this device has them (it sent or showed the file), without asking the computer.
    static func cachedAttachment(_ id: String) -> Data? {
        attachmentCache(id).flatMap { try? Data(contentsOf: $0) }
    }

    private static func attachmentCache(_ id: String) -> URL? {
        guard let uuid = UUID(uuidString: id) else { return nil }
        return URL.cachesDirectory.appending(path: "codync-attachments").appending(path: uuid.uuidString)
    }

    private static func cacheAttachment(_ id: String, _ data: Data) {
        guard let url = attachmentCache(id) else { return }
        try? FileManager.default.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
        try? data.write(to: url)
    }

    public func discard(_ entry: Entry, in thread: WorkThread? = nil) {
        if let nonce = entry.data.clientNonce {
            if let attempt = recalledThreadSends[nonce] {
                guard entry.id == Entry.localId(nonce), thread == attempt.thread else { return }
                releaseRecalledComposer(attempt)
            }
            outgoingFiles[nonce] = nil
        }
        if let thread { return dropThreadEntry(entry.id, thread: thread.threadId) }
        entries[entry.botId]?.removeAll { $0.id == entry.id }
        scheduleSave()
    }

    private func markLocal(nonce: String, botId: String, status: String) {
        guard var list = entries[botId], let i = list.firstIndex(where: { $0.id == "local-\(nonce)" }) else { return }
        list[i].data.status = status
        entries[botId] = list
        scheduleSave()
        if status == "failed", let bot = bots[botId] { onSent?(bot, .failed) }
    }
}
