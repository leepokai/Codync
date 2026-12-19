import Foundation
import Testing
@testable import CodyncKit
@testable import CodyncUI

@MainActor @Test(arguments: [200, 250]) func aRestoredHostReplacesAnOlderPageEdit(_ restoredRev: Int) async throws {
    var reported: [AnalyticsEvent] = []
    let capture: @MainActor (AnalyticsEvent) -> Void = { reported.append($0) }
    let rig = ApprovalHistoryRig(accountID: UUID().uuidString, captureAnalytics: capture)
    let store = rig.store
    defer {
        if !store.retired { store.retire() }
        store.storage.erase()
    }
    await rig.remote.holdHistory(1)
    try await rig.start()
    await rig.remote.emit(botEvent("only-later", name: "Not in the backup", rev: 199))
    try #require(await until { store.bots["only-later"] != nil })
    let page = Task { await store.loadOlder("b") }
    try #require(await until { await rig.remote.historyRequests == [201] })
    await rig.remote.answerHistory(0, with: approvalPage("Edited later", rev: 290))
    try #require(await page.value)
    #expect(store.rev == 201)
    #expect(store.historyComplete.contains("b"))
    try await rig.reconnect(rev: 290, count: 0)
    #expect(store.requestedSince == 201)
    #expect(store.chat("b").first?.data.title == "Edited later")
    #expect(reported.isEmpty)
    store.upsert(Entry(id: "local-unsent", seq: .max, botId: "b", rev: 0, kind: "user", turn: 0,
                       data: EntryData(text: "Unsent", status: "failed"), createdAt: 1, updatedAt: 1))
    store.retire()

    let remote = FakeRemote(.ready(.direct))
    let reopened = BotStore(computer: store.computer, storage: store.storage, captureAnalytics: capture) { _ in remote }
    defer { reopened.retire() }
    reopened.setActive(true)
    try #require(await until { await remote.subscribed })
    #expect(reopened.requestedSince == 201)
    #expect(reopened.chat("b").first?.data.title == "Edited later")
    reopened.selection = "b"
    let task = try #require(reopened.bots["b"]?.work.first)
    reopened.requestCard(of: "b", task: task)
    let request = reopened.cardRequest?.id

    let expected: [AnalyticsEvent] = restoredRev >= 201 ? [.chatPageRestoreReset] : [.chatStreamRestoreRestart]
    let hello = #"{"type":"hello","hostId":"h1","rev":\#(restoredRev),"catchUp":2}"#
    await remote.emit(hello)
    try #require(await until { await remote.eventSubscriptionCount == 2 })
    #expect(reported == expected)
    #expect(reopened.requestedSince == 0)
    #expect(reopened.bots.isEmpty)
    #expect(reopened.chat("b").map(\.id) == ["local-unsent"])
    #expect(reopened.cardRequestLookup(for: "b") == nil)
    #expect(reopened.cardRequest?.id == request)
    #expect(reopened.selection == "b")
    await remote.emit(hello)
    await remote.emit(#"{"type":"entry","entry":\#(approval("Before the edit", rev: 2))}"#)
    await remote.emit(#"{"type":"bot","bot":{"id":"b","name":"Saved bot","rev":3,"work":[{"id":"t","title":"Work","status":"needsYou","thread":"th","card":{"id":"approval"}}]}}"#)
    try #require(await until { reopened.rosterIsCurrent })
    #expect(reopened.bots.keys.sorted() == ["b"])
    #expect(reopened.bots["b"]?.name == "Saved bot")
    #expect(reopened.selection == "b")
    #expect(reopened.chat("b").map(\.id) == ["approval", "local-unsent"])
    #expect(reopened.chat("b").first?.data.title == "Before the edit")
    #expect(reopened.rev == 3)
    #expect(reopened.cardRequestLookup(for: "b") != nil)
    #expect(reported == expected + [.botRosterPrunedAfterRestore])
}

@MainActor @Test func aMountedThreadRetriesItsOlderApprovalOnlyAfterTheNewStreamCatchesUp() async throws {
    let rig = ApprovalHistoryRig()
    let store = rig.store
    let remote = rig.remote
    defer { store.retire() }
    await remote.holdHistory(2)
    try await rig.start()
    #expect(store.threadCardLookup(botId: "b", taskId: "plan") == nil)
    let before = try #require(store.threadCardLookup(botId: "b", taskId: "t"))
    let first = Task { await store.findThreadCard(before) }
    try #require(await until { await remote.historyRequests == [201] })

    try await rig.reconnect(rev: 202, count: 1)
    #expect(store.connection == .online, "the header can stay online through the drop")
    #expect(store.bots["b"]?.work.first?.status == .needsYou)
    #expect(store.threadCardLookup(botId: "b", taskId: "t") == nil)
    await rig.bot(rev: 202)
    try #require(await until { store.rosterIsCurrent })
    let after = try #require(store.threadCardLookup(botId: "b", taskId: "t"))
    #expect(after != before)
    let retry = Task { await store.findThreadCard(after) }
    try #require(await until { await remote.historyRequests == [201, 201] })

    await remote.answerHistory(0, with: approvalPage("Retired stream", rev: 180))
    await first.value
    #expect(store.chat("b").map(\.id) == ["recent"])
    #expect(!store.historyComplete.contains("b"))

    await remote.answerHistory(1, with: approvalPage("Current approval", rev: 2))
    await retry.value
    #expect(store.chat("b").map(\.id) == ["approval", "recent"])
    await rig.bot(rev: 203)
    try #require(await until { store.rev == 203 })
    #expect(store.threadCardLookup(botId: "b", taskId: "t") == after)
    #expect(await remote.historyRequests == [201, 201])
}

@MainActor @Test func anOldCursorResubscribesAndRebuildsTheRosterWithoutDroppingLocalWork() async throws {
    var reported: [AnalyticsEvent] = []
    let rig = ApprovalHistoryRig(accountID: UUID().uuidString, captureAnalytics: { reported.append($0) })
    let store = rig.store
    defer { store.retire(); store.storage.erase() }
    try await rig.start()
    #expect(store.chatHistoryRevision == 0)
    store.upsert(Entry(id: "backup", seq: 49, botId: "b", rev: 200, kind: "agent", turn: 1,
                       data: EntryData(text: "Edited later"), createdAt: 1, updatedAt: 1))
    store.upsert(Entry(id: "local-unsent", seq: .max, botId: "b", rev: 0, kind: "user", turn: 0,
                       data: EntryData(text: "Unsent", status: "failed"), createdAt: 1, updatedAt: 1))
    await rig.remote.emit(botEvent("gone", name: "Not in the backup", rev: 202))
    try #require(await until { store.bots["gone"] != nil })
    store.selection = "gone"
    store.setComposerDraft("Unsent draft", for: "gone")
    let file = OutgoingFile(name: "draft.bin", data: Data([1, 2, 3]))
    store.addComposerFiles([file], for: "gone")
    let fileURL = store.storage.draftFilesFolder(store.computer.id).appending(path: file.id.uuidString)
    try #require(await until { FileManager.default.fileExists(atPath: fileURL.path()) })
    let local = Entry(id: "local-retry", seq: .max, botId: "gone", rev: 0, kind: "user", turn: 0,
                      data: EntryData(text: "Retry this", status: "failed", clientNonce: "retry"), createdAt: 1, updatedAt: 1)
    store.upsert(local)
    store.outgoingFiles["retry"] = [file]
    var rosterWasCleared = false
    var removed: [String] = []
    store.onRosterChanged = { rosterWasCleared = rosterWasCleared || store.bots.isEmpty }
    store.onBotDeleted = { id, elsewhere in
        #expect(!elsewhere)
        removed.append(id)
    }

    try await rig.reconnect(restoredRev: 50, count: 4)
    #expect(store.chat("b").map(\.id) == ["local-unsent"])
    #expect(rosterWasCleared)
    #expect(store.selection == "gone", "wait until the replacement roster is known")
    do {
        BackgroundWrite.flush()
        let partial = BotStore(computer: store.computer, storage: store.storage) { _ in rig.remote }
        defer { partial.retire() }
        #expect(partial.bots.isEmpty)
        #expect(partial.rev == 0)
        #expect(partial.restoringRoster == Set(["b", "gone"]))
        #expect(partial.chat("gone") == [local])
    }
    await rig.remote.emit(#"{"type":"entry","entry":{"id":"removed-message","botId":"b","seq":47,"rev":47,"kind":"user","turn":1,"data":{"clientNonce":"unsent","removed":true},"createdAt":1,"updatedAt":1}}"#)
    await rig.remote.emit(#"{"type":"bot","bot":{"id":"gone","deleted":true,"rev":48}}"#)
    await rig.entry("backup", seq: 49)
    await rig.bot(rev: 50)
    try #require(await until { store.rosterIsCurrent })
    #expect(store.chat("b").map(\.id) == ["backup", "local-unsent"])
    #expect(store.chat("b").first?.data.text == "Reply")
    #expect(store.bots.keys.sorted() == ["b"])
    #expect(store.selection == nil)
    #expect(removed == ["gone"])
    #expect(store.chat("gone") == [local])
    #expect(store.outgoingFiles["retry"]?.first?.data == file.data)
    #expect(store.composerDraft(for: "gone") == "Unsent draft")
    #expect(store.composerFiles(for: "gone").first?.data == file.data)
    #expect(store.rev == 50)
    #expect(reported == [.chatStreamRestoreRestart, .botRosterPrunedAfterRestore])

    store.saveCache()
    BackgroundWrite.flush()
    let reopened = BotStore(computer: store.computer, storage: store.storage) { _ in rig.remote }
    defer { reopened.retire() }
    #expect(reopened.bots.keys.sorted() == ["b"])
    #expect(reopened.chat("gone") == [local])
    #expect(reopened.composerDraft(for: "gone") == "Unsent draft")
    #expect(reopened.composerFiles(for: "gone").first?.data == file.data)
    #expect(try Data(contentsOf: fileURL) == file.data)
}

@MainActor @Test func aReplacementHostReplaysFromZeroWithoutReportingARestore() async throws {
    var reported: [AnalyticsEvent] = []
    let rig = ApprovalHistoryRig(captureAnalytics: { reported.append($0) })
    let store = rig.store
    defer { store.retire() }
    try await rig.start()
    await rig.remote.setHello(#"{"hostId":"replacement","name":"Mac","version":"3.0.0","os":"macos","backends":[],"rev":50}"#)

    try await rig.reconnect(restoredRev: 50, count: 2, hostID: "replacement")
    await rig.entry("replacement-message", seq: 49)
    await rig.bot(rev: 50)
    try #require(await until { store.rosterIsCurrent })
    #expect(store.hostId == "replacement")
    #expect(store.chat("b").map(\.id) == ["replacement-message"])
    #expect(!reported.contains(.chatStreamRestoreRestart))
}

@MainActor @Test func aNeedsYouJumpKeepsItsRequestedCardAcrossAHistoryReset() async throws {
    let rig = ApprovalHistoryRig()
    let store = rig.store
    let remote = rig.remote
    defer { store.retire() }
    await remote.holdHistory(3)
    try await rig.start()
    let task = try #require(store.bots["b"]?.work.first)
    store.requestCard(of: "b", task: task)
    let before = try #require(store.cardRequestLookup(for: "b"))
    var results: [Entry?] = []
    let first = Task { await store.resolveCardRequest(before, for: "b") { results.append($0) } }
    try #require(await until { await remote.historyRequests == [201] })
    let scrolling = Task { await store.loadOlder("b") }
    try #require(await until { await remote.historyRequests == [201, 201] })

    try await rig.reconnect(restoredRev: 50, count: 2)
    #expect(store.threadHistoryEpoch != before.epoch)
    #expect(store.chat("b").isEmpty, "the old rows belong to the retired database revision")
    #expect(store.cardRequestLookup(for: "b") == nil)
    #expect(store.cardRequest?.id == before.requestId)

    // This backup has no recent chat rows in its catch-up.
    await remote.emit(#"{"type":"icons","icons":{},"iconsRevision":0}"#)
    await rig.bot(rev: 51, card: "another-approval")
    try #require(await until { store.rosterIsCurrent && store.rev == 51 })
    #expect(store.chat("b").isEmpty)
    #expect(store.bots["b"]?.work.first?.card?.id == "another-approval")
    let after = try #require(store.cardRequestLookup(for: "b"))
    #expect(after != before)
    #expect(after.requestId == before.requestId)
    let retry = Task { await store.resolveCardRequest(after, for: "b") { results.append($0) } }
    try #require(await until { await remote.historyRequests == [201, 201, Int64.max] })

    await remote.answerHistory(0, with: approvalPage("Before restore", rev: 180))
    await remote.answerHistory(1, with: approvalPage("Old manual page", rev: 180))
    await first.value
    #expect(await scrolling.value == false)
    #expect(results.isEmpty)
    #expect(store.chat("b").isEmpty)
    #expect(!store.historyComplete.contains("b"))
    #expect(store.cardRequest?.id == before.requestId)

    await remote.answerHistory(2, with: approvalPage("Restored approval", rev: 2))
    await retry.value
    #expect(results.count == 1)
    #expect(results.compactMap { $0?.id } == ["approval"])
    #expect(results.compactMap { $0?.data.title } == ["Restored approval"])
    #expect(store.cardRequest == nil)
}

@MainActor @Test func onlyTheMatchingChatAndRequestCanConsumeAnApprovalJump() async throws {
    let rig = ApprovalHistoryRig()
    let store = rig.store
    defer { store.retire() }
    let entry = try JSONDecoder().decode(Entry.self, from: Data(approval("Already loaded", rev: 2).utf8))
    store.upsert(entry)
    var task = WorkTask(id: "t", title: "Work", status: .needsYou, card: .init(id: "approval"))
    store.requestCard(of: "b", task: task)
    let previous = try #require(store.cardRequestLookup(for: "b"))
    #expect(store.cardRequestLookup(for: "wrong-bot") == nil)
    await store.resolveCardRequest(previous, for: "wrong-bot") { _ in Issue.record("Wrong bot consumed the jump") }

    store.requestCard(of: "b", task: task)
    let current = try #require(store.cardRequestLookup(for: "b"))
    #expect(current != previous, "even another tap on the same card supersedes the earlier request")
    await store.resolveCardRequest(previous, for: "b") { _ in Issue.record("Obsolete lookup consumed the jump") }
    var hits: [String] = []
    await store.resolveCardRequest(current, for: "b") { if let id = $0?.id { hits.append(id) } }
    await store.resolveCardRequest(current, for: "b") { _ in Issue.record("Jump completed twice") }
    #expect(hits == ["approval"])
    #expect(store.cardRequest == nil)
    #expect(await rig.remote.historyRequests.isEmpty, "a held card is usable without a connection")

    try await rig.start()
    store.historyComplete.insert("b")
    task.card = .init(id: "missing")
    store.requestCard(of: "b", task: task)
    let missing = try #require(store.cardRequestLookup(for: "b"))
    var misses = 0
    await store.resolveCardRequest(missing, for: "b") { card in
        #expect(card == nil, "a different card cannot satisfy the request")
        misses += 1
    }
    #expect(misses == 1)
    #expect(store.cardRequest == nil)
}

@MainActor
private final class ApprovalHistoryRig {
    let remote = FakeRemote(.ready(.direct))
    let store: BotStore
    private let suite = "ApprovalHistoryTests.\(UUID().uuidString)"

    init(accountID: String? = nil, captureAnalytics: @escaping @MainActor (AnalyticsEvent) -> Void = { _ in }) {
        let remote = remote
        store = BotStore(computer: Computer(id: UUID().uuidString, name: "Mac", signKey: "test"),
                         storage: SharedStore.Context(accountID: accountID, suite: suite),
                         captureAnalytics: captureAnalytics) { _ in remote }
    }

    deinit { UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }

    func start() async throws {
        store.setActive(true)
        try #require(await until { await remote.subscribed })
        await hello(rev: 201, count: 2)
        await bot(rev: 200)
        await entry("recent", seq: 201)
        try #require(await until { store.rosterIsCurrent })
    }

    func reconnect(restoredRev: Int, count: Int, hostID: String = "h1") async throws {
        let subscriptions = await remote.eventSubscriptionCount
        try await subscribeAgain()
        #expect(store.requestedSince > Int64(restoredRev))
        await hello(rev: restoredRev, count: 0, hostID: hostID)
        try #require(await until { await remote.eventSubscriptionCount == subscriptions + 2 })
        #expect(store.requestedSince == 0)
        #expect(!store.rosterIsCurrent)
        await hello(rev: restoredRev, count: count, hostID: hostID)
        try #require(await until { store.catchUpRev == Int64(restoredRev) })
    }

    func reconnect(rev: Int, count: Int) async throws {
        try await subscribeAgain()
        await hello(rev: rev, count: count)
        try #require(await until { store.catchUpRev == Int64(rev) })
    }

    private func subscribeAgain() async throws {
        let subscriptions = await remote.eventSubscriptionCount
        await remote.set(.connecting)
        try #require(await until { !store.rosterIsCurrent })
        await remote.set(.ready(.direct))
        try #require(await until { await remote.eventSubscriptionCount > subscriptions })
    }

    private func hello(rev: Int, count: Int, hostID: String = "h1") async {
        await remote.emit(#"{"type":"hello","hostId":"\#(hostID)","rev":\#(rev),"catchUp":\#(count)}"#)
    }

    func bot(rev: Int, card: String = "approval") async {
        let work = #"{"id":"t","title":"Work","status":"needsYou","thread":"th","card":{"id":"\#(card)"}}"#
        let plan = #"{"id":"plan","title":"Plan","status":"needsYou","kind":"plan","thread":"p","card":{"id":"start"}}"#
        await remote.emit(#"{"type":"bot","bot":{"id":"b","name":"Bot","rev":\#(rev),"work":[\#(work),\#(plan)]}}"#)
    }

    func entry(_ id: String, seq: Int) async {
        let row = #"{"id":"\#(id)","botId":"b","seq":\#(seq),"rev":\#(seq),"kind":"agent","turn":1,"data":{"text":"Reply"},"createdAt":1,"updatedAt":1}"#
        await remote.emit(#"{"type":"entry","entry":\#(row)}"#)
    }
}

private func approval(_ title: String, rev: Int) -> String {
    #"{"id":"approval","botId":"b","seq":1,"rev":\#(rev),"kind":"permission","turn":1,"data":{"task":"t","status":"pending","title":"\#(title)"},"createdAt":1,"updatedAt":1}"#
}

private func approvalPage(_ title: String, rev: Int) -> String {
    #"{"entries":[\#(approval(title, rev: rev))]}"#
}
