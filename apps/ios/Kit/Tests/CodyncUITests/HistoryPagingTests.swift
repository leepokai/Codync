import Foundation
import Testing
@testable import CodyncKit
@testable import CodyncUI

@MainActor @Test func syncedEntriesOfferServerHistoryUntilItIsComplete() {
    let suite = "HistoryPagingTests.\(UUID().uuidString)"
    let storage = SharedStore.Context(accountID: UUID().uuidString, suite: suite)
    defer { UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let computer = Computer(id: "history", name: "Test", signKey: "")
    let store = BotStore(computer: computer, storage: storage) { _ in throw HostError.unreachable }
    defer { store.retire() }
    store.entries["b"] = (0..<200).map { index in
        Entry(id: "e\(index)", seq: Int64(index + 100), botId: "b", rev: 1, kind: "notice", turn: 0, data: EntryData(),
              createdAt: 1, updatedAt: 1)
    }
    #expect(store.canLoadOlder("b"))
    store.historyComplete.insert("b")
    #expect(!store.canLoadOlder("b"))
}

@MainActor @Test func emptyChatsAndUnsentMessagesDoNotOfferServerHistory() {
    let suite = "HistoryPagingTests.\(UUID().uuidString)"
    let storage = SharedStore.Context(accountID: UUID().uuidString, suite: suite)
    defer { UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let computer = Computer(id: "history", name: "Test", signKey: "")
    let store = BotStore(computer: computer, storage: storage) { _ in throw HostError.unreachable }
    defer { store.retire() }
    #expect(!store.canLoadOlder("b"))
    store.entries["b"] = [Entry(id: "local-draft", seq: Int64.max, botId: "b", rev: 1, kind: "user", turn: 0,
                                data: EntryData(), createdAt: 1, updatedAt: 1)]
    #expect(!store.canLoadOlder("b"))
}

/// A long turn can fill all this phone was sent of a chat with its steps: the messages before them must still be reachable.
@MainActor @Test func aChatOfStepsAloneStillOffersServerHistory() {
    let (storage, suite) = context()
    defer { UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let store = BotStore(computer: randomComputer("Mac"), storage: storage) { _ in throw HostError.unreachable }
    defer { store.retire() }
    store.entries["b"] = (0..<200).map { index in
        Entry(id: "s\(index)", seq: Int64(index + 100), botId: "b", rev: 1, kind: "tool", turn: 1, data: EntryData(),
              createdAt: 1, updatedAt: 1)
    }
    #expect(store.messages("b").isEmpty)
    #expect(store.canLoadOlder("b"))
}
