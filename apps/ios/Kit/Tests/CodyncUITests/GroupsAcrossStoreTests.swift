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
    #expect(store.reachToRead("g") == nil, "the catch-up goes first")
    await remote.emit(#"{"type":"entry","entry":\#(said("old", rev: 3))}"#)
    #expect(await until { store.reachToRead("g") == .here })
    await store.readGroup("g")
    #expect(store.chat("g").map(\.id) == ["read there"])
    #expect(store.reachToRead("g") == nil)

    await remote.emit(row("away", rev: 8))
    // What waits, also when this app was closed as it was written.
    await remote.setAnswer("history", #"{"entries":[\#(said("mine", rev: 9, #","status":"queued","waitsFor":"laptop""#))]}"#)
    #expect(await until { store.reachToRead("g") == .away })
    await store.readGroup("g")
    #expect(store.chat("g").map(\.id) == ["read there", "mine"])
    await remote.setAnswer("history", #"{"entries":[\#(said("read there", rev: 7))]}"#)
    await remote.emit(row("here", rev: 10))
    #expect(await until { store.reachToRead("g") == .here }, "the rest is read once it is back")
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

/// A group made on another computer takes its bots in by what they are called there.
@MainActor @Test func aComputerThatIsAwayAsTheAppOpensIsKnownByItsNameAndItsBotsInItsNetworks() async throws {
    let (storage, suite) = context()
    defer { UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let remote = FakeRemote(.ready(.direct))
    let computer = randomComputer("Mac")
    let store = BotStore(computer: computer, storage: storage) { _ in remote }
    defer { store.retire() }
    store.setActive(true)
    #expect(await until { await remote.subscribed })
    #expect(store.knownNetworks == nil, "it never said")
    let book = #"{"name":"book","role":"admin","me":false,"own":true,"online":true,"agents":[{"id":"tests","name":"Tests"}]}"#
    let mini = #"{"name":"mini","role":"owner","me":true,"online":true,"agents":[{"id":"scout","name":"Scout","kind":"codync","bot":"b1"}]}"#
    await remote.emit(#"{"type":"network","network":{"joined":true,"networks":[{"id":"home","key":"k","name":"home","computer":"mini","#
        + #""computers":[\#(mini),\#(book)],"rules":[{"fromComputer":"book","fromAgent":"*","toAgent":"*","access":"allow"}]}]}}"#)
    #expect(await until { store.knownNetworks?.first?.computers?.count == 2 })

    store.saveCache()
    BackgroundWrite.flush()
    let reopened = BotStore(computer: computer, storage: storage) { _ in FakeRemote(.connecting) }
    defer { reopened.retire() }
    let kept = try #require(reopened.knownNetworks?.first)
    #expect(kept.key == "k" && kept.computer == "mini")
    #expect(kept.computers?.map(\.name) == ["mini"] && kept.rules == nil, "who else was there is not kept")
    #expect(kept.computers?.first?.agents?.map(\.bot) == ["b1"])
}

/// The computer that has the group may be left out of the list: then the other one's row is the only way to it.
@MainActor @Test func aGroupTwoComputersShowIsListedOnceAndStaysWithItsOwnerFilteredOut() async throws {
    let (storage, suite) = context()
    defer { UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let (member, owner) = (randomComputer("Mac"), randomComputer("laptop"))
    storage.computers = [member, owner]
    let fakes = [member.id: FakeRemote(.ready(.direct)), owner.id: FakeRemote(.ready(.direct))]
    let account = AccountStore(storage: storage, cloud: nil) { computer in
        BotStore(computer: computer, storage: storage) { _ in fakes[computer.id]! }
    }
    for fake in fakes.values { #expect(await until { await fake.subscribed }) }
    await fakes[member.id]!.emit(row("here", rev: 1))
    await fakes[owner.id]!.emit(#"{"type":"bot","bot":{"id":"g1","kind":"group","rev":1,"members":["a"]}}"#)
    #expect(await until { account.store(for: member.id)?.bot("g") != nil && account.store(for: owner.id)?.bot("g1") != nil })

    #expect(account.roster.map(\.bot.id) == ["g1"])
    #expect(account.mergedRoster([member.id, owner.id], stored: "").map(\.bot.id) == ["g1"])
    #expect(account.roster(of: [member.id]).map(\.bot.id) == ["g"])
    #expect(account.mergedRoster([member.id], stored: "").map(\.bot.id) == ["g"])
}
