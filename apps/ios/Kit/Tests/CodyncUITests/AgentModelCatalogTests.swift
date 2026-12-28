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

    await fake.setAgentModels(#"{"models":[{"id":"scoped","name":"Scoped"}],"modes":[{"id":"bypassPermissions","name":"Turbo"}]}"#)
    let scoped = AgentModelCatalog()
    await scoped.load(store, backend: "antigravity", loginProfile: nil, botId: "b1", animation: nil)

    let body = try #require(await fake.rawBodies["agentModels"])
    let request = try #require(JSONSerialization.jsonObject(with: body) as? [String: Any])
    #expect(request["botId"] as? String == "b1")
    #expect(scoped.catalog?.models.map(\.id) == ["gpt"], "the catalog reads the live shared model list")
    #expect(store.models(for: AgentLogin(backend: "antigravity"))?.models.map(\.id) == ["gpt"], "the scoped answer never enters the shared cache")
    let choice = ModeChoice.choices(mode: "bypassPermissions", catalog: scoped.modeCatalog)
    #expect((choice.selected.label, choice.selected.icon, choice.selected.listed) == ("Turbo", "exclamationmark.shield", true))
    #expect(choice.all.map(\.id) == ["auto", "bypassPermissions"], "the shared list with the scoped answer's Turbo")
    let unlisted = ModeChoice.choices(mode: "bypassPermissions", catalog: shared.modeCatalog).selected
    #expect((unlisted.label, unlisted.listed) == ("bypassPermissions", false), "without botId Turbo is not offered locally")

    // Live updates to the shared catalog show immediately through `scoped.catalog` while preserving scoped modes.
    let updated = try JSONDecoder().decode(AgentModels.self, from: Data(#"{"models":[{"id":"gemini","name":"Gemini"}],"modes":[{"id":"auto","name":"Auto"}]}"#.utf8))
    store.keepModels(updated, for: AgentLogin(backend: "antigravity"))
    #expect(scoped.catalog?.models.map(\.id) == ["gemini"])
    #expect(ModeChoice.choices(mode: "bypassPermissions", catalog: scoped.modeCatalog).all.map(\.id) == ["auto", "bypassPermissions"])

    // Switching scope drops stale Turbo from `modeCatalog`.
    await fake.setAgentModels(#"{"models":[{"id":"gemini","name":"Gemini"}],"modes":[{"id":"auto","name":"Auto"}]}"#)
    await scoped.load(store, backend: "antigravity", loginProfile: nil, botId: nil, animation: nil)
    #expect(ModeChoice.choices(mode: "bypassPermissions", catalog: scoped.modeCatalog).selected.listed == false)
}
