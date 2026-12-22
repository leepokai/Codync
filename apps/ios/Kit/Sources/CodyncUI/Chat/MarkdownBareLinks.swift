import Foundation

/// Bare web addresses in a reply's parsed inline Markdown, linked by `NSDataDetector` over its plain
/// runs: never in code or a link's label, and only an address written with `http://` or `https://`
/// (no `www.` guesses or mail), as the desktop's linkify-it, Android's commonmark autolink and the
/// terminal's `linkify` find them. The source text is never rewritten.
enum MarkdownBareLinks {
    /// Marks a run linked here, so a tap counts as `bare_url` rather than `markdown`.
    enum Key: AttributedStringKey {
        typealias Value = Bool
        static let name = "codync.bareLink"
    }

    /// Built once: every block of every reply runs it, and building one loads its patterns.
    private static let detector = try? NSDataDetector(types: NSTextCheckingResult.CheckingType.link.rawValue)

    /// Links the bare addresses in `text`'s runs that have no link and aren't code.
    static func link(_ text: inout AttributedString) {
        guard let detector else { return }
        // Found first, as character offsets: setting an attribute invalidates the runs' indices.
        var found: [(offset: Int, count: Int, url: URL)] = []
        for run in text.runs where run.link == nil && run.inlinePresentationIntent?.contains(.code) != true {
            let plain = String(text[run.range].characters)
            guard plain.range(of: "http", options: .caseInsensitive) != nil else { continue }
            let start = text.characters.distance(from: text.startIndex, to: run.range.lowerBound)
            for match in detector.matches(in: plain, range: NSRange(plain.startIndex..., in: plain)) {
                guard let url = match.url, let at = Range(match.range, in: plain), isWritten(plain[at]) else { continue }
                found.append((start + plain.distance(from: plain.startIndex, to: at.lowerBound), plain[at].count, url))
            }
        }
        for link in found {
            let lower = text.characters.index(text.startIndex, offsetBy: link.offset)
            let range = lower ..< text.characters.index(lower, offsetBy: link.count)
            text[range].link = link.url
            text[range][Key.self] = true
        }
    }

    /// Written out with a web scheme, as the reply has it: `NSDataDetector` also guesses at bare
    /// domains (`a.dev`) and takes any scheme (`xhttps://`), which stay text.
    private static func isWritten(_ address: Substring) -> Bool {
        ["http://", "https://"].contains { address.lowercased().hasPrefix($0) }
    }

    /// Whether `url` is a bare address `source` shows, rather than one of its Markdown links.
    @MainActor static func isBare(_ url: URL, in source: String) -> Bool {
        MarkdownBlocks.parse(source).flatMap(\.inlineTexts).contains { text in
            MarkdownText.inline(text).runs.contains { $0.link == url && $0[Key.self] == true }
        }
    }
}

extension MarkdownBlocks.Block {
    /// The text of this block that inline Markdown styles.
    var inlineTexts: [String] {
        switch self {
        case let .paragraph(t), let .heading(t, _), let .bullet(t, _, _), let .quote(t): [t]
        case let .table(header, rows): header + rows.flatMap(\.self)
        case .code, .rule: []
        }
    }
}
