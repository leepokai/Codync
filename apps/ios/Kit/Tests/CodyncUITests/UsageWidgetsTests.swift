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
