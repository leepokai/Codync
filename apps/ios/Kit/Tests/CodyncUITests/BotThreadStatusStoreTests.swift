import Foundation
import Testing
@testable import CodyncKit
@testable import CodyncUI

/// *Show bot threads' status* is the computer's, for every device of the account
/// ([notification dots](docs/design/notification-dots.md#show-bot-threads-status)).
@MainActor @Test func showBotThreadsStatusFollowsAnotherDeviceAndIsSentToTheComputer() async throws {
    let (storage, suite) = context()
    defer { UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let fake = FakeRemote(.ready(.relay))
    await fake.setHello(#"{"hostId":"h1","name":"Mac","version":"3.0.0","os":"macos","backends":[],"rev":0,"botThreadStatus":false}"#)
    let store = BotStore(computer: randomComputer("Mac"), storage: storage) { _ in fake }
    defer { store.retire() }
    store.setActive(true)
    #expect(await until { await fake.subscribed })
    #expect(await until { store.hello?.botThreadStatus == false })
    #expect(!store.showsBotThreadStatus, "off by default")

    // Switched on another device: the computer tells every app connected.
    await fake.emit(#"{"type":"botThreadStatus","enabled":true}"#)
    #expect(await until { store.showsBotThreadStatus })

    // Switched here: shown at once and kept by the computer.
    store.setBotThreadStatus(false)
    #expect(!store.showsBotThreadStatus)
    #expect(await until { await fake.calls.contains("setBotThreadStatus") })
}

@MainActor @Test func anOlderHostHasNoSwitchAndHidesNothing() async throws {
    let (storage, suite) = context()
    defer { UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let fake = FakeRemote(.ready(.relay))
    let store = BotStore(computer: randomComputer("Mac"), storage: storage) { _ in fake }
    defer { store.retire() }
    #expect(!store.showsBotThreadStatus, "hidden until its hello says")
    store.setActive(true)
    #expect(await until { await fake.subscribed })
    #expect(store.hello?.botThreadStatus == nil)
    #expect(store.showsBotThreadStatus)
}
