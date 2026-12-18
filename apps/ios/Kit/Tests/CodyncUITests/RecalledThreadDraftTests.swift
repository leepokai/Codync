import Foundation
import Observation
import Testing
@testable import CodyncKit
@testable import CodyncUI

private let thread = WorkThread(botId: "b1", taskId: "task", threadId: "thread-1")
private let edited = "  Original with edits\n"
private let uploadId = "04d1783b-a6fa-4a6b-a1e7-9b962353ae3b"
private let recalledAttachment = #"{"id":"\#(uploadId)","name":"host.txt","size":3}"#
private let recallReply = #"{"text":"Original","attachments":[\#(recalledAttachment)]}"#
private let recalledEntryId = "original-entry"

private func originalRow(status: String = "queued", id: String = recalledEntryId, removed: Bool = false, rev: Int = 5,
                         withAttachment: Bool = false) -> String {
    let files = withAttachment ? #","attachments":[\#(recalledAttachment)]"# : ""
    return #"{"id":"\#(id)","seq":12,"botId":"thread-1","rev":\#(rev),"kind":"user","turn":1,"data":{"text":"Original","status":"\#(status)","removed":\#(removed),"clientNonce":"old"\#(files)},"createdAt":1,"updatedAt":1}"#
}

private func editReceipt(_ nonce: String, id: String = "edited-entry", removed: Bool = false, status: String? = nil,
                         seq: Int = 14, rev: Int = 11, planFeedback: Bool = false) -> String {
    let field = status.map { #","status":"\#($0)""# } ?? ""
    let feedback = planFeedback ? #","planFeedback":{"botId":"b1","taskId":"task"}"# : ""
    return #"{"id":"\#(id)","seq":\#(seq),"botId":"thread-1","rev":\#(rev),"kind":"user","turn":1,"data":{"text":"Original with edits","removed":\#(removed),"clientNonce":"\#(nonce)"\#(field)\#(feedback)},"createdAt":1,"updatedAt":1}"#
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

    func open(_ fake: FakeRemote, rev: Int = 10, host: String = "h1", threadId: String = thread.threadId,
              computer: Computer? = nil,
              capture: @escaping @MainActor (AnalyticsEvent) -> Void = { _ in }) async throws -> BotStore {
        let store = BotStore(computer: computer ?? self.computer, storage: storage, captureAnalytics: capture) { _ in fake }
        store.setActive(true)
        try #require(await until { await fake.subscribed })
        await fake.emit(#"{"type":"hello","hostId":"\#(host)","rev":\#(rev),"catchUp":1}"#)
        await fake.emit(threadRoster(rev: rev, threadId: threadId))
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

private enum KeptRecallFile: CaseIterable, Sendable {
    case original, emptyWhileAwaitingReplacement, changedSnapshot, transientReadFailure, truncatedUpload

    var bytes: Data { self == .emptyWhileAwaitingReplacement ? Data() : Data([4, 5, 6]) }
}

@MainActor @Test(arguments: KeptRecallFile.allCases)
private func aConfirmedRecallFromAnotherDeviceStaysInDraftKeptAfterTheTaskMoves(_ result: KeptRecallFile) async throws {
    let fixture = EditFixture()
    defer { fixture.erase() }
    let fake = FakeRemote(.ready(.direct))
    let store = try await fixture.open(fake)
    defer { if !store.retired { store.retire() } }
    let replacement = WorkThread(botId: thread.botId, taskId: thread.taskId, threadId: "thread-2")
    let text = "  Original text\n\n🙂\n "
    let quote = ReplyQuote(id: "quoted", author: "b1", text: "Quoted excerpt", artifact: "doc", part: true)
    let encodedQuote = String(decoding: try JSONEncoder().encode(quote), as: UTF8.self)
    let encodedText = String(decoding: try JSONEncoder().encode(text), as: UTF8.self)
    let bytes = result.bytes
    let upload = recalledAttachment.replacingOccurrences(of: #""size":3"#, with: #""size":\#(bytes.count)"#)
    let row = originalRow(withAttachment: true).replacingOccurrences(of: recalledAttachment, with: upload)
    await fake.emit(#"{"type":"threadEntry","thread":"thread-1","entry":\#(row)}"#)
    try #require(await until { store.threadEntries[thread.threadId]?.first?.id == recalledEntryId })
    let original = try #require(store.threadEntries[thread.threadId]?.first)
    #expect(original.data.clientNonce == "old")
    #expect(store.localThreadSend("old", thread: thread.threadId) == nil)
    #expect(store.outgoingFiles.isEmpty)

    await fake.holdNextRecall()
    store.recallQueued(original, in: thread)
    try #require(await until { await fake.hasHeldRecall })
    defer { Task { await fake.answerRecall(.failure(.unreachable)) } }
    #expect(await fake.bodies["recallQueuedForEdit"]?["botId"] == thread.botId)
    #expect(await fake.bodies["recallQueuedForEdit"]?["entryId"] == original.id)
    #expect(await fake.bodies["recallQueuedForEdit"]?["expectedThreadId"] == thread.threadId)
    #expect(await fake.bodies["recallQueuedForEdit"]?["taskId"] == thread.taskId)
    let tombstone = originalRow(status: "cancelled", removed: true, rev: 11)
        .replacingOccurrences(of: #""removed":true"#, with: #""removed":true,"recalled":1710000000000"#)
    await fake.emit(#"{"type":"threadEntry","thread":"thread-1","entry":\#(tombstone)}"#)
    let awaitingReplacement = result == .emptyWhileAwaitingReplacement
    if awaitingReplacement {
        await fake.emit(#"{"type":"bot","bot":{"id":"b1","name":"Bot","rev":12,"work":[]}}"#)
        try #require(await until { store.rev == 12 && store.currentDraftTask(thread) == nil })
    } else {
        await fake.emit(threadRoster(rev: 12, threadId: replacement.threadId))
        try #require(await until { store.rev == 12 && store.isCurrentDraftTarget(replacement) })
    }
    let replacementFile = OutgoingFile(name: "host.txt", data: bytes.isEmpty ? Data() : fixture.file.data)
    store.setComposerDraft("Replacement typing", for: replacement.draftKey)
    store.addComposerFiles([replacementFile], for: replacement.draftKey)
    let localCopy = fixture.storage.draftFilesFolder(fixture.computer.id).appending(path: replacementFile.id.uuidString)
    try #require(await until { FileManager.default.fileExists(atPath: localCopy.path()) })
    let readReply = #"{"data":"\#(bytes.base64EncodedString())","size":\#(bytes.count)}"#
    let truncated = Data(bytes.dropLast())
    let truncatedReply = #"{"data":"\#(truncated.base64EncodedString())","size":\#(bytes.count)}"#
    await fake.setReadUpload(result == .truncatedUpload ? truncatedReply : readReply)
    if result == .transientReadFailure { await fake.fail("readUpload", times: 1) }
    let answer = #"{"text":\#(encodedText),"attachments":[\#(upload)],"replyTo":\#(encodedQuote)}"#
    await fake.answerRecall(.success(answer))
    try #require(await until { store.answering[original.id] == nil })

    if awaitingReplacement {
        await fake.emit(threadRoster(rev: 13, threadId: replacement.threadId))
        try #require(await until { store.rev == 13 && store.isCurrentDraftTarget(replacement) })
    }

    let kept = try #require(store.movedThreadEdits(for: replacement).first)
    #expect(store.composerDraftRecalls[kept.id]?.first?.thread == thread)
    #expect(kept.original == thread && kept.text == text && kept.entry.seq == original.seq)
    #expect(kept.entry.data.replyTo == quote)
    #expect(store.lastRecall == nil && store.lastError == nil)
    #expect(store.recalledThreadSends.isEmpty)
    #expect(store.outgoingFiles.isEmpty)
    #expect(store.composerDraft(for: replacement.draftKey) == "Replacement typing")
    #expect(store.composerFiles(for: replacement.draftKey).map(\.id) == [replacementFile.id])
    #expect(await fake.calls.filter { $0 == "recallQueuedForEdit" } == ["recallQueuedForEdit"])
    let read = try #require(await fake.bodies["readUpload"])
    #expect(read["botId"] == thread.threadId && read["uploadId"] == uploadId)
    #expect(await fake.calls.filter { $0 == "readUpload" }.count == 1)
    #expect(await editWrites(fake).isEmpty)
    let folder = fixture.storage.draftFilesFolder(fixture.computer.id)
    let copy = fixture.storage.composerDraftFiles[fixture.computer.id]?[kept.id]?.first.map { saved in
        #expect(saved.id.uuidString.lowercased() != uploadId)
        return folder.appending(path: saved.id.uuidString)
    }
    if result == .transientReadFailure || result == .truncatedUpload {
        #expect(copy == nil)
    } else {
        let snapshot = try #require(copy)
        #expect(try Data(contentsOf: snapshot) == bytes)
    }
    store.retire()

    let reopenedHost = FakeRemote(.ready(.direct))
    await reopenedHost.refuse("readUpload", "unknown upload", status: 404)
    let reopened = try await fixture.open(reopenedHost, rev: 13, threadId: replacement.threadId)
    defer { if !reopened.retired { reopened.retire() } }
    let drafts = reopened.movedThreadEdits(for: replacement)
    #expect(drafts.map(\.id) == [kept.id])
    let draft = try #require(drafts.first)
    #expect(draft.original == thread && draft.text == text)
    #expect(draft.entry.data.replyTo == quote)
    #expect(draft.entry.data.attachments == [Attachment(id: uploadId, name: "host.txt", size: Int64(bytes.count))])
    let file = try #require(draft.files.first)
    #expect(draft.files.count == 1)
    #expect(file.uploaded && file.data.isEmpty)
    #expect(file.id.uuidString.lowercased() == uploadId)
    #expect(reopened.composerDraft(for: replacement.draftKey) == "Replacement typing")
    #expect(reopened.composerFiles(for: replacement.draftKey).map(\.data) == [replacementFile.data])
    #expect(reopened.threadEntries[thread.threadId]?.contains { $0.id.hasPrefix("local-") } != true)
    #expect(reopened.recalledThreadSends.isEmpty)
    #expect(!reopened.threadDraftBusy(replacement))
    #expect(reopened.movedThreadEdits(for: thread).isEmpty)
    let otherTask = WorkThread(botId: thread.botId, taskId: "other", threadId: replacement.threadId)
    await reopenedHost.emit(#"""
        {"type":"bot","bot":{"id":"b1","name":"Bot","rev":14,"work":[
            {"id":"task","title":"Fix login","status":"working","thread":"thread-2","talk":true},
            {"id":"other","title":"Another task","status":"working","thread":"thread-2","talk":true}
        ]}}
        """#)
    try #require(await until { reopened.isCurrentDraftTarget(otherTask) })
    #expect(reopened.movedThreadEdits(for: otherTask).isEmpty)
    reopened.discardMovedThreadEdit(draft.id, for: otherTask)

    if result == .changedSnapshot {
        let snapshot = try #require(copy)
        try Data([7, 8, 9]).write(to: snapshot, options: .atomic)
    }
    if result == .changedSnapshot || result == .transientReadFailure || result == .truncatedUpload {
        if result == .truncatedUpload {
            await reopenedHost.refuse("readUpload", nil)
            await reopenedHost.setReadUpload(#"{"data":"\#(truncated.base64EncodedString())","size":\#(truncated.count)}"#)
            await #expect(throws: FileDownloadError.invalidChunk) {
                try await reopened.movedThreadEditFile(file.id, edit: draft.id, for: replacement)
            }
        } else {
            await #expect(throws: HostError.http(404, "unknown upload")) {
                try await reopened.movedThreadEditFile(file.id, edit: draft.id, for: replacement)
            }
            await reopenedHost.refuse("readUpload", nil)
        }
        #expect(reopened.movedThreadEdits(for: replacement).map(\.id) == [draft.id])
        await reopenedHost.setReadUpload(readReply)
        #expect(try await reopened.movedThreadEditFile(file.id, edit: draft.id, for: replacement) == bytes)
        let fallback = try #require(await reopenedHost.bodies["readUpload"])
        #expect(fallback["botId"] == thread.threadId && fallback["uploadId"] == uploadId)
    } else {
        #expect(try await reopened.movedThreadEditFile(file.id, edit: draft.id, for: replacement) == bytes)
        #expect(await reopenedHost.calls.contains("readUpload") == false)
    }
    #expect(await editWrites(reopenedHost).isEmpty)
    #expect(!(await reopenedHost.calls).contains("recallQueuedForEdit"))
    reopened.retire()

    let other = try await fixture.open(FakeRemote(.ready(.direct)), rev: 13,
                                       threadId: replacement.threadId, computer: randomComputer("Other Mac"))
    #expect(other.movedThreadEdits(for: replacement).isEmpty)
    other.retire()
    let sameHost = try await fixture.open(FakeRemote(.ready(.direct)), rev: 15)
    defer { sameHost.retire() }
    #expect(sameHost.movedThreadEdits(for: thread).map(\.id) == [draft.id])
    #expect(sameHost.composerDraft(for: thread.draftKey) == "Replacement typing")
    if awaitingReplacement {
        sameHost.removeRecalledOutboxes(for: thread.botId)
    } else {
        sameHost.discardMovedThreadEdit(draft.id, for: thread)
    }
    #expect(sameHost.movedThreadEdits(for: thread).isEmpty)
    #expect(fixture.storage.composerDraftRecalls[fixture.computer.id] == nil)
    #expect(fixture.storage.composerDrafts[fixture.computer.id] == [thread.draftKey: "Replacement typing"])
    #expect(fixture.storage.composerDraftFiles[fixture.computer.id]?[kept.id] == nil)
    if let copy { #expect(await until { !FileManager.default.fileExists(atPath: copy.path()) }) }
    #expect(try Data(contentsOf: localCopy) == replacementFile.data)
}

@MainActor @Test(arguments: [false, true])
func forgettingAComputerClearsMovedRecallText(withIndexedRecalls: Bool) throws {
    let fixture = EditFixture()
    defer { fixture.erase() }
    let storage = fixture.storage
    let computer = fixture.computer
    let other = randomComputer("Other Mac")
    let savedPrefix = "/recalled-thread-send/moved-recall/"
    let legacyKey = savedPrefix + UUID().uuidString
    let indexedKey = savedPrefix + UUID().uuidString
    let ordinaryDrafts = [thread.botId: "Keep typing"]

    func saveDrafts(on computer: Computer, indexed: Bool) throws {
        let recall = ThreadDraftRecall(computerId: computer.id, hostId: "h1", thread: thread, entryId: recalledEntryId, seq: 12)
        let source = String(decoding: try JSONEncoder().encode(recall), as: UTF8.self)
        var drafts = ordinaryDrafts
        for key in indexed ? [legacyKey, indexedKey] : [legacyKey] {
            drafts[key] = #"{"source":\#(source),"entry":\#(originalRow(id: key))}"#
        }
        if indexed {
            drafts[thread.draftKey] = "Indexed edit"
            storage.composerDraftRecalls[computer.id] = [indexedKey: [recall], thread.draftKey: [recall]]
        }
        storage.composerDrafts[computer.id] = drafts
    }

    storage.computers = [computer, other]
    try saveDrafts(on: computer, indexed: withIndexedRecalls)
    try saveDrafts(on: other, indexed: true)
    let otherDrafts = storage.composerDrafts[other.id]
    let otherRecalls = storage.composerDraftRecalls[other.id]
    let account = AccountStore(storage: storage, cloud: nil) { computer in
        BotStore(computer: computer, storage: storage) { _ in FakeRemote(.ready(.direct)) }
    }
    defer { account.retire() }

    account.forget(computer.id)

    #expect(storage.composerDrafts[computer.id] == ordinaryDrafts)
    #expect(storage.composerDraftRecalls[computer.id] == nil)
    #expect(storage.composerDrafts[other.id] == otherDrafts)
    #expect(storage.composerDraftRecalls[other.id] == otherRecalls)
}

private enum UnconfirmedMovedRecall: CaseIterable, Sendable {
    case refused, missingAttachments, missingOriginalFile, invalidUpload, oldEpoch, differentHost

    var answer: String {
        switch self {
        case .refused: #"{"refused":"sent","text":"Original","attachments":[]}"#
        case .missingAttachments: #"{"text":"Original"}"#
        case .missingOriginalFile: #"{"text":"Original","attachments":[]}"#
        case .invalidUpload: #"{"text":"Original","attachments":[{"id":"not-a-uuid","name":"file","size":3}]}"#
        case .oldEpoch, .differentHost: recallReply
        }
    }
}

@MainActor @Test(arguments: UnconfirmedMovedRecall.allCases)
private func anUnconfirmedRecallAfterATaskMoveDoesNotCreateADraft(_ result: UnconfirmedMovedRecall) async throws {
    let fixture = EditFixture()
    defer { fixture.erase() }
    let fake = FakeRemote(.ready(.direct))
    let store = try await fixture.open(fake)
    defer { store.retire() }
    let replacement = WorkThread(botId: thread.botId, taskId: thread.taskId, threadId: "thread-2")
    let original = originalRow(withAttachment: result == .missingOriginalFile)
    await fake.emit(#"{"type":"threadEntry","thread":"thread-1","entry":\#(original)}"#)
    try #require(await until { store.threadEntries[thread.threadId]?.first?.id == recalledEntryId })
    let row = try #require(store.threadEntries[thread.threadId]?.first)
    await fake.holdNextRecall()
    store.recallQueued(row, in: thread)
    try #require(await until { await fake.hasHeldRecall })
    defer { Task { await fake.answerRecall(.failure(.unreachable)) } }
    if result == .oldEpoch || result == .differentHost {
        try await fixture.restore(store, on: fake, host: result == .differentHost ? "h2" : "h1", threadId: replacement.threadId)
    } else {
        await fake.emit(threadRoster(rev: 11, threadId: replacement.threadId))
    }
    try #require(await until { store.isCurrentDraftTarget(replacement) })
    store.setComposerDraft("Keep typing", for: replacement.draftKey)
    await fake.answerRecall(.success(result.answer))
    try #require(await until { store.answering[row.id] == nil })
    #expect(store.lastRecall == nil)
    #expect(store.movedThreadEdits(for: replacement).isEmpty)
    #expect(store.composerDraftRecalls.isEmpty)
    #expect(fixture.storage.composerDrafts[fixture.computer.id] == [replacement.draftKey: "Keep typing"])
    #expect(await fake.calls.filter { $0 == "recallQueuedForEdit" } == ["recallQueuedForEdit"])
    #expect(await editWrites(fake).isEmpty)
}

private enum RestoredOriginal: CaseIterable, Sendable {
    case queued, sent, absent, removed, inconclusive, malformedRecall, steerInProgress, unsupportedRecall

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
    if original == .unsupportedRecall { await fake.refuse("recallQueuedForEdit", "unknown method", status: 404) }

    await fake.holdHistory(1)
    #expect(!store.sendComposerDraft(to: thread.botId, draft: thread.draftKey, thread: thread))
    try #require(await until { await fake.historyRequests == [13] })
    let data = try #require(await fake.rawBodies["history"])
    let request = try #require(JSONSerialization.jsonObject(with: data) as? [String: Any])
    #expect(request["botId"] as? String == thread.threadId)
    #expect(request["limit"] as? Int == 1)
    #expect(await fake.sent.isEmpty)
    await fake.answerHistory(0, with: original.rows)
    try #require(await until { !store.submittingThreadDrafts.contains(thread) })
    fixture.expectKept(in: store)
    #expect(store.lastError != nil)
    #expect(await fake.sent.isEmpty)
    let recaptured = [.queued, .malformedRecall, .steerInProgress, .unsupportedRecall].contains(original)
    #expect(await fake.calls.filter { $0 == "recallQueuedForEdit" }.count == (recaptured ? 2 : 1))
    #expect(await fake.bodies["recallQueuedForEdit"]?["entryId"] == recalledEntryId)
    #expect(await fake.bodies["recallQueuedForEdit"]?["expectedThreadId"] == thread.threadId)
    #expect(!(await fake.calls).contains("recallQueued"))
    if original == .unsupportedRecall {
        #expect(store.lastError == L10n.tr(UpdateNeededText.how(os: store.hello?.os)))
        #expect(await editWrites(fake).isEmpty)
        return
    }

    store.lastError = nil
    #expect(!store.sendComposerDraft(to: thread.botId, draft: thread.draftKey, thread: thread))
    try #require(await until { !store.submittingThreadDrafts.contains(thread) })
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
    #expect(await fake.calls.contains("recallQueuedForEdit") == false)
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
    #expect(await fake.calls.filter { $0 == "recallQueuedForEdit" }.count == 1)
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
    try #require(await until { !store.submittingThreadDrafts.contains(thread) })
    #expect(await fake.calls.filter { $0 == "recallQueuedForEdit" }.count == (awaitingRecall ? 2 : 1))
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
    try #require(await until { !store.submittingThreadDrafts.contains(thread) })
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
    await fake.fail("sendToExpectedThread", times: 1)
    #expect(!store.sendComposerDraft(to: thread.botId, draft: thread.draftKey, thread: thread))
    try #require(await until { store.threadEntries[thread.threadId]?.last?.data.status == "failed" })
    let failed = try #require(store.threadEntries[thread.threadId]?.last)
    let nonce = try #require(failed.data.clientNonce)
    try await fixture.restore(store, on: fake, restoredRow: originalRow())
    await fake.holdHistory(1)
    store.retry(failed, in: thread)
    try #require(await until { await fake.historyRequests == [13] })
    await fake.answerHistory(0, with: RestoredOriginal.queued.rows)
    try #require(await until { !store.submittingThreadDrafts.contains(thread) })
    #expect(store.threadEntries[thread.threadId]?.last?.data.status == "failed")
    #expect(store.outgoingFiles[nonce]?.map(\.uploaded) == [true, false])
    #expect(store.lastError != nil)
    #expect(await fake.calls.filter { $0 == "recallQueuedForEdit" }.count == 2)
    #expect(await editWrites(fake) == ["uploadToExpectedThread", "sendToExpectedThread"])
    store.retry(failed, in: thread)
    try #require(await until { store.localThreadSend(nonce, thread: thread.threadId) == nil })
    #expect(await fake.bodies["sendToExpectedThread"]?["clientNonce"] == nonce)
    #expect(await editWrites(fake) == ["uploadToExpectedThread", "sendToExpectedThread", "uploadToExpectedThread", "sendToExpectedThread"])
}

private enum EditReconnectReceipt: CaseIterable, Sendable {
    case sameHost, liveReceipt, eventBeforeReply, eventBeforeTimeout, timeoutBeforeEvent, newerText, newerFile
    case anotherHost, unverifiableHost, movedThread, wrongEntry, wrongNonce, missingReceipt, failedReceipt, anotherStream
}

@MainActor @Test(arguments: EditReconnectReceipt.allCases)
private func anEditReplyWaitsForTheSameAcceptedThreadAndExactReceipt(_ result: EditReconnectReceipt) async throws {
    let fixture = EditFixture()
    defer { fixture.erase() }
    let fake = FakeRemote(.ready(.direct))
    var events: [AnalyticsEvent] = []
    let store = try await fixture.open(fake) { events.append($0) }
    defer { store.retire() }
    try await fixture.recall(in: store, on: fake)

    await fake.holdNextThreadSend()
    #expect(!store.sendComposerDraft(to: thread.botId, draft: thread.draftKey, thread: thread))
    try #require(await until { await fake.hasHeldThreadSend })
    let nonce = try #require(await fake.bodies["sendToExpectedThread"]?["clientNonce"])
    let receipt = editReceipt(nonce)
    let oldStream = try #require(store.historyStream)
    await fake.endEvents()
    try #require(await until { store.historyStream == nil })
    let awaitsEvent = result == .eventBeforeReply || result == .eventBeforeTimeout
    if !awaitsEvent {
        if result == .timeoutBeforeEvent { await fake.answerThreadSend(.failure(.unreachable)) }
        else { await fake.answerThreadSend(#"{"entry":\#(receipt)}"#) }
        try #require(await until { !store.submittingThreadDrafts.contains(thread) })
    }
    #expect(store.localThreadSend(nonce, thread: thread.threadId)?.data.status == (result == .timeoutBeforeEvent ? "failed" : "sending"))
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
    } else if awaitsEvent || result == .timeoutBeforeEvent {
        await fake.emit(#"{"type":"threadEntry","thread":"thread-1","entry":\#(receipt)}"#)
        try #require(await until { store.threadEntries[thread.threadId]?.contains { $0.id == "edited-entry" } == true })
        if awaitsEvent {
            #expect(store.localThreadSend(nonce, thread: thread.threadId) != nil)
            #expect(events.isEmpty)
            if result == .eventBeforeTimeout { await fake.answerThreadSend(.failure(.unreachable)) }
            else { await fake.answerThreadSend(#"{"entry":\#(receipt)}"#) }
        }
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
        case .failedReceipt: await fake.answerHistory(0, with: #"{"entries":[\#(editReceipt(nonce, status: "failed"))]}"#)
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

    let confirmed = [.sameHost, .liveReceipt, .eventBeforeReply, .eventBeforeTimeout, .timeoutBeforeEvent, .newerText, .newerFile].contains(result)
    if confirmed {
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
        if result == .movedThread {
            #expect(store.composerDraft(for: thread.draftKey).isEmpty)
            #expect(store.recalledThreadSends[nonce]?.thread == thread)
        } else {
            fixture.expectKept(in: store)
        }
        #expect(store.outgoingFiles[nonce]?.last?.data == fixture.file.data)
        #expect(store.visibleThreadEntries(in: thread.threadId, fetched: []).contains { $0.id == Entry.localId(nonce) })
        #expect(!store.sendComposerDraft(to: thread.botId, draft: thread.draftKey, thread: thread))
    }
    if confirmed {
        let replay = receipt.replacingOccurrences(of: #""rev":11"#, with: #""rev":13"#)
        await fake.emit(#"{"type":"threadEntry","thread":"thread-1","entry":\#(replay)}"#)
        try #require(await until { store.rev == 13 })
    }
    #expect(events.filter { $0 == .threadEditSendRecoveredAfterReconnect }.count == (confirmed ? 1 : 0))
    #expect(!events.contains(.threadRecallRecoveredAfterReconnect))
    #expect(await editWrites(fake) == ["uploadToExpectedThread", "sendToExpectedThread"])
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
    let nonce = try #require(await fake.bodies["sendToExpectedThread"]?["clientNonce"])
    let epoch = store.threadHistoryEpoch
    let stream = store.historyStream
    if duringReconnect {
        await fake.endEvents()
        try #require(await until { store.historyStream == nil })
    }
    await fake.answerThreadSend(.failure(.unreachable))
    try #require(await until {
        !store.submittingThreadDrafts.contains(thread)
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
    #expect(await editWrites(fake) == ["uploadToExpectedThread", "sendToExpectedThread"])
    if removed {
        await fake.emit(#"{"type":"threadEntry","thread":"thread-1","entry":\#(editReceipt(nonce, removed: true))}"#)
        try #require(await until { store.rev == 11 })
    }

    await fake.holdHistory(1)
    store.retry(failed, in: thread)
    store.retry(failed, in: thread)
    try #require(await until { await fake.historyRequests == [13] })
    #expect(await editWrites(fake) == ["uploadToExpectedThread", "sendToExpectedThread"])
    await fake.answerHistory(0, with: #"{"entries":[\#(originalRow(removed: true, rev: 11))]}"#)
    try #require(await until { store.localThreadSend(nonce, thread: thread.threadId) == nil
        && !store.submittingThreadDrafts.contains(thread) })
    let retriedNonce = try #require(await fake.bodies["sendToExpectedThread"]?["clientNonce"])
    #expect((retriedNonce != nonce) == removed)
    #expect(await fake.bodies["sendToExpectedThread"]?["expectedThreadId"] == thread.threadId)
    #expect(await editWrites(fake) == ["uploadToExpectedThread", "sendToExpectedThread", "uploadToExpectedThread", "sendToExpectedThread"])
    #expect(store.outgoingFiles[nonce] == nil && store.outgoingFiles[retriedNonce] == nil)
    #expect(store.composerDraft(for: thread.draftKey) == "New typing")
}

@MainActor @Test(arguments: [false, true])
func explicitEditRetryRotatesOnlyAfterConfirmedHostFailureAndRollsBackIfNotWritten(notWritten: Bool) async throws {
    let fixture = EditFixture()
    defer { fixture.erase() }
    let fake = FakeRemote(.ready(.direct))
    let store = try await fixture.open(fake)
    defer { store.retire() }
    try await fixture.recall(in: store, on: fake)
    await fake.holdNextThreadSend()
    #expect(!store.sendComposerDraft(to: thread.botId, draft: thread.draftKey, thread: thread))
    try #require(await until { await fake.hasHeldThreadSend })
    let old = try #require(await fake.bodies["sendToExpectedThread"]?["clientNonce"])
    let failed = editReceipt(old, status: "failed")
    await fake.answerThreadSend(#"{"entry":\#(failed)}"#)
    try #require(await until {
        !store.submittingThreadDrafts.contains(thread) && store.localThreadSend(old, thread: thread.threadId)?.data.status == "failed"
    })
    #expect(await fake.sent.count == 1)
    store.setComposerDraft("New typing", for: thread.draftKey)
    await fake.setThreadEntries(#"{"entries":[\#(failed)]}"#)
    await fake.holdNextThreadSend()
    store.retry(try #require(store.localThreadSend(old, thread: thread.threadId)), in: thread)
    try #require(await until { await fake.hasHeldThreadSend })
    let fresh = try #require(await fake.bodies["sendToExpectedThread"]?["clientNonce"])
    let saved = try #require(fixture.storage.threadEditRetries[fixture.computer.id]?.values.first)
    #expect(fresh != old && saved.nonce == fresh && saved.prior == [old: "edited-entry"])
    #expect(store.outgoingFiles[fresh]?.last?.data == fixture.file.data)
    let body = try #require(await fake.rawBodies["sendToExpectedThread"])
    let request = try #require(JSONSerialization.jsonObject(with: body) as? [String: Any])
    #expect(request["expectedThreadId"] as? String == thread.threadId)
    #expect((request["attachments"] as? [String])?.count == 2)
    #expect(store.composerDraft(for: thread.draftKey) == "New typing")
    if notWritten {
        await fake.refuseThreadSendBeforeWrite()
        try #require(await until { !store.submittingThreadDrafts.contains(thread) })
        #expect(store.localThreadSend(old, thread: thread.threadId)?.data.status == "failed")
        #expect(store.outgoingFiles[old]?.last?.data == fixture.file.data)
        #expect(fixture.storage.threadEditRetries[fixture.computer.id]?.values.first?.nonce == old)
        #expect(fixture.storage.threadEditRetries[fixture.computer.id]?.values.first?.prior.isEmpty == true)
    } else {
        await fake.answerThreadSend(#"{"entry":\#(editReceipt(fresh, id: "new-entry", status: "queued", rev: 12))}"#)
        try #require(await until { !store.threadDraftBusy(thread) })
        #expect(store.outgoingFiles[fresh] == nil)
        #expect(fixture.storage.threadEditRetries[fixture.computer.id]?.isEmpty == true)
    }
    #expect(store.composerDraft(for: thread.draftKey) == "New typing")
}

private enum UnprovenEditFailure: CaseIterable, Sendable { case missing, stale, uncertain, fallback, unacceptedStream }

@MainActor @Test(arguments: UnprovenEditFailure.allCases)
private func editedRetryDoesNotRotateForMissingStaleOrUnacceptedFailure(_ evidence: UnprovenEditFailure) async throws {
    let fixture = EditFixture()
    defer { fixture.erase() }
    let fake = FakeRemote(.ready(.direct))
    let store = try await fixture.open(fake)
    defer { store.retire() }
    try await fixture.recall(in: store, on: fake)
    await fake.holdNextThreadSend()
    #expect(!store.sendComposerDraft(to: thread.botId, draft: thread.draftKey, thread: thread))
    try #require(await until { await fake.hasHeldThreadSend })
    let nonce = try #require(await fake.bodies["sendToExpectedThread"]?["clientNonce"])
    await fake.answerThreadSend(.failure(.unreachable))
    try #require(await until { !store.submittingThreadDrafts.contains(thread) })
    if evidence == .stale {
        let latest = editReceipt(nonce, status: "failed", rev: 12)
        await fake.emit(#"{"type":"threadEntry","thread":"thread-1","entry":\#(latest)}"#)
    }
    let row = editReceipt(nonce, status: evidence == .uncertain ? "pending" : "failed", planFeedback: evidence == .fallback)
    let page = evidence == .missing ? #"{"entries":[]}"# : #"{"entries":[\#(row)]}"#
    await fake.setThreadEntries(page)
    if evidence == .unacceptedStream { await fake.holdNextThreadEntries() }
    var didStartRetry = false
    try #require(await until {
        guard evidence != .stale || store.rev == 12,
              !store.checkingRecalledThreadReplies.contains(nonce),
              let failed = store.localThreadSend(nonce, thread: thread.threadId) else { return false }
        store.retry(failed, in: thread)
        didStartRetry = store.submittingThreadDrafts.contains(thread)
        return true
    })
    try #require(didStartRetry)
    if evidence == .unacceptedStream {
        try #require(await until { await fake.hasHeldThreadEntries })
        await fake.endEvents()
        try #require(await until { store.acceptedDraftStamp == nil })
        await fake.answerThreadEntries(page)
    }
    try #require(await until { !store.submittingThreadDrafts.contains(thread) })
    #expect(await fake.sent.count == (evidence == .unacceptedStream ? 1 : 2))
    #expect(await fake.bodies["sendToExpectedThread"]?["clientNonce"] == nonce)
}

@MainActor @Test(arguments: [true, false])
func reopenedEditRecoversPriorNonceFromRecentOrExactHistoryWithoutResending(recent: Bool) async throws {
    let fixture = EditFixture()
    defer { fixture.erase() }
    let first = FakeRemote(.ready(.direct))
    let store = try await fixture.open(first)
    defer { if !store.retired { store.retire() } }
    try await fixture.recall(in: store, on: first)
    await first.holdNextThreadSend()
    #expect(!store.sendComposerDraft(to: thread.botId, draft: thread.draftKey, thread: thread))
    try #require(await until { await first.hasHeldThreadSend })
    let old = try #require(await first.bodies["sendToExpectedThread"]?["clientNonce"])
    await first.emit(threadRoster(rev: 12).replacingOccurrences(of: #""status":"working""#, with: #""status":"failed","endedAt":2"#))
    try #require(await until { store.rev == 12 })
    let failure = editReceipt(old, status: "failed", rev: 12, planFeedback: true)
    await first.answerThreadSend(#"{"entry":\#(failure)}"#)
    try #require(await until { !store.submittingThreadDrafts.contains(thread) })
    await first.setThreadEntries(#"{"entries":[\#(failure)]}"#)
    await first.holdNextThreadSend()
    store.retry(try #require(store.localThreadSend(old, thread: thread.threadId)), in: thread)
    try #require(await until { await first.hasHeldThreadSend })
    let fresh = try #require(await first.bodies["sendToExpectedThread"]?["clientNonce"])
    #expect(fresh != old)
    await first.answerThreadSend(.failure(.unreachable))
    try #require(await until { !store.submittingThreadDrafts.contains(thread) })
    store.setComposerDraft("New typing", for: thread.draftKey)
    store.retire()

    let fake = FakeRemote(.ready(.direct))
    let reopened = try await fixture.open(fake, rev: 12)
    defer { reopened.retire() }
    #expect(reopened.outgoingFiles[fresh]?.last?.data == fixture.file.data)
    #expect(await fake.sent.isEmpty)
    let found = editReceipt(old, status: "queued", rev: 11)
    let page = #"{"entries":[\#(found)]}"#
    if recent { await fake.setThreadEntries(page) } else { await fake.holdHistory(1) }
    reopened.retry(try #require(reopened.localThreadSend(fresh, thread: thread.threadId)), in: thread)
    if !recent {
        try #require(await until { await fake.historyRequests == [-1] })
        #expect(await fake.bodies["history"]?["entryId"] == "edited-entry")
        #expect(await fake.bodies["history"]?["botId"] == thread.threadId)
        await fake.answerHistory(0, with: page)
    }
    try #require(await until { !reopened.threadDraftBusy(thread) })
    #expect(await editWrites(fake).isEmpty)
    #expect(reopened.composerDraft(for: thread.draftKey) == "New typing")
}

@MainActor @Test(arguments: [false, true])
func aReplacementComposerSendsIndependentlyOfTheOriginalThreadsUncertainEdit(relaunch: Bool) async throws {
    let fixture = EditFixture()
    defer { fixture.erase() }
    let fake = FakeRemote(.ready(.direct))
    let store = try await fixture.open(fake)
    defer { store.retire() }
    try await fixture.recall(in: store, on: fake)
    await fake.holdNextThreadSend()
    #expect(!store.sendComposerDraft(to: thread.botId, draft: thread.draftKey, thread: thread))
    try #require(await until { await fake.hasHeldThreadSend })
    let oldNonce = try #require(await fake.bodies["sendToExpectedThread"]?["clientNonce"])
    #expect(store.threadDraftBusy(thread))
    #expect(!store.sendComposerDraft(to: thread.botId, draft: thread.draftKey, thread: thread))

    let replacement = WorkThread(botId: thread.botId, taskId: thread.taskId, threadId: "thread-2")
    #expect(replacement.draftKey == thread.draftKey)
    await fake.emit(threadRoster(rev: 11, threadId: replacement.threadId))
    try #require(await until { store.rev == 11 })
    #expect(store.threadDraftBusy(thread))
    #expect(!store.threadDraftBusy(replacement))
    #expect(store.composerDraft(for: replacement.draftKey).isEmpty)
    #expect(store.composerFiles(for: replacement.draftKey).isEmpty)
    #expect(store.recalledThreadSends[oldNonce]?.thread == thread)
    #expect(store.outgoingFiles[oldNonce]?.last?.data == fixture.file.data)
    #expect(store.localThreadSend(oldNonce, thread: thread.threadId)?.data.clientNonce == oldNonce)

    store.setComposerDraft("New message", for: replacement.draftKey)
    #expect(store.sendComposerDraft(to: replacement.botId, draft: replacement.draftKey, thread: replacement))
    try #require(await until { await fake.sent == ["Original with edits", "New message"] })
    let replacementCall = try #require(await fake.bodies["send"])
    #expect(replacementCall["expectedThreadId"] == replacement.threadId)
    #expect(replacementCall["clientNonce"] != oldNonce)
    let replacementData = try #require(await fake.rawBodies["send"])
    let replacementBody = try #require(JSONSerialization.jsonObject(with: replacementData) as? [String: Any])
    #expect(replacementBody["attachments"] == nil)
    let nextFile = OutgoingFile(name: "new.txt", data: Data([4]))
    store.setComposerDraft("Next message", for: replacement.draftKey)
    store.addComposerFiles([nextFile], for: replacement.draftKey)

    if relaunch {
        let nextCopy = fixture.storage.draftFilesFolder(fixture.computer.id).appending(path: nextFile.id.uuidString)
        try #require(await until { FileManager.default.fileExists(atPath: nextCopy.path()) })
        store.retire()
        await fake.answerThreadSend(.failure(.unreachable))
        let reopenedHost = FakeRemote(.ready(.direct))
        let reopened = BotStore(computer: fixture.computer, storage: fixture.storage) { _ in reopenedHost }
        defer { reopened.retire() }
        let recovered = try #require(reopened.localThreadSend(oldNonce, thread: thread.threadId))
        #expect(recovered.data.status == "failed")
        #expect(recovered.data.clientNonce == oldNonce)
        #expect(recovered.data.text == "Original with edits")
        #expect(reopened.recalledThreadSends[oldNonce]?.thread == thread)
        #expect(reopened.outgoingFiles[oldNonce]?.map { $0.id.uuidString.lowercased() } == [uploadId, fixture.file.id.uuidString.lowercased()])
        #expect(reopened.outgoingFiles[oldNonce]?.map(\.uploaded) == [true, false])
        #expect(reopened.outgoingFiles[oldNonce]?.last?.data == fixture.file.data)
        #expect(reopened.composerDraft(for: replacement.draftKey) == "Next message")
        #expect(reopened.composerFiles(for: replacement.draftKey).map(\.id) == [nextFile.id])
        #expect(!reopened.threadDraftBusy(replacement))
        reopened.setActive(true)
        try #require(await until { await reopenedHost.subscribed })
        await reopenedHost.emit(#"{"type":"hello","hostId":"h1","rev":11,"catchUp":1}"#)
        await reopenedHost.emit(threadRoster(rev: 11, threadId: replacement.threadId))
        try #require(await until { reopened.acceptedDraftStamp != nil })
        reopened.retry(recovered, in: replacement)
        #expect(reopened.localThreadSend(oldNonce, thread: replacement.threadId) == nil)
        let draft = try #require(reopened.movedThreadEdits(for: replacement).first)
        #expect(draft.original == thread)
        #expect(draft.text == edited)
        #expect(draft.files.map(\.name) == ["host.txt", "local.txt"])
        #expect(try await reopened.movedThreadEditFile(fixture.file.id, edit: draft.id, for: replacement) == fixture.file.data)
        await reopenedHost.setReadUpload(#"{"data":"BAUG","size":3}"#)
        let hostFile = try #require(draft.files.first)
        #expect(try await reopened.movedThreadEditFile(hostFile.id, edit: draft.id, for: replacement) == Data([4, 5, 6]))
        let read = try #require(await reopenedHost.rawBodies["readUpload"])
        let request = try #require(JSONSerialization.jsonObject(with: read) as? [String: Any])
        #expect(request["botId"] as? String == thread.threadId)
        #expect((request["uploadId"] as? String)?.lowercased() == uploadId)
        var otherBot = replacement
        otherBot.botId = "b2"
        #expect(reopened.movedThreadEdits(for: otherBot).isEmpty)
        reopened.discardMovedThreadEdit(draft.id, for: otherBot)
        #expect(reopened.localThreadSend(oldNonce, thread: thread.threadId) != nil)
        #expect(await editWrites(reopenedHost).isEmpty)
        reopened.discardMovedThreadEdit(draft.id, for: replacement)
        #expect(reopened.movedThreadEdits(for: replacement).isEmpty)
        #expect(await editWrites(reopenedHost).isEmpty)
        let reopenedAgain = BotStore(computer: fixture.computer, storage: fixture.storage) { _ in reopenedHost }
        defer { reopenedAgain.retire() }
        #expect(reopenedAgain.localThreadSend(oldNonce, thread: thread.threadId) == nil)
        #expect(reopenedAgain.composerDraft(for: replacement.draftKey) == "Next message")
        return
    }

    await fake.answerThreadSend(#"{"entry":\#(editReceipt(oldNonce))}"#)
    try #require(await until { store.localThreadSend(oldNonce, thread: thread.threadId)?.data.status == "failed" })
    let held = try #require(store.localThreadSend(oldNonce, thread: thread.threadId))
    store.retry(held, in: replacement)
    #expect(store.localThreadSend(oldNonce, thread: thread.threadId)?.data.clientNonce == oldNonce)
    #expect(store.threadDraftBusy(thread))
    #expect(!store.threadDraftBusy(replacement))
    #expect(store.lastError == nil)
    let draft = try #require(store.movedThreadEdits(for: replacement).first)
    #expect(draft.original == thread && draft.text == edited)
    store.discardMovedThreadEdit(draft.id, for: replacement)
    #expect(store.localThreadSend(oldNonce, thread: thread.threadId) == nil)
    #expect(store.composerDraft(for: replacement.draftKey) == "Next message")
    #expect(store.composerFiles(for: replacement.draftKey).map(\.id) == [nextFile.id])
    #expect(await editWrites(fake) == ["uploadToExpectedThread", "sendToExpectedThread", "send"])
}

@MainActor @Test(arguments: [false, true], [false, true])
func reopeningBeforeTheFirstEditReplyRecoversItsNonceFromHistory(newerText: Bool, newerFiles: Bool) async throws {
    let fixture = EditFixture()
    defer { fixture.erase() }
    let first = FakeRemote(.ready(.direct))
    let store = try await fixture.open(first)
    defer { if !store.retired { store.retire() } }
    try await fixture.recall(in: store, on: first)
    await first.holdNextThreadSend()
    #expect(!store.sendComposerDraft(to: thread.botId, draft: thread.draftKey, thread: thread))
    try #require(await until { await first.hasHeldThreadSend })
    let nonce = try #require(await first.bodies["sendToExpectedThread"]?["clientNonce"])
    defer { Task { await first.answerThreadSend(#"{"entry":\#(editReceipt(nonce, status: "queued"))}"#) } }
    let nextFile = OutgoingFile(name: "next.txt", data: Data([9]))
    if newerText { store.setComposerDraft("Newer typing", for: thread.draftKey) }
    if newerFiles {
        store.removeComposerFile(fixture.file.id, for: thread.draftKey)
        store.addComposerFiles([nextFile], for: thread.draftKey)
        let copy = fixture.storage.draftFilesFolder(fixture.computer.id).appending(path: nextFile.id.uuidString)
        try #require(await until { FileManager.default.fileExists(atPath: copy.path()) })
    }
    #expect(store.localThreadSend(nonce, thread: thread.threadId)?.data.status == "sending")
    store.retire()

    let fake = FakeRemote(.ready(.direct))
    let reopened = try await fixture.open(fake, rev: 11)
    defer { reopened.retire() }
    let kept = try #require(reopened.localThreadSend(nonce, thread: thread.threadId))
    #expect(kept.data.status == "failed")
    #expect(reopened.recalledThreadSends[nonce]?.thread == thread)
    #expect(reopened.recalledThreadSends[nonce]?.recalls.first?.hostId == "h1")
    #expect(reopened.outgoingFiles[nonce]?.map(\.name) == ["host.txt", "local.txt"])
    #expect(reopened.outgoingFiles[nonce]?.last?.data == fixture.file.data)

    await fake.setThreadEntries(#"{"entries":[\#(editReceipt(nonce, status: "queued"))]}"#)
    let rows = try await reopened.fetchThreadEntries(thread.botId, thread: thread.threadId)
    #expect(reopened.visibleThreadEntries(in: thread.threadId, fetched: rows).map(\.id) == ["edited-entry"])
    #expect(reopened.localThreadSend(nonce, thread: thread.threadId) == nil)
    #expect(!reopened.threadDraftBusy(thread))
    #expect(await editWrites(fake).isEmpty)
    #expect(reopened.composerDraft(for: thread.draftKey) == (newerText ? "Newer typing" : newerFiles ? edited : ""))
    let files = reopened.composerFiles(for: thread.draftKey)
    let expectedFiles = newerFiles ? ["host.txt", "next.txt"] : newerText ? ["host.txt", "local.txt"] : []
    #expect(files.map(\.name) == expectedFiles)
    if newerFiles { #expect(files.last?.data == nextFile.data) }
    #expect(fixture.storage.threadEditRetries[fixture.computer.id]?.isEmpty != false)
}

@MainActor @Test(arguments: [false, true])
func aMissingDraftFileDoesNotBringBackTheOldEditAfterDelivery(newerText: Bool) async throws {
    let fixture = EditFixture()
    defer { fixture.erase() }
    let first = FakeRemote(.ready(.direct))
    let store = try await fixture.open(first)
    defer { if !store.retired { store.retire() } }
    try await fixture.recall(in: store, on: first)
    await first.holdNextThreadSend()
    #expect(!store.sendComposerDraft(to: thread.botId, draft: thread.draftKey, thread: thread))
    try #require(await until { await first.hasHeldThreadSend })
    let nonce = try #require(await first.bodies["sendToExpectedThread"]?["clientNonce"])
    defer { Task { await first.answerThreadSend(#"{"entry":\#(editReceipt(nonce, status: "queued"))}"#) } }
    if newerText { store.setComposerDraft("Newer typing", for: thread.draftKey) }
    store.retire()
    let copy = fixture.storage.draftFilesFolder(fixture.computer.id).appending(path: fixture.file.id.uuidString)
    try FileManager.default.removeItem(at: copy)

    let fake = FakeRemote(.ready(.direct))
    let reopened = try await fixture.open(fake, rev: 11)
    defer { reopened.retire() }
    #expect(reopened.recalledThreadSends[nonce]?.thread == thread)
    #expect(reopened.outgoingFiles[nonce] == nil)
    await fake.setThreadEntries(#"{"entries":[\#(editReceipt(nonce, status: "queued"))]}"#)
    let rows = try await reopened.fetchThreadEntries(thread.botId, thread: thread.threadId)
    #expect(reopened.visibleThreadEntries(in: thread.threadId, fetched: rows).map(\.id) == ["edited-entry"])
    #expect(reopened.localThreadSend(nonce, thread: thread.threadId) == nil)
    #expect(reopened.composerDraft(for: thread.draftKey) == (newerText ? "Newer typing" : ""))
    #expect(reopened.composerFiles(for: thread.draftKey).map(\.name) == (newerText ? ["host.txt"] : []))
    #expect(await editWrites(fake).isEmpty)
}

private enum IncompleteEditProof: CaseIterable, Sendable {
    case failed, liveFailure, occupiedComposer, absent, pending, staleFailure, activeFallback, anotherHost, anotherNonce
    case priorFailed, priorDelivered, priorAbsent, staleStream

    var allowsRepair: Bool { [.failed, .liveFailure, .occupiedComposer, .priorFailed].contains(self) }
}

@MainActor @Test(arguments: IncompleteEditProof.allCases)
private func aRestoredEditWithMissingFilesNeedsCurrentFailureProofBeforeRepair(_ proof: IncompleteEditProof) async throws {
    let fixture = EditFixture()
    defer { fixture.erase() }
    let first = FakeRemote(.ready(.direct))
    let store = try await fixture.open(first)
    defer { if !store.retired { store.retire() } }
    try await fixture.recall(in: store, on: first)
    let emptyFile = OutgoingFile(name: "empty.txt", data: Data())
    store.addComposerFiles([emptyFile], for: thread.draftKey)
    await first.holdNextThreadSend()
    #expect(!store.sendComposerDraft(to: thread.botId, draft: thread.draftKey, thread: thread))
    try #require(await until { await first.hasHeldThreadSend })
    let nonce = try #require(await first.bodies["sendToExpectedThread"]?["clientNonce"])
    let outboxKey = try #require(store.recalledThreadSends[nonce]?.outboxKey)
    await first.answerThreadSend(.failure(.unreachable))
    try #require(await until { !store.submittingThreadDrafts.contains(thread) })
    let nextFile = OutgoingFile(name: "next.txt", data: Data([9]))
    let folder = fixture.storage.draftFilesFolder(fixture.computer.id)
    if proof == .occupiedComposer {
        store.setComposerDraft("Next message", for: thread.draftKey)
        store.addComposerFiles([nextFile], for: thread.draftKey)
        try #require(await until { FileManager.default.fileExists(atPath: folder.appending(path: nextFile.id.uuidString).path()) })
    }
    store.retire()
    try FileManager.default.removeItem(at: folder.appending(path: fixture.file.id.uuidString))
    let priorNonce = UUID().uuidString
    let priorId = "prior-entry"
    if [.priorFailed, .priorDelivered, .priorAbsent].contains(proof) {
        fixture.storage.threadEditRetries[fixture.computer.id]?[outboxKey]?.prior[priorNonce] = priorId
    }

    let fake = FakeRemote(.ready(.direct))
    let reopened = try await fixture.open(fake, rev: 11, host: proof == .anotherHost ? "h2" : "h1")
    defer { reopened.retire() }
    #expect(reopened.threadDraftBusy(thread))
    #expect(reopened.outgoingFiles[nonce] == nil)
    #expect(reopened.movedThreadEdits(for: thread).isEmpty)
    reopened.retry(try #require(reopened.localThreadSend(nonce, thread: thread.threadId)), in: thread)
    if proof == .staleFailure {
        let newer = editReceipt(nonce, status: "pending", rev: 12)
        await fake.emit(#"{"type":"threadEntry","thread":"thread-1","entry":\#(newer)}"#)
        try #require(await until { reopened.rev == 12 })
    }
    let row = editReceipt(proof == .anotherNonce ? "unrelated" : nonce, status: proof == .pending ? "pending" : "failed",
                          planFeedback: proof == .activeFallback)
    let page = proof == .absent ? #"{"entries":[]}"# : #"{"entries":[\#(row)]}"#
    await fake.setThreadEntries(page)
    switch proof {
    case .liveFailure:
        await fake.emit(#"{"type":"threadEntry","thread":"thread-1","entry":\#(row)}"#)
        try #require(await until { !reopened.threadDraftBusy(thread) })
    case .priorFailed, .priorDelivered:
        await fake.holdHistory(1)
        _ = try await reopened.fetchThreadEntries(thread.botId, thread: thread.threadId)
        try #require(await until { await fake.historyRequests == [-1] })
        #expect(await fake.bodies["history"]?["entryId"] == priorId)
        #expect(reopened.threadDraftBusy(thread))
        let prior = editReceipt(priorNonce, id: priorId, status: proof == .priorFailed ? "failed" : "queued")
        await fake.answerHistory(0, with: #"{"entries":[\#(prior)]}"#)
        try #require(await until { !reopened.threadDraftBusy(thread) })
    case .priorAbsent:
        _ = try await reopened.fetchThreadEntries(thread.botId, thread: thread.threadId)
        try #require(await until { await fake.historyRequests == [-1] })
        #expect(await fake.bodies["history"]?["entryId"] == priorId)
    case .staleStream:
        await fake.holdNextThreadEntries()
        let fetch = Task { try await reopened.fetchThreadEntries(thread.botId, thread: thread.threadId) }
        try #require(await until { await fake.hasHeldThreadEntries })
        await fake.endEvents()
        let disconnected = await until { reopened.acceptedDraftStamp == nil }
        await fake.answerThreadEntries(page)
        _ = await fetch.result
        try #require(disconnected)
    default:
        _ = try await reopened.fetchThreadEntries(thread.botId, thread: thread.threadId)
    }
    #expect(await editWrites(fake).isEmpty)
    #expect(reopened.threadDraftBusy(thread) == (!proof.allowsRepair && proof != .priorDelivered))

    if proof == .occupiedComposer {
        #expect(reopened.composerDraft(for: thread.draftKey) == "Next message")
        #expect(reopened.composerFiles(for: thread.draftKey).map(\.id) == [nextFile.id])
        let kept = try #require(reopened.movedThreadEdits(for: thread).first)
        #expect(kept.text == edited)
        #expect(kept.files.map(\.name) == ["host.txt", "empty.txt"])
        #expect(try await reopened.movedThreadEditFile(emptyFile.id, edit: kept.id, for: thread).isEmpty)
        #expect(fixture.storage.composerDrafts[fixture.computer.id]?[outboxKey] == edited)
        reopened.clearComposerDraft(thread.draftKey)
        _ = try await reopened.fetchThreadEntries(thread.botId, thread: thread.threadId)
    }
    if proof.allowsRepair {
        #expect(reopened.composerDraft(for: thread.draftKey) == edited)
        #expect(reopened.composerFiles(for: thread.draftKey).map(\.name) == ["host.txt", "empty.txt"])
        #expect(reopened.composerDraftRecalls[thread.draftKey]?.first?.entryId == recalledEntryId)
        #expect(reopened.localThreadSend(nonce, thread: thread.threadId) == nil)
        #expect(fixture.storage.threadEditRetries[fixture.computer.id]?[outboxKey] == nil)
        #expect(FileManager.default.fileExists(atPath: folder.appending(path: emptyFile.id.uuidString).path()))
        reopened.setComposerDraft("Repaired edit", for: thread.draftKey)
        reopened.addComposerFiles([nextFile], for: thread.draftKey)
        #expect(reopened.composerDraft(for: thread.draftKey) == "Repaired edit")
        #expect(reopened.composerFiles(for: thread.draftKey).map(\.name) == ["host.txt", "empty.txt", "next.txt"])
    } else if proof == .priorDelivered {
        #expect(reopened.composerDraft(for: thread.draftKey).isEmpty)
        #expect(reopened.localThreadSend(nonce, thread: thread.threadId) == nil)
        #expect(reopened.visibleThreadEntries(in: thread.threadId, fetched: []).map(\.id) == [priorId])
    } else {
        #expect(reopened.composerDraft(for: thread.draftKey).isEmpty)
        #expect(reopened.movedThreadEdits(for: thread).isEmpty)
        #expect(reopened.localThreadSend(nonce, thread: thread.threadId)?.data.status == "failed")
        #expect(fixture.storage.composerDrafts[fixture.computer.id]?[outboxKey] == edited)
    }
    #expect(await editWrites(fake).isEmpty)
    if proof == .failed {
        #expect(!reopened.sendComposerDraft(to: thread.botId, draft: thread.draftKey, thread: thread))
        try #require(await until { !reopened.threadDraftBusy(thread) })
        #expect(await editWrites(fake).isEmpty)
        #expect(!reopened.sendComposerDraft(to: thread.botId, draft: thread.draftKey, thread: thread))
        try #require(await until { !reopened.threadDraftBusy(thread) && reopened.composerDraft(for: thread.draftKey).isEmpty })
        #expect(await fake.sent == ["Repaired edit"])
        #expect(await fake.bodies["sendToExpectedThread"]?["clientNonce"] != nonce)
        let body = try #require(await fake.rawBodies["sendToExpectedThread"])
        let request = try #require(JSONSerialization.jsonObject(with: body) as? [String: Any])
        let attachments = try #require(request["attachments"] as? [String])
        #expect(attachments.count == 3 && attachments.first == uploadId)
    }
}

@MainActor @Test
func aReopenedRepairedEditWaitsForRemovalOfItsMissingAttachment() async throws {
    let fixture = EditFixture()
    defer { fixture.erase() }
    let first = FakeRemote(.ready(.direct))
    let store = try await fixture.open(first)
    defer { if !store.retired { store.retire() } }
    try await fixture.recall(in: store, on: first)
    let key = thread.draftKey
    let recalls = try #require(store.composerDraftRecalls[key])
    let source = try #require(recalls.first)
    let hostFile = try #require(store.composerFiles(for: key).first)
    let folder = fixture.storage.draftFilesFolder(fixture.computer.id)
    let empty = OutgoingFile(name: "empty.txt", data: Data())
    store.addComposerFiles([empty], for: key)
    try #require(await until { FileManager.default.fileExists(atPath: folder.appending(path: empty.id.uuidString).path()) })
    try FileManager.default.removeItem(at: folder.appending(path: hostFile.id.uuidString))

    let failedNonce = UUID().uuidString
    let removedNonce = UUID().uuidString
    var proof = SavedThreadEditProof(source: source)
    proof.repaired = [failedNonce: "edited-entry", removedNonce: "removed-edit"]
    proof.removed = [removedNonce: "removed-edit"]
    store.saveThreadEditProof(proof, for: key)
    let saved = try #require(fixture.storage.composerDraftFiles[fixture.computer.id]?[key])
    let lostCopy = folder.appending(path: fixture.file.id.uuidString)
    #expect(try Data(contentsOf: lostCopy) == fixture.file.data)
    store.retire()
    try FileManager.default.removeItem(at: lostCopy)

    let fake = FakeRemote(.ready(.direct))
    let failed = editReceipt(failedNonce, status: "failed")
    await fake.setThreadEntries(#"{"entries":[\#(failed)]}"#)
    let reopened = try await fixture.open(fake, rev: 11)
    defer { reopened.retire() }
    #expect(!reopened.sendComposerDraft(to: thread.botId, draft: key, thread: thread))
    try #require(await until { !reopened.threadDraftBusy(thread) })
    let missingMessage = L10n.tr("Some draft files are missing. Attach them again before sending.")
    #expect(reopened.lastError == missingMessage + "\n\n" + fixture.file.name)
    #expect(await editWrites(fake).isEmpty)
    #expect(await fake.historyRequests.isEmpty)
    #expect(reopened.recalledThreadSends.isEmpty)
    #expect(reopened.composerDraft(for: key) == edited)
    let files = reopened.composerFiles(for: key)
    #expect(files.map(\.id) == saved.map(\.id))
    #expect(files.map(\.name) == saved.map(\.name))
    #expect(files.map(\.uploaded) == [true, false, false])
    #expect(files.first?.size == hostFile.size)
    #expect(fixture.storage.composerDrafts[fixture.computer.id]?[key] == edited)
    #expect(fixture.storage.composerDraftFiles[fixture.computer.id]?[key] == saved)
    #expect(fixture.storage.threadEditProofs[fixture.computer.id]?[key] == proof)
    #expect(fixture.storage.composerDraftRecalls[fixture.computer.id]?[key] == recalls)

    reopened.removeComposerFile(fixture.file.id, for: key)
    #expect(reopened.composerFiles(for: key).map(\.id) == [hostFile.id, empty.id])
    #expect(fixture.storage.composerDraftFiles[fixture.computer.id]?[key] == saved.filter { $0.id != fixture.file.id })
    #expect(reopened.threadEditProofs[key] == proof)
    reopened.lastError = nil
    #expect(!reopened.sendComposerDraft(to: thread.botId, draft: key, thread: thread))
    try #require(await until { !reopened.threadDraftBusy(thread) })
    #expect(reopened.lastError == L10n.tr("Original message checked. Tap Send to send your edits."))
    #expect(await editWrites(fake).isEmpty)
    #expect(!reopened.sendComposerDraft(to: thread.botId, draft: key, thread: thread))
    try #require(await until { !reopened.threadDraftBusy(thread) && reopened.composerDraft(for: key).isEmpty })
    #expect(await editWrites(fake) == ["uploadToExpectedThread", "sendToExpectedThread"])
    #expect(await fake.bodies["uploadToExpectedThread"]?["name"] == empty.name)
    #expect(await fake.bodies["uploadToExpectedThread"]?["data"] == "")
    #expect(await fake.sent == ["Original with edits"])
    let emptyUpload = try #require(await fake.bodies["uploadToExpectedThread"]?["uploadId"])
    let body = try #require(await fake.rawBodies["sendToExpectedThread"])
    let request = try #require(JSONSerialization.jsonObject(with: body) as? [String: Any])
    #expect(request["attachments"] as? [String] == [uploadId, emptyUpload])
}

@MainActor @Test
func replacingTheOnlyMissingFileAfterRelaunchRechecksPriorThreadSends() async throws {
    let fixture = EditFixture()
    defer { fixture.erase() }
    let computer = fixture.computer.id
    let key = thread.draftKey
    let source = ThreadDraftRecall(computerId: computer, hostId: "h1", thread: thread, entryId: recalledEntryId, seq: 12)
    let failedNonce = UUID().uuidString
    let removedNonce = UUID().uuidString
    let removedId = "removed-edit"
    var proof = SavedThreadEditProof(source: source)
    proof.repaired = [failedNonce: "edited-entry", removedNonce: removedId]
    proof.removed = [removedNonce: removedId]
    let missing = SavedDraftFile(id: fixture.file.id, name: fixture.file.name)
    fixture.storage.composerDraftRecalls[computer] = [key: [source]]
    fixture.storage.threadEditProofs[computer] = [key: proof]
    fixture.storage.composerDraftFiles[computer] = [key: [missing]]

    let first = FakeRemote(.ready(.direct))
    let store = try await fixture.open(first, rev: 11)
    defer { if !store.retired { store.retire() } }
    #expect(store.composerDraft(for: key).isEmpty)
    #expect(store.composerFiles(for: key).map(\.id) == [missing.id])
    #expect(store.missingRepairedDraftFiles[key] == [missing.id: missing])
    store.removeComposerFile(missing.id, for: key)
    #expect(store.composerFiles(for: key).isEmpty)
    #expect(store.missingRepairedDraftFiles[key] == nil)
    #expect(fixture.storage.composerDraftFiles[computer]?[key] == nil)
    #expect(fixture.storage.composerDraftRecalls[computer]?[key] == [source])
    #expect(fixture.storage.threadEditProofs[computer]?[key] == proof)
    store.retire()

    let fake = FakeRemote(.ready(.direct))
    let reopened = try await fixture.open(fake, rev: 12)
    defer { reopened.retire() }
    #expect(reopened.composerDraft(for: key).isEmpty)
    #expect(reopened.composerFiles(for: key).isEmpty)
    reopened.setComposerDraft("", for: key)
    #expect(reopened.composerDraftRecalls[key] == [source])
    #expect(reopened.threadEditProofs[key] == proof)
    #expect(!reopened.sendComposerDraft(to: thread.botId, draft: key, thread: thread))
    #expect(!reopened.threadDraftBusy(thread))
    #expect(await fake.historyRequests.isEmpty)
    #expect(await editWrites(fake).isEmpty)

    let replacement = OutgoingFile(name: "replacement.txt", data: Data([4, 5]))
    reopened.addComposerFiles([replacement], for: key)
    let copy = fixture.storage.draftFilesFolder(computer).appending(path: replacement.id.uuidString)
    try #require(await until { FileManager.default.fileExists(atPath: copy.path()) })
    let failed = editReceipt(failedNonce, status: "failed")
    await fake.setThreadEntries(#"{"entries":[\#(failed)]}"#)
    try #require(!reopened.sendComposerDraft(to: thread.botId, draft: key, thread: thread))
    try #require(await until { !reopened.threadDraftBusy(thread) })
    #expect(reopened.lastError == L10n.tr("Original message checked. Tap Send to send your edits."))
    #expect(await fake.historyRequests == [-1, -1])
    #expect(await fake.bodies["history"]?["entryId"] == recalledEntryId)
    #expect(await editWrites(fake).isEmpty)

    let discard = try #require(reopened.repairedComposerDiscard(in: thread))
    await fake.holdHistory(1)
    #expect(!reopened.sendComposerDraft(to: thread.botId, draft: key, thread: thread))
    try #require(await until { await fake.historyRequests == [-1, -1, -1] })
    #expect(await fake.bodies["history"]?["botId"] == thread.threadId)
    #expect(await fake.bodies["history"]?["entryId"] == removedId)
    #expect(!reopened.discardRepairedComposerDraft(discard))
    let restored = editReceipt(removedNonce, id: removedId, status: "sent", seq: 13, rev: 13)
    await fake.answerHistory(2, with: #"{"entries":[\#(restored)]}"#)
    try #require(await until { !reopened.threadDraftBusy(thread) })
    #expect(reopened.lastError == L10n.tr("The original message was already sent. Your draft was kept."))
    #expect(await editWrites(fake).isEmpty)
    #expect(reopened.recalledThreadSends.isEmpty)
    #expect(reopened.composerFiles(for: key).map(\.id) == [replacement.id])
    #expect(reopened.threadEditProofs[key] == proof)

    #expect(reopened.discardRepairedComposerDraft(discard))
    #expect(reopened.composerFiles(for: key).isEmpty)
    #expect(!reopened.isRepairedComposerDraft(key))
    #expect(reopened.composerDraftRecalls[key] == nil)
    #expect(reopened.lastError == nil)
    #expect(fixture.storage.composerDraftRecalls[computer]?[key] == nil)
    #expect(fixture.storage.threadEditProofs[computer]?[key] == nil)
    #expect(fixture.storage.composerDraftFiles[computer]?[key] == nil)
    try #require(await until { !FileManager.default.fileExists(atPath: copy.path()) })
}

@MainActor @Test
func discardingAnEmptyRepairedEditAfterTheThreadMovesSendsNormallyAfterReopen() async throws {
    let fixture = EditFixture()
    defer { fixture.erase() }
    let computer = fixture.computer.id
    let storage = fixture.storage
    let key = thread.draftKey
    let source = ThreadDraftRecall(computerId: computer, hostId: "h1", thread: thread, entryId: recalledEntryId, seq: 12)
    var proof = SavedThreadEditProof(source: source)
    proof.repaired = [UUID().uuidString: "failed-edit"]
    let missing = SavedDraftFile(id: fixture.file.id, name: fixture.file.name)
    let oldThread = WorkThread(botId: thread.botId, taskId: thread.taskId, threadId: "older-thread")
    let pending = ThreadDraftRecall(computerId: computer, hostId: "h1", thread: oldThread, entryId: "pending-original", seq: 9)
    let nonce = UUID().uuidString
    let outbox = SharedStore.recalledThreadSendPrefix + nonce
    storage.composerDraftRecalls[computer] = [key: [source], outbox: [pending]]
    storage.threadEditProofs[computer] = [key: proof]
    storage.composerDraftFiles[computer] = [key: [missing]]
    storage.composerDrafts[computer] = [thread.botId: "Keep unrelated chat draft", outbox: "Keep pending edit"]
    storage.threadEditRetries[computer] = [outbox: SavedThreadEditRetry(nonce: nonce)]

    let first = FakeRemote(.ready(.direct))
    let store = try await fixture.open(first)
    defer { if !store.retired { store.retire() } }
    let original = try JSONDecoder().decode(Entry.self, from: Data(originalRow().utf8))
    let backup = try store.keepMovedThreadRecall(RecallAnswer(text: "Keep moved backup"), source: source, original: original)
    #expect(!store.sendComposerDraft(to: thread.botId, draft: key, thread: thread))
    try #require(store.lastError?.contains(missing.name) == true)
    store.removeComposerFile(missing.id, for: key)
    #expect(store.composerDraft(for: key).isEmpty && store.composerFiles(for: key).isEmpty)
    let oldThreadDiscard = try #require(store.repairedComposerDiscard(in: thread))
    let replacement = WorkThread(botId: thread.botId, taskId: thread.taskId, threadId: "thread-2")
    await first.emit(threadRoster(rev: 11, threadId: replacement.threadId))
    try #require(await until { store.rev == 11 && store.isCurrentDraftTarget(replacement) })
    #expect(!store.discardRepairedComposerDraft(oldThreadDiscard))
    let supersededDiscard = try #require(store.repairedComposerDiscard(in: replacement))
    proof.repaired?[UUID().uuidString] = "another-failed-edit"
    store.saveThreadEditProof(proof, for: key)
    #expect(!store.discardRepairedComposerDraft(supersededDiscard))
    let currentDiscard = try #require(store.repairedComposerDiscard(in: replacement))
    await confirmation("Discard invalidates the composer's observed repair state") { changed in
        withObservationTracking {
            #expect(store.isRepairedComposerDraft(key))
        } onChange: {
            changed()
        }
        #expect(store.discardRepairedComposerDraft(currentDiscard))
    }
    #expect(!store.isRepairedComposerDraft(key))
    #expect(store.lastError == nil)
    #expect(await first.historyRequests.isEmpty)
    #expect(await editWrites(first).isEmpty)
    store.retire()

    let fake = FakeRemote(.ready(.direct))
    let reopened = try await fixture.open(fake, rev: 11, threadId: replacement.threadId)
    defer { reopened.retire() }
    #expect(!reopened.isRepairedComposerDraft(key))
    #expect(reopened.composerDraftRecalls[key] == nil)
    #expect(reopened.composerDraft(for: thread.botId) == "Keep unrelated chat draft")
    #expect(reopened.movedThreadEdits(for: replacement).contains { $0.id == backup && $0.text == "Keep moved backup" })
    #expect(reopened.recalledThreadSends[nonce]?.retry.nonce == nonce)
    #expect(reopened.composerDraft(for: outbox) == "Keep pending edit")
    #expect(storage.threadEditRetries[computer]?[outbox]?.nonce == nonce)
    reopened.setComposerDraft("New message", for: key)
    #expect(reopened.sendComposerDraft(to: replacement.botId, draft: key, thread: replacement))
    try #require(await until { await fake.sent == ["New message"] })
    #expect(await editWrites(fake) == ["send"])
    #expect(await fake.bodies["send"]?["expectedThreadId"] == replacement.threadId)
    #expect(await fake.historyRequests.isEmpty)
}

@MainActor @Test
func staleDiscardConfirmationKeepsALateQueuedEditReply() async throws {
    let fixture = EditFixture()
    defer { fixture.erase() }
    let computer = fixture.computer.id
    let key = thread.draftKey
    let source = ThreadDraftRecall(computerId: computer, hostId: "h1", thread: thread, entryId: "prior-original", seq: 10)
    var proof = SavedThreadEditProof(source: source)
    proof.repaired = [UUID().uuidString: "failed-edit"]
    fixture.storage.threadEditProofs[computer] = [key: proof]
    fixture.storage.composerDraftRecalls[computer] = [key: [source]]
    fixture.storage.composerDrafts[computer] = [key: "Repaired draft"]

    let fake = FakeRemote(.ready(.direct))
    let store = try await fixture.open(fake)
    defer { store.retire() }
    let queued = originalRow(rev: 11, withAttachment: true)
    await fake.emit(#"{"type":"threadEntry","thread":"thread-1","entry":\#(queued)}"#)
    try #require(await until { store.threadEntries[thread.threadId]?.first?.id == recalledEntryId })
    let row = try #require(store.threadEntries[thread.threadId]?.first)
    await fake.holdNextRecall()
    store.recallQueued(row, in: thread)
    try #require(await until { await fake.hasHeldRecall })
    defer { Task { await fake.answerRecall(.failure(.unreachable)) } }
    let stale = try #require(store.repairedComposerDiscard(in: thread))

    let removed = originalRow(status: "cancelled", removed: true, rev: 12)
        .replacingOccurrences(of: #""removed":true"#, with: #""removed":true,"recalled":1710000000000"#)
    await fake.emit(#"{"type":"threadEntry","thread":"thread-1","entry":\#(removed)}"#)
    try #require(await until { store.rev == 12 && store.threadEntries[thread.threadId]?.threadTranscript.rest.isEmpty == true })
    await fake.answerRecall(.success(recallReply))
    try #require(await until { store.answering[row.id] == nil && store.lastRecall?.draftKey == key })

    let late = ThreadDraftRecall(computerId: computer, hostId: "h1", thread: thread, entryId: row.id, seq: row.seq)
    let file = try #require(UUID(uuidString: uploadId))
    let copy = fixture.storage.draftFilesFolder(computer).appending(path: file.uuidString)
    try #require(await until { FileManager.default.fileExists(atPath: copy.path()) })
    let stamp = try #require(store.acceptedDraftStamp)
    try #require(store.threadEditProofs[key] == proof && store.recalledDraftVersions[key] != stale.snapshot.version)
    #expect(!store.discardRepairedComposerDraft(stale))
    #expect(store.composerDraft(for: key) == "Original\n\nRepaired draft")
    #expect(store.composerFiles(for: key).map(\.id) == [file])
    #expect(store.composerDraftRecalls[key] == [source, late])
    #expect(store.checkedDraftRecalls[late] == .ready(stamp))
    #expect(store.threadEditProofs[key] == proof)
    #expect(fixture.storage.composerDraftRecalls[computer]?[key] == [source, late])

    let fresh = try #require(store.repairedComposerDiscard(in: thread))
    #expect(store.discardRepairedComposerDraft(fresh))
    #expect(store.composerDraft(for: key).isEmpty && store.composerFiles(for: key).isEmpty)
    #expect(store.composerDraftRecalls[key] == nil && store.threadEditProofs[key] == nil)
    #expect(await editWrites(fake).isEmpty)
}

private enum RepairedEditHistory: CaseIterable, Sendable {
    case removed, accepted, queued, pending, currentQueued, wrongTarget, wrongNonce, interrupted, failedRead, absentFailure
}

@MainActor @Test(arguments: RepairedEditHistory.allCases)
private func aRepairedEditRechecksEachAttemptAfterRelaunchAndRestore(_ history: RepairedEditHistory) async throws {
    let fixture = EditFixture()
    defer { fixture.erase() }
    let first = FakeRemote(.ready(.direct))
    let store = try await fixture.open(first)
    defer { if !store.retired { store.retire() } }
    try await fixture.recall(in: store, on: first)
    await first.holdNextThreadSend()
    #expect(!store.sendComposerDraft(to: thread.botId, draft: thread.draftKey, thread: thread))
    try #require(await until { await first.hasHeldThreadSend })
    let old = try #require(await first.bodies["sendToExpectedThread"]?["clientNonce"])
    await first.answerThreadSend(.failure(.unreachable))
    try #require(await until { !store.submittingThreadDrafts.contains(thread) })
    await first.emit(#"{"type":"threadEntry","thread":"thread-1","entry":\#(editReceipt(old, removed: true, status: "cancelled"))}"#)
    try #require(await until { store.threadSendEvidence[old] == .removed })

    await first.holdNextThreadSend()
    store.retry(try #require(store.localThreadSend(old, thread: thread.threadId)), in: thread)
    try #require(await until { await first.hasHeldThreadSend })
    let latest = try #require(await first.bodies["sendToExpectedThread"]?["clientNonce"])
    try #require(latest != old)
    let failed = editReceipt(latest, id: "later-edit", status: "failed", rev: 12)
    await first.answerThreadSend(#"{"entry":\#(failed)}"#)
    try #require(await until { !store.submittingThreadDrafts.contains(thread) })
    let outboxKey = try #require(store.recalledThreadSends[latest]?.outboxKey)
    #expect(fixture.storage.threadEditProofs[fixture.computer.id]?[outboxKey]?.removed == [old: "edited-entry"])
    store.retire()
    let folder = fixture.storage.draftFilesFolder(fixture.computer.id)
    try FileManager.default.removeItem(at: folder.appending(path: fixture.file.id.uuidString))

    let repairHost = FakeRemote(.ready(.direct))
    let repairing = try await fixture.open(repairHost, rev: 12)
    defer { if !repairing.retired { repairing.retire() } }
    let page = #"{"entries":[\#(failed)]}"#
    await repairHost.setThreadEntries(page)
    await repairHost.holdHistory(1)
    _ = try await repairing.fetchThreadEntries(thread.botId, thread: thread.threadId)
    try #require(await until { await repairHost.historyRequests == [-1] })
    #expect(await repairHost.bodies["history"]?["entryId"] == "edited-entry")
    #expect(repairing.threadDraftBusy(thread))
    await repairHost.answerHistory(0, with: #"{"entries":[]}"#)
    try #require(await until { !repairing.threadDraftBusy(thread) })
    let ids = [old: "edited-entry", latest: "later-edit"]
    let proof = try #require(fixture.storage.threadEditProofs[fixture.computer.id]?[thread.draftKey])
    #expect(proof.repaired == ids)
    #expect(fixture.storage.threadEditProofs[fixture.computer.id]?[outboxKey] == nil)
    #expect(repairing.composerDraft(for: thread.draftKey) == edited)
    #expect(repairing.composerFiles(for: thread.draftKey).map(\.name) == ["host.txt"])
    #expect(await editWrites(repairHost).isEmpty)
    repairing.retire()

    let fake = FakeRemote(.ready(.direct))
    let reopened = try await fixture.open(fake, rev: 12)
    defer { reopened.retire() }
    #expect(reopened.threadEditProofs[thread.draftKey] == proof)
    try await fixture.restore(reopened, on: fake)
    let replacement = OutgoingFile(name: "reattached.txt", data: Data([4, 5]))
    reopened.addComposerFiles([replacement], for: thread.draftKey)
    let acceptedLatest = editReceipt(latest, id: "later-edit", status: "queued", rev: 13)
    let currentPage = switch history {
    case .absentFailure: #"{"entries":[]}"#
    case .currentQueued: #"{"entries":[\#(acceptedLatest)]}"#
    default: page
    }
    await fake.setThreadEntries(currentPage)
    if history == .failedRead { await fake.fail("history", times: 1) } else { await fake.holdHistory(1) }
    #expect(!reopened.sendComposerDraft(to: thread.botId, draft: thread.draftKey, thread: thread))
    if history != .failedRead {
        try #require(await until { await fake.historyRequests == [-1] })
        #expect(await fake.bodies["history"]?["botId"] == thread.threadId)
        #expect(await fake.bodies["history"]?["entryId"] == "edited-entry")
        #expect(await editWrites(fake).isEmpty)
        let priorStatus = switch history {
        case .accepted: "sent"
        case .pending: "pending"
        default: "queued"
        }
        let prior = editReceipt(history == .wrongNonce ? "unrelated" : old, status: priorStatus)
        if history == .interrupted {
            await fake.endEvents()
            try #require(await until { reopened.acceptedDraftStamp == nil })
        }
        let exact = switch history {
        case .accepted, .queued, .pending, .wrongNonce: #"{"entries":[\#(prior)]}"#
        case .wrongTarget: #"{"entries":[\#(prior.replacingOccurrences(of: "thread-1", with: "thread-other"))]}"#
        default: #"{"entries":[]}"#
        }
        await fake.answerHistory(0, with: exact)
    }
    try #require(await until { !reopened.submittingThreadDrafts.contains(thread) })
    #expect(await editWrites(fake).isEmpty)
    #expect(reopened.threadEditProofs[thread.draftKey] == proof)
    #expect(reopened.composerDraft(for: thread.draftKey) == edited)
    #expect(reopened.composerFiles(for: thread.draftKey).map(\.name) == ["host.txt", "reattached.txt"])
    if history == .accepted || history == .queued || history == .currentQueued {
        #expect(reopened.lastError == L10n.tr("The original message was already sent. Your draft was kept."))
    } else if history != .removed {
        #expect(reopened.lastError == L10n.tr("Couldn't confirm the original message. Your draft was kept."))
    }
    guard history == .removed else { return }

    #expect(await fake.bodies["history"]?["entryId"] == recalledEntryId)
    await fake.holdNextThreadSend()
    #expect(!reopened.sendComposerDraft(to: thread.botId, draft: thread.draftKey, thread: thread))
    try #require(await until { await fake.hasHeldThreadSend })
    let fresh = try #require(await fake.bodies["sendToExpectedThread"]?["clientNonce"])
    #expect(ids[fresh] == nil)
    let newKey = try #require(reopened.recalledThreadSends[fresh]?.outboxKey)
    #expect(fixture.storage.threadEditRetries[fixture.computer.id]?[newKey]?.prior == ids)
    #expect(fixture.storage.threadEditProofs[fixture.computer.id]?[newKey] == proof)
    #expect(await fake.sent == [edited.trimmingCharacters(in: .whitespacesAndNewlines)])
    let body = try #require(await fake.rawBodies["sendToExpectedThread"])
    let request = try #require(JSONSerialization.jsonObject(with: body) as? [String: Any])
    let attachments = try #require(request["attachments"] as? [String])
    #expect(attachments.count == 2 && attachments.first == uploadId)
    await fake.answerThreadSend(#"{"entry":\#(editReceipt(fresh, id: "repaired", status: "queued", rev: 14))}"#)
    try #require(await until { !reopened.threadDraftBusy(thread) && reopened.composerDraft(for: thread.draftKey).isEmpty })
}

@MainActor @Test
func confirmedBotDeletionRemovesOnlyTheMatchingHostsSavedThreadEdits() async throws {
    let fixture = EditFixture()
    defer { fixture.erase() }
    let first = FakeRemote(.ready(.direct))
    let store = try await fixture.open(first)
    defer { if !store.retired { store.retire() } }
    try await fixture.recall(in: store, on: first)
    await first.holdNextThreadSend()
    #expect(!store.sendComposerDraft(to: thread.botId, draft: thread.draftKey, thread: thread))
    try #require(await until { await first.hasHeldThreadSend })
    let nonce = try #require(await first.bodies["sendToExpectedThread"]?["clientNonce"])
    await first.answerThreadSend(.failure(.unreachable))
    try #require(await until { store.localThreadSend(nonce, thread: thread.threadId)?.data.status == "failed" })
    let outboxKey = try #require(store.recalledThreadSends[nonce]?.outboxKey)
    store.retire()

    let computer = fixture.computer.id
    let other = WorkThread(botId: "other-bot", taskId: "other-task", threadId: "other-thread")
    let scopes = [("other-host", thread), ("h1", other)]
    let kept = scopes.map { host, target in
        let otherNonce = UUID().uuidString
        let key = "/recalled-thread-send/\(otherNonce)"
        let recall = ThreadDraftRecall(computerId: computer, hostId: host, thread: target, entryId: recalledEntryId, seq: 12)
        fixture.storage.composerDraftRecalls[computer, default: [:]][key] = [recall]
        fixture.storage.composerDrafts[computer, default: [:]][key] = "Keep this edit"
        fixture.storage.threadEditRetries[computer, default: [:]][key] = SavedThreadEditRetry(nonce: otherNonce)
        return (key, otherNonce)
    }

    let fake = FakeRemote(.ready(.direct))
    let reopened = try await fixture.open(fake, rev: 11)
    defer { reopened.retire() }
    try #require(reopened.recalledThreadSends[nonce] != nil)
    await fake.emit(#"{"type":"bot","bot":{"id":"b1","rev":12,"deleted":true}}"#)
    try #require(await until { reopened.bots[thread.botId] == nil && reopened.rev == 12 })
    #expect(reopened.localThreadSend(nonce, thread: thread.threadId) == nil)
    #expect(reopened.recalledThreadSends[nonce] == nil)
    #expect(reopened.outgoingFiles[nonce] == nil)
    #expect(fixture.storage.composerDrafts[computer]?[outboxKey] == nil)
    #expect(fixture.storage.composerDraftRecalls[computer]?[outboxKey] == nil)
    #expect(fixture.storage.composerDraftFiles[computer]?[outboxKey] == nil)
    #expect(fixture.storage.threadEditRetries[computer]?[outboxKey] == nil)
    for (key, otherNonce) in kept {
        #expect(fixture.storage.composerDrafts[computer]?[key] == "Keep this edit")
        #expect(fixture.storage.composerDraftRecalls[computer]?[key] != nil)
        #expect(fixture.storage.threadEditRetries[computer]?[key]?.nonce == otherNonce)
        #expect(reopened.recalledThreadSends[otherNonce] != nil)
    }
    let copy = fixture.storage.draftFilesFolder(computer).appending(path: fixture.file.id.uuidString)
    #expect(await until { !FileManager.default.fileExists(atPath: copy.path()) })
}

private enum SavedEditReceipt: String, CaseIterable, Sendable {
    case legacy, queued, sent, completed, failed, cancelled, pending, newerFailure
    case anotherNonce, anotherThread, anotherBot, anotherHost, removed, staleStream

    var status: String? {
        switch self {
        case .queued, .sent, .completed, .failed, .cancelled, .pending: rawValue
        case .newerFailure: "queued"
        default: nil
        }
    }

    var settles: Bool { [.legacy, .queued, .sent, .completed].contains(self) }
}

@MainActor @Test(arguments: SavedEditReceipt.allCases)
private func aReopenedOutboxSettlesOnlyFromItsAcceptedThreadsExactHistory(_ result: SavedEditReceipt) async throws {
    let fixture = EditFixture()
    defer { fixture.erase() }
    let first = FakeRemote(.ready(.direct))
    let store = try await fixture.open(first)
    defer { if !store.retired { store.retire() } }
    try await fixture.recall(in: store, on: first)
    await first.holdNextThreadSend()
    #expect(!store.sendComposerDraft(to: thread.botId, draft: thread.draftKey, thread: thread))
    try #require(await until { await first.hasHeldThreadSend })
    let nonce = try #require(await first.bodies["sendToExpectedThread"]?["clientNonce"])
    await first.answerThreadSend(.failure(.unreachable))
    try #require(await until { store.localThreadSend(nonce, thread: thread.threadId)?.data.status == "failed" })
    let outboxKey = try #require(fixture.storage.composerDraftRecalls[fixture.computer.id]?.keys.first { BotStore.isRecalledOutboxKey($0) })
    store.setComposerDraft("New typing", for: thread.draftKey)
    store.retire()

    let fake = FakeRemote(.ready(.direct))
    var events: [AnalyticsEvent] = []
    let reopened = try await fixture.open(fake, rev: 11, host: result == .anotherHost ? "h2" : "h1", capture: { events.append($0) })
    defer { reopened.retire() }
    #expect(reopened.threadDraftBusy(thread))
    var row = editReceipt(result == .anotherNonce ? "unrelated" : nonce, removed: result == .removed, status: result.status)
    if result == .anotherThread { row = row.replacingOccurrences(of: "thread-1", with: "thread-2") }
    if result == .newerFailure {
        let failure = editReceipt(nonce, status: "failed").replacingOccurrences(of: #""rev":11"#, with: #""rev":12"#)
        await fake.emit(#"{"type":"threadEntry","thread":"thread-1","entry":\#(failure)}"#)
        try #require(await until { reopened.rev == 12 })
    }
    let page = #"{"entries":[\#(row)]}"#
    if result == .staleStream {
        let stamp = try #require(reopened.acceptedDraftStamp)
        await fake.holdNextThreadEntries()
        let fetch = Task { try await reopened.fetchThreadEntries(thread.botId, thread: thread.threadId) }
        try #require(await until { await fake.hasHeldThreadEntries })
        await fake.endEvents()
        let resubscribed = await until { await fake.subscribed && reopened.acceptedDraftStamp == nil }
        if resubscribed { await fake.emit(#"{"type":"hello","hostId":"h1","rev":11,"catchUp":0}"#) }
        let accepted = await until { reopened.acceptedDraftStamp.map { $0 != stamp } == true }
        await fake.answerThreadEntries(page)
        _ = await fetch.result
        try #require(resubscribed && accepted)
    } else {
        await fake.setThreadEntries(page)
        let rows = try await reopened.fetchThreadEntries(result == .anotherBot ? "b2" : thread.botId, thread: thread.threadId)
        if result.settles {
            #expect(reopened.visibleThreadEntries(in: thread.threadId, fetched: rows).map(\.id) == ["edited-entry"])
        }
    }
    let held = reopened.localThreadSend(nonce, thread: thread.threadId)
    #expect(reopened.threadDraftBusy(thread) == !result.settles)
    #expect(reopened.composerDraft(for: thread.draftKey) == "New typing")
    #expect(await editWrites(fake).isEmpty)
    #expect(!(await fake.calls).contains("recallQueuedForEdit"))
    #expect(events.filter { $0 == .threadEditOutboxRestored }.count == 1)
    #expect(events.filter { $0 == .threadEditOutboxReceiptRecovered }.count == (result.settles ? 1 : 0))
    #expect(!events.contains(.threadEditSendRecoveredAfterReconnect))
    if result.settles {
        #expect(held == nil)
        #expect(reopened.outgoingFiles[nonce] == nil)
        #expect(fixture.storage.composerDraftRecalls[fixture.computer.id] == nil)
        #expect(fixture.storage.composerDrafts[fixture.computer.id]?[outboxKey] == nil)
        #expect(fixture.storage.composerDraftFiles[fixture.computer.id]?[outboxKey] == nil)
        #expect(reopened.sendComposerDraft(to: thread.botId, draft: thread.draftKey, thread: thread))
        #expect(await until { await fake.sent == ["New typing"] })
    } else {
        #expect(held?.data.status == "failed")
        #expect(held?.data.text == edited.trimmingCharacters(in: .whitespacesAndNewlines))
        #expect(fixture.storage.composerDrafts[fixture.computer.id]?[outboxKey] == edited)
        let files = reopened.outgoingFiles[nonce]
        #expect(files?.map(\.name) == ["host.txt", "local.txt"])
        #expect(files?.last?.data == fixture.file.data)
        #expect(fixture.storage.composerDraftFiles[fixture.computer.id]?[outboxKey]?.map(\.id) == files?.map(\.id))
        let copy = fixture.storage.draftFilesFolder(fixture.computer.id).appending(path: fixture.file.id.uuidString)
        #expect(try Data(contentsOf: copy) == fixture.file.data)
    }
}

@MainActor @Test
func anOlderHostCannotRecallAThreadEditButStillTakesAnOrdinaryMessage() async throws {
    let fixture = EditFixture()
    defer { fixture.erase() }
    let fake = FakeRemote(.ready(.direct))
    await fake.setHello(#"{"hostId":"h1","name":"Mac","version":"2.59.1","os":"macos","backends":[],"rev":0}"#)
    await fake.refuse("recallQueuedForEdit", "unknown method", status: 404)
    await fake.setRecallAnswer(recallReply)
    let store = try await fixture.open(fake)
    defer { store.retire() }
    await fake.emit(#"{"type":"threadEntry","thread":"thread-1","entry":\#(originalRow())}"#)
    try #require(await until { store.threadEntries[thread.threadId]?.first?.id == recalledEntryId })
    let original = try #require(store.threadEntries[thread.threadId]?.first)
    store.setComposerDraft("A different message", for: thread.draftKey)
    store.recallQueued(original, in: thread)
    try #require(await until { store.answering[original.id] == nil && store.lastError != nil })
    #expect(store.lastError == L10n.tr(UpdateNeededText.how(os: "macos")))
    #expect(store.lastRecall == nil)
    #expect(store.threadEntries[thread.threadId] == [original])
    #expect(store.composerDraft(for: thread.draftKey) == "A different message")
    #expect(await fake.calls.filter { $0.hasPrefix("recallQueued") } == ["recallQueuedForEdit"])
    #expect(await fake.bodies["recallQueuedForEdit"]?["expectedThreadId"] == thread.threadId)
    #expect(store.sendComposerDraft(to: thread.botId, draft: thread.draftKey, thread: thread))
    try #require(await until { await fake.sent == ["A different message"] })
    #expect(await editWrites(fake) == ["send"])
    let chatRecall = try await HostClient(transport: fake).recallQueued(botId: thread.botId, entryId: "chat-entry", draftMerged: false)
    #expect(chatRecall.text == "Original")
    let chatRequest = try #require(await fake.rawBodies["recallQueued"])
    let body = try #require(JSONSerialization.jsonObject(with: chatRequest) as? [String: Any])
    #expect(body["taskId"] == nil && body["expectedThreadId"] == nil)
}

private enum OlderEdit: CaseIterable, Sendable {
    case freshWithLocalFile, freshWithHostFile, restoredWithLocalFile, restoredWithHostFile
}

@MainActor @Test(arguments: OlderEdit.allCases)
private func refusedEditWritesNeverFallBackToOriginalMethods(_ mode: OlderEdit) async throws {
    let fixture = EditFixture()
    defer { fixture.erase() }
    let fake = FakeRemote(.ready(.direct))
    await fake.setHello(#"{"hostId":"h1","name":"Mac","version":"2.59.1","os":"macos","backends":[],"rev":0}"#)
    await fake.refuse("uploadToExpectedThread", "unknown method", status: 404)
    await fake.refuse("sendToExpectedThread", "unknown method", status: 404)
    let store = try await fixture.open(fake)
    defer { store.retire() }
    try await fixture.recall(in: store, on: fake)
    let restored = mode == .restoredWithLocalFile || mode == .restoredWithHostFile
    let onlyHostFile = mode == .freshWithHostFile || mode == .restoredWithHostFile
    if onlyHostFile { store.removeComposerFile(fixture.file.id, for: thread.draftKey) }
    let fileIDs = store.composerFiles(for: thread.draftKey).map(\.id)
    if restored {
        try await fixture.restore(store, on: fake)
        await fake.holdHistory(1)
        #expect(!store.sendComposerDraft(to: thread.botId, draft: thread.draftKey, thread: thread))
        try #require(await until { await fake.historyRequests == [13] })
        await fake.answerHistory(0, with: RestoredOriginal.removed.rows)
        try #require(await until { !store.submittingThreadDrafts.contains(thread) })
    }
    #expect(!store.sendComposerDraft(to: thread.botId, draft: thread.draftKey, thread: thread))
    try #require(await until { !store.submittingThreadDrafts.contains(thread) })
    let method = onlyHostFile ? "sendToExpectedThread" : "uploadToExpectedThread"
    #expect(await editWrites(fake) == [method])
    #expect(store.lastError == L10n.tr(UpdateNeededText.how(os: "macos")))
    #expect(store.composerDraft(for: thread.draftKey) == edited)
    #expect(store.composerFiles(for: thread.draftKey).map(\.id) == fileIDs)
    let data = try #require(await fake.rawBodies[method])
    let body = try #require(JSONSerialization.jsonObject(with: data) as? [String: Any])
    #expect(body["taskId"] as? String == thread.taskId)
    #expect(body["expectedThreadId"] as? String == thread.threadId)
}
