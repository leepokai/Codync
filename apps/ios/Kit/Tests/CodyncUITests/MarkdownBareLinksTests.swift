import Foundation
import Testing
@testable import CodyncUI

/// docs/reference/fixtures/bare-links.json (linked beside this file): the cases every client's renderer checks.
struct BareLinkCase: Decodable, Sendable, CustomTestStringConvertible {
    let text: String
    let links: [[String]]
    var testDescription: String { text }
}

private let bareLinkCases: [BareLinkCase] = {
    struct Fixture: Decodable { let cases: [BareLinkCase] }
    guard let url = Bundle.module.url(forResource: "bare-links", withExtension: "json"),
          let data = try? Data(contentsOf: url) else { return [] }
    return (try? JSONDecoder().decode(Fixture.self, from: data).cases) ?? []
}()

/// Every link of `text`, in order, as [label, url].
private func links(_ text: AttributedString) -> [[String]] {
    text.runs.compactMap { run in run.link.map { [String(text[run.range].characters), $0.absoluteString] } }
}

@Test func theSharedBareLinkCasesAreThere() {
    #expect(bareLinkCases.count > 10)
}

@MainActor @Test(arguments: bareLinkCases) func bareWebAddressesLinkAsEveryClientLinksThem(_ c: BareLinkCase) {
    #expect(links(MarkdownText.inline(c.text)) == c.links)
}

@Test func aBareAddressIsMarkedBareAndAMarkdownLinkIsNot() throws {
    let bare = try #require(URL(string: "https://a.dev"))
    let markdown = try #require(URL(string: "https://b.dev"))
    let source = "[docs](https://b.dev) or https://a.dev"
    #expect(MarkdownBareLinks.isBare(bare, in: source))
    #expect(!MarkdownBareLinks.isBare(markdown, in: source))
    #expect(!MarkdownBareLinks.isBare(bare, in: "[https://a.dev](https://a.dev)"))
    #expect(!MarkdownBareLinks.isBare(bare, in: "<https://a.dev>"))
}

@MainActor @Test func aBareAddressKeepsItsSentencePunctuationAsTextAndIsUnderlined() {
    let text = MarkdownText.inline("see https://a.dev/x.")
    #expect(String(text.characters) == "see https://a.dev/x.")
    #expect(text.runs.contains { $0.link != nil && $0.underlineStyle == .single })
}
