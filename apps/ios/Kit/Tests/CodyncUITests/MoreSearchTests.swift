import Foundation
import Testing
@testable import CodyncKit
@testable import CodyncUI

@MainActor @Test func theSearchFindsTheAgentsTheirPageListsByName() async throws {
    let (storage, suite) = context()
    defer { UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let fake = FakeRemote(.ready(.relay))
    let agent = { (id: String, name: String, rest: String) in #"{"id":"\#(id)","name":"\#(name)","command":"\#(id)","installHint":"",\#(rest)}"# }
    await fake.setHello(helloJSON(version: "3.0.0", backends: "[" + [
        agent("claude", "Claude Code", #""available":true"#),
        agent("codex", "Codex", #""available":false,"curated":true"#),
        // Neither on the computer nor in the catalog: their page doesn't list it, so the search doesn't either.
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

/// A computer as the search asks it, which answers nothing while it is away.
@MainActor private final class AskedComputer {
    var away = false
    private(set) var asked: [String] = []

    func skills() throws -> [MarketSkill] {
        asked.append("skills")
        if away { throw HostError.unreachable }
        return [MarketSkill(source: "pdf", name: "pdf", description: "Read and fill in forms")]
    }

    func connectors(search: String, cursor: String?) throws -> (items: [MarketConnector], next: String?) {
        asked.append(search)
        if away { throw HostError.unreachable }
        return ([MarketConnector(name: "io.example/\(search)", title: search, options: [])], nil)
    }
}

@MainActor @Test func whatAComputerCouldntAnswerWhileAwayIsAskedAgainOnceItIsBack() async {
    let computer = AskedComputer(), answers = MoreAnswers()
    computer.away = true
    await answers.loadSkills(fetch: computer.skills)
    await answers.search("pdf", online: false, fetch: computer.connectors)
    #expect(!answers.waits(for: "pdf") && answers.error == HostError.unreachable.localizedDescription)

    computer.away = false
    await answers.loadSkills(fetch: computer.skills)
    await answers.search("pdf", online: true, fetch: computer.connectors)
    #expect(answers.skills.map(\.id) == ["pdf"])
    #expect(answers.connectors.items.items.map(\.id) == ["io.example/pdf"])
    #expect(!answers.waits(for: "pdf") && answers.error == nil)
}

@MainActor @Test func whatTheSearchFoundStaysWhenItsComputerGoesAwayAndComesBack() async {
    let computer = AskedComputer(), answers = MoreAnswers()
    await answers.loadSkills(fetch: computer.skills)
    await answers.search("pdf", online: true, fetch: computer.connectors)

    for away in [true, false] {
        computer.away = away
        await answers.loadSkills(fetch: computer.skills)
        await answers.search("pdf", online: !away, fetch: computer.connectors)
        #expect(answers.skills.map(\.id) == ["pdf"])
        #expect(answers.connectors.items.items.map(\.id) == ["io.example/pdf"])
        #expect(!answers.waits(for: "pdf") && answers.error == nil)
    }
    #expect(computer.asked == ["skills", "pdf"], "nothing it answered is asked again")
}
