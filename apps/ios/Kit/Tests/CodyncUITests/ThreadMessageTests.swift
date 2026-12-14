import Foundation
import Testing
@testable import CodyncKit
@testable import CodyncUI

/// A store on a computer whose bot `b1` has the task `i1`, worked by `thread-1`.
@MainActor private func threadStore() async -> (BotStore, FakeRemote, String) {
    let (storage, suite) = context()
    let fake = FakeRemote(.ready(.direct))
    let store = BotStore(computer: randomComputer("Mac"), storage: storage) { _ in fake }
    store.setActive(true)
    #expect(await until { await fake.subscribed })
    await fake.emit(#"{"type":"hello","hostId":"h1","rev":1,"catchUp":1}"#)
    await fake.emit(#"{"type":"bot","bot":{"id":"b1","name":"Bot","rev":1,"work":[{"id":"i1","title":"Fix login","status":"working","thread":"thread-1","talk":true}]}}"#)
    #expect(await until { store.rosterIsCurrent && store.bots["b1"]?.work.first?.talk == true })
    return (store, fake, suite)
}

private let thread = WorkThread(botId: "b1", taskId: "i1", threadId: "thread-1")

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

/// Send now and Remove on a message waiting in a thread name the task too; Remove takes it out at once.
@MainActor @Test func aWaitingMessageInAThreadIsSentNowOrTakenBackByItsTask() async throws {
    let (store, fake, suite) = await threadStore()
    defer { store.retire(); UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    await fake.emit(#"{"type":"threadEntry","rev":2,"thread":"thread-1","entry":{"id":"q1","seq":1,"botId":"thread-1","rev":2,"kind":"user","turn":1,"data":{"text":"Also the docs","status":"queued"},"createdAt":1,"updatedAt":1}}"#)
    #expect(await until { store.threadEntries["thread-1"]?.count == 1 })
    let queued = try #require(store.threadEntries["thread-1"]?.first)

    store.steer(queued, in: thread)
    #expect(await until { await fake.bodies["steer"] == ["botId": "b1", "taskId": "i1", "entryId": "q1"] })
    #expect(await until { store.answering["q1"] == nil })

    store.unqueue(queued, in: thread)
    #expect(store.threadEntries["thread-1"]?.threadTranscript.rest.isEmpty == true)
    #expect(await until { await fake.bodies["unqueue"] == ["botId": "b1", "taskId": "i1", "entryId": "q1"] })
    // A refusal puts it back.
    await fake.refuse("unqueue", "It was sent already")
    var other = queued
    other.id = "q2"
    store.unqueue(other, in: thread)
    #expect(await until { store.lastError == "It was sent already" })
    #expect(store.threadEntries["thread-1"]?.threadTranscript.rest.map(\.id) == ["q2"])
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

@MainActor @Test(arguments: [false, true], [false, true])
func resendAfterAPreWriteLinkFailureOnAnOlderHost(withFiles: Bool, taskMoved: Bool) async throws {
    let (storage, suite) = context()
    let fake = FakeRemote(.hostOffline(lastSeen: nil))
    let store = BotStore(computer: randomComputer("Mac"), storage: storage) { _ in fake }
    defer { store.retire(); UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    await fake.setHello(#"{"hostId":"h1","name":"Mac","version":"2.62.0","os":"macos","backends":[],"rev":1}"#)
    await fake.refuse("sendToExpectedThread", "unknown method", status: 404)
    await fake.refuse("uploadToExpectedThread", "unknown method", status: 404)
    store.setActive(true)
    try #require(await until { store.connection == .computerOffline(lastSeen: nil) })

    let bytes = Data([0, 42, 255])
    let files = withFiles ? [OutgoingFile(name: "report.bin", data: bytes)] : []
    store.send("Original draft", to: thread, files: files, nonce: "original")
    try #require(await until { store.threadEntries[thread.threadId]?.first?.data.status == "failed" })
    let failed = try #require(store.threadEntries[thread.threadId]?.first)
    let writes = ["upload", "uploadToExpectedThread", "send", "sendToExpectedThread"]
    #expect(await fake.calls.filter { writes.contains($0) }.isEmpty)

    await fake.set(.ready(.direct))
    try #require(await until { await fake.subscribed })
    await fake.emit(#"{"type":"hello","hostId":"h1","rev":1,"catchUp":1}"#)
    let taskThread = taskMoved ? "thread-2" : thread.threadId
    await fake.emit(#"{"type":"bot","bot":{"id":"b1","name":"Bot","rev":1,"work":[{"id":"i1","title":"Fix login","status":"working","thread":"\#(taskThread)","talk":true,"talkFiles":true}]}}"#)
    try #require(await until { store.rosterIsCurrent })
    try #require(store.bots[thread.botId]?.work.first?.thread == taskThread)
    // Keep the failed row to exercise a Resend already dispatched by a stale thread view.
    if taskMoved { store.putThreadEntry(failed, thread: thread.threadId) }

    store.retry(failed, in: thread)
    if taskMoved {
        #expect(await until { store.threadEntries[thread.threadId]?.first?.data.status == "failed" })
        let method = withFiles ? "uploadToExpectedThread" : "sendToExpectedThread"
        #expect(await fake.calls.filter { writes.contains($0) } == [method])
        let request = try #require(await fake.rawBodies[method])
        let body = try #require(JSONSerialization.jsonObject(with: request) as? [String: Any])
        #expect(body["expectedThreadId"] as? String == thread.threadId)
        #expect(await fake.enqueued.isEmpty)
        return
    }
    #expect(await until { store.threadEntries[thread.threadId]?.map(\.id) == ["e1"] })
    #expect(await fake.calls.filter { writes.contains($0) } == (withFiles ? ["upload", "send"] : ["send"]))
    #expect(await fake.enqueued.isEmpty)
    let send = try #require(await fake.rawBodies["send"])
    let body = try #require(JSONSerialization.jsonObject(with: send) as? [String: Any])
    #expect(body["botId"] as? String == thread.botId)
    #expect(body["taskId"] as? String == thread.taskId)
    #expect(body["expectedThreadId"] as? String == thread.threadId)
    #expect(body["clientNonce"] as? String == "original")
    #expect(body["text"] as? String == "Original draft")
    if withFiles {
        let upload = try #require(await fake.uploadBodies.first)
        let file = try #require(JSONSerialization.jsonObject(with: upload) as? [String: Any])
        let uploadId = try #require(file["uploadId"] as? String)
        #expect(file["taskId"] as? String == thread.taskId)
        #expect(file["expectedThreadId"] as? String == thread.threadId)
        #expect(file["data"] as? String == bytes.base64EncodedString())
        #expect(body["attachments"] as? [String] == [uploadId])
    }
}

@MainActor @Test func aLocalThreadFailureWithoutDeliveryMetadataStaysGuarded() async throws {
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
    func writes() async -> [String] {
        await fake.calls.filter { ["upload", "uploadToExpectedThread", "send", "sendToExpectedThread"].contains($0) }
    }
    await fake.fail(firstWrite, times: 1)
    await fake.refuse(strict, "unknown method", status: 404)
    store.send("Original draft", to: thread, files: files, nonce: "original")
    #expect(await until { store.threadEntries[thread.threadId]?.first?.data.status == "failed" })
    #expect(await writes() == ordinary + [strict])
    #expect(store.lastError == "unknown method")
    let failed = try #require(store.threadEntries[thread.threadId]?.first)
    #expect(failed.data.text == "Original draft")
    #expect(failed.data.clientNonce == "original")
    #expect((store.outgoingFiles["original"]?.map(\.id) ?? []) == files.map(\.id))

    let replacement = WorkThread(botId: thread.botId, taskId: thread.taskId, threadId: "replacement")
    store.retry(failed, in: replacement)
    #expect(await until { store.threadEntries[thread.threadId]?.first?.data.status == "failed" })
    #expect(await writes() == ordinary + [strict, strict])
    #expect(await fake.enqueued.isEmpty)
    await fake.refuse(strict, nil)
    let stillFailed = try #require(store.threadEntries[thread.threadId]?.first)
    store.retry(stillFailed, in: replacement)
    #expect(await until { store.threadEntries[thread.threadId]?.map(\.id) == ["e1"] })
    let guarded = withFiles ? ["uploadToExpectedThread", "uploadToExpectedThread", "sendToExpectedThread"] : ["sendToExpectedThread"]
    #expect(await writes() == ordinary + [strict, strict] + guarded)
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
    #expect(await writes() == ordinary + [strict, strict] + guarded + ["send"])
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
