import CryptoKit
import Foundation
import Testing
@testable import CodyncKit
@testable import CodyncUI

@MainActor @Test func aBotDeletedElsewhereClosesItsOpenChatOnly() async throws {
    let suite = "OpenChatDeleted.\(UUID().uuidString)"
    defer { UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let storage = SharedStore.Context(accountID: nil, suite: suite)
    let key = Curve25519.Signing.PrivateKey().publicKey.rawRepresentation
    storage.computers = [Computer(id: RelayCrypto.computerId(signKey: key), name: "Mac", signKey: key.base64URL)]
    let remote = FakeRemote(.ready(.direct))
    let accounts = AccountStore(storage: storage, cloud: nil) { computer in
        BotStore(computer: computer, storage: storage) { _ in remote }
    }
    defer { accounts.retire() }
    let computer = try #require(accounts.computers.first)
    let store = try #require(accounts.store(for: computer.id))
    let open = BotReference(accountId: nil, computerId: computer.id, botId: "b1")
    #expect(accounts.selectionIsGone, "no chat was chosen yet")
    accounts.selection = open
    #expect(!accounts.selectionIsGone, "its computer hasn't said what bots it has")
    #expect(await until { await remote.subscribed })
    await remote.emit(#"{"type":"hello","hostId":"h1","rev":2}"#)
    await remote.emit(#"{"type":"bot","rev":3,"bot":{"id":"b1","name":"Ada","rev":3}}"#)
    await remote.emit(#"{"type":"bot","rev":4,"bot":{"id":"b2","name":"Bo","rev":4}}"#)
    #expect(await until { store.bots["b2"] != nil })

    // Another bot going leaves the open chat as it is.
    await remote.emit(#"{"type":"bot","rev":5,"bot":{"id":"b2","deleted":true,"rev":5}}"#)
    #expect(await until { store.bots["b2"] == nil })
    #expect(accounts.selection == open && !accounts.selectionIsGone)

    // The open chat's own bot going leaves the Bots tab to go on to another.
    await remote.emit(#"{"type":"bot","rev":6,"bot":{"id":"b1","deleted":true,"rev":6}}"#)
    #expect(await until { accounts.selection == nil })
    #expect(accounts.selectionIsGone)

    // A bot deleted on this phone isn't one deleted elsewhere, even when an update of it arrives first.
    await remote.emit(#"{"type":"bot","rev":7,"bot":{"id":"b3","name":"Cy","rev":7}}"#)
    #expect(await until { store.bots["b3"] != nil })
    var elsewhere: [Bool] = []
    store.onBotDeleted = { _, other in elsewhere.append(other) }
    store.delete(try #require(store.bots["b3"]))
    await remote.emit(#"{"type":"bot","rev":8,"bot":{"id":"b3","name":"Cy","rev":8}}"#)
    await remote.emit(#"{"type":"bot","rev":9,"bot":{"id":"b3","deleted":true,"rev":9}}"#)
    #expect(await until { elsewhere == [false] })
}

@MainActor @Test func aRefusedDeleteBringsTheBotBackAndLaterDeletesCountAsElsewhere() async throws {
    let suite = "OpenChatDeleted.\(UUID().uuidString)"
    defer { UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let storage = SharedStore.Context(accountID: nil, suite: suite)
    let key = Curve25519.Signing.PrivateKey().publicKey.rawRepresentation
    storage.computers = [Computer(id: RelayCrypto.computerId(signKey: key), name: "Mac", signKey: key.base64URL)]
    let remote = FakeRemote(.ready(.direct))
    let accounts = AccountStore(storage: storage, cloud: nil) { computer in
        BotStore(computer: computer, storage: storage) { _ in remote }
    }
    defer { accounts.retire() }
    let computer = try #require(accounts.computers.first)
    let store = try #require(accounts.store(for: computer.id))
    accounts.selection = BotReference(accountId: nil, computerId: computer.id, botId: "b1")
    #expect(await until { await remote.subscribed })
    await remote.emit(#"{"type":"hello","hostId":"h1","rev":2}"#)
    await remote.emit(#"{"type":"bot","rev":3,"bot":{"id":"b1","name":"Ada","rev":3}}"#)
    #expect(await until { store.bots["b1"] != nil })

    store.composerDrafts["b1"] = "Unsent"
    await remote.refuse("deleteBot", "Not now")
    store.delete(try #require(store.bots["b1"]))
    #expect(await until { store.bots["b1"] != nil && store.lastError != nil })
    #expect(store.composerDrafts["b1"] == "Unsent")

    var elsewhere: [Bool] = []
    store.onBotDeleted = { _, other in elsewhere.append(other) }
    await remote.emit(#"{"type":"bot","rev":4,"bot":{"id":"b1","deleted":true,"rev":4}}"#)
    #expect(await until { elsewhere == [true] })
}

@MainActor @Test func theBotsTabComesBackToItsLastChatUnlessThatBotIsGone() async throws {
    let suite = "OpenChatDeleted.\(UUID().uuidString)"
    defer { UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let storage = SharedStore.Context(accountID: nil, suite: suite)
    let key = Curve25519.Signing.PrivateKey().publicKey.rawRepresentation
    let computer = Computer(id: RelayCrypto.computerId(signKey: key), name: "Mac", signKey: key.base64URL)
    storage.computers = [computer]
    let launch = { remote in AccountStore(storage: storage, cloud: nil) { BotStore(computer: $0, storage: storage) { _ in remote } } }
    let last = BotReference(accountId: nil, computerId: computer.id, botId: "b1")
    let before = FakeRemote(.ready(.direct))
    let first = launch(before)
    #expect(await until { await before.subscribed })
    // A chat made on this phone opens before its computer has sent the bot.
    first.selection = last
    #expect(storage.lastBot == nil, "it may be a conversation between bots")
    await before.emit(#"{"type":"hello","hostId":"h1","rev":1}"#)
    await before.emit(#"{"type":"bot","rev":1,"bot":{"id":"b1","name":"Ada","rev":1}}"#)
    #expect(await until { storage.lastBot == last })
    first.retire()

    let remote = FakeRemote(.ready(.direct))
    let next = launch(remote)
    defer { next.retire() }
    #expect(next.selection == last)
    #expect(!next.selectionIsGone)
    // Deleted while the app was closed: its computer says so once it is reached.
    #expect(await until { await remote.subscribed })
    await remote.emit(#"{"type":"hello","hostId":"h1","rev":4,"catchUp":2}"#)
    await remote.emit(#"{"type":"bot","rev":3,"bot":{"id":"b2","name":"Bo","rev":3}}"#)
    #expect(!next.selectionIsGone)
    await remote.emit(#"{"type":"bot","rev":4,"bot":{"id":"b1","deleted":true,"rev":4}}"#)
    #expect(await until { next.selectionIsGone })
}

/// A phone with one computer on `remote`, and what it keeps from launch to launch.
@MainActor private func phone(_ remote: FakeRemote) throws -> (accounts: AccountStore, storage: SharedStore.Context, suite: String, computer: ComputerID) {
    let (storage, suite) = context()
    let computer = randomComputer("Mac")
    storage.computers = [computer]
    let accounts = AccountStore(storage: storage, cloud: nil) { BotStore(computer: $0, storage: storage) { _ in remote } }
    return (accounts, storage, suite, computer.id)
}

@MainActor @Test func aBotThisPhoneDoesntHaveIsGoneOnceItsComputerCantBeReachedUnlessItWasAskedFor() async throws {
    let remote = FakeRemote(.hostOffline(lastSeen: nil))
    let (accounts, _, suite, computer) = try phone(remote)
    defer { accounts.retire(); UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let chat = BotReference(accountId: accounts.accountId, computerId: computer, botId: "b1")
    accounts.selection = chat
    #expect(!accounts.selectionIsGone, "its computer is still being reached")
    #expect(await until(4) { accounts.selectionIsGone })
    // An alert's chat isn't swapped for another bot's: it waits for its computer to say which bots it has.
    accounts.show(chat)
    #expect(!accounts.selectionIsGone)
    await remote.set(.ready(.direct))
    #expect(await until(4) { await remote.subscribed })
    await remote.emit(#"{"type":"hello","hostId":"h1","rev":1,"catchUp":1}"#)
    await remote.emit(#"{"type":"bot","rev":1,"bot":{"id":"b2","name":"Bo","rev":1}}"#)
    #expect(await until { accounts.selectionIsGone })
}

@MainActor @Test func theChatOfARemovedComputerSaysSoUntilAnotherIsChosenOrAdded() async throws {
    let (accounts, storage, suite, computer) = try phone(FakeRemote(.ready(.direct)))
    defer { accounts.retire(); UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let chat = BotReference(accountId: accounts.accountId, computerId: computer, botId: "b1")
    accounts.show(chat)
    storage.lastBot = chat
    #expect(!accounts.selectionIsRemoved)

    accounts.forget(computer)
    #expect(accounts.selectionIsRemoved)
    #expect(!accounts.selectionIsGone, "the tab goes on to another bot only when the user does")
    #expect(storage.lastBot == nil, "the next launch has nothing to say about it")

    let next = randomComputer("Next")
    accounts.save(next)
    accounts.open(next)
    #expect(accounts.selection == nil && !accounts.selectionIsRemoved)
}

@MainActor @Test func aConversationBetweenBotsIsntTheChatTheNextLaunchOpens() async throws {
    let remote = FakeRemote(.ready(.direct))
    let (accounts, storage, suite, computer) = try phone(remote)
    defer { accounts.retire(); UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    #expect(await until { await remote.subscribed })
    await remote.emit(#"{"type":"hello","hostId":"h1","rev":2}"#)
    await remote.emit(#"{"type":"bot","rev":1,"bot":{"id":"b1","name":"Ada","rev":1}}"#)
    await remote.emit(#"{"type":"bot","rev":2,"bot":{"id":"talk","kind":"group","rev":2,"conversation":{}}}"#)
    #expect(await until { accounts.store(for: computer)?.bots["talk"] != nil })
    let chat = BotReference(accountId: accounts.accountId, computerId: computer, botId: "b1")
    accounts.selection = chat
    accounts.selection = BotReference(accountId: accounts.accountId, computerId: computer, botId: "talk")
    #expect(storage.lastBot == chat)
    // Deleted while it shows, it doesn't take the chat before it along; nor does one an alert opens before it is known here.
    await remote.emit(#"{"type":"bot","rev":3,"bot":{"id":"talk","deleted":true,"rev":3}}"#)
    #expect(await until { accounts.selection == nil })
    #expect(storage.lastBot == chat)
    accounts.show(BotReference(accountId: accounts.accountId, computerId: computer, botId: "later"))
    await remote.emit(#"{"type":"bot","rev":4,"bot":{"id":"later","kind":"group","rev":4,"conversation":{}}}"#)
    #expect(await until { accounts.store(for: computer)?.bots["later"] != nil })
    #expect(storage.lastBot == chat)
}
