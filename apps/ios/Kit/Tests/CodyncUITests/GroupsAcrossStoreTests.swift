import Foundation
import Testing
@testable import CodyncKit
@testable import CodyncUI

private func row(_ reach: String, rev: Int) -> String {
    #"{"type":"bot","bot":{"id":"g","kind":"group","rev":\#(rev),"members":["r"],"lastMessage":"Secret plan","ownedBy":{"computer":"laptop","reach":"\#(reach)","group":"g1"},"#
        + #""remoteMembers":[{"id":"ada@studio","name":"Ada","computer":"studio","state":"allowed"},{"id":"bo@studio","name":"Bo","computer":"studio","state":"pending"}]}}"#
}

private func said(_ id: String, rev: Int, _ data: String = "") -> String {
    #"{"id":"\#(id)","seq":\#(rev),"botId":"g","rev":\#(rev),"kind":"user","turn":1,"data":{"text":"\#(id)"\#(data)},"createdAt":1,"updatedAt":1}"#
}

/// The phone may have been away for longer than the catch-up reaches back, and never keeps what was said there.
@MainActor @Test func anotherComputersGroupIsReadFromItAndNeverKeptHere() async throws {
    let (storage, suite) = context()
    defer { UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let remote = FakeRemote(.ready(.direct))
    await remote.setAnswer("history", #"{"entries":[\#(said("read there", rev: 7))]}"#)
    let computer = randomComputer("Mac")
    let store = BotStore(computer: computer, storage: storage) { _ in remote }
    defer { store.retire() }
    store.setActive(true)
    #expect(await until { await remote.subscribed })
    await remote.emit(#"{"type":"hello","hostId":"h1","rev":3,"usage":{"providers":[]},"catchUp":2}"#)
    await remote.emit(row("here", rev: 2))
    #expect(await until { store.bot("g") != nil })
    #expect(!store.needsRead("g"), "the catch-up goes first")
    await remote.emit(#"{"type":"entry","entry":\#(said("old", rev: 3))}"#)
    #expect(await until { store.needsRead("g") })
    await store.readGroup("g")
    #expect(store.chat("g").map(\.id) == ["read there"])
    #expect(!store.needsRead("g"))

    await remote.emit(row("away", rev: 8))
    await remote.emit(#"{"type":"entry","entry":\#(said("mine", rev: 9, #","status":"queued","waitsFor":"laptop""#))}"#)
    #expect(await until { store.chat("g").count == 2 })
    #expect(!store.needsRead("g"), "nobody to ask")
    await remote.emit(row("here", rev: 10))
    #expect(await until { store.needsRead("g") })
    await store.readGroup("g")
    #expect(Set(store.chat("g").map(\.id)) == ["read there", "mine"])

    // Those who take part, and by name; one who left goes by its address.
    let group = try #require(store.bot("g"))
    #expect(store.members(of: group).map(\.name) == ["Ada"])
    #expect(store.authorName("ada@studio") == "Ada")
    #expect(store.authorName("gone@studio") == "gone@studio")

    store.saveCache()
    BackgroundWrite.flush()
    let reopened = BotStore(computer: computer, storage: storage) { _ in remote }
    defer { reopened.retire() }
    #expect(reopened.bot("g")?.remoteMembers.count == 2)
    #expect(reopened.bot("g")?.lastMessage == nil)
    #expect(reopened.chat("g").isEmpty)
}
