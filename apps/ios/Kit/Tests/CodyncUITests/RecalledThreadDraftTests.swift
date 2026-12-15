import Foundation
import Testing
@testable import CodyncKit
@testable import CodyncUI

private let thread = WorkThread(botId: "b1", taskId: "task", threadId: "thread-1")
private let edited = "  Original with edits\n"
private let uploadId = "04d1783b-a6fa-4a6b-a1e7-9b962353ae3b"
private let recallReply = #"{"text":"Original","attachments":[{"id":"\#(uploadId)","name":"host.txt","size":3}]}"#
private let recalledEntryId = "original-entry"

private func originalRow(status: String = "queued", id: String = recalledEntryId, removed: Bool = false, rev: Int = 5) -> String {
    #"{"id":"\#(id)","seq":12,"botId":"thread-1","rev":\#(rev),"kind":"user","turn":1,"data":{"text":"Original","status":"\#(status)","removed":\#(removed),"clientNonce":"old"},"createdAt":1,"updatedAt":1}"#
}

private func editReceipt(_ nonce: String, id: String = "edited-entry", removed: Bool = false) -> String {
    #"{"id":"\#(id)","seq":14,"botId":"thread-1","rev":11,"kind":"user","turn":1,"data":{"text":"Original with edits","removed":\#(removed),"clientNonce":"\#(nonce)"},"createdAt":1,"updatedAt":1}"#
}

private func editWrites(_ fake: FakeRemote) async -> [String] {
    await fake.calls.filter { ["upload", "uploadToExpectedThread", "send", "sendToExpectedThread"].contains($0) }
}

private func threadRoster(rev: Int, threadId: String? = "thread-1") -> String {
    let work = threadId.map { #"[{"id":"task","title":"Fix login","status":"working","thread":"\#($0)","talk":true}]"# } ?? "[]"
    return #"{"type":"bot","bot":{"id":"b1","name":"Bot","rev":\#(rev),"work":\#(work)}}"#
}

@MainActor
private struct EditFixture {
    let storage: SharedStore.Context
    let suite: String
    let computer = randomComputer("Mac")
    let file = OutgoingFile(name: "local.txt", data: Data([1, 2, 3]))

    init() { (storage, suite) = context() }

    func open(_ fake: FakeRemote, rev: Int = 10) async throws -> BotStore {
        let store = BotStore(computer: computer, storage: storage) { _ in fake }
        store.setActive(true)
        try #require(await until { await fake.subscribed })
        await fake.emit(#"{"type":"hello","hostId":"h1","rev":\#(rev),"catchUp":1}"#)
        await fake.emit(threadRoster(rev: rev))
        try #require(await until { store.rosterIsCurrent && store.rev == rev })
        return store
    }

    func recall(in store: BotStore, on fake: FakeRemote) async throws {
        await fake.emit(#"{"type":"threadEntry","thread":"thread-1","entry":\#(originalRow())}"#)
        try #require(await until { store.threadEntries[thread.threadId]?.first?.id == recalledEntryId })
        let original = try #require(store.threadEntries[thread.threadId]?.first)
        await fake.setRecallAnswer(recallReply)
        store.recallQueued(original, in: thread)
        try #require(await until { store.lastRecall?.draftKey == thread.draftKey })
        store.setComposerDraft(edited, for: thread.draftKey)
        store.addComposerFiles([file], for: thread.draftKey)
        let folder = storage.draftFilesFolder(computer.id)
        try #require(await until {
            store.composerFiles(for: thread.draftKey).allSatisfy {
                FileManager.default.fileExists(atPath: folder.appending(path: $0.id.uuidString).path())
            }
        })
    }

    func restore(_ store: BotStore, on fake: FakeRemote, host: String = "h1", threadId: String? = "thread-1",
                 restoredRow: String? = nil) async throws {
        let epoch = store.threadHistoryEpoch
        await fake.set(.connecting)
        try #require(await until { store.live == nil })
        await fake.set(.ready(.direct))
        try #require(await until { await fake.eventSubscriptionCount == 2 })
        await fake.emit(#"{"type":"hello","hostId":"\#(host)","rev":5,"catchUp":0}"#)
        try #require(await until { await fake.eventSubscriptionCount == 3 })
        let catchUp = restoredRow == nil ? 1 : 2
        await fake.emit(#"{"type":"hello","hostId":"\#(host)","rev":5,"catchUp":\#(catchUp)}"#)
        try #require(await until { store.eventStream != nil && store.historyStream == nil && store.threadHistoryEpoch > epoch })
        #expect(!store.sendComposerDraft(to: thread.botId, draft: thread.draftKey, thread: thread))
        #expect(await fake.historyRequests.isEmpty)
        #expect(await fake.sent.isEmpty)
        store.lastError = nil
        await fake.emit(threadRoster(rev: 5, threadId: threadId))
        if let restoredRow {
            await fake.emit(#"{"type":"threadEntry","thread":"thread-1","entry":\#(restoredRow)}"#)
        }
        try #require(await until { store.rosterIsCurrent && store.hostId == host })
    }

    func expectKept(in store: BotStore) {
        #expect(store.composerDraft(for: thread.draftKey) == edited)
        let files = store.composerFiles(for: thread.draftKey)
        #expect(files.map { $0.id.uuidString.lowercased() } == [uploadId, file.id.uuidString.lowercased()])
        #expect(files.map(\.uploaded) == [true, false])
        #expect(files.last?.data == file.data)
    }

    func erase() {
        storage.erase()
        UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite)
    }
}

private enum RestoredOriginal: CaseIterable, Sendable {
    case queued, sent, absent, removed, inconclusive, malformedRecall, steerInProgress

    var rows: String {
        let row: String
        switch self {
        case .sent: row = originalRow(status: "sent")
        case .absent: row = originalRow(status: "sent", id: "unrelated-same-text")
        case .removed: row = originalRow(removed: true)
        case .inconclusive: return #"{"entries":[{}]}"#
        default: row = originalRow()
        }
        return #"{"entries":[\#(row)]}"#
    }
}

@MainActor @Test(arguments: RestoredOriginal.allCases)
private func restoredEditChecksTheOriginalBeforeSending(_ original: RestoredOriginal) async throws {
    let fixture = EditFixture()
    defer { fixture.erase() }
    let fake = FakeRemote(.ready(.direct))
    let store = try await fixture.open(fake)
    defer { store.retire() }
    try await fixture.recall(in: store, on: fake)
    let restoredRow = original == .queued ? originalRow() : nil
    try await fixture.restore(store, on: fake, restoredRow: restoredRow)
    if original == .malformedRecall { await fake.setRecallAnswer("{}") }
    if original == .steerInProgress { await fake.setRecallAnswer(#"{"refused":"sending"}"#) }

    await fake.holdHistory(1)
    #expect(!store.sendComposerDraft(to: thread.botId, draft: thread.draftKey, thread: thread))
    try #require(await until { await fake.historyRequests == [13] })
    let data = try #require(await fake.rawBodies["history"])
    let request = try #require(JSONSerialization.jsonObject(with: data) as? [String: Any])
    #expect(request["botId"] as? String == thread.threadId)
    #expect(request["limit"] as? Int == 1)
    #expect(await fake.sent.isEmpty)
    await fake.answerHistory(0, with: original.rows)
    try #require(await until { !store.submittingThreadDrafts.contains(thread.draftKey) })
    fixture.expectKept(in: store)
    #expect(store.lastError != nil)
    #expect(await fake.sent.isEmpty)
    let recaptured = original == .queued || original == .malformedRecall || original == .steerInProgress
    #expect(await fake.calls.filter { $0 == "recallQueued" }.count == (recaptured ? 2 : 1))
    #expect(await fake.bodies["recallQueued"]?["entryId"] == recalledEntryId)

    store.lastError = nil
    #expect(!store.sendComposerDraft(to: thread.botId, draft: thread.draftKey, thread: thread))
    try #require(await until { !store.submittingThreadDrafts.contains(thread.draftKey) })
    if original == .queued || original == .absent || original == .removed {
        #expect(await fake.sent == ["Original with edits"])
        let sendData = try #require(await fake.rawBodies["sendToExpectedThread"])
        let send = try #require(JSONSerialization.jsonObject(with: sendData) as? [String: Any])
        let files = try #require(send["attachments"] as? [String])
        #expect(files.count == 2)
        #expect(files.first == uploadId)
        #expect(send["expectedThreadId"] as? String == thread.threadId)
        #expect(send["clientNonce"] as? String != "old")
        #expect(store.composerDraft(for: thread.draftKey).isEmpty)
        #expect(store.composerFiles(for: thread.draftKey).isEmpty)
        #expect(fixture.storage.composerDraftRecalls[fixture.computer.id]?[thread.draftKey] == nil)
    } else {
        // The fixture's default empty page can only clear uncertainty for a subsequent deliberate Send.
        #expect(await fake.sent.isEmpty)
        fixture.expectKept(in: store)
    }
}

@MainActor @Test
func aReopenedEditDraftChecksItsOriginalAndKeepsHostFileReferences() async throws {
    let fixture = EditFixture()
    defer { fixture.erase() }
    let first = FakeRemote(.ready(.direct))
    let original = try await fixture.open(first)
    original.setComposerDraft("Ordinary chat draft", for: thread.botId)
    try await fixture.recall(in: original, on: first)
    original.retire()
    let saved = try #require(fixture.storage.composerDraftRecalls[fixture.computer.id]?[thread.draftKey]?.first)
    #expect(saved.entryId == recalledEntryId && saved.seq == 12)
    #expect(saved.hostId == "h1" && saved.computerId == fixture.computer.id && saved.thread == thread)
    let fileId = try #require(UUID(uuidString: uploadId))
    try FileManager.default.removeItem(at: fixture.storage.draftFilesFolder(fixture.computer.id).appending(path: fileId.uuidString))

    let fake = FakeRemote(.ready(.direct))
    let store = try await fixture.open(fake)
    defer { store.retire() }
    fixture.expectKept(in: store)
    #expect(store.composerDraft(for: thread.botId) == "Ordinary chat draft")
    await fake.holdHistory(1)
    #expect(!store.sendComposerDraft(to: thread.botId, draft: thread.draftKey, thread: thread))
    try #require(await until { await fake.historyRequests == [13] })
    await fake.answerHistory(0, with: RestoredOriginal.sent.rows)
    try #require(await until { store.lastError != nil })
    #expect(await fake.sent.isEmpty)
    #expect(await fake.calls.contains("recallQueued") == false)
    fixture.expectKept(in: store)
}

private enum ChangedEditTarget: CaseIterable, Sendable {
    case hostReplaced, threadMoved, threadMissing
}

@MainActor @Test(arguments: ChangedEditTarget.allCases)
private func aRestoredEditNeverChecksOrSendsForAnotherTarget(_ target: ChangedEditTarget) async throws {
    let fixture = EditFixture()
    defer { fixture.erase() }
    let fake = FakeRemote(.ready(.direct))
    let store = try await fixture.open(fake)
    defer { store.retire() }
    try await fixture.recall(in: store, on: fake)
    let host = target == .hostReplaced ? "replacement" : "h1"
    let threadId = target == .threadMissing ? nil : target == .threadMoved ? "thread-2" : "thread-1"
    try await fixture.restore(store, on: fake, host: host, threadId: threadId)
    let destination = WorkThread(botId: thread.botId, taskId: thread.taskId, threadId: threadId ?? thread.threadId)
    #expect(!store.sendComposerDraft(to: thread.botId, draft: thread.draftKey, thread: destination))
    #expect(store.lastError != nil)
    #expect(await fake.historyRequests.isEmpty)
    #expect(await fake.sent.isEmpty)
    #expect(await fake.calls.filter { $0 == "recallQueued" }.count == 1)
    fixture.expectKept(in: store)
}

@MainActor @Test(arguments: [false, true])
func aNewMirrorCannotUseAHistoryOrRecallReplyFromTheOldMirror(awaitingRecall: Bool) async throws {
    let fixture = EditFixture()
    defer { fixture.erase() }
    let fake = FakeRemote(.ready(.direct))
    let store = try await fixture.open(fake)
    defer { store.retire() }
    try await fixture.recall(in: store, on: fake)
    try await fixture.restore(store, on: fake)
    await fake.holdHistory(1)
    #expect(!store.sendComposerDraft(to: thread.botId, draft: thread.draftKey, thread: thread))
    try #require(await until { await fake.historyRequests == [13] })
    if awaitingRecall {
        await fake.holdNextRecall()
        await fake.answerHistory(0, with: RestoredOriginal.queued.rows)
        try #require(await until { await fake.hasHeldRecall })
    }
    let stream = store.historyStream
    await fake.endEvents()
    try #require(await until { await fake.subscribed })
    await fake.emit(#"{"type":"hello","hostId":"h1","rev":5,"catchUp":0}"#)
    try #require(await until { store.rosterIsCurrent && store.historyStream != stream })
    if awaitingRecall {
        await fake.answerRecall(.success(recallReply))
    } else {
        await fake.answerHistory(0, with: RestoredOriginal.queued.rows)
    }
    try #require(await until { !store.submittingThreadDrafts.contains(thread.draftKey) })
    #expect(await fake.calls.filter { $0 == "recallQueued" }.count == (awaitingRecall ? 2 : 1))
    #expect(await fake.sent.isEmpty)
    #expect(store.lastError != nil)
    fixture.expectKept(in: store)
}

@MainActor @Test
func aThreadMovedDuringAnEditUploadDoesNotSendOrConsumeTheDraft() async throws {
    let fixture = EditFixture()
    defer { fixture.erase() }
    let fake = FakeRemote(.ready(.direct))
    let store = try await fixture.open(fake)
    defer { store.retire() }
    try await fixture.recall(in: store, on: fake)
    await fake.holdNextThreadUpload()
    #expect(!store.sendComposerDraft(to: thread.botId, draft: thread.draftKey, thread: thread))
    try #require(await until { await fake.hasHeldThreadUpload })
    #expect(await fake.historyRequests.isEmpty)
    await fake.emit(threadRoster(rev: 11, threadId: "thread-2"))
    try #require(await until { store.rev == 11 })
    await fake.answerThreadUpload()
    try #require(await until { !store.submittingThreadDrafts.contains(thread.draftKey) })
    #expect(await fake.sent.isEmpty)
    #expect(store.lastError != nil)
    fixture.expectKept(in: store)
}

@MainActor @Test
func aFailedEditedSendTakesBackARequeuedOriginalBeforeASecondResend() async throws {
    let fixture = EditFixture()
    defer { fixture.erase() }
    let fake = FakeRemote(.ready(.direct))
    let store = try await fixture.open(fake)
    defer { store.retire() }
    try await fixture.recall(in: store, on: fake)
    await fake.fail("send", times: 1)
    #expect(!store.sendComposerDraft(to: thread.botId, draft: thread.draftKey, thread: thread))
    try #require(await until { store.threadEntries[thread.threadId]?.last?.data.status == "failed" })
    let failed = try #require(store.threadEntries[thread.threadId]?.last)
    let nonce = try #require(failed.data.clientNonce)
    try await fixture.restore(store, on: fake, restoredRow: originalRow())
    await fake.holdHistory(1)
    store.retry(failed, in: thread)
    try #require(await until { await fake.historyRequests == [13] })
    await fake.answerHistory(0, with: RestoredOriginal.queued.rows)
    try #require(await until { !store.submittingThreadDrafts.contains(thread.draftKey) })
    #expect(store.threadEntries[thread.threadId]?.last?.data.status == "failed")
    #expect(store.outgoingFiles[nonce]?.map(\.uploaded) == [true, false])
    #expect(store.lastError != nil)
    #expect(await fake.calls.filter { $0 == "recallQueued" }.count == 2)
    #expect(await editWrites(fake) == ["upload", "send"])
    store.retry(failed, in: thread)
    try #require(await until { store.localThreadSend(nonce, thread: thread.threadId) == nil })
    #expect(await fake.bodies["sendToExpectedThread"]?["clientNonce"] == nonce)
    #expect(await editWrites(fake) == ["upload", "send", "uploadToExpectedThread", "sendToExpectedThread"])
}

private enum EditReconnectReceipt: CaseIterable, Sendable {
    case sameHost, liveReceipt, newerText, newerFile, anotherHost, unverifiableHost, movedThread, wrongEntry, wrongNonce, missingReceipt, anotherStream
}

@MainActor @Test(arguments: EditReconnectReceipt.allCases)
private func anEditReplyWaitsForTheSameAcceptedThreadAndExactReceipt(_ result: EditReconnectReceipt) async throws {
    let fixture = EditFixture()
    defer { fixture.erase() }
    let fake = FakeRemote(.ready(.direct))
    let store = try await fixture.open(fake)
    defer { store.retire() }
    try await fixture.recall(in: store, on: fake)

    await fake.holdNextThreadSend()
    #expect(!store.sendComposerDraft(to: thread.botId, draft: thread.draftKey, thread: thread))
    try #require(await until { await fake.hasHeldThreadSend })
    let nonce = try #require(await fake.bodies["send"]?["clientNonce"])
    let receipt = editReceipt(nonce)
    let oldStream = try #require(store.historyStream)
    await fake.endEvents()
    try #require(await until { store.historyStream == nil })
    await fake.answerThreadSend(#"{"entry":\#(receipt)}"#)
    try #require(await until { !store.submittingThreadDrafts.contains(thread.draftKey) })
    #expect(store.localThreadSend(nonce, thread: thread.threadId)?.data.status == "sending")
    #expect(store.outgoingFiles[nonce]?.last?.data == fixture.file.data)
    fixture.expectKept(in: store)
    #expect(!store.sendComposerDraft(to: thread.botId, draft: thread.draftKey, thread: thread))

    let newerFile = OutgoingFile(name: "new.txt", data: Data([4]))
    if result == .newerText {
        store.setComposerDraft("Typed during reconnect", for: thread.draftKey)
    }
    if result == .newerFile {
        store.addComposerFiles([newerFile], for: thread.draftKey)
    }
    await fake.holdHistory(1)
    try #require(await until { await fake.subscribed })
    let host = result == .anotherHost ? "other" : result == .unverifiableHost ? "" : "h1"
    await fake.emit(#"{"type":"hello","hostId":"\#(host)","rev":11,"catchUp":1}"#)
    try #require(await until { store.eventStream != nil && store.historyStream == nil })
    #expect(await fake.historyRequests.isEmpty)
    await fake.emit(threadRoster(rev: 11, threadId: result == .movedThread ? "thread-2" : thread.threadId))
    try #require(await until { store.rosterIsCurrent && store.historyStream != oldStream })
    if result == .anotherHost || result == .unverifiableHost || result == .movedThread {
        try #require(await until { store.localThreadSend(nonce, thread: thread.threadId)?.data.status == "failed" })
        // Even an exact nonce in an event cannot vouch for this attempted write from this scope.
        await fake.emit(#"{"type":"threadEntry","thread":"thread-1","entry":\#(receipt)}"#)
        await fake.emit(threadRoster(rev: 12, threadId: result == .movedThread ? "thread-2" : thread.threadId))
        try #require(await until { store.rev == 12 })
        #expect(await fake.historyRequests.isEmpty)
        let failed = try #require(store.localThreadSend(nonce, thread: thread.threadId))
        store.retry(failed, in: thread)
        #expect(store.localThreadSend(nonce, thread: thread.threadId)?.data.status == "failed")
    } else {
        try #require(await until { await fake.historyRequests == [15] })
        #expect(!store.sendComposerDraft(to: thread.botId, draft: thread.draftKey, thread: thread))
        switch result {
        case .liveReceipt:
            let liveReceipt = receipt.replacingOccurrences(of: #""rev":11"#, with: #""rev":12"#)
            await fake.emit(#"{"type":"threadEntry","thread":"thread-1","entry":\#(liveReceipt)}"#)
            try #require(await until { store.rev == 12 })
            await fake.answerHistory(0, with: #"{"entries":[]}"#)
        case .missingReceipt: await fake.answerHistory(0, with: #"{"entries":[]}"#)
        case .wrongEntry: await fake.answerHistory(0, with: #"{"entries":[\#(editReceipt(nonce, id: "other-entry"))]}"#)
        case .wrongNonce: await fake.answerHistory(0, with: #"{"entries":[\#(editReceipt("other-nonce"))]}"#)
        case .anotherStream:
            let checkingStream = store.historyStream
            await fake.endEvents()
            try #require(await until { await fake.subscribed })
            await fake.emit(#"{"type":"hello","hostId":"h1","rev":11,"catchUp":0}"#)
            try #require(await until { store.rosterIsCurrent && store.historyStream != checkingStream })
            await fake.holdHistory(1)
            await fake.answerHistory(0, with: #"{"entries":[\#(receipt)]}"#)
            try #require(await until { await fake.historyRequests == [15, 15] })
            fixture.expectKept(in: store)
            await fake.answerHistory(1, with: #"{"entries":[]}"#)
        default: await fake.answerHistory(0, with: #"{"entries":[\#(receipt)]}"#)
        }
    }

    if result == .sameHost || result == .liveReceipt || result == .newerText || result == .newerFile {
        try #require(await until { store.localThreadSend(nonce, thread: thread.threadId) == nil })
        #expect(store.outgoingFiles[nonce] == nil)
        #expect(store.threadEntries[thread.threadId]?.filter { $0.data.clientNonce == nonce }.map(\.id) == ["edited-entry"])
        if result == .newerText {
            #expect(store.composerDraft(for: thread.draftKey) == "Typed during reconnect")
            #expect(store.composerFiles(for: thread.draftKey).last?.id == fixture.file.id)
        } else if result == .newerFile {
            #expect(store.composerDraft(for: thread.draftKey) == edited)
            #expect(store.composerFiles(for: thread.draftKey).map(\.id).suffix(2) == [fixture.file.id, newerFile.id])
        } else {
            #expect(store.composerDraft(for: thread.draftKey).isEmpty)
            #expect(store.composerFiles(for: thread.draftKey).isEmpty)
        }
    } else {
        try #require(await until { store.localThreadSend(nonce, thread: thread.threadId)?.data.status == "failed" })
        fixture.expectKept(in: store)
        #expect(store.outgoingFiles[nonce]?.last?.data == fixture.file.data)
        #expect(store.visibleThreadEntries(in: thread.threadId, fetched: []).contains { $0.id == Entry.localId(nonce) })
        #expect(!store.sendComposerDraft(to: thread.botId, draft: thread.draftKey, thread: thread))
    }
    #expect(await editWrites(fake) == ["upload", "send"])
}

@MainActor @Test(arguments: [false, true], [false, true])
func timedOutEditResendsAfterRecheckingTheOriginalWithNonceProof(removed: Bool, duringReconnect: Bool) async throws {
    let fixture = EditFixture()
    defer { fixture.erase() }
    let fake = FakeRemote(.ready(.direct))
    let store = try await fixture.open(fake)
    defer { store.retire() }
    try await fixture.recall(in: store, on: fake)
    await fake.holdNextThreadSend()
    #expect(!store.sendComposerDraft(to: thread.botId, draft: thread.draftKey, thread: thread))
    try #require(await until { await fake.hasHeldThreadSend })
    let nonce = try #require(await fake.bodies["send"]?["clientNonce"])
    let epoch = store.threadHistoryEpoch
    let stream = store.historyStream
    if duringReconnect {
        await fake.endEvents()
        try #require(await until { store.historyStream == nil })
    }
    await fake.answerThreadSend(.failure(.unreachable))
    try #require(await until {
        !store.submittingThreadDrafts.contains(thread.draftKey)
            && store.localThreadSend(nonce, thread: thread.threadId)?.data.status == "failed"
    })
    let failed = try #require(store.localThreadSend(nonce, thread: thread.threadId))
    if duringReconnect {
        fixture.expectKept(in: store)
    } else {
        #expect(store.composerDraft(for: thread.draftKey).isEmpty)
        #expect(store.composerFiles(for: thread.draftKey).isEmpty)
    }
    #expect(store.outgoingFiles[nonce]?.last?.data == fixture.file.data)
    store.setComposerDraft("New typing", for: thread.draftKey)
    #expect(!store.sendComposerDraft(to: thread.botId, draft: thread.draftKey, thread: thread))

    if !duringReconnect { await fake.endEvents() }
    try #require(await until { await fake.subscribed })
    await fake.emit(#"{"type":"hello","hostId":"h1","rev":10,"catchUp":0}"#)
    try #require(await until { store.rosterIsCurrent && store.historyStream != stream })
    #expect(store.threadHistoryEpoch == epoch)
    #expect(await editWrites(fake) == ["upload", "send"])
    if removed {
        await fake.emit(#"{"type":"threadEntry","thread":"thread-1","entry":\#(editReceipt(nonce, removed: true))}"#)
        try #require(await until { store.rev == 11 })
    }

    await fake.holdHistory(1)
    store.retry(failed, in: thread)
    store.retry(failed, in: thread)
    try #require(await until { await fake.historyRequests == [13] })
    #expect(await editWrites(fake) == ["upload", "send"])
    await fake.answerHistory(0, with: #"{"entries":[\#(originalRow(removed: true, rev: 11))]}"#)
    try #require(await until { store.localThreadSend(nonce, thread: thread.threadId) == nil
        && !store.submittingThreadDrafts.contains(thread.draftKey) })
    let retriedNonce = try #require(await fake.bodies["sendToExpectedThread"]?["clientNonce"])
    #expect((retriedNonce != nonce) == removed)
    #expect(await fake.bodies["sendToExpectedThread"]?["expectedThreadId"] == thread.threadId)
    #expect(await editWrites(fake) == ["upload", "send", "uploadToExpectedThread", "sendToExpectedThread"])
    #expect(store.outgoingFiles[nonce] == nil && store.outgoingFiles[retriedNonce] == nil)
    #expect(store.composerDraft(for: thread.draftKey) == "New typing")
}

private enum OlderEdit: CaseIterable, Sendable {
    case fresh, restoredWithLocalFile, restoredWithHostFile
}

@MainActor @Test(arguments: OlderEdit.allCases)
private func onlyFreshUninterruptedEditsUseOriginalMethodsOnOlderHosts(_ mode: OlderEdit) async throws {
    let fixture = EditFixture()
    defer { fixture.erase() }
    let fake = FakeRemote(.ready(.direct))
    await fake.setHello(#"{"hostId":"h1","name":"Mac","version":"2.59.1","os":"macos","backends":[],"rev":0}"#)
    await fake.refuse("uploadToExpectedThread", "unknown method", status: 404)
    await fake.refuse("sendToExpectedThread", "unknown method", status: 404)
    let store = try await fixture.open(fake)
    defer { store.retire() }
    try await fixture.recall(in: store, on: fake)
    let restored = mode != .fresh
    if mode == .restoredWithHostFile { store.removeComposerFile(fixture.file.id, for: thread.draftKey) }
    let fileIDs = store.composerFiles(for: thread.draftKey).map(\.id)
    if restored {
        try await fixture.restore(store, on: fake)
        await fake.holdHistory(1)
        #expect(!store.sendComposerDraft(to: thread.botId, draft: thread.draftKey, thread: thread))
        try #require(await until { await fake.historyRequests == [13] })
        await fake.answerHistory(0, with: RestoredOriginal.removed.rows)
        try #require(await until { !store.submittingThreadDrafts.contains(thread.draftKey) })
    }
    #expect(!store.sendComposerDraft(to: thread.botId, draft: thread.draftKey, thread: thread))
    try #require(await until { !store.submittingThreadDrafts.contains(thread.draftKey) })
    if restored {
        let guarded = mode == .restoredWithHostFile ? "sendToExpectedThread" : "uploadToExpectedThread"
        #expect(await editWrites(fake) == [guarded])
        #expect(store.lastError != nil)
        #expect(store.composerDraft(for: thread.draftKey) == edited)
        #expect(store.composerFiles(for: thread.draftKey).map(\.id) == fileIDs)
    } else {
        #expect(await editWrites(fake) == ["upload", "send"])
        #expect(await fake.bodies["send"]?["expectedThreadId"] == thread.threadId)
        let upload = try #require(await fake.rawBodies["upload"])
        let body = try #require(JSONSerialization.jsonObject(with: upload) as? [String: Any])
        #expect(body["taskId"] as? String == thread.taskId)
        #expect(body["expectedThreadId"] as? String == thread.threadId)
        #expect(store.composerDraft(for: thread.draftKey).isEmpty)
    }
}
