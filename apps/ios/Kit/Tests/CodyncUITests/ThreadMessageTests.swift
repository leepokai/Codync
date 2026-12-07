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
    await fake.emit(#"{"type":"bot","bot":{"id":"b1","name":"Bot","rev":1,"work":[{"id":"i1","title":"Fix login","status":"working","thread":"thread-1","talk":true}]}}"#)
    #expect(await until { store.bots["b1"]?.work.first?.talk == true })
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
    #expect(await fake.bodies["send"] == ["botId": "b1", "taskId": "i1", "text": "Also the docs", "clientNonce": "n1"])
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

    // Resend goes with the same nonce.
    await fake.refuse("send", nil)
    store.retry(failed, in: thread)
    #expect(await until { store.threadEntries["thread-1"]?.map(\.id) == ["e1"] })
    #expect(await fake.bodies["send"]?["clientNonce"] == "n2")

    await fake.refuse("send", refusal)
    store.send("And again", to: thread, nonce: "n3")
    #expect(await until { store.threadEntries["thread-1"]?.last?.data.status == "failed" })
    let again = try #require(store.threadEntries["thread-1"]?.last)
    store.discard(again, in: thread)
    #expect(store.threadEntries["thread-1"]?.map(\.id) == ["e1"])
    #expect(store.entries.isEmpty)
}

/// A message's files go to the thread's own uploads (`upload` names the task), then with it; one whose files this app no longer holds can't go again.
@MainActor @Test func filesToAThreadAreUploadedForItsTask() async throws {
    let (store, fake, suite) = await threadStore()
    defer { store.retire(); UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let json = { (method: String) async throws -> [String: Any] in
        let body = try #require(await fake.rawBodies[method])
        return try #require(try JSONSerialization.jsonObject(with: body) as? [String: Any])
    }

    store.send("", to: thread, files: [OutgoingFile(name: "shot.png", data: Data([1]))], nonce: "n4")
    #expect(store.threadEntries["thread-1"]?.first?.data.attachments?.map(\.name) == ["shot.png"])
    #expect(await until { await fake.calls.contains("send") })
    let upload = try await json("upload")
    #expect(upload["botId"] as? String == "b1" && upload["taskId"] as? String == "i1")
    let send = try await json("send")
    #expect(send["taskId"] as? String == "i1" && send["itemId"] == nil)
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
