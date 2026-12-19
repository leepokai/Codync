import Foundation
import Testing
@testable import CodyncKit
@testable import CodyncUI

/// A store on `remote`, subscribed and counting its roster callbacks.
@MainActor
private final class Rig {
    let remote = FakeRemote(.ready(.direct))
    let store: BotStore
    var rosterChanges = 0
    private let suite = "RosterCurrentTests.\(UUID().uuidString)"

    init() {
        let remote = remote
        store = BotStore(computer: Computer(id: UUID().uuidString, name: "Mac", signKey: "unused", boxKey: "unused"),
                         storage: SharedStore.Context(accountID: nil, suite: suite)) { _ in remote }
        store.onRosterChanged = { [weak self] in self?.rosterChanges += 1 }
    }

    func start() async {
        store.setActive(true)
        #expect(await until { await remote.subscribed })
    }

    func hello(rev: Int, catchUp: Int?) async {
        await remote.emit(#"{"type":"hello","hostId":"h1","rev":\#(rev)\#(catchUp.map { #","catchUp":\#($0)"# } ?? "")}"#)
        #expect(await until { store.connection == .online && store.catchUpRev == Int64(rev) })
    }

    /// A bot event from the stream, applied.
    func bot(rev: Int) async {
        await remote.emit(botEvent("b\(rev)", name: "Bot", rev: rev))
        #expect(await until { store.bots["b\(rev)"] != nil })
    }

    /// Long enough for the store to have handled what was sent, when nothing visible should come of it.
    func settle() async { try? await Task.sleep(for: .milliseconds(50)) }

    deinit { UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
}

@MainActor @Test func theRosterIsCurrentOnlyOnceThisStreamsCatchUpEnded() async {
    let rig = Rig()
    defer { rig.store.retire() }
    #expect(!rig.store.rosterIsCurrent)
    await rig.start()
    await rig.hello(rev: 2, catchUp: 2)
    #expect(!rig.store.rosterIsCurrent, "hello only names what's coming")
    await rig.bot(rev: 1)
    #expect(!rig.store.rosterIsCurrent)
    let before = rig.rosterChanges
    await rig.bot(rev: 2)
    #expect(await until { rig.store.rosterIsCurrent })
    #expect(rig.rosterChanges == before + 2, "the bot, then the end of the catch-up")

    // Backgrounded and back in the same process: still `.online`, rev unchanged, but this stream has caught up on nothing.
    rig.store.setActive(false)
    #expect(!rig.store.rosterIsCurrent)
    #expect(await until { await !rig.remote.subscribed })
    await rig.start()
    #expect(rig.store.connection == .online)
    #expect(!rig.store.rosterIsCurrent)
    await rig.hello(rev: 3, catchUp: 1)
    #expect(!rig.store.rosterIsCurrent)
    await rig.bot(rev: 3)
    #expect(await until { rig.store.rosterIsCurrent })

    // Live events after the catch-up don't count against the next one.
    await rig.bot(rev: 4)
    #expect(rig.store.rosterIsCurrent)
}

@MainActor @Test func theRosterStopsBeingCurrentAsSoonAsItsStreamStops() async {
    let rig = Rig()
    defer { rig.store.retire() }
    await rig.start()
    await rig.hello(rev: 0, catchUp: 0)
    #expect(await until { rig.store.rosterIsCurrent })

    // The link drops: the header keeps saying online for the grace period, the roster is no longer current.
    let subscriptions = await rig.remote.eventSubscriptionCount
    await rig.remote.set(.connecting)
    #expect(await until { !rig.store.rosterIsCurrent })
    #expect(rig.store.connection == .online)
    await rig.remote.set(.ready(.direct))
    #expect(await until { await rig.remote.eventSubscriptionCount > subscriptions })
    await rig.hello(rev: 0, catchUp: 0)
    #expect(await until { rig.store.rosterIsCurrent })

    // The stream ends with the link up: not current during the wait for the next one.
    await rig.remote.endEvents()
    #expect(await until { !rig.store.rosterIsCurrent })
    #expect(rig.store.connection == .online)
    #expect(await until { await rig.remote.subscribed })
    await rig.settle()
    #expect(!rig.store.rosterIsCurrent)
}

@MainActor @Test func aHostRevAheadOfEveryEventStillEndsTheCatchUp() async {
    // A write no event carries (a memory file, a prune): the count says when it's over, the rev never does.
    let rig = Rig()
    defer { rig.store.retire() }
    await rig.start()
    await rig.hello(rev: 9, catchUp: 1)
    let before = rig.rosterChanges
    await rig.bot(rev: 1)
    #expect(await until { rig.store.rosterIsCurrent })
    #expect(rig.store.rev < rig.store.catchUpRev)
    #expect(rig.rosterChanges > before)
}

@MainActor @Test func nothingToCatchUpOnIsCurrentAtHello() async {
    let rig = Rig()
    defer { rig.store.retire() }
    await rig.start()
    await rig.hello(rev: 9, catchUp: 0)
    #expect(await until { rig.store.rosterIsCurrent })
    #expect(rig.rosterChanges > 0)
}

@MainActor @Test func anEventThisAppCantReadStillCountsTowardsTheCatchUp() async {
    let rig = Rig()
    defer { rig.store.retire() }
    await rig.start()
    await rig.hello(rev: 9, catchUp: 2)
    await rig.bot(rev: 1)
    #expect(!rig.store.rosterIsCurrent)
    await rig.remote.emit(#"{"type":"from-the-future"}"#)
    #expect(await until { rig.store.rosterIsCurrent })
}

@MainActor @Test func aRewindOnTheLastCatchUpEventWaitsForTheNextStream() async {
    let rig = Rig()
    defer { rig.store.retire() }
    await rig.start()
    await rig.hello(rev: 9, catchUp: 1)
    await rig.remote.emit(#"{"type":"bot","bot":{"id":1}}"#)
    #expect(await until { rig.store.rewound })
    await rig.settle()
    #expect(!rig.store.rosterIsCurrent)
}

@MainActor @Test func aHostBeforeTheCountIsCurrentAtHello() async {
    // It sends no alert totals either, so there is nothing for its roster to replace.
    let rig = Rig()
    defer { rig.store.retire() }
    await rig.start()
    await rig.hello(rev: 2, catchUp: nil)
    #expect(await until { rig.store.rosterIsCurrent })
}

@MainActor @Test func anEmptyRosterIsNotConfirmedWhileAnotherComputerIsBehind() async throws {
    let (storage, suite) = context()
    defer { UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let desk = randomComputer("Desk"), laptop = randomComputer("Laptop")
    storage.computers = [desk, laptop]
    let connected = FakeRemote(.ready(.direct)), waiting = FakeRemote(.connecting)
    let accounts = AccountStore(storage: storage, cloud: nil) { computer in
        BotStore(computer: computer, storage: storage) { _ in computer.id == desk.id ? connected : waiting }
    }
    defer { accounts.retire(); storage.erase() }
    var confirmations: [Bool] = []
    accounts.onRosterChanged = { roster, isConfirmedEmpty in
        #expect(roster.isEmpty)
        confirmations.append(isConfirmedEmpty)
    }
    #expect(accounts.computersBehind == [desk.id, laptop.id])
    try #require(await until { await connected.subscribed })
    await connected.emit(#"{"type":"hello","hostId":"h1","rev":0,"catchUp":0}"#)
    try #require(await until { accounts.computersBehind == [laptop.id] })
    #expect(confirmations == [false])

    accounts.forget(laptop.id)
    #expect(accounts.computersBehind.isEmpty)
    #expect(confirmations == [false, true], "forgetting the pending computer still confirms emptiness")
}

@MainActor @Test(arguments: [false, true]) func onlyACompletedEmptyRestoreConfirmsAnEmptyRoster(botSurvives: Bool) async throws {
    let (storage, _) = context()
    let computer = randomComputer("Desk")
    storage.computers = [computer]
    let remote = FakeRemote(.ready(.direct))
    let accounts = AccountStore(storage: storage, cloud: nil) { computer in
        BotStore(computer: computer, storage: storage) { _ in remote }
    }
    defer { accounts.retire(); storage.erase() }
    let store = try #require(accounts.store(for: computer.id))
    var emptyNotifications: [Bool] = []
    var deleted: [BotReference] = []
    accounts.onBotDeleted = { deleted.append($0) }
    accounts.onRosterChanged = { roster, isConfirmedEmpty in
        if roster.isEmpty { emptyNotifications.append(isConfirmedEmpty) }
    }

    try #require(await until { await remote.subscribed })
    await remote.emit(#"{"type":"hello","hostId":"h1","rev":10,"catchUp":1}"#)
    await remote.emit(#"{"type":"bot","bot":{"id":"b","name":"Bot","status":"working","rev":10}}"#)
    try #require(await until { store.rosterIsCurrent })

    await remote.set(.connecting)
    await remote.set(.ready(.direct))
    try #require(await until { await remote.eventSubscriptionCount == 2 })
    let restoredHello = #"{"type":"hello","hostId":"h1","rev":5,"catchUp":2}"#
    let restoredBot = #"{"type":"bot","bot":{"id":"b","name":"Bot","status":"working","rev":5}}"#
    await remote.emit(restoredHello)
    try #require(await until { await remote.eventSubscriptionCount == 3 })
    #expect(store.requestedSince == 0)
    #expect(emptyNotifications == [false], "the clear still publishes an empty roster, but cannot end an activity")
    #expect(accounts.hasRestoringRoster)
    #expect(deleted.isEmpty)

    await remote.emit(restoredHello)
    await remote.emit(restoredBot)
    try #require(await until { store.bots["b"]?.isBusyOutside == true })
    #expect(!store.rosterIsCurrent)
    #expect(deleted.isEmpty)
    await remote.set(.connecting)
    await remote.set(.ready(.direct))
    try #require(await until { await remote.eventSubscriptionCount == 4 })
    #expect(emptyNotifications == [false, false], "the restarted catch-up clears a partial roster without confirming it")
    #expect(deleted.isEmpty)

    await remote.emit(botSurvives ? restoredHello : #"{"type":"hello","hostId":"h1","rev":5,"catchUp":1}"#)
    if botSurvives { await remote.emit(restoredBot) }
    await remote.emit(#"{"type":"icons","icons":{},"iconsRevision":0}"#)
    try #require(await until { store.rosterIsCurrent })
    #expect(accounts.roster.map(\.bot.id) == (botSurvives ? ["b"] : []))
    #expect(emptyNotifications == (botSurvives ? [false, false] : [false, false, true]))
    #expect(!accounts.hasRestoringRoster)
    let ref = BotReference(accountId: storage.accountID, computerId: computer.id, botId: "b")
    #expect(deleted == (botSurvives ? [] : [ref]))
}

@MainActor @Test(arguments: [false, true]) func aRestoreReportsOnlyItsMissingBotWhileAnotherComputerIsOffline(botSurvives: Bool) async throws {
    let (storage, suite) = context()
    let desk = randomComputer("Desk"), laptop = randomComputer("Laptop")
    storage.computers = [desk, laptop]
    let remote = FakeRemote(.ready(.direct)), offline = FakeRemote(.hostOffline(lastSeen: nil))
    let accounts = AccountStore(storage: storage, cloud: nil) { computer in
        BotStore(computer: computer, storage: storage) { _ in computer.id == desk.id ? remote : offline }
    }
    defer { accounts.retire(); storage.erase(); UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let store = try #require(accounts.store(for: desk.id))
    let other = try #require(accounts.store(for: laptop.id))
    var deleted: [BotReference] = []
    var confirmedEmpty = false
    accounts.onBotDeleted = { deleted.append($0) }
    accounts.onRosterChanged = { _, confirmed in confirmedEmpty = confirmedEmpty || confirmed }

    try #require(await until { await remote.subscribed })
    await remote.emit(#"{"type":"hello","hostId":"h1","rev":10,"catchUp":\#(botSurvives ? 2 : 1)}"#)
    await remote.emit(botEvent("gone", name: "Gone", rev: 9))
    if botSurvives { await remote.emit(botEvent("kept", name: "Kept", rev: 10)) }
    try #require(await until { store.rosterIsCurrent && other.connection == .computerOffline(lastSeen: nil) })

    await remote.set(.connecting)
    await remote.set(.ready(.direct))
    try #require(await until { await remote.eventSubscriptionCount == 2 })
    let restoredHello = #"{"type":"hello","hostId":"h1","rev":5,"catchUp":\#(botSurvives ? 2 : 1)}"#
    await remote.emit(restoredHello)
    try #require(await until { await remote.eventSubscriptionCount == 3 })
    #expect(accounts.roster.isEmpty && accounts.hasRestoringRoster)
    #expect(deleted.isEmpty && !confirmedEmpty)

    await remote.emit(restoredHello)
    await remote.emit(#"{"type":"icons","icons":{},"iconsRevision":0}"#)
    if botSurvives { await remote.emit(botEvent("kept", name: "Kept", rev: 5)) }
    try #require(await until { store.rosterIsCurrent })

    #expect(accounts.roster.map(\.bot.id) == (botSurvives ? ["kept"] : []))
    #expect(accounts.computersBehind == [laptop.id])
    #expect(!confirmedEmpty)
    #expect(deleted == [BotReference(accountId: storage.accountID, computerId: desk.id, botId: "gone")])
}

@MainActor @Test func aHiddenBotKeepsAnEmptyVisibleRosterFromConfirmingAbsence() async throws {
    let (storage, suite) = context()
    let computer = randomComputer("Desk")
    storage.computers = [computer]
    let remote = FakeRemote(.ready(.direct))
    let accounts = AccountStore(storage: storage, cloud: nil) { computer in
        BotStore(computer: computer, storage: storage) { _ in remote }
    }
    defer { accounts.retire(); storage.erase(); UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let store = try #require(accounts.store(for: computer.id))
    var confirmations: [Bool] = []
    accounts.onRosterChanged = { _, confirmed in confirmations.append(confirmed) }

    try #require(await until { await remote.subscribed })
    await remote.emit(#"{"type":"hello","hostId":"h1","rev":1,"catchUp":1}"#)
    await remote.emit(#"{"type":"bot","bot":{"id":"hidden","name":"Hidden","hidden":true,"rev":1}}"#)
    try #require(await until { store.rosterIsCurrent })
    #expect(accounts.roster.isEmpty)
    #expect(store.hiddenBots.map(\.id) == ["hidden"])
    #expect(confirmations == [false, false])
}
