import Foundation
import Synchronization
import Testing
@testable import CodyncKit
@testable import CodyncUI

/// A bot's settings read its sandbox again as its login changes, while the computer goes on sending the bot.
@MainActor @Test func aBotUpdateThatArrivesDuringASandboxReadIsKept() async throws {
    let (storage, suite) = context()
    defer { UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let fake = FakeRemote(.ready(.relay))
    let store = BotStore(computer: randomComputer("Mac"), storage: storage) { _ in fake }
    defer { store.retire() }
    store.setActive(true)
    #expect(await until { await fake.subscribed })
    await fake.emit(botEvent("b1", name: "Before", rev: 1))
    #expect(await until { store.bots["b1"] != nil && store.connection == .online })
    let bot = try #require(store.bots["b1"])

    await fake.holdNext("botSandbox")
    let read = Task { await store.refreshBotSandbox(bot) }
    #expect(await until { await fake.isHolding("botSandbox") })
    await fake.emit(botEvent("b1", name: "After", rev: 2))
    #expect(await until { store.bots["b1"]?.name == "After" })
    await fake.answer("botSandbox")
    await read.value
    #expect(store.bots["b1"]?.name == "After", "the answer is put on the bot as it is by then")
    #expect(store.bots["b1"]?.sandbox?.inEffect == .codync)
}

@MainActor @Test func theScreensHearOfAComputersNewNameOnceItIsThere() async {
    let (storage, suite) = context()
    defer { UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let fake = FakeRemote(.ready(.relay))
    let store = BotStore(computer: randomComputer("Mac"), storage: storage) { _ in fake }
    defer { store.retire() }
    store.setActive(true)
    #expect(await until { await fake.subscribed })
    await fake.emit(#"{"type":"hello","hostId":"h1","rev":1}"#)
    #expect(await until { store.connection == .online && store.hello != nil })

    await fake.holdNext("setComputerName")
    store.setComputerName("Studio")
    #expect(await until { await fake.isHolding("setComputerName") })
    // A screen drawn while the request is out.
    let told = Mutex(false)
    withObservationTracking { _ = store.hello?.name } onChange: { told.withLock { $0 = true } }
    await fake.answer("setComputerName")
    #expect(await until { store.hello?.name == "Studio" })
    #expect(told.withLock { $0 })
}
