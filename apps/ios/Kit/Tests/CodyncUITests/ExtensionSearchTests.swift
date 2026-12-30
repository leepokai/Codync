import Foundation
import Testing
@testable import CodyncKit
@testable import CodyncUI

@MainActor @Test func theSearchFindsTheAgentsMarketplaceListsByName() async throws {
    let (storage, suite) = context()
    defer { UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let fake = FakeRemote(.ready(.relay))
    let agent = { (id: String, name: String, rest: String) in #"{"id":"\#(id)","name":"\#(name)","command":"\#(id)","installHint":"",\#(rest)}"# }
    await fake.setHello(helloJSON(version: "3.0.0", backends: "[" + [
        agent("claude", "Claude Code", #""available":true"#),
        agent("codex", "Codex", #""available":false,"curated":true"#),
        // Neither on the computer nor in the catalog: Marketplace doesn't list it, so the search doesn't either.
        agent("code-x", "Code X", #""available":false"#),
    ].joined(separator: ",") + "]"))
    let store = BotStore(computer: randomComputer("Mac"), storage: storage) { _ in fake }
    defer { store.retire() }
    store.setActive(true)
    #expect(await until { store.hello != nil })

    #expect(store.marketAgents(matching: "CODE").map(\.id) == ["claude", "codex"])
    #expect(store.marketAgents(matching: "claude").map(\.id) == ["claude"])
    #expect(store.marketAgents(matching: "gemini").isEmpty)
    #expect(store.marketAgents(matching: "").count == 2)
}

@Test func theSearchFindsSkillsByNameOrDescription() {
    let skills = [MarketSkill(source: "pdf", name: "pdf", description: "Read and fill in forms"),
                  MarketSkill(source: "brand", name: "Brand", description: "Colors and type")]
    #expect(skills.matching("PDF").map(\.id) == ["pdf"])
    #expect(skills.matching("colors").map(\.id) == ["brand"])
    #expect(skills.matching("spreadsheet").isEmpty)
    #expect(skills.matching("").count == 2)
}
