import Foundation
import Testing
@testable import CodyncKit
@testable import CodyncUI

@MainActor @Test(arguments: ["original", "moved", "other-bot"])
func anOpenArchivedThreadRefreshesItsOwnTaskAfterPageOneReplacesTheList(_ answer: String) async throws {
    let (storage, suite) = context()
    defer { storage.erase(); UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let fake = FakeRemote(.ready(.relay))
    await fake.setHello(#"{"hostId":"h1","name":"Mac","version":"3.0.0","os":"macos","backends":[],"rev":1,"threadKeepDays":30}"#)
    let store = BotStore(computer: randomComputer("Mac"), storage: storage) { _ in fake }
    defer { store.retire() }
    let target = WorkThread(botId: "b1", taskId: "t2", threadId: "th-2")
    let archived = WorkTask(id: "t2", title: "Old", status: .done, thread: "th-2", endedAt: 3, talk: true, talkFiles: true)
    store.olderThreads.add(OlderThreadsPage(threads: [OlderThread(botId: "b1", task: archived)], more: false))
    store.setActive(true)
    try #require(await until { await fake.subscribed })
    await fake.emit(#"{"type":"hello","hostId":"h1","rev":1,"catchUp":1}"#)
    await fake.emit(botEvent("b1", name: "Bot", rev: 1))
    try #require(await until { store.acceptedDraftStamp != nil })
    store.loadFirstOlderThreads()
    try #require(await until { store.olderThreads.rows.map(\.task.id) == ["t1"] })
    #expect(!store.isCurrentDraftTarget(target))

    let bot = answer == "other-bot" ? "b2" : "b1"
    let id = answer == "moved" ? "th-3" : "th-2"
    await fake.setScopedOlderThreads(#"{"threads":[{"botId":"\#(bot)","id":"t2","title":"Old","status":"done","thread":"\#(id)","endedAt":3,"talk":true,"talkFiles":true}],"more":false}"#)
    try await store.refreshOlderThread(target, endedAt: 3)
    let body = try #require(await fake.rawBodies["olderThreads"])
    let request = try #require(JSONSerialization.jsonObject(with: body) as? [String: Any])
    #expect(request["botId"] as? String == "b1")
    #expect(request["before"] as? Int == 4)
    #expect(store.olderThreads.rows.map(\.task.id) == ["t1"])
    #expect(store.olderThreads.cursor == 5)
    #expect(store.isCurrentDraftTarget(target) == (answer == "original"))
    store.setComposerDraft("A message from archive", for: target.draftKey)
    #expect(store.sendComposerDraft(to: target.botId, draft: target.draftKey, thread: target) == (answer == "original"))
    if answer == "original" {
        #expect(store.currentDraftTask(target)?.talkFiles == true)
        #expect(await until { await fake.sent == ["A message from archive"] })
        #expect(await fake.bodies["send"]?["expectedThreadId"] == target.threadId)
    } else {
        #expect(await fake.sent.isEmpty)
    }
}

@MainActor @Test func olderThreadsPageInAndStartOverWhenTheKeepChoiceChanges() async throws {
    let (storage, suite) = context()
    defer { UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let fake = FakeRemote(.ready(.relay))
    await fake.setHello(#"{"hostId":"h1","name":"Mac","version":"3.0.0","os":"macos","backends":[],"rev":0,"threadKeepDays":0}"#)
    let store = BotStore(computer: randomComputer("Mac"), storage: storage) { _ in fake }
    defer { store.retire() }
    store.setActive(true)
    #expect(await until { await fake.subscribed })
    await fake.emit(botEvent("b1", name: "Bot", rev: 1))
    #expect(await until { store.listsOlderThreads })
    store.loadFirstOlderThreads()
    #expect(await until { store.olderThreads.rows.map(\.task.id) == ["t1"] })
    #expect(!store.olderThreads.more)
    // The host had no more: the list's end asks nothing.
    store.loadOlderThreads()
    try await Task.sleep(for: .milliseconds(100))
    #expect(await fake.calls.filter { $0 == "olderThreads" }.count == 1)

    await fake.emit(#"{"type":"threadKeepDays","days":30}"#)
    #expect(await until { store.hello?.threadKeepDays == 30 })
    // Still listed until the first page is read again, so the list doesn't shrink and grow back.
    #expect(store.olderThreads.stale && store.olderThreads.rows.map(\.task.id) == ["t1"])
    // Dropping an older thread takes it off the list at once.
    store.loadFirstOlderThreads()
    #expect(await until { !store.olderThreads.stale })
    #expect(store.olderThreads.rows.map(\.task.id) == ["t1"])
    store.dropWork("b1", task: "t1")
    #expect(store.olderThreads.rows.isEmpty)
}

@MainActor @Test func anOlderHostListsNoOlderThreads() async throws {
    let (storage, suite) = context()
    defer { UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let fake = FakeRemote(.ready(.relay))
    let store = BotStore(computer: randomComputer("Mac"), storage: storage) { _ in fake }
    defer { store.retire() }
    store.setActive(true)
    #expect(await until { await fake.subscribed })
    await fake.emit(botEvent("b1", name: "Bot", rev: 1))
    #expect(await until { store.connection == .online })
    store.loadFirstOlderThreads()
    try await Task.sleep(for: .milliseconds(100))
    #expect(!store.listsOlderThreads)
    #expect(await !fake.calls.contains("olderThreads"))
}

/// The Threads list opens in its last order: a relaunch reads *Show bot threads' status* and the older threads from the
/// mirror before any `hello`, instead of sorting as if the switch were off and the older threads not there.
@MainActor @Test func aRelaunchListsThreadsAsTheyLastRead() async throws {
    let (storage, suite) = context()
    defer { storage.erase(); UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let computer = randomComputer("Mac")
    let fake = FakeRemote(.ready(.relay))
    await fake.setHello(#"{"hostId":"h1","name":"Mac","version":"3.0.0","os":"macos","backends":[],"rev":0,"threadKeepDays":30}"#)
    let store = BotStore(computer: computer, storage: storage) { _ in fake }
    store.setActive(true)
    #expect(await until { await fake.subscribed })
    await fake.emit(botEvent("b1", name: "Bot", rev: 1))
    #expect(await until { store.listsOlderThreads && store.showsBotThreadStatus })
    store.loadFirstOlderThreads()
    #expect(await until { store.olderThreads.rows.map(\.task.id) == ["t1"] })
    store.retire()

    let relaunched = BotStore(computer: computer, storage: storage) { _ in FakeRemote(.ready(.relay)) }
    defer { relaunched.retire() }
    #expect(relaunched.hello == nil)
    #expect(relaunched.showsBotThreadStatus)
    #expect(relaunched.olderThreads.byBot["b1"]?.map(\.id) == ["t1"])
    #expect(relaunched.olderThreads.wantsFirstPage, "the first page is asked again once connected")
}

/// A chat's row opens a thread long past its bot's `work`: read from the computer, nil once it is gone.
@MainActor @Test func aThreadPastItsBotsWorkIsFoundAmongTheOlderOnes() async throws {
    let (storage, suite) = context()
    defer { UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let fake = FakeRemote(.ready(.relay))
    await fake.setHello(#"{"hostId":"h1","name":"Mac","version":"3.0.0","os":"macos","backends":[],"rev":0,"threadKeepDays":0}"#)
    let store = BotStore(computer: randomComputer("Mac"), storage: storage) { _ in fake }
    defer { store.retire() }
    store.setActive(true)
    #expect(await until { await fake.subscribed })
    await fake.emit(botEvent("b1", name: "Bot", rev: 1))
    #expect(await until { store.listsOlderThreads })
    #expect(store.task("t1", of: "b1") == nil)
    #expect(try await store.findTask("t1", of: "b1")?.title == "Old")
    #expect(try await store.findTask("gone", of: "b1") == nil)
}
