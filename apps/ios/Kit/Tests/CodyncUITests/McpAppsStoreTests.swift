import Foundation
import Testing
@testable import CodyncKit
@testable import CodyncUI

@MainActor @Test func aReadOfMcpAppsThatAnswersAfterARevokeNeverBringsTheAppBack() async throws {
    let (storage, suite) = context()
    defer { UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let fake = FakeRemote(.ready(.relay))
    let store = BotStore(computer: randomComputer("Mac"), storage: storage) { _ in fake }
    defer { store.retire() }
    store.setActive(true)
    #expect(await until { await fake.subscribed })
    await fake.emit(botEvent("b1", name: "Bot", rev: 1))
    #expect(await until { store.connection == .online })
    // The sheet opens: its read is on its way when the user revokes app a.
    await fake.holdNext("mcpClients")
    let opening = Task { await store.loadMcpApps() }
    #expect(await until { await fake.calls.contains("mcpClients") })
    await store.revokeMcpApp("a")
    #expect(store.mcpApps?.map(\.id) == ["b"])
    await fake.answer("mcpClients")
    await opening.value
    #expect(store.mcpApps?.map(\.id) == ["b"], "the older read, with a still in it, is dropped")
}
