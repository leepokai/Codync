import Foundation
import Testing
@testable import CodyncKit
@testable import CodyncUI

/// A store on a computer whose bot `b1` has the task `i1`, worked by `thread-1`.
@MainActor private func threadStore(hostVersion: String = "3.0.0", captureAnalytics: @escaping @MainActor (AnalyticsEvent) -> Void = { _ in }) async -> (BotStore, FakeRemote, String) {
    let (storage, suite) = context()
    let fake = FakeRemote(.ready(.direct))
    await fake.setHello(#"{"hostId":"h1","name":"Mac","version":"\#(hostVersion)","os":"macos","backends":[],"rev":0}"#)
    let store = BotStore(computer: randomComputer("Mac"), storage: storage, captureAnalytics: captureAnalytics) { _ in fake }
    store.setActive(true)
    #expect(await until { await fake.subscribed })
    await fake.emit(#"{"type":"hello","hostId":"h1","rev":1,"catchUp":1}"#)
    await fake.emit(threadBotEvent(rev: 1))
    #expect(await until { store.rosterIsCurrent && store.bots["b1"]?.work.first?.talk == true })
    return (store, fake, suite)
}

private let thread = WorkThread(botId: "b1", taskId: "i1", threadId: "thread-1")

private func threadBotEvent(rev: Int, talk: Bool = true) -> String {
    #"{"type":"bot","bot":{"id":"b1","name":"Bot","rev":\#(rev),"work":[{"id":"i1","title":"Fix login","status":"working","thread":"thread-1","talk":\#(talk)}]}}"#
}

private func threadWrites(_ fake: FakeRemote) async -> [String] {
    await fake.calls.filter { ["upload", "uploadToExpectedThread", "send", "sendToExpectedThread"].contains($0) }
}

/// A message written to a task's thread names the bot and its task, shows in the thread's transcript at once, and
/// never enters a chat.
@MainActor @Test func aMessageToAThreadGoesToItsTaskAndShowsInItsTranscript() async throws {
    let (store, fake, suite) = await threadStore()
    defer { store.retire(); UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }

    store.send("  Also the docs ", to: thread, nonce: "n1")
    #expect(store.threadEntries["thread-1"]?.map(\.id) == ["local-n1"])
    #expect(store.threadEntries["thread-1"]?.first?.data.status == "sending")
    // The computer's copy takes its place.
    #expect(await until { store.threadEntries["thread-1"]?.map(\.id) == ["e1"] })
    #expect(await fake.bodies["send"] == [
        "botId": "b1", "taskId": "i1", "expectedThreadId": "thread-1", "text": "Also the docs", "clientNonce": "n1"
    ])
    #expect(store.entries.isEmpty)
}

private enum ThreadReconnect: CaseIterable, Sendable {
    case unchanged, restoredWithoutReceipt, restoredWithHistory, restoredWithLiveReceipt
}

@MainActor @Test(arguments: [false, true])
func anOpeningHelloChecksTheThreadHistoryHeldWhenSubscribing(restored: Bool) async throws {
    var events: [AnalyticsEvent] = []
    let (store, fake, suite) = await threadStore { events.append($0) }
    defer { store.retire(); UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let held = #"{"entries":[{"id":"held","seq":4,"botId":"thread-1","rev":4,"kind":"agent","turn":1,"data":{"text":"Held"},"createdAt":1,"updatedAt":1}]}"#
    await fake.setThreadEntries(held)
    _ = try await store.fetchThreadEntries(thread.botId, thread: thread.threadId)
    let epoch = store.threadHistoryEpoch
    let stream = try #require(store.historyStream)

    await fake.endEvents()
    try #require(await until { await fake.subscribed })
    try #require(store.live != nil && store.historyStream == nil)

    let newer = #"{"entries":[{"id":"newer","seq":7,"botId":"thread-1","rev":7,"kind":"agent","turn":1,"data":{"text":"Newer"},"createdAt":1,"updatedAt":1}]}"#
    await fake.setThreadEntries(newer)
    let page = try await store.fetchThreadEntries(thread.botId, thread: thread.threadId)
    #expect(page.map(\.id) == ["newer"])
    let hostRev = restored ? 3 : 5
    await fake.emit(#"{"type":"hello","hostId":"h1","rev":\#(hostRev),"catchUp":0}"#)
    try #require(await until { store.rosterIsCurrent && store.historyStream != stream })

    #expect(store.threadHistoryEpoch == epoch + (restored ? 1 : 0))
    #expect(store.threadHistoryRevision == (restored ? 0 : 7))
    #expect(events.contains(.threadHistoryAheadOfHello) == !restored)
}

@MainActor @Test(arguments: ThreadReconnect.allCases)
private func aLateThreadReplyCannotConfirmAnEntryLostToRestore(_ reconnect: ThreadReconnect) async throws {
    var events: [AnalyticsEvent] = []
    let (store, fake, suite) = await threadStore { events.append($0) }
    defer { store.retire(); UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let file = OutgoingFile(name: "report.bin", data: Data([1, 2, 3]))
    let nonce = "original"
    let epoch = store.threadHistoryEpoch
    let stream = try #require(store.historyStream)
    let old = #"{"id":"old-ack","seq":5,"botId":"thread-1","rev":5,"kind":"user","turn":1,"data":{"text":"Original","clientNonce":"original"},"createdAt":1,"updatedAt":1}"#
    await fake.holdNextThreadSend()
    store.send("Original", to: thread, files: [file], nonce: nonce)
    store.setComposerDraft("New draft", for: thread.draftKey)
    try #require(await until { await fake.hasHeldThreadSend })
    // The old stream could already have shown the accepted message without finishing the RPC.
    await fake.emit(#"{"type":"threadEntry","thread":"thread-1","entry":\#(old)}"#)
    try #require(await until { store.rev == 5 })
    #expect(store.threadEntries[thread.threadId]?.mergingThreadEntries([]).map(\.id) == ["old-ack"])

    await fake.set(.connecting)
    try #require(await until { store.live == nil })
    await fake.set(.ready(.direct))
    try #require(await until { await fake.eventSubscriptionCount == 2 })
    let hostRev = reconnect == .unchanged ? 5 : 4
    await fake.emit(#"{"type":"hello","hostId":"h1","rev":\#(hostRev),"catchUp":0}"#)
    if reconnect != .unchanged {
        try #require(await until { await fake.eventSubscriptionCount == 3 })
        await fake.emit(#"{"type":"hello","hostId":"h1","rev":4,"catchUp":1}"#)
        await fake.emit(#"{"type":"bot","bot":{"id":"b1","name":"Bot","rev":1,"work":[{"id":"i1","title":"Fix login","status":"working","thread":"thread-1","talk":true}]}}"#)
    }
    try #require(await until { store.rosterIsCurrent && store.historyStream != stream })
    if reconnect == .unchanged {
        await fake.answerThreadSend(#"{"entry":\#(old)}"#)
        try #require(await until { store.outgoingFiles[nonce] == nil })
        #expect(store.threadHistoryEpoch == epoch)
        #expect(store.threadEntries[thread.threadId]?.map(\.id) == ["old-ack"])
        #expect(events.isEmpty)
        return
    }
    #expect(store.threadHistoryEpoch != epoch)

    let hasMatch = reconnect == .restoredWithHistory || reconnect == .restoredWithLiveReceipt
    let savedId = hasMatch ? "old-ack" : "unrelated"
    let savedNonce = hasMatch ? nonce : "unrelated"
    let saved = #"{"id":"\#(savedId)","seq":5,"botId":"thread-1","rev":3,"kind":"user","turn":1,"data":{"text":"Original","clientNonce":"\#(savedNonce)"},"createdAt":1,"updatedAt":1}"#
    await fake.setThreadEntries(#"{"entries":[\#(saved)]}"#)
    let reloaded = try await store.fetchThreadEntries(thread.botId, thread: thread.threadId)
    #expect(reloaded.map(\.id) == [savedId])
    let hasLiveReceipt = reconnect == .restoredWithLiveReceipt
    if hasLiveReceipt {
        await fake.emit(#"{"type":"threadEntry","thread":"thread-1","entry":\#(saved)}"#)
        try #require(await until { store.threadEntries[thread.threadId]?.contains(where: { $0.id == savedId }) == true })
    }
    await fake.answerThreadSend(#"{"entry":\#(old)}"#)
    if hasLiveReceipt {
        try #require(await until { store.outgoingFiles[nonce] == nil })
        #expect(store.threadEntries[thread.threadId] == reloaded)
        #expect(events == [.chatStreamRestoreRestart])
    } else {
        try #require(await until { store.threadEntries[thread.threadId]?.first?.data.status == "failed" })
        let failed = try #require(store.threadEntries[thread.threadId]?.first)
        #expect(store.threadEntries[thread.threadId]?.map(\.id) == [Entry.localId(nonce)])
        #expect(failed.data.text == "Original")
        #expect(failed.data.clientNonce == nonce)
        #expect(store.outgoingFiles[nonce]?.first?.data == file.data)
        #expect(events == [.chatStreamRestoreRestart, .threadSendReplyDiscardedAfterReset])
        store.retry(failed, in: thread)
        try #require(await until { store.threadEntries[thread.threadId]?.map(\.id) == ["e2"] })
        #expect(await fake.bodies["sendToExpectedThread"]?["clientNonce"] == nonce)
        #expect(await fake.bodies["sendToExpectedThread"]?["expectedThreadId"] == thread.threadId)
        #expect(await threadWrites(fake) == ["upload", "send", "uploadToExpectedThread", "sendToExpectedThread"])
    }
    #expect(store.composerDraft(for: thread.draftKey) == "New draft")
}

private enum LiveThreadRemoval: CaseIterable, Sendable {
    case sameEntry, withoutNonceAfterPrune, stale, staleAfterPrune, recalledAtSameRevision, otherEntry, otherThread, wrongOwner
}

@MainActor @Test(arguments: [false, true])
func anOfflineRemovedThreadRetryWaitsForTheNewStream(restored: Bool) async throws {
    var recoveries = 0
    let (store, fake, suite) = await threadStore { if $0 == .threadResendAfterRemoval { recoveries += 1 } }
    defer { store.retire(); UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let original = "original"
    let file = OutgoingFile(name: "report.bin", data: Data([1, 2, 3]))
    let saved = #"{"id":"saved","seq":2,"botId":"thread-1","rev":4,"kind":"user","turn":1,"data":{"text":"Original","clientNonce":"original"},"createdAt":1,"updatedAt":1}"#
    let removal = #"{"id":"saved","seq":2,"botId":"thread-1","rev":7,"kind":"user","turn":1,"data":{"removed":true,"clientNonce":"original"},"createdAt":1,"updatedAt":2}"#
    await fake.holdNextThreadSend()
    store.send("Original", to: thread, files: [file], nonce: original)
    try #require(await until { await fake.hasHeldThreadSend })
    await fake.emit(#"{"type":"threadEntry","thread":"thread-1","entry":\#(removal)}"#)
    try #require(await until { store.threadSendEvidence[original] == .removed })
    await fake.answerThreadSend(#"{"entry":\#(removal)}"#)
    try #require(await until { store.threadEntries[thread.threadId]?.last?.data.status == "failed" })
    let failed = try #require(store.threadEntries[thread.threadId]?.last)
    let epoch = store.threadHistoryEpoch
    let stream = try #require(store.historyStream)

    await fake.set(.connecting)
    try #require(await until { store.live == nil })
    await fake.holdNextThreadSend()
    store.retry(failed, in: thread)
    store.retry(failed, in: thread)
    #expect(store.threadEntries[thread.threadId]?.last?.id == Entry.localId(original))
    #expect(store.threadEntries[thread.threadId]?.last?.data.status == "sending")
    #expect(store.outgoingFiles[original]?.map(\.id) == [file.id])
    try #require(await until { store.waiting > 0 })

    await fake.set(.ready(.direct))
    try #require(await until { await fake.eventSubscriptionCount == 2 })
    let revision = restored ? 4 : 8
    await fake.emit(#"{"type":"hello","hostId":"h1","rev":\#(revision),"catchUp":1}"#)
    if restored {
        try #require(await until { await fake.eventSubscriptionCount == 3 })
        await fake.emit(#"{"type":"hello","hostId":"h1","rev":4,"catchUp":1}"#)
    }
    try #require(await until {
        store.waiting == 0 && store.live != nil && store.eventStream != nil
            && store.eventStream != stream && store.historyStream == nil
    })
    let openingStream = try #require(store.eventStream)
    try #require(restored ? store.threadHistoryEpoch > epoch : store.threadHistoryEpoch == epoch)
    #expect(await threadWrites(fake) == ["upload", "send"])
    await fake.emit(threadBotEvent(rev: restored ? 1 : revision))
    try #require(await until { store.historyStream == openingStream })
    try #require(await until { await fake.hasHeldThreadSend })
    let request = try #require(await fake.rawBodies["sendToExpectedThread"])
    let body = try #require(JSONSerialization.jsonObject(with: request) as? [String: Any])
    let nonce = try #require(body["clientNonce"] as? String)
    #expect((nonce == original) == restored)
    #expect(body["expectedThreadId"] as? String == thread.threadId)
    #expect(body["text"] as? String == "Original")
    #expect((body["attachments"] as? [String])?.count == 1)
    let upload = try #require(await fake.rawBodies["uploadToExpectedThread"])
    let chunk = try #require(JSONSerialization.jsonObject(with: upload) as? [String: Any])
    #expect(chunk["expectedThreadId"] as? String == thread.threadId)
    #expect(chunk["data"] as? String == file.data.base64EncodedString())
    #expect(await threadWrites(fake) == ["upload", "send", "uploadToExpectedThread", "sendToExpectedThread"])
    let receipt = restored ? saved : saved.replacingOccurrences(of: "saved", with: "replacement")
        .replacingOccurrences(of: "original", with: nonce).replacingOccurrences(of: #""rev":4"#, with: #""rev":9"#)
    await fake.answerThreadSend(#"{"entry":\#(receipt)}"#)
    try #require(await until { store.outgoingFiles[nonce] == nil })
    #expect(store.threadEntries[thread.threadId]?.threadTranscript.rest.map(\.id) == [restored ? "saved" : "replacement"])
    #expect(recoveries == (restored ? 0 : 1))
}

@MainActor @Test func reconnectingDuringUploadDoesNotCommitAFreshThreadNonce() async throws {
    let (store, fake, suite) = await threadStore()
    defer { store.retire(); UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let nonce = "original"
    let file = OutgoingFile(name: "report.bin", data: Data([1, 2, 3]))
    let removed = #"{"id":"saved","seq":2,"botId":"thread-1","rev":7,"kind":"user","turn":1,"data":{"removed":true,"clientNonce":"original"},"createdAt":1,"updatedAt":2}"#
    await fake.holdNextThreadSend()
    store.send("Original", to: thread, files: [file], nonce: nonce)
    try #require(await until { await fake.hasHeldThreadSend })
    await fake.answerThreadSend(#"{"entry":\#(removed)}"#)
    try #require(await until { store.threadEntries[thread.threadId]?.last?.data.status == "failed" })
    let failed = try #require(store.threadEntries[thread.threadId]?.last)
    let oldStream = try #require(store.historyStream)

    await fake.holdNextThreadUpload()
    store.retry(failed, in: thread)
    try #require(await until { await fake.hasHeldThreadUpload })
    await fake.set(.connecting)
    try #require(await until { store.live == nil })
    await fake.set(.ready(.direct))
    try #require(await until { await fake.eventSubscriptionCount == 2 })
    await fake.emit(#"{"type":"hello","hostId":"h1","rev":7,"catchUp":0}"#)
    try #require(await until { store.rosterIsCurrent && store.historyStream != oldStream })
    await fake.answerThreadUpload()
    try #require(await until { store.threadEntries[thread.threadId]?.last?.data.status == "failed" })
    #expect(store.threadEntries[thread.threadId]?.last == failed)
    #expect(store.outgoingFiles[nonce]?.map(\.id) == [file.id])
    #expect(await threadWrites(fake) == ["upload", "send", "uploadToExpectedThread"])
}

@MainActor @Test(arguments: LiveThreadRemoval.allCases, [false, true])
private func aThreadSendKeepsItsRetryCopyWhenItsLiveReceiptIsRemoved(_ removal: LiveThreadRemoval, successfulReply: Bool) async throws {
    var events: [AnalyticsEvent] = []
    let (store, fake, suite) = await threadStore { events.append($0) }
    defer { store.retire(); UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }

    let nonce = "original"
    let file = OutgoingFile(name: "report.bin", data: Data([1, 2, 3]))
    let epoch = store.threadHistoryEpoch
    let accepted = #"{"id":"accepted","seq":2,"botId":"thread-1","rev":5,"kind":"user","turn":1,"data":{"text":"Original","clientNonce":"original"},"createdAt":1,"updatedAt":1}"#
    await fake.holdNextThreadSend()
    store.send("Original", to: thread, files: [file], nonce: nonce)
    try #require(await until { await fake.hasHeldThreadSend })
    await fake.emit(#"{"type":"threadEntry","thread":"thread-1","entry":\#(accepted)}"#)
    try #require(await until { store.rev == 5 })
    #expect(store.threadEntries[thread.threadId]?.mergingThreadEntries([]).threadTranscript.rest.map(\.id) == ["accepted"])
    #expect(store.outgoingFiles[nonce]?.map(\.id) == [file.id])

    if removal == .withoutNonceAfterPrune || removal == .staleAfterPrune {
        await fake.emit(#"{"type":"bot","bot":{"id":"b1","name":"Bot","rev":6,"work":[]}}"#)
        try #require(await until { store.threadEntries[thread.threadId]?.map(\.id) == [Entry.localId(nonce)] })
    }
    let eventThread = removal == .otherThread ? "thread-2" : thread.threadId
    let owner = removal == .wrongOwner ? "thread-2" : eventThread
    let id = removal == .otherEntry ? "unrelated" : "accepted"
    let rev: Int
    let data: String
    switch removal {
    case .recalledAtSameRevision:
        rev = 5
        data = #"{"removed":true,"recalled":1710000000000,"clientNonce":"original"}"#
    case .stale, .staleAfterPrune:
        rev = 4
        data = #"{"removed":true,"clientNonce":"original"}"#
    case .withoutNonceAfterPrune:
        rev = 7
        data = #"{"removed":true}"#
    default:
        rev = 7
        data = #"{"removed":true,"clientNonce":"original"}"#
    }
    await fake.emit(#"{"type":"threadEntry","thread":"\#(eventThread)","entry":{"id":"\#(id)","seq":2,"botId":"\#(owner)","rev":\#(rev),"kind":"user","turn":1,"data":\#(data),"createdAt":1,"updatedAt":2}}"#)
    await fake.emit(#"{"type":"threadEntry","thread":"marker","entry":{"id":"marker","seq":1,"botId":"marker","rev":8,"kind":"agent","turn":1,"data":{},"createdAt":1,"updatedAt":1}}"#)
    try #require(await until { store.rev == 8 })
    if removal == .withoutNonceAfterPrune {
        await fake.emit(#"{"type":"bot","bot":{"id":"b1","name":"Bot","rev":9,"work":[]}}"#)
        try #require(await until { store.rev == 9 })
        #expect(store.threadEntries[thread.threadId]?.map(\.id) == [Entry.localId(nonce)])
    }
    #expect(store.threadHistoryEpoch == epoch)

    await fake.answerThreadSend(successfulReply ? #"{"entry":\#(accepted)}"# : "{}")
    if removal == .sameEntry || removal == .withoutNonceAfterPrune {
        try #require(await until { store.threadEntries[thread.threadId]?.last?.data.status == "failed" })
        let shown = store.threadEntries[thread.threadId]?.mergingThreadEntries([]).threadTranscript.rest
        let failed = try #require(shown?.first)
        #expect(shown?.map(\.id) == [Entry.localId(nonce)])
        #expect(failed.data.text == "Original")
        #expect(failed.data.clientNonce == nonce)
        #expect(store.outgoingFiles[nonce]?.map(\.id) == [file.id])
        #expect(store.outgoingFiles[nonce]?.map(\.data) == [file.data])
        #expect(events == (successfulReply ? [.threadSendReceiptRevoked, .threadSendReplySupersededByRemoval] : [.threadSendReceiptRevoked]))
        let refreshed = WorkThread(botId: thread.botId, taskId: thread.taskId, threadId: "replacement")
        await fake.holdNextThreadSend()
        store.retry(failed, in: refreshed)
        store.retry(failed, in: refreshed)
        try #require(await until { await fake.hasHeldThreadSend })
        let freshNonce = try #require(store.lastSentNonce)
        #expect(freshNonce != nonce)
        #expect(store.outgoingFiles[nonce] == nil)
        #expect(store.outgoingFiles[freshNonce]?.map(\.id) == [file.id])
        let send = try #require(await fake.rawBodies["sendToExpectedThread"])
        let body = try #require(JSONSerialization.jsonObject(with: send) as? [String: Any])
        #expect(body["clientNonce"] as? String == freshNonce)
        #expect(body["expectedThreadId"] as? String == thread.threadId)
        #expect(body["taskId"] as? String == thread.taskId)
        #expect(body["botId"] as? String == thread.botId)
        #expect(body["text"] as? String == "Original")
        #expect((body["attachments"] as? [String])?.count == 1)
        let upload = try #require(await fake.rawBodies["uploadToExpectedThread"])
        let chunk = try #require(JSONSerialization.jsonObject(with: upload) as? [String: Any])
        #expect(chunk["expectedThreadId"] as? String == thread.threadId)
        #expect(chunk["data"] as? String == file.data.base64EncodedString())
        #expect(await threadWrites(fake) == ["upload", "send", "uploadToExpectedThread", "sendToExpectedThread"])
        let recovery = events.filter { $0 == .threadResendAfterRemoval }
        #expect(recovery.map(\.name) == ["thread_resend_after_removal"])
        #expect(recovery.allSatisfy { $0.properties.isEmpty })

        // Even if a reply carries the removed attempt or its stale accepted copy, it cannot settle the new nonce.
        await fake.answerThreadSend(#"{"entry":\#(accepted)}"#)
        try #require(await until { store.threadEntries[thread.threadId]?.last?.data.status == "failed" })
        let replacement = try #require(store.threadEntries[thread.threadId]?.last)
        #expect(replacement.id == Entry.localId(freshNonce))
        #expect(store.outgoingFiles[freshNonce]?.map(\.id) == [file.id])
        #expect(store.threadEntries[refreshed.threadId] == nil)
        #expect(events.last == .threadResendAfterRemoval)

        let fresh = accepted.replacingOccurrences(of: "accepted", with: "fresh")
            .replacingOccurrences(of: #""rev":5"#, with: #""rev":10"#)
            .replacingOccurrences(of: #""clientNonce":"original""#, with: #""clientNonce":"\#(freshNonce)""#)
        await fake.emit(#"{"type":"threadEntry","thread":"thread-1","entry":\#(fresh)}"#)
        try #require(await until { store.outgoingFiles[freshNonce] == nil })
        #expect(store.threadEntries[thread.threadId]?.mergingThreadEntries([]).threadTranscript.rest.map(\.id) == ["fresh"])
    } else {
        try #require(await until { store.outgoingFiles[nonce] == nil })
        let shown = store.threadEntries[thread.threadId]?.mergingThreadEntries([]).threadTranscript.rest
        let hidden = !successfulReply && removal == .staleAfterPrune
        #expect(shown?.map(\.id) == (hidden ? [] : ["accepted"]))
        #expect(store.lastError == nil)
        #expect(events.isEmpty)
    }
}

private enum QueuedRecall: CaseIterable, Sendable {
    case event, eventWithoutNonceAfterPrune, sendReply
}

@MainActor @Test(arguments: QueuedRecall.allCases)
private func editingALiveQueuedThreadMessageDoesNotLeaveAResend(_ recall: QueuedRecall) async throws {
    var events: [AnalyticsEvent] = []
    let (store, fake, suite) = await threadStore { events.append($0) }
    defer { store.retire(); UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let nonce = "original"
    let file = OutgoingFile(name: "report.bin", data: Data([1, 2, 3]))
    let draftFile = OutgoingFile(name: "draft.txt", data: Data([4]))
    await fake.holdNextThreadSend()
    store.send("Original", to: thread, files: [file], nonce: nonce)
    try #require(await until { await fake.hasHeldThreadSend })
    let send = try #require(await fake.rawBodies["send"])
    let body = try #require(JSONSerialization.jsonObject(with: send) as? [String: Any])
    let uploadId = try #require((body["attachments"] as? [String])?.first)
    let recalledFileId = try #require(UUID(uuidString: uploadId))
    let attachment = #"{"id":"\#(uploadId)","name":"report.bin","size":3}"#
    let queued = #"{"id":"accepted","seq":2,"botId":"thread-1","rev":5,"kind":"user","turn":1,"data":{"text":"Original","status":"queued","clientNonce":"original","attachments":[\#(attachment)]},"createdAt":1,"updatedAt":1}"#
    await fake.emit(#"{"type":"threadEntry","thread":"thread-1","entry":\#(queued)}"#)
    try #require(await until { store.rev == 5 })

    let row = try #require(store.threadEntries[thread.threadId]?.mergingThreadEntries([]).threadTranscript.queue(working: true).first)
    #expect(row.id == "accepted")
    #expect(store.outgoingFiles[nonce]?.first?.data == file.data)

    store.setComposerDraft("New draft", for: thread.draftKey)
    store.addComposerFiles([draftFile], for: thread.draftKey)
    await fake.setRecallAnswer(#"{"text":"Original","attachments":[\#(attachment)]}"#)
    if recall == .eventWithoutNonceAfterPrune {
        await fake.emit(#"{"type":"bot","bot":{"id":"b1","name":"Bot","rev":6,"work":[]}}"#)
        try #require(await until { store.threadEntries[thread.threadId]?.map(\.id) == [Entry.localId(nonce)] })
        await fake.emit(threadBotEvent(rev: 7))
        try #require(await until { store.isCurrentDraftTarget(thread) })
        #expect(store.threadEntries[thread.threadId]?.map(\.id) == [Entry.localId(nonce)])
    }
    store.recallQueued(row, in: thread)
    try #require(await until { store.lastRecall?.draftKey == thread.draftKey && store.answering[row.id] == nil })
    #expect(store.outgoingFiles[nonce] == nil)
    let request = try #require(await fake.rawBodies["recallQueuedForEdit"])
    let recallBody = try #require(JSONSerialization.jsonObject(with: request) as? [String: Any])
    #expect(recallBody["entryId"] as? String == row.id)
    #expect(recallBody["botId"] as? String == thread.botId)
    #expect(recallBody["taskId"] as? String == thread.taskId)
    #expect(recallBody["expectedThreadId"] as? String == thread.threadId)
    #expect(recallBody["draftMerged"] as? Bool == true)

    var tombstone = #"{"id":"accepted","seq":2,"botId":"thread-1","rev":8,"kind":"user","turn":1,"data":{"removed":true,"recalled":1710000000000,"clientNonce":"original"},"createdAt":1,"updatedAt":2}"#
    if recall == .eventWithoutNonceAfterPrune {
        tombstone = tombstone.replacingOccurrences(of: #","clientNonce":"original""#, with: "")
    }
    if recall == .sendReply {
        await fake.answerThreadSend(#"{"entry":\#(tombstone)}"#)
    } else {
        await fake.emit(#"{"type":"threadEntry","thread":"thread-1","entry":\#(tombstone)}"#)
        try #require(await until { store.rev == 8 })
        await fake.answerThreadSend(#"{"entry":\#(queued)}"#)
    }
    try #require(await until { store.outgoingFiles[nonce] == nil })
    #expect(store.threadEntries[thread.threadId]?.map(\.id) == [row.id])
    #expect(store.threadEntries[thread.threadId]?.threadTranscript.rest.isEmpty == true)
    #expect(store.composerDraft(for: thread.draftKey) == "Original\n\nNew draft")
    let files = store.composerFiles(for: thread.draftKey)
    #expect(files.map(\.id) == [recalledFileId, draftFile.id])
    #expect(files.map(\.data) == [file.data, draftFile.data])
    #expect(files.map(\.uploaded) == [true, false])
    #expect(events.isEmpty)
}

private enum RecallReconnect: CaseIterable, Sendable {
    case sameHost, restored, replaced
}

@MainActor @Test(arguments: RecallReconnect.allCases)
private func confirmedQueuedSendKeepsItsRecalledDraftOnlyOnTheSameMirror(_ reconnect: RecallReconnect) async throws {
    var reports: [AnalyticsEvent] = []
    let (store, fake, suite) = await threadStore { reports.append($0) }
    defer { store.retire(); UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let file = OutgoingFile(name: "report.bin", data: Data([1, 2, 3]))
    let draftFile = OutgoingFile(name: "notes.txt", data: Data([4]))
    await fake.holdNextThreadSend()
    store.send("Original", to: thread, files: [file], nonce: "confirmed")
    try #require(await until { await fake.hasHeldThreadSend })
    let request = try #require(await fake.rawBodies["send"])
    let body = try #require(JSONSerialization.jsonObject(with: request) as? [String: Any])
    let upload = try #require((body["attachments"] as? [String])?.first)
    let uploadId = try #require(UUID(uuidString: upload))
    let attachment = #"{"id":"\#(upload)","name":"report.bin","size":3}"#
    let queued = #"{"id":"accepted","seq":2,"botId":"thread-1","rev":5,"kind":"user","turn":1,"data":{"text":"Original","status":"queued","clientNonce":"confirmed","attachments":[\#(attachment)]},"createdAt":1,"updatedAt":1}"#
    await fake.answerThreadSend(#"{"entry":\#(queued)}"#)
    try #require(await until { store.threadEntries[thread.threadId]?.map(\.id) == ["accepted"] })
    #expect(store.outgoingFiles["confirmed"] == nil)
    await fake.emit(#"{"type":"threadEntry","thread":"thread-1","entry":\#(queued)}"#)
    try #require(await until { store.rev == 5 })
    let row = try #require(store.threadEntries[thread.threadId]?.first)
    let stream = try #require(store.historyStream)
    let epoch = store.threadHistoryEpoch

    await fake.holdNextRecall()
    store.recallQueued(row, in: thread)
    try #require(await until { await fake.hasHeldRecall })
    store.setComposerDraft("Keep typing", for: thread.draftKey)
    store.addComposerFiles([draftFile], for: thread.draftKey)
    await fake.set(.connecting)
    try #require(await until { store.live == nil })
    await fake.set(.ready(.direct))
    try #require(await until { await fake.eventSubscriptionCount == 2 })
    await fake.answerRecall(.success(#"{"text":"Original","attachments":[\#(attachment)]}"#))
    try #require(await until { store.waiting > 0 })
    #expect(store.answering[row.id] != nil)
    #expect(store.lastRecall == nil)
    #expect(store.composerDraft(for: thread.draftKey) == "Keep typing")

    if reconnect == .restored {
        await fake.emit(#"{"type":"hello","hostId":"h1","rev":4,"catchUp":0}"#)
        try #require(await until { await fake.eventSubscriptionCount == 3 })
    }
    let host = reconnect == .replaced ? "h2" : "h1"
    let head = reconnect == .restored ? 4 : 7
    await fake.emit(#"{"type":"hello","hostId":"\#(host)","rev":\#(head),"catchUp":1}"#)
    if reconnect == .sameHost {
        let removed = #"{"id":"accepted","seq":2,"botId":"thread-1","rev":7,"kind":"user","turn":1,"data":{"removed":true,"recalled":1710000000000},"createdAt":1,"updatedAt":2}"#
        await fake.emit(#"{"type":"threadEntry","thread":"thread-1","entry":\#(removed)}"#)
    } else {
        await fake.emit(#"{"type":"bot","bot":{"id":"b1","name":"Bot","rev":\#(head),"work":[{"id":"i1","title":"Fix login","status":"working","thread":"thread-1","talk":true}]}}"#)
    }
    try #require(await until { store.rosterIsCurrent && store.historyStream != stream && store.answering[row.id] == nil })
    #expect(await fake.calls.filter { $0 == "recallQueuedForEdit" }.count == 1)
    if reconnect == .sameHost {
        #expect(store.threadHistoryEpoch == epoch)
        #expect(store.lastError == nil)
        #expect(store.lastRecall?.draftKey == thread.draftKey)
        #expect(store.composerDraft(for: thread.draftKey) == "Original\n\nKeep typing")
        #expect(store.composerFiles(for: thread.draftKey).map(\.id) == [uploadId, draftFile.id])
        #expect(store.composerFiles(for: thread.draftKey).map(\.uploaded) == [true, false])
        #expect(reports == [.threadRecallRecoveredAfterReconnect])
    } else {
        #expect(store.threadHistoryEpoch > epoch)
        #expect(store.lastError != nil)
        #expect(store.lastRecall == nil)
        #expect(store.composerDraft(for: thread.draftKey) == (reconnect == .restored ? "Keep typing" : ""))
        #expect(!store.composerFiles(for: thread.draftKey).contains { $0.uploaded })
        #expect(!reports.contains(.threadRecallRecoveredAfterReconnect))
    }
}

private enum ThreadEditRace: CaseIterable, Sendable {
    case eventBeforeSuccess, eventBeforeError, errorBeforeEvent, sendReplyBeforeEvent
    case plainUnqueue, competingRecall, staleEvent, restoredMirror, movedTask, incompleteReply
}

@MainActor @Test(arguments: ThreadEditRace.allCases)
private func onlyAConfirmedThreadEditReplacesThePendingSend(_ race: ThreadEditRace) async throws {
    let (store, fake, suite) = await threadStore()
    defer { store.retire(); UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    #expect(store.supportsRecall)
    let nonce = "original"
    let file = OutgoingFile(name: "report.bin", data: Data([1, 2, 3]))
    let draftFile = OutgoingFile(name: "new.txt", data: Data([4]))
    await fake.holdNextThreadSend()
    store.send("Original", to: thread, files: [file], nonce: nonce)
    try #require(await until { await fake.hasHeldThreadSend })
    let send = try #require(await fake.rawBodies["send"])
    let body = try #require(JSONSerialization.jsonObject(with: send) as? [String: Any])
    let uploadId = try #require((body["attachments"] as? [String])?.first)
    let attachment = #"{"id":"\#(uploadId)","name":"report.bin","size":3}"#
    let queued = #"{"id":"accepted","seq":2,"botId":"thread-1","rev":5,"kind":"user","turn":1,"data":{"text":"Original","status":"queued","clientNonce":"original","attachments":[\#(attachment)]},"createdAt":1,"updatedAt":1}"#
    await fake.emit(#"{"type":"threadEntry","thread":"thread-1","entry":\#(queued)}"#)
    try #require(await until { store.rev == 5 })
    let row = try #require(store.threadEntries[thread.threadId]?.first)
    await fake.holdNextRecall()
    store.recallQueued(row, in: thread)
    try #require(await until { await fake.hasHeldRecall })
    store.setComposerDraft("Newer draft", for: thread.draftKey)
    store.addComposerFiles([draftFile], for: thread.draftKey)

    if race == .errorBeforeEvent {
        await fake.answerRecall(.failure(.unreachable))
        try #require(await until { store.lastError != nil && store.answering[row.id] == nil })
    } else if race == .sendReplyBeforeEvent {
        await fake.answerThreadSend(#"{"entry":\#(queued)}"#)
        try #require(await until {
            store.threadEntries[thread.threadId]?.last?.data.status == "failed" || store.outgoingFiles[nonce] == nil
        })
    } else if race == .restoredMirror {
        await fake.setThreadEntries(#"{"entries":[{"id":"held","seq":6,"botId":"thread-1","rev":6,"kind":"agent","turn":1,"data":{},"createdAt":1,"updatedAt":1}]}"#)
        _ = try await store.fetchThreadEntries(thread.botId, thread: thread.threadId)
        let stream = store.historyStream
        let epoch = store.threadHistoryEpoch
        await fake.set(.connecting)
        try #require(await until { store.live == nil })
        await fake.set(.ready(.direct))
        try #require(await until { await fake.eventSubscriptionCount == 2 })
        await fake.emit(#"{"type":"hello","hostId":"h1","rev":5,"catchUp":0}"#)
        try #require(await until { store.rosterIsCurrent && store.historyStream != stream })
        #expect(store.threadHistoryEpoch == epoch + 1)
    } else if race == .movedTask {
        await fake.emit(#"{"type":"bot","bot":{"id":"b1","name":"Bot","rev":6,"work":[{"id":"i1","title":"Fix login","status":"working","thread":"new-thread","talk":true}]}}"#)
        try #require(await until { store.rev == 6 })
    }

    let recalled = race == .plainUnqueue ? "" : #","recalled":1710000000000"#
    let removalNonce = race == .eventBeforeSuccess ? "" : #","clientNonce":"original""#
    let removalRev = race == .staleEvent ? 5 : 8
    let tombstone = #"{"id":"accepted","seq":2,"botId":"thread-1","rev":\#(removalRev),"kind":"user","turn":1,"data":{"removed":true\#(removalNonce)\#(recalled)},"createdAt":1,"updatedAt":2}"#
    await fake.emit(#"{"type":"threadEntry","thread":"thread-1","entry":\#(tombstone)}"#)
    await fake.emit(#"{"type":"threadEntry","thread":"thread-1","entry":{"id":"barrier","seq":3,"botId":"thread-1","rev":9,"kind":"agent","turn":2,"data":{},"createdAt":1,"updatedAt":1}}"#)
    try #require(await until { store.rev == 9 })
    let localId = Entry.localId(nonce)
    #expect(store.threadEntries[thread.threadId]?.first(where: { $0.id == localId })?.data.text == "Original")
    #expect(store.outgoingFiles[nonce]?.first?.data == file.data)
    #expect(store.composerDraft(for: thread.draftKey) == "Newer draft")
    #expect(store.composerFiles(for: thread.draftKey).map(\.id) == [draftFile.id])
    #expect(store.lastRecall == nil)

    let success = #"{"text":"Original","attachments":[\#(attachment)]}"#
    switch race {
    case .eventBeforeSuccess, .restoredMirror, .movedTask: await fake.answerRecall(.success(success))
    case .incompleteReply: await fake.answerRecall(.success(#"{"text":"Original"}"#))
    case .competingRecall: await fake.answerRecall(.success(#"{"refused":"gone"}"#))
    case .errorBeforeEvent: break
    default: await fake.answerRecall(.failure(.unreachable))
    }
    try #require(await until { store.answering[row.id] == nil })
    await fake.answerThreadSend(#"{"entry":\#(queued)}"#)

    if race == .eventBeforeSuccess {
        let recall = try #require(store.lastRecall)
        await fake.emit(#"{"type":"threadEntry","thread":"thread-1","entry":\#(tombstone)}"#)
        await fake.emit(#"{"type":"threadEntry","thread":"thread-1","entry":\#(tombstone.replacingOccurrences(of: #""rev":8"#, with: #""rev":10"#))}"#)
        try #require(await until { store.rev == 10 })
        #expect(store.lastRecall == recall)
        #expect(store.threadEntries[thread.threadId]?.contains { $0.id == localId } == false)
        #expect(store.outgoingFiles[nonce] == nil)
        #expect(store.composerDraft(for: thread.draftKey) == "Original\n\nNewer draft")
        #expect(store.composerFiles(for: thread.draftKey).map(\.data) == [file.data, draftFile.data])
    } else if race == .movedTask {
        let replacement = WorkThread(botId: thread.botId, taskId: thread.taskId, threadId: "new-thread")
        let kept = try #require(store.movedThreadEdits(for: replacement).first)
        #expect(kept.original == thread && kept.text == "Original")
        #expect(kept.files.first?.id.uuidString.lowercased() == uploadId.lowercased())
        #expect(store.localThreadSend(nonce, thread: thread.threadId) == nil)
        #expect(store.outgoingFiles[nonce] == nil)
        #expect(store.lastRecall == nil)
        #expect(store.composerDraft(for: replacement.draftKey) == "Newer draft")
        #expect(store.composerFiles(for: replacement.draftKey).map(\.id) == [draftFile.id])
    } else {
        try #require(await until { store.threadEntries[thread.threadId]?.last?.data.status == "failed" })
        #expect(store.lastRecall == nil)
        #expect(store.composerDraft(for: thread.draftKey) == "Newer draft")
        #expect(store.composerFiles(for: thread.draftKey).map(\.id) == [draftFile.id])
        #expect(store.outgoingFiles[nonce]?.first?.data == file.data)
        #expect(store.threadEntries[thread.threadId]?.last?.data.text == "Original")
    }
}

@MainActor @Test(arguments: [false, true])
func aThreadRecallWithoutMatchingLiveEvidenceKeepsTheRetryCopy(historyOnly: Bool) async throws {
    let (store, fake, suite) = await threadStore()
    defer { store.retire(); UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let nonce = "original"
    let file = OutgoingFile(name: "report.bin", data: Data([1, 2, 3]))
    let accepted = #"{"id":"accepted","seq":2,"botId":"thread-1","rev":5,"kind":"user","turn":1,"data":{"text":"Original","clientNonce":"original"},"createdAt":1,"updatedAt":1}"#
    await fake.holdNextThreadSend()
    store.send("Original", to: thread, files: [file], nonce: nonce)
    try #require(await until { await fake.hasHeldThreadSend })
    if historyOnly {
        await fake.setThreadEntries(#"{"entries":[\#(accepted)]}"#)
        _ = try await store.fetchThreadEntries(thread.botId, thread: thread.threadId)
    } else {
        await fake.emit(#"{"type":"threadEntry","thread":"thread-1","entry":\#(accepted)}"#)
        try #require(await until { store.rev == 5 })
    }

    let recallNonce = historyOnly ? nonce : "unrelated"
    let tombstone = #"{"id":"accepted","seq":2,"botId":"thread-1","rev":8,"kind":"user","turn":1,"data":{"removed":true,"recalled":1710000000000,"clientNonce":"\#(recallNonce)"},"createdAt":1,"updatedAt":2}"#
    await fake.emit(#"{"type":"threadEntry","thread":"thread-1","entry":\#(tombstone)}"#)
    try #require(await until { store.rev == 8 })
    await fake.answerThreadSend(#"{"entry":\#(accepted)}"#)
    try #require(await until { store.threadEntries[thread.threadId]?.last?.data.status == "failed" })
    #expect(store.threadEntries[thread.threadId]?.threadTranscript.rest.map(\.id) == [Entry.localId(nonce)])
    #expect(store.outgoingFiles[nonce]?.first?.data == file.data)
}

@MainActor @Test(arguments: [false, true])
func aRemovedThreadReplyStartsOneGuardedReplacementUnlessHistoryReset(restored: Bool) async throws {
    let (store, fake, suite) = await threadStore()
    defer { store.retire(); UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let nonce = "original"
    let file = OutgoingFile(name: "report.bin", data: Data([1, 2, 3]))
    await fake.holdNextThreadSend()
    store.send("Original", to: thread, files: [file], nonce: nonce)
    try #require(await until { await fake.hasHeldThreadSend })
    if restored {
        let epoch = store.threadHistoryEpoch
        await fake.emit(threadBotEvent(rev: 2))
        try #require(await until { store.rev == 2 })
        await fake.set(.connecting)
        try #require(await until { store.live == nil })
        await fake.set(.ready(.direct))
        try #require(await until { await fake.eventSubscriptionCount == 2 })
        await fake.emit(#"{"type":"hello","hostId":"h1","rev":1,"catchUp":0}"#)
        try #require(await until { await fake.eventSubscriptionCount == 3 })
        await fake.emit(#"{"type":"hello","hostId":"h1","rev":1,"catchUp":1}"#)
        await fake.emit(threadBotEvent(rev: 1))
        try #require(await until { store.threadHistoryEpoch > epoch && store.rosterIsCurrent })
    }
    await fake.answerThreadSend(#"{"entry":{"id":"taken","seq":2,"botId":"thread-1","rev":5,"kind":"user","turn":1,"data":{"clientNonce":"original","removed":true},"createdAt":1,"updatedAt":2}}"#)
    try #require(await until { store.threadEntries[thread.threadId]?.last?.data.status == "failed" })
    let failed = try #require(store.threadEntries[thread.threadId]?.last)

    await fake.refuse("uploadToExpectedThread", "unknown method", status: 404)
    store.retry(failed, in: thread)
    try #require(await until { store.lastError != nil && store.threadEntries[thread.threadId]?.last?.data.status == "failed" })
    #expect(await threadWrites(fake) == ["upload", "send", "uploadToExpectedThread"])
    #expect(store.lastSentNonce == nonce)
    #expect(store.outgoingFiles[nonce]?.map(\.id) == [file.id])
    let retained = try #require(store.threadEntries[thread.threadId]?.last)

    await fake.refuse("uploadToExpectedThread", nil)
    store.retry(retained, in: thread)
    try #require(await until { store.threadEntries[thread.threadId]?.threadTranscript.rest.map(\.id) == ["e2"] })
    let next = try #require(store.lastSentNonce)
    #expect((next == nonce) == restored)
    #expect(store.outgoingFiles[next] == nil)
    #expect(await threadWrites(fake) == ["upload", "send", "uploadToExpectedThread", "uploadToExpectedThread", "sendToExpectedThread"])
    let request = try #require(await fake.rawBodies["sendToExpectedThread"])
    let body = try #require(JSONSerialization.jsonObject(with: request) as? [String: Any])
    #expect(body["clientNonce"] as? String == next)
    #expect(body["expectedThreadId"] as? String == thread.threadId)
}

@MainActor @Test(arguments: [false, true])
func historyShowingAThreadSendWithoutAReplyKeepsItsRetryCopy(untilLive: Bool) async throws {
    var events: [AnalyticsEvent] = []
    let (store, fake, suite) = await threadStore { events.append($0) }
    defer { store.retire(); UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let file = OutgoingFile(name: "report.bin", data: Data([1, 2, 3]))
    let nonce = "original"
    let saved = #"{"id":"saved","seq":2,"botId":"thread-1","rev":5,"kind":"user","turn":1,"data":{"text":"Original","clientNonce":"original"},"createdAt":1,"updatedAt":1}"#
    await fake.holdNextThreadSend()
    store.send("Original", to: thread, files: [file], nonce: nonce)
    try #require(await until { await fake.hasHeldThreadSend })
    await fake.answerThreadSend("{}")
    try #require(await until { store.threadEntries[thread.threadId]?.first?.data.status == "failed" })

    await fake.setThreadEntries(#"{"entries":[\#(saved)]}"#)
    let page = try await store.fetchThreadEntries(thread.botId, thread: thread.threadId)
    #expect(page.mergingThreadEntries(store.threadEntries[thread.threadId] ?? []).map(\.id) == ["saved"])
    #expect(store.outgoingFiles[nonce]?.first?.data == file.data)

    if untilLive {
        let discarded = Entry(id: "discarded", seq: 2, botId: thread.threadId, rev: 3, kind: "user", turn: 1,
                              data: EntryData(text: "Original", clientNonce: nonce), createdAt: 1, updatedAt: 1)
        var removed = discarded
        removed.rev = 4
        removed.data.removed = true
        store.putThreadEntry(removed, thread: thread.threadId)
        store.receiveLiveThreadEntry(discarded, thread: thread.threadId)
        #expect(store.outgoingFiles[nonce]?.first?.data == file.data)
        store.dropThreadEntry(removed.id, thread: thread.threadId)

        await fake.emit(#"{"type":"threadEntry","thread":"thread-1","entry":\#(saved)}"#)
        try #require(await until { store.outgoingFiles[nonce] == nil })
        #expect(store.threadEntries[thread.threadId]?.map(\.id) == ["saved"])
        #expect(events.isEmpty)
        return
    }

    let epoch = store.threadHistoryEpoch
    let stream = try #require(store.historyStream)
    await fake.set(.connecting)
    try #require(await until { store.live == nil })
    await fake.set(.ready(.direct))
    try #require(await until { await fake.eventSubscriptionCount == 2 })
    await fake.setThreadEntries(#"{"entries":[]}"#)
    await fake.emit(#"{"type":"hello","hostId":"h1","rev":4,"catchUp":0}"#)
    try #require(await until { store.rosterIsCurrent && store.historyStream != stream })
    #expect(store.threadHistoryEpoch == epoch + 1)
    #expect(events == [.threadSendHistoryObservationReset])
    let restored = try await store.fetchThreadEntries(thread.botId, thread: thread.threadId)
    let failed = try #require(restored.mergingThreadEntries(store.threadEntries[thread.threadId] ?? []).first)
    #expect(failed.id == Entry.localId(nonce))
    #expect(failed.botId == thread.threadId)
    #expect(failed.data.clientNonce == nonce)
    #expect(failed.data.text == "Original")
    #expect(failed.data.status == "failed")

    store.retry(failed, in: thread)
    try #require(await until { store.threadEntries[thread.threadId]?.map(\.id) == ["e2"] })
    let upload = try #require(await fake.rawBodies["uploadToExpectedThread"])
    let uploadBody = try #require(JSONSerialization.jsonObject(with: upload) as? [String: Any])
    #expect(uploadBody["expectedThreadId"] as? String == thread.threadId)
    #expect(uploadBody["data"] as? String == file.data.base64EncodedString())
    let request = try #require(await fake.rawBodies["sendToExpectedThread"])
    let body = try #require(JSONSerialization.jsonObject(with: request) as? [String: Any])
    #expect(body["expectedThreadId"] as? String == thread.threadId)
    #expect(body["clientNonce"] as? String == nonce)
    #expect(body["text"] as? String == "Original")
    #expect((body["attachments"] as? [String])?.count == 1)
    #expect(store.outgoingFiles[nonce] == nil)
}

/// Send now and Remove name the task; only a Host removal changes the queue after Remove.
@MainActor @Test func aWaitingMessageInAThreadIsSentNowOrTakenBackByItsTask() async throws {
    let (store, fake, suite) = await threadStore()
    defer { store.retire(); UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    await fake.emit(#"{"type":"threadEntry","rev":2,"thread":"thread-1","entry":{"id":"q1","seq":1,"botId":"thread-1","rev":2,"kind":"user","turn":1,"data":{"text":"Also the docs","status":"queued"},"createdAt":1,"updatedAt":1}}"#)
    try #require(await until { store.threadEntries[thread.threadId]?.count == 1 })
    let queued = try #require(store.threadEntries[thread.threadId]?.first)
    await fake.setThreadEntries(#"{"entries":[{"id":"q2","seq":2,"botId":"thread-1","rev":3,"kind":"user","turn":1,"data":{"text":"And the tests","status":"queued"},"createdAt":1,"updatedAt":1}]}"#)
    let history = try await store.fetchThreadEntries(thread.botId, thread: thread.threadId)
    let other = try #require(history.first)
    func queue() -> [Entry] {
        store.visibleThreadEntries(in: thread.threadId, fetched: history).threadTranscript.queue(working: true)
    }

    store.steer(queued, in: thread)
    #expect(await until { await fake.bodies["steer"] == ["botId": "b1", "taskId": "i1", "entryId": "q1"] })
    try #require(await until { store.answering[queued.id] == nil })

    store.unqueue(queued, in: thread)
    #expect(store.answering[queued.id] != nil)
    #expect(queue() == [queued, other])
    try #require(await until { store.answering[queued.id] == nil })
    #expect(await fake.bodies["unqueue"] == ["botId": "b1", "taskId": "i1", "entryId": "q1"])
    #expect(store.lastError == nil)
    #expect(queue() == [queued, other])

    await fake.emit(#"{"type":"threadEntry","rev":4,"thread":"thread-1","entry":{"id":"q1","seq":1,"botId":"thread-1","rev":4,"kind":"user","turn":1,"data":{"text":"Also the docs","status":"cancelled","removed":true},"createdAt":1,"updatedAt":2}}"#)
    try #require(await until { store.threadEntries[thread.threadId]?.first?.data.removed == true })
    #expect(queue() == [other])

    let synced = store.threadEntries[thread.threadId]
    await fake.refuse("unqueue", "It was sent already")
    store.unqueue(other, in: thread)
    try #require(await until { store.answering[other.id] == nil })
    #expect(await fake.bodies["unqueue"] == ["botId": "b1", "taskId": "i1", "entryId": "q2"])
    #expect(store.lastError == "It was sent already")
    #expect(store.threadEntries[thread.threadId] == synced)
    #expect(queue() == [other])
}

private enum QueuedRemovalReconnect: CaseIterable, Sendable {
    case acknowledged, lostReply, alreadySent, stillQueued, cancelled
}

@MainActor @Test(arguments: QueuedRemovalReconnect.allCases)
private func reconnectChecksOnlyTheMessageAskedToBeRemoved(_ outcome: QueuedRemovalReconnect) async throws {
    let (store, fake, suite) = await threadStore()
    defer { store.retire(); UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    func row(_ id: String, seq: Int, rev: Int, status: String) -> String {
        #"{"id":"\#(id)","seq":\#(seq),"botId":"thread-1","rev":\#(rev),"kind":"user","turn":1,"data":{"text":"Waiting","status":"\#(status)"},"createdAt":1,"updatedAt":1}"#
    }
    let waiting = row("q1", seq: 2, rev: 2, status: "queued")
    let other = row("q2", seq: 3, rev: 3, status: "queued")
    await fake.emit(#"{"type":"threadEntry","thread":"thread-1","entry":\#(waiting)}"#)
    try #require(await until { store.rev == 2 })
    let queued = try #require(store.threadEntries[thread.threadId]?.first)
    let startedOn = try #require(store.acceptedDraftStamp)

    if outcome == .lostReply { await fake.fail("unqueue", times: 1) }
    store.unqueue(queued, in: thread)
    try #require(await until { store.answering[queued.id] == nil })
    #expect(await fake.historyRequests.isEmpty)

    await fake.setThreadEntries(#"{"entries":[\#(other)]}"#)
    await fake.holdHistory(1)
    await fake.set(.connecting)
    try #require(await until { store.acceptedDraftStamp == nil })
    await fake.set(.ready(.direct))
    try #require(await until { await fake.eventSubscriptionCount == 2 })
    await fake.emit(#"{"type":"hello","hostId":"h1","rev":5,"catchUp":1}"#)
    try #require(await until { store.eventStream != nil && store.eventStream != startedOn.stream })
    #expect(await fake.historyRequests.isEmpty)
    await fake.emit(threadBotEvent(rev: 5, talk: outcome != .lostReply))
    try #require(await until { store.rosterIsCurrent })
    #expect(store.threadHistoryEpoch == startedOn.epoch)

    let history = try await store.fetchThreadEntries(thread.botId, thread: thread.threadId)
    func transcript() -> ThreadTranscript {
        store.visibleThreadEntries(in: thread.threadId, fetched: history).threadTranscript
    }
    #expect(history.map(\.id) == ["q2"])
    #expect(transcript().queue(working: true).map(\.id) == ["q1", "q2"])
    try #require(await until { await fake.historyRequests.count == 1 })
    #expect(await fake.historyRequests == [3])
    #expect(await fake.bodies["history"] == ["botId": "thread-1"])
    let body = try #require(await fake.rawBodies["history"])
    let query = try #require(JSONSerialization.jsonObject(with: body) as? [String: Any])
    #expect(query["limit"] as? Int == 1)
    let exact: String
    switch outcome {
    case .acknowledged: exact = #"{"entries":[]}"#
    case .lostReply: exact = #"{"entries":[\#(row("prior", seq: 1, rev: 1, status: "sent"))]}"#
    case .alreadySent: exact = #"{"entries":[\#(row("q1", seq: 2, rev: 4, status: "sent"))]}"#
    case .cancelled: exact = #"{"entries":[\#(row("q1", seq: 2, rev: 4, status: "cancelled"))]}"#
    case .stillQueued: exact = #"{"entries":[\#(row("q1", seq: 2, rev: 4, status: "queued"))]}"#
    }
    await fake.answerHistory(0, with: exact)
    switch outcome {
    case .acknowledged, .lostReply:
        #expect(await until { transcript().rest.map(\.id) == ["q2"] })
    case .alreadySent:
        #expect(await until { transcript().rest.first?.data.status == "sent" })
    case .cancelled:
        #expect(await until { transcript().rest.first?.data.status == "cancelled" })
    case .stillQueued:
        #expect(await until { transcript().queue(working: true).first?.rev == 4 })
    }
    #expect(transcript().queue(working: true).map(\.id) == (outcome == .stillQueued ? ["q1", "q2"] : ["q2"]))
    if outcome == .stillQueued {
        await fake.holdHistory(1)
        await fake.set(.connecting)
        try #require(await until { store.acceptedDraftStamp == nil })
        await fake.set(.ready(.direct))
        try #require(await until { await fake.eventSubscriptionCount == 3 })
        await fake.emit(#"{"type":"hello","hostId":"h1","rev":6,"catchUp":1}"#)
        await fake.emit(threadBotEvent(rev: 6))
        try #require(await until { await fake.historyRequests == [3, 3] })
        await fake.answerHistory(1, with: #"{"entries":[]}"#)
        #expect(await until { transcript().rest.map(\.id) == ["q2"] })
    }
    #expect(await fake.calls.filter { $0 == "unqueue" }.count == 1)
}

@MainActor @Test func reconnectRechecksAQueuedThreadMessageBroughtBackByALatePage() async throws {
    let (store, fake, suite) = await threadStore()
    defer { store.retire(); UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    func row(_ rev: Int, status: String = "queued") -> String {
        #"{"id":"q1","seq":2,"botId":"thread-1","rev":\#(rev),"kind":"user","turn":1,"data":{"text":"Waiting","status":"\#(status)"},"createdAt":1,"updatedAt":1}"#
    }
    func queue(_ page: [Entry] = []) -> [Entry] {
        store.visibleThreadEntries(in: thread.threadId, fetched: page).threadTranscript.queue(working: true)
    }
    func reconnect(rev: Int) async throws -> ThreadDraftStamp {
        let count = await fake.eventSubscriptionCount
        await fake.set(.connecting)
        try #require(await until { store.acceptedDraftStamp == nil })
        await fake.set(.ready(.direct))
        try #require(await until { await fake.eventSubscriptionCount == count + 1 })
        await fake.emit(#"{"type":"hello","hostId":"h1","rev":\#(rev),"catchUp":1}"#)
        await fake.emit(threadBotEvent(rev: rev))
        try #require(await until { store.acceptedDraftStamp != nil })
        return try #require(store.acceptedDraftStamp)
    }

    await fake.emit(#"{"type":"threadEntry","thread":"thread-1","entry":\#(row(2))}"#)
    try #require(await until { queue().first?.rev == 2 })
    let queued = try #require(queue().first)
    store.unqueue(queued, in: thread)
    try #require(await until { store.answering[queued.id] == nil })

    await fake.holdHistory(1)
    _ = try await reconnect(rev: 3)
    try #require(await until { await fake.historyRequests == [3] })
    await fake.holdNextThreadEntries()
    let fetch = Task { try await store.fetchThreadEntries(thread.botId, thread: thread.threadId) }
    try #require(await until { await fake.hasHeldThreadEntries })

    let empty = #"{"entries":[]}"#
    await fake.answerHistory(0, with: empty)
    try #require(await until { queue().isEmpty })
    await fake.answerThreadEntries(#"{"entries":[\#(row(4))]}"#)
    let page = try await fetch.value
    #expect(queue(page).map(\.rev) == [4])
    #expect(await fake.historyRequests == [3])

    await fake.holdHistory(1)
    let rechecked = try await reconnect(rev: 5)
    try #require(await until { await fake.historyRequests == [3, 3] })
    await fake.answerHistory(1, with: empty)
    try #require(await until { queue(page).isEmpty })
    _ = try await reconnect(rev: 6)
    #expect(store.pendingThreadRemovals[queued.id]?.checkedOn == rechecked)
    #expect(await fake.historyRequests == [3, 3])

    await fake.emit(#"{"type":"threadEntry","thread":"thread-1","entry":\#(row(7))}"#)
    try #require(await until { queue(page).map(\.rev) == [7] })
    await fake.emit(#"{"type":"threadEntry","thread":"thread-1","entry":\#(row(8, status: "sent"))}"#)
    try #require(await until { store.pendingThreadRemovals[queued.id] == nil })
    #expect(store.visibleThreadEntries(in: thread.threadId, fetched: page).first?.data.status == "sent")
    #expect(await fake.calls.filter { $0 == "unqueue" }.count == 1)
}

/// A thread the computer won't take a message for says why, and the message stays to send again or delete.
@MainActor @Test func aRefusedThreadMessageSaysWhyAndCanGoAgain() async throws {
    let (store, fake, suite) = await threadStore()
    defer { store.retire(); UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let refusal = #""Fix login" ended too long ago to write to: add new work instead"#
    await fake.refuse("send", refusal)

    store.send("Once more", to: thread, nonce: "n2")
    #expect(await until { store.threadEntries["thread-1"]?.first?.data.status == "failed" })
    #expect(store.lastError == refusal)
    let failed = try #require(store.threadEntries["thread-1"]?.first)
    let first = await fake.bodies["send"]
    #expect(first?["expectedThreadId"] == "thread-1")

    // Resend keeps the failed message's thread even if the task now shows another thread.
    await fake.refuse("send", nil)
    let refreshed = WorkThread(botId: thread.botId, taskId: thread.taskId, threadId: "thread-2")
    store.retry(failed, in: refreshed)
    #expect(await until { store.threadEntries["thread-1"]?.map(\.id) == ["e1"] })
    #expect(first?["clientNonce"] == "n2")
    #expect(await fake.bodies["sendToExpectedThread"] == first)

    await fake.refuse("send", refusal)
    store.send("And again", to: thread, nonce: "n3")
    #expect(await until { store.threadEntries["thread-1"]?.last?.data.status == "failed" })
    let again = try #require(store.threadEntries["thread-1"]?.last)
    store.discard(again, in: thread)
    #expect(store.threadEntries["thread-1"]?.map(\.id) == ["e1"])
    #expect(store.entries.isEmpty)
}

private enum RetryRoster: CaseIterable, Sendable {
    case matching, changed, lagging
}

@MainActor @Test(arguments: [false, true], RetryRoster.allCases)
private func anOlderHostRefusesResendEvenBeforeAnyWrite(withFiles: Bool, roster: RetryRoster) async throws {
    let (storage, suite) = context()
    let fake = FakeRemote(.hostOffline(lastSeen: nil))
    let store = BotStore(computer: randomComputer("Mac"), storage: storage) { _ in fake }
    defer { store.retire(); UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    await fake.setHello(#"{"hostId":"h1","name":"Mac","version":"2.62.0","os":"macos","backends":[],"rev":1}"#)
    await fake.refuse("sendToExpectedThread", "unknown method", status: 404)
    await fake.refuse("uploadToExpectedThread", "unknown method", status: 404)
    store.setActive(true)
    try #require(await until { store.connection == .computerOffline(lastSeen: nil) })

    let files = withFiles ? [OutgoingFile(name: "report.bin", data: Data([0, 42, 255]))] : []
    store.send("Original draft", to: thread, files: files, nonce: "original")
    try #require(await until { store.threadEntries[thread.threadId]?.first?.data.status == "failed" })
    let failed = try #require(store.threadEntries[thread.threadId]?.first)
    #expect(await threadWrites(fake).isEmpty)

    await fake.set(.ready(.direct))
    try #require(await until { await fake.subscribed })
    let catchUp = roster == .lagging ? 2 : 1
    await fake.emit(#"{"type":"hello","hostId":"h1","rev":\#(catchUp),"catchUp":\#(catchUp)}"#)
    let taskThread = roster == .changed ? "thread-2" : thread.threadId
    await fake.emit(#"{"type":"bot","bot":{"id":"b1","name":"Bot","rev":1,"work":[{"id":"i1","title":"Fix login","status":"working","thread":"\#(taskThread)","talk":true,"talkFiles":true}]}}"#)
    try #require(await until { store.bots[thread.botId]?.work.first?.thread == taskThread })
    #expect(store.rosterIsCurrent == (roster != .lagging))
    #expect(store.threadEntries[thread.threadId] == [failed])

    let shown = WorkThread(botId: thread.botId, taskId: thread.taskId, threadId: taskThread)
    store.retry(failed, in: shown)
    let help = L10n.tr(UpdateNeededText.how(os: "macos"))
    try #require(await until { store.lastError?.contains(help) == true })
    let method = withFiles ? "uploadToExpectedThread" : "sendToExpectedThread"
    #expect(await threadWrites(fake) == [method])
    let request = try #require(await fake.rawBodies[method])
    let body = try #require(JSONSerialization.jsonObject(with: request) as? [String: Any])
    #expect(body["expectedThreadId"] as? String == thread.threadId)
    #expect(body["taskId"] as? String == thread.taskId)
    #expect(body["botId"] as? String == thread.botId)
    if let file = files.first {
        #expect(body["data"] as? String == file.data.base64EncodedString())
    } else {
        #expect(body["clientNonce"] as? String == "original")
        #expect(body["text"] as? String == "Original draft")
    }
    #expect(store.threadEntries[thread.threadId] == [failed])
    #expect((store.outgoingFiles["original"]?.map(\.id) ?? []) == files.map(\.id))
    #expect((store.outgoingFiles["original"]?.map(\.data) ?? []) == files.map(\.data))
    #expect(await fake.sent.isEmpty)
    #expect(await fake.enqueued.isEmpty)

    guard roster == .matching else { return }
    await fake.refuse("uploadToExpectedThread", nil)
    await fake.refuse("sendToExpectedThread", nil)
    store.retry(failed, in: shown)
    try #require(await until { store.threadEntries[thread.threadId]?.map(\.id) == ["e1"] })
    #expect(await threadWrites(fake) == (withFiles ? [method, method, "sendToExpectedThread"] : [method, method]))
    #expect(store.threadEntries[thread.threadId]?.first?.data.clientNonce == "original")
    #expect(store.outgoingFiles["original"] == nil)
}

@MainActor @Test func aHeldThreadEntryResendsWithItsNonce() async throws {
    let (store, fake, suite) = await threadStore()
    defer { store.retire(); UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let json = #"{"id":"local-old","seq":1,"botId":"thread-1","rev":0,"kind":"user","turn":0,"data":{"text":"Old draft","clientNonce":"old","status":"failed"},"createdAt":1,"updatedAt":0}"#
    let failed = try JSONDecoder().decode(Entry.self, from: Data(json.utf8))
    store.putThreadEntry(failed, thread: thread.threadId)

    store.retry(failed, in: thread)
    #expect(await until { store.threadEntries[thread.threadId]?.map(\.id) == ["e1"] })
    #expect(!(await fake.calls.contains("send")))
    #expect(await fake.bodies["sendToExpectedThread"]?["clientNonce"] == "old")
    #expect(await fake.bodies["sendToExpectedThread"]?["expectedThreadId"] == thread.threadId)
}

@MainActor @Test(arguments: [false, true])
func anOlderHostRefusesUnconfirmedThreadRetries(withFiles: Bool) async throws {
    let (store, fake, suite) = await threadStore()
    defer { store.retire(); UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let files = withFiles ? [OutgoingFile(name: "report.bin", data: Data(repeating: 42, count: HostClient.uploadChunk + 1))] : []
    let strict = withFiles ? "uploadToExpectedThread" : "sendToExpectedThread"
    let firstWrite = withFiles ? "upload" : "send"
    let ordinary = [firstWrite]
    await fake.fail(firstWrite, times: 1)
    await fake.refuse(strict, "unknown method", status: 404)
    store.send("Original draft", to: thread, files: files, nonce: "original")
    #expect(await until { store.threadEntries[thread.threadId]?.first?.data.status == "failed" })
    #expect(await threadWrites(fake) == ordinary + [strict])
    #expect(store.lastError?.contains(L10n.tr(UpdateNeededText.how(os: "macos"))) == true)
    let failed = try #require(store.threadEntries[thread.threadId]?.first)
    #expect(failed.data.text == "Original draft")
    #expect(failed.data.clientNonce == "original")
    #expect((store.outgoingFiles["original"]?.map(\.id) ?? []) == files.map(\.id))

    let replacement = WorkThread(botId: thread.botId, taskId: thread.taskId, threadId: "replacement")
    store.retry(failed, in: replacement)
    #expect(await until { store.threadEntries[thread.threadId]?.first?.data.status == "failed" })
    #expect(await threadWrites(fake) == ordinary + [strict, strict])
    #expect(await fake.enqueued.isEmpty)
    await fake.refuse(strict, nil)
    await fake.fail("sendToExpectedThread", times: 1)
    let stillFailed = try #require(store.threadEntries[thread.threadId]?.first)
    store.retry(stillFailed, in: replacement)
    #expect(await until { store.threadEntries[thread.threadId]?.map(\.id) == ["e1"] })
    let guarded = withFiles ? ["uploadToExpectedThread", "uploadToExpectedThread", "sendToExpectedThread"] : ["sendToExpectedThread"]
    let beforeEdit = ordinary + [strict, strict] + guarded + guarded
    #expect(await threadWrites(fake) == beforeEdit)
    let send = try #require(await fake.rawBodies["sendToExpectedThread"])
    let body = try #require(JSONSerialization.jsonObject(with: send) as? [String: Any])
    #expect(body["clientNonce"] as? String == "original")
    #expect(body["expectedThreadId"] as? String == thread.threadId)
    #expect(body["text"] as? String == "Original draft")
    if withFiles {
        let uploads = await fake.uploadBodies
        let chunks = try uploads.suffix(2).map { data in
            try #require(JSONSerialization.jsonObject(with: data) as? [String: Any])
        }
        #expect(chunks.map { $0["offset"] as? Int } == [0, HostClient.uploadChunk])
        #expect(chunks.allSatisfy { $0["expectedThreadId"] as? String == thread.threadId && $0["taskId"] as? String == thread.taskId })
        let bytes = chunks.compactMap { ($0["data"] as? String).flatMap { Data(base64Encoded: $0) } }
        #expect(Data(bytes.joined()) == files.first?.data)
    }

    store.send("Edited draft", to: replacement)
    #expect(await until { store.threadEntries[replacement.threadId]?.map(\.id) == ["e2"] })
    #expect(await threadWrites(fake) == beforeEdit + ["send"])
    #expect(await fake.bodies["send"]?["expectedThreadId"] == replacement.threadId)
    #expect(await fake.bodies["send"]?["clientNonce"] != "original")
}

/// A message's files go to the thread's own uploads (`upload` names the task), then with it; one whose files this app no longer holds can't go again.
@MainActor @Test func filesToAThreadAreUploadedForItsTask() async throws {
    let (store, fake, suite) = await threadStore()
    defer { store.retire(); UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let json = { (method: String) async throws -> [String: Any] in
        let body = try #require(await fake.rawBodies[method])
        return try #require(try JSONSerialization.jsonObject(with: body) as? [String: Any])
    }

    let image = OutgoingFile(name: "shot.png", data: Data(repeating: 1, count: HostClient.uploadChunk + 1))
    store.send("", to: thread, files: [image], nonce: "n4")
    #expect(store.threadEntries["thread-1"]?.first?.data.attachments?.map(\.name) == ["shot.png"])
    #expect(await until { await fake.calls.contains("send") })
    let uploadBodies = await fake.uploadBodies
    let uploads = try uploadBodies.map { data in
        try #require(try JSONSerialization.jsonObject(with: data) as? [String: Any])
    }
    #expect(uploads.map { $0["offset"] as? Int } == [0, HostClient.uploadChunk])
    for upload in uploads {
        #expect(upload["botId"] as? String == "b1")
        #expect(upload["taskId"] as? String == "i1")
        #expect(upload["expectedThreadId"] as? String == "thread-1")
    }
    let send = try await json("send")
    #expect(send["taskId"] as? String == "i1" && send["itemId"] == nil)
    #expect(send["expectedThreadId"] as? String == "thread-1")
    #expect((send["attachments"] as? [String])?.count == 1)
    #expect(await until { store.outgoingFiles["n4"] == nil })

    await fake.refuse("send", "No")
    store.send("", to: thread, files: [OutgoingFile(name: "log.txt", data: Data([2]))], nonce: "n5")
    #expect(await until { store.threadEntries["thread-1"]?.last?.data.status == "failed" })
    let failed = try #require(store.threadEntries["thread-1"]?.last)
    store.outgoingFiles["n5"] = nil
    store.retry(failed, in: thread)
    #expect(store.lastError == "This message's files aren't on this device anymore. Delete it and attach them again.")
}

@Test func ordinaryChatWritesOmitThreadFields() async throws {
    let fake = FakeRemote(.ready(.direct))
    let client = HostClient(transport: fake)
    let ids = try await client.upload(botId: "b1", files: [OutgoingFile(name: "log.txt", data: Data([1]))])
    _ = try await client.send(botId: "b1", text: "See the log", clientNonce: "n1", attachments: ids)
    let bodies = await fake.rawBodies
    for method in ["send", "upload"] {
        let data = try #require(bodies[method])
        let body = try #require(try JSONSerialization.jsonObject(with: data) as? [String: Any])
        #expect(body["taskId"] == nil)
        #expect(body["expectedThreadId"] == nil)
    }
}

/// A task and a thread go out under their own names only (`minHost` is past the hosts that said `item` and `task`).
@Test func aTaskAndAThreadGoOutUnderTheirOwnNames() async throws {
    let fake = FakeRemote(.ready(.direct))
    let client = HostClient(transport: fake)
    try await client.steer(botId: "b1", entryId: "q1", taskId: "i1")
    #expect(await fake.bodies["steer"] == ["botId": "b1", "taskId": "i1", "entryId": "q1"])
    try await client.stopWork(botId: "b1", taskId: "i1")
    #expect(await fake.bodies["stopWork"] == ["botId": "b1", "taskId": "i1"])
    try await client.workCutIn(botId: "b1", taskId: "i1", insteadOf: "i2")
    #expect(await fake.bodies["workCutIn"] == ["botId": "b1", "taskId": "i1", "insteadOf": "i2"])
    // A plain cut-in: the host picks the thread that started last to give way.
    try await client.workCutIn(botId: "b1", taskId: "i1")
    #expect(await fake.bodies["workCutIn"] == ["botId": "b1", "taskId": "i1"])
    try await client.work("workStartAnyway", botId: "b1", taskId: "i1")
    #expect(await fake.bodies["workStartAnyway"] == ["botId": "b1", "taskId": "i1"])
    _ = try? await client.threadEntries(botId: "b1", threadId: "thread-1")
    #expect(await fake.bodies["threadEntries"] == ["botId": "b1", "threadId": "thread-1"])
}
