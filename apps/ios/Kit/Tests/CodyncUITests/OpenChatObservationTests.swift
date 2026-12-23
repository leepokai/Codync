import Foundation
import Observation
import Synchronization
import Testing
@testable import CodyncUI

/// Whether what `read` reads told its reader of a change while `change` ran, as SwiftUI would hear it.
@MainActor
private func isTold(reading read: @MainActor () -> Void, of change: () async -> Void) async -> Bool {
    let told = Mutex(false)
    withObservationTracking { read() } onChange: { told.withLock { $0 = true } }
    await change()
    return told.withLock { $0 }
}

private func entryEvent(_ id: String, bot: String, seq: Int, text: String) -> String {
    #"{"type":"entry","entry":{"id":"\#(id)","seq":\#(seq),"botId":"\#(bot)","rev":\#(seq),"kind":"agent","turn":1,"data":{"text":"\#(text)","final":false},"createdAt":1,"updatedAt":\#(seq)}}"#
}

@MainActor @Test func anotherBotsUpdatesDoNotDrawTheOpenChatAgain() async throws {
    let (storage, suite) = context()
    defer { UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let fake = FakeRemote(.ready(.direct))
    let store = BotStore(computer: randomComputer("Mac"), storage: storage) { _ in fake }
    store.setActive(true)
    defer { store.setActive(false) }
    #expect(await until { await fake.subscribed })
    await fake.emit(botEvent("b1", name: "Open", rev: 1))
    await fake.emit(botEvent("b2", name: "Other", rev: 1))
    await fake.emit(entryEvent("own", bot: "b1", seq: 2, text: "one"))
    #expect(await until { store.chat("b1").last?.id == "own" && store.bot("b2") != nil })

    let openChat: @MainActor () -> Void = {
        _ = store.bot("b1")
        _ = store.chat("b1")
        _ = store.messages("b1")
        _ = store.canLoadOlder("b1")
    }
    let byAnother = await isTold(reading: openChat) {
        await fake.emit(botEvent("b2", name: "Renamed", rev: 3))
        await fake.emit(entryEvent("other", bot: "b2", seq: 4, text: "elsewhere"))
        #expect(await until { store.chat("b2").last?.id == "other" && store.bot("b2")?.name == "Renamed" })
    }
    #expect(!byAnother)
    let byItsOwn = await isTold(reading: openChat) {
        await fake.emit(entryEvent("own", bot: "b1", seq: 5, text: "one two"))
        #expect(await until { store.chat("b1").last?.rev == 5 })
    }
    #expect(byItsOwn)
    #expect(store.messages("b1").last?.rev == 5)
}
