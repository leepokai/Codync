import Foundation
import Testing
@testable import CodyncKit
@testable import CodyncUI

@MainActor @Test func aBotScopedModelListStaysOutOfTheSharedCatalogAndFeedsPermissionsOnly() async throws {
    let (storage, suite) = context()
    defer { UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let fake = FakeRemote(.ready(.relay))
    let store = BotStore(computer: randomComputer("Mac"), storage: storage) { _ in fake }
    defer { store.retire() }
    store.setActive(true)
    #expect(await until { await fake.subscribed })
    await fake.emit(botEvent("b1", name: "Bot", rev: 1))
    #expect(await until { store.connection == .online })

    // The host's shared answer has no Turbo; only the bot-scoped answer names it.
    await fake.setAgentModels(#"{"models":[{"id":"gpt","name":"GPT"}],"modes":[{"id":"auto","name":"Auto"}]}"#)
    let shared = AgentModelCatalog()
    await shared.load(store, backend: "antigravity", loginProfile: nil, animation: nil)
    #expect(await until { store.models(for: AgentLogin(backend: "antigravity")) != nil })

    await fake.setAgentModels(#"{"models":[{"id":"scoped","name":"Scoped"}],"modes":[{"id":"turbo","name":"Turbo"}]}"#)
    let scoped = AgentModelCatalog()
    await scoped.load(store, backend: "antigravity", loginProfile: nil, botId: "b1", animation: nil)

    let body = try #require(await fake.rawBodies["agentModels"])
    let request = try #require(JSONSerialization.jsonObject(with: body) as? [String: Any])
    #expect(request["botId"] as? String == "b1")
    #expect(scoped.catalog?.models.map(\.id) == ["scoped"], "a bot-scoped answer is used in this open panel")
    #expect(store.models(for: AgentLogin(backend: "antigravity"))?.models.map(\.id) == ["gpt"], "the scoped answer never enters the shared cache")
    let choice = ModeChoice.choices(mode: "turbo", catalog: scoped.modeCatalog)
    #expect((choice.selected.label, choice.selected.icon, choice.selected.listed) == ("Turbo", "bolt", true))
    #expect(choice.all.map(\.id) == ["turbo"], "the scoped answer's modes are the permission menu's list")
    #expect(ModeChoice.choices(mode: "turbo", catalog: shared.modeCatalog).selected.label == "turbo", "without botId Turbo is not invented locally")
}
