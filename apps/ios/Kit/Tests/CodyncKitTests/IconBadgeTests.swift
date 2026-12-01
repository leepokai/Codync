import Foundation
import Testing
@testable import CodyncKit

private func storage(paired: [ComputerID], waiting: [(ComputerID, Int)]) throws -> (SharedStore.Context, String) {
    let suite = "IconBadgeTests.\(UUID().uuidString)"
    let store = SharedStore.Context(accountID: nil, suite: suite)
    store.computers = paired.map { Computer(id: $0, name: $0, signKey: "unused") }
    store.bots = try waiting.enumerated().map { index, row in
        let bot = try JSONDecoder().decode(Bot.self, from: Data(#"{"id":"b\#(index)","waiting":\#(row.1)}"#.utf8))
        return BotSnapshot(computerId: row.0, bot: bot)
    }
    return (store, suite)
}

private func push(_ totals: [ComputerID: Int], into store: SharedStore.Context) {
    for (computerId, count) in totals { store.setPushedWaiting(count, for: computerId) }
}

@Test func anAlertsTotalStandsInForItsComputersSnapshotAndKeepsEarlierAlerts() throws {
    let (store, suite) = try storage(paired: ["a", "b", "c"], waiting: [("a", 5), ("b", 0), ("c", 3)])
    defer { UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    #expect(IconBadge.alerted(2, from: "a", in: store) == 5)
    #expect(IconBadge.alerted(1, from: "b", in: store) == 6)
    #expect(store.pushedWaiting == ["a": 2, "b": 1])
}

@Test func aRemovedComputersAlertCountsNoMore() throws {
    let (store, suite) = try storage(paired: ["a"], waiting: [("a", 1)])
    defer { UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    push(["gone": 4], into: store)
    #expect(IconBadge.alerted(7, from: "gone", in: store) == nil)
    #expect(store.pushedWaiting == ["gone": 4], "nothing from a computer no longer here is kept")
    #expect(IconBadge.alerted(2, from: "a", in: store) == 2)
    #expect(store.pushedWaiting == ["a": 2], "an earlier alert of a removed computer goes with the next one")
}

@Test func onlyComputersStillBehindKeepTheirAlerts() throws {
    let (store, suite) = try storage(paired: ["a", "b", "c"], waiting: [("a", 5), ("b", 0), ("c", 3)])
    defer { UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    push(["a": 2, "b": 1, "gone": 4], into: store)
    // A's roster caught up: its live 5 replaces its alert. B, still unreachable, keeps its alert's 1. C sent none.
    #expect(IconBadge.settled(behind: ["b", "c"], in: store) == 9)
    #expect(store.pushedWaiting == ["b": 1])
    #expect(IconBadge.settled(behind: [], in: store) == 8)
    #expect(store.pushedWaiting.isEmpty)
}

@Test func eachComputersTotalIsItsOwnKeySoWritersNeverClobberEachOther() throws {
    let (app, suite) = try storage(paired: ["a", "b"], waiting: [])
    defer { UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    // The extension, in its own process, sets only B's; the app's settle drops only A's.
    #expect(IconBadge.alerted(3, from: "b", in: SharedStore.Context(accountID: nil, suite: suite)) == 3)
    push(["a": 1], into: app)
    #expect(IconBadge.settled(behind: ["b"], in: app) == 3)
    #expect(app.pushedWaiting == ["b": 3])
}

@Test func aComputerCannotOverflowOrLowerTheBadge() throws {
    let (store, suite) = try storage(paired: ["a", "b"], waiting: [("b", -3)])
    defer { UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let badge = IconBadge.alerted(.max, from: "a", in: store)
    #expect(badge == 99_999)
    push(["a": .max, "b": .max], into: store)
    #expect(IconBadge.settled(behind: ["a", "b"], in: store) == 199_998, "what's saved already is bounded too")
    #expect(IconBadge.alerted(-2, from: "a", in: store) == 99_999)
}

@Test func theIconShowsNoCountWhileTheSwitchIsOff() {
    #expect(IconBadge.shown(4, enabled: false) == 0)
    #expect(IconBadge.shown(4, enabled: true) == 4)
}

@Test func theIconCountsOnlyWhatWaitsOnTheUser() throws {
    let suite = "IconBadgeTests.\(UUID().uuidString)"
    defer { UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let store = SharedStore.Context(accountID: nil, suite: suite)
    store.computers = [Computer(id: "a", name: "a", signKey: "unused")]
    let read = { (json: String) in BotSnapshot(computerId: "a", bot: try JSONDecoder().decode(Bot.self, from: Data(json.utf8))) }
    // Unread messages light no number; a card waiting in a chat, or in the box of threads without a bot, does.
    store.bots = try [read(#"{"id":"chat","unread":5}"#), read(#"{"id":"asks","unread":2,"waiting":1}"#),
                      read(#"{"id":"box","plain":true,"hidden":true,"unread":1,"waiting":1}"#)]
    #expect(IconBadge.settled(behind: [], in: store) == 2)
}
