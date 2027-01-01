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
    /// What the registry finds for any words: the connectors on each of its pages, by name.
    var pages = [["pdf"]]
    private(set) var asked: [String] = []

    func skills() throws -> [MarketSkill] {
        asked.append("skills")
        if away { throw HostError.unreachable }
        return [MarketSkill(source: "pdf", name: "pdf", description: "Read and fill in forms")]
    }

    func connectors(search: String, cursor: String?) throws -> (items: [MarketConnector], next: String?) {
        asked.append(search + (cursor ?? ""))
        if away { throw HostError.unreachable }
        let page = cursor.flatMap(Int.init) ?? 0
        return (pages[page].map { MarketConnector(name: "io.example/\($0)", title: $0, options: []) }, page + 1 < pages.count ? "\(page + 1)" : nil)
    }
}

@MainActor private extension MoreAnswers {
    /// Everything a computer is asked as `words` are typed.
    func ask(_ words: String, _ computer: AskedComputer) async {
        await loadSkills(fetch: computer.skills)
        await search(words, fetch: computer.connectors)
    }

    func names(_ words: String) -> [String] { connectors(for: words).map(\.title) }
}

@MainActor @Test func whatAComputerCouldntAnswerWhileAwayIsAskedAgainOnceItIsBack() async {
    let computer = AskedComputer(), answers = MoreAnswers()
    computer.away = true
    await answers.ask("pdf", computer)
    #expect(!answers.waits(for: "pdf") && answers.error == HostError.unreachable.localizedDescription)

    computer.away = false
    await answers.ask("pdf", computer)
    #expect(answers.skills.map(\.id) == ["pdf"] && answers.names("pdf") == ["pdf"])
    #expect(!answers.waits(for: "pdf") && answers.error == nil)
}

@MainActor @Test func whatTheSearchFoundStaysWhenItsComputerGoesAwayAndComesBack() async {
    let computer = AskedComputer(), answers = MoreAnswers()
    await answers.ask("pdf", computer)

    for away in [true, false] {
        computer.away = away
        await answers.ask("pdf", computer)
        #expect(answers.skills.map(\.id) == ["pdf"] && answers.names("pdf") == ["pdf"])
        #expect(!answers.waits(for: "pdf") && answers.error == nil)
    }
    #expect(computer.asked == ["skills", "pdf"], "nothing it answered is asked again")
}

@MainActor @Test func whatWasFoundForOtherWordsIsNoResultOfTheOnesTypedNow() async {
    let computer = AskedComputer(), answers = MoreAnswers()
    await answers.ask("pdf", computer)
    #expect(answers.names("pdf") == ["pdf"])
    // The registry answers for the new words later: until then, their search has found nothing.
    #expect(answers.waits(for: "slack") && answers.names("slack").isEmpty)

    computer.pages = [["slack"]]
    await answers.ask("slack", computer)
    #expect(!answers.waits(for: "slack") && answers.names("slack") == ["slack"])
}

@MainActor @Test func aSearchIsOnlyOverOnceTheSkillsAndEveryPageOfTheRegistryAreIn() async {
    let computer = AskedComputer(), answers = MoreAnswers()
    computer.pages = [[], ["pdf"]]
    await answers.search("pdf", fetch: computer.connectors)
    #expect(answers.waits(for: "pdf"), "the skills aren't in yet")
    await answers.loadSkills(fetch: computer.skills)
    // The first page has nothing to install, and the registry goes on.
    #expect(!answers.waits(for: "pdf") && answers.names("pdf").isEmpty && answers.next == "1")
    await answers.loadMore(fetch: computer.connectors)
    #expect(answers.names("pdf") == ["pdf"] && answers.next == nil)
}

@MainActor @Test func aPageOfTheRegistryThatFailedIsAskedAgainAndKeepsTheOnesBeforeIt() async {
    let computer = AskedComputer(), answers = MoreAnswers()
    computer.pages = [["pdf"], ["pdf-tools"]]
    await answers.ask("pdf", computer)
    computer.away = true
    await answers.loadMore(fetch: computer.connectors)
    // It says so in place of the page it waits for, which Try again then asks for.
    #expect(answers.error != nil && answers.next == nil && answers.names("pdf") == ["pdf"])

    computer.away = false
    await answers.ask("pdf", computer)
    #expect(answers.error == nil && answers.names("pdf") == ["pdf", "pdf-tools"])
    #expect(computer.asked == ["skills", "pdf", "pdf1", "pdf1"])
}

@MainActor @Test func aSearchClosedWithoutAnAnswerCountsAsFailedAndSaysWhy() async {
    let computer = AskedComputer(), answers = MoreAnswers()
    computer.away = true
    await answers.ask("pdf", computer)
    #expect(answers.closing("pdf", found: false, online: false) == .moreSearched(.failed, error: .unreachable))
    // The computer is there and the registry isn't; what other lists found doesn't hide that.
    #expect(answers.closing("pdf", found: true, online: true) == .moreSearched(.failed, error: .catalog))

    computer.away = false
    await answers.ask("pdf", computer)
    #expect(answers.closing("pdf", found: true, online: true) == .moreSearched(.left))
    #expect(answers.closing("pdf", found: false, online: true) == .moreSearched(.nothing))
}
