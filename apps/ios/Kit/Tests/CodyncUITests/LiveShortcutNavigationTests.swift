import CryptoKit
import Foundation
import Testing
@testable import CodyncKit
@testable import CodyncUI

/// How the chat a shortcut opened is left.
enum LeavingAChat: CaseIterable {
    case forAnotherBot, forNone, forAnotherTab
}

@MainActor @Test(arguments: LeavingAChat.allCases)
func leavingLiveShortcutBeforeBotArrivesDoesNotStartCallOnReturn(leaving: LeavingAChat) async throws {
    let suite = "LiveShortcutNavigation.\(UUID().uuidString)"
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
    let original = BotReference(accountId: nil, computerId: computer.id, botId: "b1")
    let other = BotReference(accountId: nil, computerId: computer.id, botId: "b2")
    func leaveAndReturn() {
        switch leaving {
        case .forAnotherBot: accounts.selection = other
        case .forNone: accounts.selection = nil
        case .forAnotherTab: accounts.cancelVoiceCallRequests()
        }
        accounts.selection = original
    }
    accounts.selection = original
    #expect(await until { await remote.subscribed })
    await remote.emit(#"{"type":"hello","hostId":"h1","rev":2}"#)
    let opening = Task { try await store.requestVoiceCall(to: "b1") }
    #expect(await until { store.preparingVoiceCall != nil })
    // Returning before the connection completes must not revalidate the abandoned request.
    leaveAndReturn()
    await remote.emit(#"{"type":"bot","bot":{"id":"b1","name":"Ada","rev":1}}"#)
    await #expect(throws: CancellationError.self) { try await opening.value }
    #expect(!store.takeVoiceCallRequest(for: "b1"))

    // A fresh shortcut for the same bot still starts normally.
    try await store.requestVoiceCall(to: "b1")
    #expect(store.takeVoiceCallRequest(for: "b1"))
    #expect(!store.takeVoiceCallRequest(for: "b1"))

    // A ready request awaiting the view is invalidated by the same navigation path.
    try await store.requestVoiceCall(to: "b1")
    leaveAndReturn()
    #expect(!store.takeVoiceCallRequest(for: "b1"))
}
