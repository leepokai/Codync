import Foundation
import Testing
@testable import CodyncKit
@testable import CodyncUI

@MainActor @Test func usageChangesRefreshEveryProviderAndTheSummary() throws {
    let (storage, suite) = context()
    defer { UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let fake = FakeRemote(.ready(.relay))
    let store = BotStore(computer: randomComputer("Mac"), storage: storage) { _ in fake }
    defer { store.retire() }
    storage.lastComputerId = store.computer.id
    var notifications: [String] = []
    let report = Usage(services: [])
    store.setUsage(report, activeContext: storage) { notifications.append($0) }
    #expect(notifications.sorted() == [
        "CodyncClaudeUsage", "CodyncCodexUsage", "CodyncProviderUsage", "CodyncUsage",
    ])
    notifications.removeAll()
    store.setUsage(report, activeContext: storage) { notifications.append($0) }
    storage.lastComputerId = randomComputer("Other").id
    store.setUsage(Usage(), activeContext: storage) { notifications.append($0) }
    #expect(notifications.isEmpty)
}

@MainActor @Test func selectingAnotherComputerRefreshesOnlyActiveUsageWidgets() {
    let (storage, suite) = context()
    let (other, otherSuite) = context()
    defer {
        UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite)
        UserDefaults(suiteName: otherSuite)?.removePersistentDomain(forName: otherSuite)
    }
    let id = randomComputer("Mac").id
    var notifications: [String] = []
    UsageWidgets.select(id, in: storage, activeContext: storage) { notifications.append($0) }
    #expect(notifications.sorted() == ["CodyncClaudeUsage", "CodyncCodexUsage", "CodyncProviderUsage", "CodyncUsage"])
    notifications.removeAll()
    UsageWidgets.select(id, in: storage, activeContext: storage) { notifications.append($0) }
    UsageWidgets.select(id, in: other, activeContext: storage) { notifications.append($0) }
    #expect(other.lastComputerId == id)
    #expect(notifications.isEmpty)
}
