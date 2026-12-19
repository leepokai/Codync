import Foundation
import Testing
@testable import CodyncKit
@testable import CodyncUI

private func artifact(_ id: String = "p1", title: String = "Weekly report", updatedAt: Int64,
                      entryId: String? = "e9", rev: Int64? = nil, digest: String = "") -> Artifact {
    Artifact(id: id, botId: "b1", title: title, size: 1, sha256: digest, createdAt: 1, updatedAt: updatedAt, entryId: entryId, rev: rev)
}

@Test func aArtifactIsReadAgainOnlyWhenANewerVersionIsKnown() {
    var cache = ArtifactCache()
    let stream = UUID()
    #expect(cache.needsRead("p1"), "nothing held yet")
    cache.reading.insert("p1")
    #expect(!cache.needsRead("p1"), "one read at a time")
    cache.reading.remove("p1")

    cache.store(artifact(updatedAt: 5), html: "<h1>v5</h1>", stream: stream)
    #expect(!cache.needsRead("p1"))
    // The card a newer publish posted names its version before any artifact event does.
    cache.announce(ArtifactRef(id: "p1", title: "Weekly report", updatedAt: 9), stream: stream)
    #expect(cache.needsRead("p1"))
    cache.store(artifact(updatedAt: 9), html: "<h1>v9</h1>", stream: stream)
    #expect(!cache.needsRead("p1") && cache.html["p1"]?.text == "<h1>v9</h1>")

    // A late answer about an older version changes nothing; a rename keeps the version and still lands.
    cache.upsert(artifact(title: "Old", updatedAt: 5), stream: stream)
    #expect(cache.details["p1"]?.title == "Weekly report")
    cache.upsert(artifact(title: "Sales", updatedAt: 9), stream: stream)
    #expect(cache.details["p1"]?.title == "Sales" && !cache.needsRead("p1"))
    #expect(cache.title(ArtifactRef(id: "p1", title: "Weekly report", updatedAt: 9)) == "Sales", "an older card shows the newest title")
    let nextCard = ArtifactRef(id: "p1", title: "Q4", updatedAt: 12)
    cache.announce(nextCard, stream: stream)
    #expect(cache.title(nextCard) == "Q4", "until the details catch up with a newer card")
}

@Test func aRestoredArtifactWithDifferentHTMLNeedsAnotherRead() {
    var cache = ArtifactCache()
    let earlier = UUID(), current = UUID()
    let discarded = artifact(title: "Discarded", updatedAt: 30, rev: 30, digest: "new")
    let restored = artifact(title: "Restored", updatedAt: 12, rev: 12, digest: "old")
    cache.store(discarded, html: "new HTML", stream: earlier)
    cache.upsert(restored, stream: current)
    #expect(cache.needsRead("p1"))
    #expect(cache.html["p1"] == nil)
    cache.store(restored, html: "old HTML", stream: current)
    cache.store(artifact(title: "Stale", updatedAt: 40, rev: 11, digest: "stale"), html: "stale HTML", stream: current)
    #expect(!cache.needsRead("p1") && cache.html["p1"]?.text == "old HTML")
    let sameStream = UUID()
    cache.upsert(artifact(title: "An earlier title", updatedAt: 10, rev: 10, digest: "old"), stream: sameStream)
    #expect(!cache.needsRead("p1") && cache.html["p1"]?.text == "old HTML", "a restored title can reuse matching HTML")
    cache.announce(ArtifactRef(id: "p1", title: "Published again", updatedAt: 11), stream: sameStream)
    #expect(!cache.hasCurrentHTML("p1"), "the old HTML's timestamp cannot confirm a live publish after restore")
    cache.upsert(artifact(updatedAt: 32, rev: 32, digest: "next"), stream: sameStream)
    #expect(cache.needsRead("p1") && cache.html["p1"]?.text == "old HTML", "a live publish leaves the open HTML until its replacement loads")
}

@MainActor @Test func aNewerHistoryCardCannotShareCachedHTMLEvenOnTheSameStream() async throws {
    let (storage, suite) = context()
    defer { UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let fake = FakeRemote(.ready(.direct))
    let store = BotStore(computer: Computer(id: "artifacts", name: "Mac", signKey: ""), storage: storage) { _ in fake }
    defer { store.retire() }
    store.setActive(true)
    try #require(await until { await fake.subscribed })
    await fake.emit(#"{"type":"hello","hostId":"h1","rev":5,"catchUp":0}"#)
    try #require(await until { store.eventStream != nil })
    let stream = try #require(store.eventStream)
    store.artifacts.store(artifact(updatedAt: 5, rev: 5, digest: "old"), html: "Old HTML", stream: stream)
    await fake.refuse("readArtifact", "HTML is unavailable", status: 404)

    store.showArtifact(ArtifactRef(id: "p1", title: "New", updatedAt: 9), botId: "b1")
    #expect(store.artifacts.reading.contains("p1"))
    #expect(!store.artifacts.hasCurrentHTML("p1"))
    await #expect(throws: HostError.http(404, "HTML is unavailable")) {
        let url = try await store.artifactFile("p1", botId: "b1")
        store.removeArtifactFile(url)
    }
}

@Test func aFreshReadCanConfirmARestoredArtifactDespiteNewerHistory() throws {
    var cache = ArtifactCache()
    let earlier = UUID(), current = UUID()
    let restored = artifact(title: "Restored", updatedAt: 12, rev: 12, digest: "restored")
    cache.store(artifact(title: "Discarded", updatedAt: 30, rev: 30, digest: "discarded"), html: "Discarded HTML", stream: earlier)
    cache.upsert(restored, stream: current)
    cache.store(restored, html: "Restored HTML", stream: current)
    for updatedAt: Int64 in [11, 12] {
        cache.announceFromHistory(ArtifactRef(id: "p1", title: "Old card", updatedAt: updatedAt), stream: nil)
        #expect(cache.hasCurrentHTML("p1"), "equal and older cards keep exact HTML available offline")
    }

    let discarded = ArtifactRef(id: "p1", title: "Discarded", updatedAt: 30)
    cache.announceFromHistory(discarded, stream: current)
    let checking = try #require(cache.pendingHistory("p1"))
    cache.announceFromHistory(discarded, stream: current)
    #expect(cache.pendingHistory("p1") == checking, "the same card does not restart validation")
    cache.store(restored, html: "Restored HTML", stream: current, checkingHistory: checking)
    cache.announceFromHistory(discarded, stream: current)
    #expect(!cache.needsRead("p1") && cache.hasCurrentHTML("p1"))
    #expect(cache.title(discarded) == "Restored")

    let live = ArtifactRef(id: "p1", title: "Published again", updatedAt: 20)
    cache.announce(live, stream: current)
    cache.announceFromHistory(ArtifactRef(id: "p1", title: "Discarded later", updatedAt: 40), stream: current)
    cache.store(restored, html: "Restored HTML", stream: current, checkingHistory: cache.pendingHistory("p1"))
    #expect(cache.needsRead("p1") && !cache.hasCurrentHTML("p1"), "a live card still requires its version")
    #expect(cache.title(discarded) == live.title)
}

@Test func anArtifactReadCannotClearAHistoryHintThatArrivedDuringTheRead() throws {
    var cache = ArtifactCache()
    let stream = UUID()
    let cached = artifact(updatedAt: 5, rev: 5, digest: "cached")
    cache.store(cached, html: "Old HTML", stream: stream)
    cache.announceFromHistory(ArtifactRef(id: "p1", title: "First hint", updatedAt: 9), stream: stream)
    let checking = try #require(cache.pendingHistory("p1"))
    cache.reading.insert("p1")
    cache.announceFromHistory(ArtifactRef(id: "p1", title: "Newer hint", updatedAt: 10), stream: stream)
    #expect(!cache.needsRead("p1"), "the in-flight read still deduplicates background loads")
    cache.store(cached, html: "Old HTML", stream: stream, checkingHistory: checking)
    #expect(!cache.hasCurrentHTML("p1"))
    cache.reading.remove("p1")
    #expect(cache.needsRead("p1"))
}

@MainActor @Test func aLibraryReadRepairsATitleAcrossReconnectWithoutRewinding() async throws {
    let (storage, suite) = context()
    defer { UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let fake = FakeRemote(.ready(.direct))
    var events: [AnalyticsEvent] = []
    let store = BotStore(computer: Computer(id: "artifacts", name: "Mac", signKey: ""), storage: storage,
                         captureAnalytics: { events.append($0) }) { _ in fake }
    defer { store.retire() }
    let encoder = JSONEncoder()
    func row(_ title: String, at: Int64, rev: Int64? = nil, digest: String = "") throws -> String {
        String(decoding: try encoder.encode(artifact(title: title, updatedAt: at, rev: rev, digest: digest)), as: UTF8.self)
    }
    func library(_ row: String) -> String { #"{"items":[{"kind":"artifact","at":1,"artifact":\#(row)}]}"# }

    store.setActive(true)
    try #require(await until { await fake.subscribed })
    await fake.emit(#"{"type":"hello","hostId":"h1","rev":20,"catchUp":1}"#)
    await fake.emit(botEvent("b1", name: "Bot", rev: 20))
    try #require(await until { store.rosterIsCurrent })
    let epoch = store.artifactEpoch
    let discarded = library(try row("Discarded", at: 30, rev: 30, digest: "discarded"))
    let staleCard = ArtifactRef(id: "p1", title: "Discarded", updatedAt: 30)
    await fake.setLibrary(discarded)
    _ = try await store.loadLibrary("b1")
    #expect(store.artifacts.title(staleCard) == "Discarded")
    let discardedArtifact = try #require(store.artifacts.details["p1"])
    let discardedStream = try #require(store.eventStream)
    store.artifacts.store(discardedArtifact, html: "Discarded HTML", stream: discardedStream)
    await fake.holdNextLibrary()
    let oldReply = Task { try await store.loadLibrary("b1") }
    try #require(await until { await fake.hasHeldLibrary })

    await fake.set(.connecting)
    try #require(await until { !store.rosterIsCurrent })
    await fake.set(.ready(.direct))
    try #require(await until { await fake.eventSubscriptionCount == 2 })
    await fake.emit(#"{"type":"hello","hostId":"h1","rev":35,"catchUp":0}"#)
    try #require(await until { store.rosterIsCurrent && store.catchUpRev == 35 })
    #expect(store.artifactEpoch == epoch && store.requestedSince == 20 && store.rev == 20)
    #expect(events.isEmpty, "the reconnect itself is not a correction")
    #expect(store.artifacts.html["p1"]?.text == "Discarded HTML")

    let restored = library(try row("Restored", at: 12, rev: 12, digest: "restored"))
    await fake.setLibrary(restored)
    _ = try await store.loadLibrary("b1")
    #expect(store.artifacts.artifacts(of: "b1").map(\.title) == ["Restored"])
    #expect(store.artifacts.title(staleCard) == "Restored")
    await fake.refuse("readArtifact", "HTML is unavailable", status: 404)
    store.loadArtifact("p1", botId: "b1")
    try #require(await until { store.artifacts.failures["p1"] == "HTML is unavailable" })
    #expect(store.artifacts.html["p1"] == nil, "otherwise the viewer hides the read error behind discarded HTML")
    await fake.answerLibrary(discarded)
    await #expect(throws: CancellationError.self) { try await oldReply.value }
    _ = try await store.loadLibrary("b1")
    #expect(events == [.libraryTitleRevisionRegressed], "the correction is counted once, not its duplicate")

    await fake.holdNextLibrary()
    let delayed = Task { try await store.loadLibrary("b1") }
    try #require(await until { await fake.hasHeldLibrary })
    let newer = try row("Current update", at: 12, rev: 36)
    await fake.emit(#"{"type":"artifact","rev":36,"artifact":\#(newer)}"#)
    try #require(await until { store.artifacts.details["p1"]?.title == "Current update" })
    await fake.answerLibrary(library(try row("Older reply", at: 41, rev: 34)))
    _ = try await delayed.value
    await fake.setLibrary(library(try row("Legacy reply at the same publish time", at: 12)))
    _ = try await store.loadLibrary("b1")
    #expect(store.artifacts.details["p1"]?.title == "Current update")
    #expect(store.artifacts.title(staleCard) == "Current update")
    #expect(store.rev == 20, "Library repair and ordering leave the event cursor alone")
    #expect(events == [.libraryTitleRevisionRegressed])
}

@Test func theLibraryGroupsByWhenEachThingCame() throws {
    var calendar = Calendar(identifier: .gregorian)
    calendar.timeZone = try #require(TimeZone(identifier: "UTC"))
    calendar.firstWeekday = 2
    // Thursday 2026-10-22, noon.
    let now = Date(timeIntervalSince1970: 1_792_670_400)
    let hour: Int64 = 3_600_000
    let at = Int64(now.timeIntervalSince1970 * 1000)
    let photo = ChatLibraryItem(.attachment(Attachment(id: "photo", name: "a.png", size: 1), entryId: "e1"), at: at - 24 * hour)
    let items = [ChatLibraryItem(artifact("old", updatedAt: at - 30 * 24 * hour)), ChatLibraryItem(artifact("today", updatedAt: at - hour)),
                 ChatLibraryItem(artifact("monday", updatedAt: at - 3 * 24 * hour)), photo, ChatLibraryItem(artifact("noon", updatedAt: at))]
    let sections = ChatLibraryItem.sections(items, now: now, calendar: calendar)
    #expect(sections.map(\.period) == [.today, .yesterday, .thisWeek, .earlier])
    #expect(sections.map { $0.items.map(\.id) } == [["artifact/noon", "artifact/today"], ["attachment/e1/photo"], ["artifact/monday"], ["artifact/old"]])
}

@MainActor @Test func aMessageAboutAArtifactRepliesToItsCardFromItsOwnDraft() async throws {
    let suite = "ArtifactCacheTests.\(UUID().uuidString)"
    let storage = SharedStore.Context(accountID: UUID().uuidString, suite: suite)
    defer { UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let fake = FakeRemote(.ready(.direct))
    let store = BotStore(computer: Computer(id: "artifacts", name: "Mac", signKey: ""), storage: storage) { _ in fake }
    defer { store.retire() }
    store.setActive(true)
    #expect(await until { await fake.subscribed })
    await fake.emit(#"{"type":"bot","bot":{"id":"b1","name":"Bot","rev":1,"lastAt":1}}"#)
    await fake.emit(#"{"type":"artifact","artifact":{"id":"p1","botId":"b1","title":"Weekly report","size":1,"sha256":"","createdAt":1,"updatedAt":5,"entryId":"e9"}}"#)
    #expect(await until { store.artifacts.details["p1"] != nil })
    let report = try #require(store.artifacts.details["p1"])

    store.setComposerDraft("Half-written", for: "b1")
    let key = BotStore.artifactDraftKey(report)
    store.setComposerDraft("Add totals", for: key)
    #expect(store.sendComposerDraft(to: "b1", draft: key, replyTo: report.replyQuote))
    #expect(store.chat("b1").last?.data.replyTo?.artifact == "p1")
    #expect(store.composerDraft(for: key).isEmpty)
    #expect(store.composerDraft(for: "b1") == "Half-written", "the chat's own draft stays")
    #expect(await until { await fake.replyTos == ["e9"] })

    store.setComposerDraft("Later", for: key)
    store.removeComposerDrafts(for: "b1")
    #expect(store.composerDraft(for: key).isEmpty, "a deleted bot's artifact drafts go with it")
}
