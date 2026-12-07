import Foundation
import Testing
@testable import CodyncUI

/// The links a reply's inline Markdown carries, as (visible text, destination).
@MainActor private func links(of source: String) -> [(String, String)] {
    let text = MarkdownText.inline(source)
    return text.runs.compactMap { run in
        run.link.map { (String(text[run.range].characters), $0.absoluteString) }
    }
}

@MainActor @Test func onlyWebAndMailLinksStayLinks() {
    // #779: a path on the computer can't open on the phone, so its label is plain text.
    let links = links(of: "[web](https://codync.dev) [mail](mailto:a@b.c) [report](/Users/me/report.md) [rel](report.md)")
    #expect(links.map(\.0) == ["web", "mail"])
    #expect(links.map(\.1) == ["https://codync.dev", "mailto:a@b.c"])
}

@MainActor @Test func bareWebUrlsLinkLikeMarkdownLinks() {
    #expect(links(of: "see https://codync.dev/docs end").map(\.1) == ["https://codync.dev/docs"])
    #expect(links(of: "http://localhost:3000/a?b=1&c=2#d").map(\.1) == ["http://localhost:3000/a?b=1&c=2#d"])
    let several = links(of: "https://a.dev and https://b.dev/x")
    #expect(several.map(\.0) == ["https://a.dev", "https://b.dev/x"])
    #expect(several.map(\.1) == ["https://a.dev", "https://b.dev/x"])
}

@MainActor @Test func bareUrlsKeepTheirUnderline() {
    let text = MarkdownText.inline("see https://codync.dev end")
    let underlined = text.runs.filter { $0.underlineStyle != nil }.map { String(text[$0.range].characters) }
    #expect(underlined == ["https://codync.dev"])
}

@MainActor @Test func aBareUrlLeavesItsTrailingPunctuationOut() {
    for (source, url) in [
        ("see https://a.dev/x.", "https://a.dev/x"),
        ("see https://a.dev/x,", "https://a.dev/x"),
        ("see https://a.dev/x!", "https://a.dev/x"),
        ("see https://a.dev/x?", "https://a.dev/x"),
        ("(https://a.dev/x)", "https://a.dev/x"),
        ("https://a.dev/x)!", "https://a.dev/x"),
        ("https://a.dev/x).", "https://a.dev/x"),
    ] {
        #expect(links(of: source).map(\.1) == [url], "\(source)")
    }
    // Brackets the URL itself opens stay in.
    #expect(links(of: "https://en.wikipedia.org/wiki/A_(b)").map(\.1) == ["https://en.wikipedia.org/wiki/A_(b)"])
    #expect(links(of: "https://en.wikipedia.org/wiki/A_(b))").map(\.1) == ["https://en.wikipedia.org/wiki/A_(b)"])
    // The visible text keeps the punctuation outside the link.
    let text = MarkdownText.inline("see https://a.dev/x.")
    #expect(String(text.characters) == "see https://a.dev/x.")
}

@MainActor @Test func noBareLinkInCodeInsideAWordOrAnotherScheme() {
    for source in [
        "`https://a.dev`",
        "xhttps://a.dev",
        "1https://a.dev",
        "ftp://a.dev",
        "javascript:alert(1)",
        "file:///etc/passwd",
    ] {
        #expect(links(of: source).isEmpty, "\(source)")
    }
}


@MainActor @Test func markdownInsideABareUrlStaysPartOfThatUrl() {
    let source = "open https://a.dev/**x**/y now"
    let text = MarkdownText.inline(source)
    #expect(String(text.characters) == source)
    #expect(links(of: source).map(\.0) == ["https://a.dev/**x**/y"])
    #expect(links(of: source).map(\.1) == ["https://a.dev/**x**/y"])
    #expect(links(of: "https://a.dev/_x_/y").map(\.1) == ["https://a.dev/_x_/y"])
    let emphasized = links(of: "**see https://a.dev/x**")
    #expect(emphasized.map(\.0) == ["https://a.dev/x"])
    #expect(emphasized.map(\.1) == ["https://a.dev/x"])
}

@MainActor @Test func closingEmphasisEndsABareUrlBeforeTextGluedToIt() {
    let source = "**https://a.dev**正文"
    let text = MarkdownText.inline(source)
    #expect(String(text.characters) == "https://a.dev正文")
    #expect(links(of: source).map(\.0) == ["https://a.dev"])
    #expect(links(of: source).map(\.1) == ["https://a.dev"])
}

@MainActor @Test func aMarkerInEarlierCodeDoesNotChangeABareUrl() {
    let source = "`*` https://a.dev/a*b/c and end*"
    #expect(links(of: source).map(\.0) == ["https://a.dev/a*b/c"])
    #expect(links(of: source).map(\.1) == ["https://a.dev/a*b/c"])
}

@MainActor @Test func aLoneBacktickDoesNotHideClosingEmphasis() {
    let source = "a lone ` then **https://a.dev**正文"
    let text = MarkdownText.inline(source)
    #expect(String(text.characters) == "a lone ` then https://a.dev正文")
    #expect(links(of: source).map(\.0) == ["https://a.dev"])
    #expect(links(of: source).map(\.1) == ["https://a.dev"])
}

@MainActor @Test func separateBoldUrlsDoNotShareEmphasisState() {
    let source = "**https://a.dev** and **https://b.dev**正文"
    let text = MarkdownText.inline(source)
    #expect(String(text.characters) == "https://a.dev and https://b.dev正文")
    #expect(links(of: source).map(\.0) == ["https://a.dev", "https://b.dev"])
    #expect(links(of: source).map(\.1) == ["https://a.dev", "https://b.dev"])
}

@MainActor @Test func nestedEmphasisStillClosesStrongAroundABareUrl() {
    let source = "**see *emph* https://a.dev/x**正文"
    let text = MarkdownText.inline(source)
    #expect(String(text.characters) == "see emph https://a.dev/x正文")
    #expect(links(of: source).map(\.0) == ["https://a.dev/x"])
    #expect(links(of: source).map(\.1) == ["https://a.dev/x"])
}

@MainActor @Test func markdownLinkDestinationsKeepTheirMarkdownCharacters() {
    let links = links(of: "[label](https://a.dev/**x**/y)")
    #expect(links.map(\.0) == ["label"])
    #expect(links.map(\.1) == ["https://a.dev/**x**/y"])
}

@MainActor @Test func gluedCjkLinksSinceItsProseHasNoSpaces() {
    #expect(links(of: "见https://a.dev").map(\.1) == ["https://a.dev"])
}

@MainActor @Test func aMarkdownLinkNeverNestsABareUrl() {
    let nested = links(of: "[https://a.dev](https://b.dev)")
    #expect(nested.map(\.0) == ["https://a.dev"])
    #expect(nested.map(\.1) == ["https://b.dev"])
    let mixed = links(of: "[docs](https://b.dev) https://a.dev")
    #expect(mixed.map(\.0) == ["docs", "https://a.dev"])
    #expect(mixed.map(\.1) == ["https://b.dev", "https://a.dev"])
}

@MainActor @Test func aUrlLabelInsideALocalMarkdownLinkStaysPlain() {
    let source = "[https://a.dev](/tmp/report.md)"
    let text = MarkdownText.inline(source)
    #expect(links(of: source).isEmpty)
    #expect(String(text.characters) == "https://a.dev")
}

@Test func aLongSuffixOfClosingBracketsTrimsWithoutRecountingIt() throws {
    let source = "https://a.dev/" + String(repeating: ")", count: 5000)
    let ranges = MarkdownBareLinks.sourceLinks(in: source)
    let range = try #require(ranges.first)
    #expect(ranges.count == 1)
    #expect(String(source[range]) == "https://a.dev/")
}

@MainActor @Test func titledMarkdownLinksKeepTheirBoundary() {
    for source in [
        "[https://a.dev](https://b.dev \"title\")",
        "[https://a.dev](https://b.dev 'title')",
        "[https://a.dev](https://b.dev (title))",
    ] {
        let links = links(of: source)
        #expect(links.map(\.0) == ["https://a.dev"], "\(source)")
        #expect(links.map(\.1) == ["https://b.dev"], "\(source)")
    }
}

@Test func unmatchedSquareBracketsScanInLinearTime() {
    let source = String(repeating: "[", count: 20_000)
    let started = Date()
    let ranges = MarkdownBareLinks.sourceLinks(in: source)
    #expect(ranges.isEmpty)
    #expect(Date().timeIntervalSince(started) < 1)
}
