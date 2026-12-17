import Foundation

/// Bare `http(s)` URLs in a reply's plain text: the scan ends at whitespace, `<`, a backtick or
/// a quote; trailing punctuation and closing brackets the URL doesn't open stay out. The same
/// rule as the desktop's `bareUrlLength` and the terminal's `bare_url_len` (Android uses
/// commonmark-java's autolink extension).
enum MarkdownBareLinks {
    private struct BareSpan {
        let range: Range<Int>
        let usable: Bool
        let protect: Bool
    }

    private struct EmphasisEnd {
        let contentStart: Int
        let closeStart: Int
        let end: Int
    }

    private struct BareCandidate {
        let scannedEnd: Int
        let urlEnd: Int
        let usable: Bool
        let protect: Bool
        let boundaryValid: Bool
    }

    /// Delimiter positions shared by every recursive scan. They are computed once, so a reply full
    /// of unmatched brackets does not make every `[` walk the rest of the message again.
    private struct ScanIndex {
        let codeSpans: [Range<Int>]
        let nextCloseBracket: [Int]
        let nextCloseParen: [Int]
        let nextOpenParen: [Int]
        let nextWhitespace: [Int]
        let nextQuote: [Int]
        let nextApostrophe: [Int]
    }

    /// The ranges of the bare web URLs inline Markdown source carries, in its own character indices.
    static func sourceLinks(in text: String) -> [Range<String.Index>] {
        let chars = Array(text)
        return inlineBareSpans(in: chars, start: 0, end: chars.count, scanIndex: scanIndex(in: chars, end: chars.count))
            .filter { $0.usable }
            .map { text.index(text.startIndex, offsetBy: $0.range.lowerBound) ..< text.index(text.startIndex, offsetBy: $0.range.upperBound) }
    }

    /// The bare URLs in text Markdown already rendered. Unlike source scanning, no emphasis or
    /// link construct is recognized here: markers visible after rendering are literal text.
    static func renderedLinks(in text: String) -> [Range<String.Index>] {
        let chars = Array(text)
        var ranges: [Range<String.Index>] = []
        var index = 0
        while index < chars.count {
            if let bare = scanBare(in: chars, from: index, end: chars.count) {
                if bare.usable {
                    ranges.append(text.index(text.startIndex, offsetBy: index) ..< text.index(text.startIndex, offsetBy: bare.urlEnd))
                }
                if !bare.boundaryValid { index += 1 }
                else if bare.usable { index = max(bare.urlEnd, index + 1) }
                else { index = max(bare.scannedEnd, index + 1) }
            } else {
                index += 1
            }
        }
        return ranges
    }

    /// Protects every bare-looking URL before Markdown parsing. ASCII characters become same-width
    /// private-use placeholders, so Markdown can neither auto-link a glued URL nor eat markers inside
    /// one; `restoringMarkdown` puts the original characters back with their run's attributes.
    static func protectingMarkdown(in text: String) -> (text: String, base: UInt32) {
        let chars = Array(text)
        let base = protectionBase(in: chars)
        var protected = chars
        for span in inlineBareSpans(in: chars, start: 0, end: chars.count, scanIndex: scanIndex(in: chars, end: chars.count))
        where span.protect && !isLinkDestination(chars, at: span.range.lowerBound) {
            // A glued ASCII candidate must not auto-link, but it is prose, not a URL: hiding only
            // its scheme leaves any Markdown later in that word available to the parser.
            let scheme = schemeLength(chars, at: span.range.lowerBound) ?? 0
            let upperBound = span.usable ? span.range.upperBound : min(span.range.lowerBound + scheme, span.range.upperBound)
            for index in span.range.lowerBound ..< upperBound {
                guard protected[index].unicodeScalars.count == 1,
                      let scalar = protected[index].unicodeScalars.first,
                      scalar.value >= 0x20, scalar.value <= 0x7E,
                      let encoded = Unicode.Scalar(base + scalar.value) else { continue }
                protected[index] = Character(encoded)
            }
        }
        return (String(protected), base)
    }

    /// Restores protected URL characters, keeping every run's attributes on its own text.
    static func restoringMarkdown(in text: AttributedString, base: UInt32) -> AttributedString {
        var result = AttributedString()
        for run in text.runs {
            let piece = String(text[run.range].characters)
            var restored = AttributedString(String(piece.map { character in
                guard character.unicodeScalars.count == 1,
                      let scalar = character.unicodeScalars.first,
                      scalar.value >= base + 0x20, scalar.value <= base + 0x7E,
                      let original = Unicode.Scalar(scalar.value - base) else { return character }
                return Character(original)
            }))
            restored.setAttributes(run.attributes)
            result.append(restored)
        }
        return result
    }

    /// Bare spans in inline source, with the same precedence as the desktop parser: a complete
    /// Markdown construct that starts first wins; inside its content the scan recurses. This is
    /// what keeps closing emphasis outside the URL without guessing emphasis state character by
    /// character, while a URL outside emphasis keeps every marker it contains.
    private static func inlineBareSpans(in chars: [Character], start: Int, end: Int, scanIndex: ScanIndex) -> [BareSpan] {
        var spans: [BareSpan] = []
        var index = start
        while index < end {
            if let code = codeSpan(in: scanIndex.codeSpans, at: index) {
                index = max(code.upperBound, index + 1)
                continue
            }
            if let close = markdownLinkEnd(in: chars, at: index, end: end, scanIndex: scanIndex) {
                index = close
                continue
            }
            if let close = autolinkEnd(in: chars, at: index, end: end) {
                index = close
                continue
            }
            if let emphasis = emphasisEnd(in: chars, at: index, end: end, codeSpans: scanIndex.codeSpans) {
                spans.append(contentsOf: inlineBareSpans(in: chars, start: emphasis.contentStart, end: emphasis.closeStart, scanIndex: scanIndex))
                index = emphasis.end
                continue
            }
            if let bare = scanBare(in: chars, from: index, end: end) {
                if bare.protect {
                    spans.append(BareSpan(range: index ..< bare.urlEnd, usable: bare.usable, protect: bare.protect))
                }
                if !bare.boundaryValid {
                    // A glued ASCII candidate is no URL at all, so a later punctuation-separated
                    // candidate in the same whitespace-delimited word can still be one.
                    index += 1
                } else if bare.usable {
                    // Trailing punctuation stays outside the link and can itself be Markdown.
                    index = max(bare.urlEnd, index + 1)
                } else {
                    index = max(bare.scannedEnd, index + 1)
                }
                continue
            }
            index += 1
        }
        return spans
    }

    /// Builds the shared delimiter index in one forward and one backward pass. Positions inside
    /// code spans or after an odd number of backslashes are not Markdown delimiters.
    private static func scanIndex(in chars: [Character], end: Int) -> ScanIndex {
        let codeSpans = codeSpans(in: chars, end: end)
        var escaped = [Bool](repeating: false, count: end + 1)
        var backslashes = 0
        for index in 0 ..< end {
            escaped[index] = backslashes % 2 == 1
            if chars[index] == "\\" { backslashes += 1 } else { backslashes = 0 }
        }
        var nextCloseBracket = [Int](repeating: end, count: end + 1)
        var nextCloseParen = [Int](repeating: end, count: end + 1)
        var nextOpenParen = [Int](repeating: end, count: end + 1)
        var nextWhitespace = [Int](repeating: end, count: end + 1)
        var nextQuote = [Int](repeating: end, count: end + 1)
        var nextApostrophe = [Int](repeating: end, count: end + 1)
        var closeBracket = end
        var closeParen = end
        var openParen = end
        var whitespace = end
        var quote = end
        var apostrophe = end
        if end > 0 {
            for index in stride(from: end - 1, through: 0, by: -1) {
                nextCloseBracket[index] = closeBracket
                nextCloseParen[index] = closeParen
                nextOpenParen[index] = openParen
                nextWhitespace[index] = whitespace
                nextQuote[index] = quote
                nextApostrophe[index] = apostrophe
                guard codeSpan(in: codeSpans, at: index) == nil else { continue }
                if chars[index].isWhitespace { whitespace = index }
                guard !escaped[index] else { continue }
                switch chars[index] {
                case "]": closeBracket = index
                case ")": closeParen = index
                case "(": openParen = index
                case "\"": quote = index
                case "'": apostrophe = index
                default: break
                }
            }
        }
        return ScanIndex(
            codeSpans: codeSpans,
            nextCloseBracket: nextCloseBracket,
            nextCloseParen: nextCloseParen,
            nextOpenParen: nextOpenParen,
            nextWhitespace: nextWhitespace,
            nextQuote: nextQuote,
            nextApostrophe: nextApostrophe
        )
    }

    private static func next(_ positions: [Int], at index: Int) -> Int {
        index < positions.count ? positions[index] : (positions.last ?? 0)
    }

    /// Every closed backtick span in the source. Code is tokenized before emphasis, as on the
    /// desktop, so markers inside it can never open or close emphasis outside it.
    private static func codeSpans(in chars: [Character], end: Int) -> [Range<Int>] {
        var spans: [Range<Int>] = []
        var index = 0
        while index < end {
            if let close = codeEnd(in: chars, at: index, end: end) {
                spans.append(index ..< close)
                index = close
            } else {
                index += 1
            }
        }
        return spans
    }

    /// The already tokenized code span containing `index`, if any. The spans are sorted and
    /// disjoint, so a binary search keeps long messages with many code spans linear to scan.
    private static func codeSpan(in codeSpans: [Range<Int>], at index: Int) -> Range<Int>? {
        var low = 0
        var high = codeSpans.count
        while low < high {
            let middle = (low + high) / 2
            let span = codeSpans[middle]
            if index < span.lowerBound { high = middle }
            else if index >= span.upperBound { low = middle + 1 }
            else { return span }
        }
        return nil
    }

    /// The end of a closed backtick run starting at `index`, or nil for a lone backtick. Code is
    /// opaque here: markers inside it never affect URLs or emphasis outside it.
    private static func codeEnd(in chars: [Character], at index: Int, end: Int) -> Int? {
        guard index < end, chars[index] == "`", !escaped(in: chars, at: index) else { return nil }
        var openEnd = index
        while openEnd < end, chars[openEnd] == "`" { openEnd += 1 }
        let length = openEnd - index
        var cursor = openEnd
        while cursor < end {
            if chars[cursor] == "`" {
                var closeEnd = cursor
                while closeEnd < end, chars[closeEnd] == "`" { closeEnd += 1 }
                if closeEnd - cursor == length { return closeEnd }
                cursor = closeEnd
            } else {
                cursor += 1
            }
        }
        return nil
    }

    /// The end of an inline link, including Markdown's optional title forms. The whole
    /// construct is opaque to bare-link scanning, label and destination included, so protecting
    /// a bare-looking URL can never hide the `](` boundary that makes the link itself parse.
    private static func markdownLinkEnd(in chars: [Character], at index: Int, end: Int, scanIndex: ScanIndex) -> Int? {
        guard index < end, chars[index] == "[", !escaped(in: chars, at: index) else { return nil }
        let close = next(scanIndex.nextCloseBracket, at: index + 1)
        guard close < end, close > index + 1, close + 1 < end, chars[close + 1] == "(" else { return nil }
        var cursor = close + 2
        while cursor < end, chars[cursor].isWhitespace { cursor += 1 }

        // An empty destination is legal (`[label]()`), and a whitespace-separated title may follow it.
        if cursor < end, chars[cursor] == ")" {
            return cursor + 1
        }
        if cursor < end, chars[cursor] == "<" {
            var after = cursor + 1
            while after < end {
                if chars[after] == ">", !escaped(in: chars, at: after) { break }
                if chars[after].isWhitespace { return nil }
                after += 1
            }
            guard after < end, after > cursor + 1 else { return nil }
            cursor = after + 1
        } else {
            // The common destination has neither whitespace nor parentheses: jump straight to its end.
            let whitespace = next(scanIndex.nextWhitespace, at: cursor)
            let closeParen = next(scanIndex.nextCloseParen, at: cursor)
            let openParen = next(scanIndex.nextOpenParen, at: cursor)
            let simpleEnd = min(whitespace, closeParen, end)
            if openParen >= simpleEnd {
                cursor = simpleEnd
            } else {
                var depth = 0
                while cursor < end {
                    if let code = codeSpan(in: scanIndex.codeSpans, at: cursor) {
                        cursor = code.upperBound
                        continue
                    }
                    let character = chars[cursor]
                    if character.isWhitespace { break }
                    if character == ")", !escaped(in: chars, at: cursor) {
                        if depth == 0 { break }
                        depth -= 1
                    } else if character == "(", !escaped(in: chars, at: cursor) {
                        depth += 1
                    }
                    cursor += 1
                }
                guard depth == 0 else { return nil }
            }
        }

        let whitespaceStart = cursor
        while cursor < end, chars[cursor].isWhitespace { cursor += 1 }
        if cursor < end, chars[cursor] == ")", !escaped(in: chars, at: cursor) { return cursor + 1 }
        guard cursor > whitespaceStart, cursor < end else { return nil }

        if chars[cursor] == "\"" || chars[cursor] == "'" {
            let marker = chars[cursor]
            let closing = next(marker == "\"" ? scanIndex.nextQuote : scanIndex.nextApostrophe, at: cursor + 1)
            guard closing < end, closing > cursor + 1 else { return nil }
            cursor = closing + 1
        } else if chars[cursor] == "(" {
            let closing = next(scanIndex.nextCloseParen, at: cursor + 1)
            let nested = next(scanIndex.nextOpenParen, at: cursor + 1)
            guard closing < end, closing > cursor + 1, nested >= closing else { return nil }
            cursor = closing + 1
        } else {
            return nil
        }
        while cursor < end, chars[cursor].isWhitespace { cursor += 1 }
        guard cursor < end, chars[cursor] == ")", !escaped(in: chars, at: cursor) else { return nil }
        return cursor + 1
    }

    /// The end of an autolink such as `<https://a.dev>`, whose destination Markdown handles itself.
    private static func autolinkEnd(in chars: [Character], at index: Int, end: Int) -> Int? {
        guard index < end, chars[index] == "<", !escaped(in: chars, at: index) else { return nil }
        var cursor = index + 1
        while cursor < end, chars[cursor] != ">", !chars[cursor].isWhitespace { cursor += 1 }
        guard cursor < end, chars[cursor] == ">", cursor > index + 1 else { return nil }
        return cursor + 1
    }

    /// The inline emphasis shape beginning at `index`, using the desktop parser's ordered subset:
    /// strong, strike, then single emphasis. Its content range is scanned recursively, so the
    /// closing delimiter is a hard boundary for any bare URL inside.
    private static func emphasisEnd(in chars: [Character], at index: Int, end: Int, codeSpans: [Range<Int>]) -> EmphasisEnd? {
        guard !escaped(in: chars, at: index) else { return nil }
        if let strong = doubleDelimiterEnd(in: chars, marker: "*", at: index, end: end, codeSpans: codeSpans) { return strong }
        if let strong = doubleDelimiterEnd(in: chars, marker: "_", at: index, end: end, codeSpans: codeSpans) { return strong }
        if let strike = doubleDelimiterEnd(in: chars, marker: "~", at: index, end: end, codeSpans: codeSpans) { return strike }
        if let star = singleStarEnd(in: chars, at: index, end: end, codeSpans: codeSpans) { return star }
        return singleUnderscoreEnd(in: chars, at: index, end: end, codeSpans: codeSpans)
    }

    /// `**x**`, `__x__` or `~~x~~`: the first unescaped pair closes the construct. Single markers
    /// inside are nested emphasis or literal text, never a reason to reject the strong span.
    private static func doubleDelimiterEnd(in chars: [Character], marker: Character, at index: Int, end: Int, codeSpans: [Range<Int>]) -> EmphasisEnd? {
        guard index + 3 < end, chars[index] == marker, chars[index + 1] == marker else { return nil }
        var cursor = index + 2
        while cursor < end {
            if let code = codeSpan(in: codeSpans, at: cursor) {
                cursor = code.upperBound
                continue
            }
            if chars[cursor] == marker {
                if escaped(in: chars, at: cursor) || cursor + 1 >= end || chars[cursor + 1] != marker {
                    cursor += 1
                    continue
                }
                guard cursor > index + 2 else { return nil }
                return EmphasisEnd(contentStart: index + 2, closeStart: cursor, end: cursor + 2)
            }
            cursor += 1
        }
        return nil
    }

    /// `*x*` in the desktop subset: no whitespace just inside, no newline or other star inside.
    private static func singleStarEnd(in chars: [Character], at index: Int, end: Int, codeSpans: [Range<Int>]) -> EmphasisEnd? {
        guard index + 2 < end, chars[index] == "*", !chars[index + 1].isWhitespace else { return nil }
        var cursor = index + 1
        while cursor < end {
            if let code = codeSpan(in: codeSpans, at: cursor) {
                cursor = code.upperBound
                continue
            }
            if chars[cursor] == "\n" { return nil }
            if chars[cursor] == "*" {
                if escaped(in: chars, at: cursor) {
                    cursor += 1
                    continue
                }
                guard cursor > index + 1, !chars[cursor - 1].isWhitespace else { return nil }
                return EmphasisEnd(contentStart: index + 1, closeStart: cursor, end: cursor + 1)
            }
            cursor += 1
        }
        return nil
    }

    /// `_x_` in the desktop subset: ASCII word characters can't touch its outside edges, and no
    /// newline or other underscore is inside.
    private static func singleUnderscoreEnd(in chars: [Character], at index: Int, end: Int, codeSpans: [Range<Int>]) -> EmphasisEnd? {
        guard index + 2 < end, chars[index] == "_" else { return nil }
        if index > 0, isASCIIWord(chars[index - 1]) { return nil }
        var cursor = index + 1
        while cursor < end {
            if let code = codeSpan(in: codeSpans, at: cursor) {
                cursor = code.upperBound
                continue
            }
            if chars[cursor] == "\n" { return nil }
            if chars[cursor] == "_" {
                if escaped(in: chars, at: cursor) {
                    cursor += 1
                    continue
                }
                guard cursor > index + 1 else { return nil }
                if cursor + 1 < end, isASCIIWord(chars[cursor + 1]) { return nil }
                return EmphasisEnd(contentStart: index + 1, closeStart: cursor, end: cursor + 1)
            }
            cursor += 1
        }
        return nil
    }

    private static func isASCIIWord(_ character: Character) -> Bool {
        guard let ascii = character.asciiValue else { return false }
        return (48 ... 57).contains(ascii) || (65 ... 90).contains(ascii) || (97 ... 122).contains(ascii) || ascii == 95
    }

    /// Whether a candidate is the destination of an inline Markdown link or autolink, whose real
    /// destination must stay untouched (`[label](https://…)` and `<https://…>`). This is a second
    /// guard for destination shapes the small inline scanner doesn't recognize.
    private static func isLinkDestination(_ chars: [Character], at start: Int) -> Bool {
        guard start > 0 else { return false }
        if chars[start - 1] == "<" { return true }
        var index = start
        while index > 0, chars[index - 1].isWhitespace { index -= 1 }
        guard index > 0, chars[index - 1] == "(" else { return false }
        index -= 1
        while index > 0, chars[index - 1].isWhitespace { index -= 1 }
        return index > 0 && chars[index - 1] == "]"
    }

    private static func escaped(in chars: [Character], at index: Int) -> Bool {
        var backslashes = 0
        var cursor = index
        while cursor > 0, chars[cursor - 1] == "\\" {
            backslashes += 1
            cursor -= 1
        }
        return backslashes % 2 == 1
    }

    /// A private-use page outside the source's own characters, so protection cannot collide with prose.
    private static func protectionBase(in chars: [Character]) -> UInt32 {
        var used = Set<UInt32>()
        for character in chars {
            for scalar in character.unicodeScalars { used.insert(scalar.value) }
        }
        for page in 0 ..< 50 {
            let base = UInt32(0xE000 + page * 0x80)
            let range = (base + 0x20) ... (base + 0x7E)
            if !range.contains(where: { used.contains($0) }) { return base }
        }
        return 0xE000
    }

    /// The candidate at `start`, when a bare-looking URL starts there. A glued
    /// ASCII letter/digit makes it unusable but still protected, because Foundation could otherwise
    /// auto-link text the final scanner must reject. An invalid host is neither usable nor protected.
    private static func scanBare(in chars: [Character], from start: Int, end limit: Int) -> BareCandidate? {
        guard let scheme = schemeLength(chars, at: start) else { return nil }
        var end = start + scheme
        while end < limit, !stops(chars[end]) { end += 1 }
        guard end > start + scheme else { return nil }
        let length = urlLength(chars[start ..< end])
        guard length > scheme else { return nil }
        let boundaryValid = !gluedASCII(chars, before: start)
        let hostValid = isHostStart(chars[start + scheme])
        return BareCandidate(scannedEnd: end, urlEnd: start + length, usable: boundaryValid && hostValid, protect: hostValid, boundaryValid: boundaryValid)
    }

    /// Only a glued ASCII letter or digit keeps it plain (`xhttps://…` is a word, not a URL);
    /// glued CJK or punctuation links, as Android's autolink library treats them — CJK prose
    /// doesn't space before a URL.
    private static func gluedASCII(_ chars: [Character], before start: Int) -> Bool {
        guard start > 0, let ascii = chars[start - 1].asciiValue else { return false }
        let digit = (48 ... 57).contains(ascii)
        let letter = (65 ... 90).contains(ascii) || (97 ... 122).contains(ascii)
        return digit || letter
    }

    /// The length of `http://` or `https://` at `at` (either case), nil when neither is there.
    private static func schemeLength(_ chars: [Character], at: Int) -> Int? {
        func matches(_ scheme: String) -> Bool {
            guard at + scheme.count <= chars.count else { return false }
            return String(chars[at ..< at + scheme.count]).lowercased() == scheme
        }
        return matches("https://") ? 8 : matches("http://") ? 7 : nil
    }

    private static func stops(_ c: Character) -> Bool {
        c.isWhitespace || c == "<" || c == "`" || c == "\""
    }

    /// A host a browser can open starts with a letter, a digit or `[` (IPv6).
    private static func isHostStart(_ c: Character) -> Bool {
        c.isLetter || c.isNumber || c == "["
    }

    /// The punctuation prose never intends as part of a URL, however legal inside one (GFM).
    private static let trailingPunctuation: Set<Character> = ["?", "!", ".", ",", ":", ";", "*", "_", "~", "'"]

    /// How much of a greedily scanned bare URL is the URL itself: `https://a.dev/x).` keeps
    /// neither bracket nor stop, `https://en.wikipedia.org/wiki/A_(b)` keeps its balanced `)`.
    private static func urlLength(_ scanned: ArraySlice<Character>) -> Int {
        let chars = Array(scanned)
        var counts = bracketCounts(in: chars)
        var end = chars.count
        while true {
            let before = end
            while end > 0, trailingPunctuation.contains(chars[end - 1]) { end -= 1 }
            while end > 0, chars[end - 1] == ">" { end -= 1 }
            for (open, close) in [("(", ")"), ("[", "]"), ("{", "}")] as [(Character, Character)] {
                while end > 0, chars[end - 1] == close, (counts[close] ?? 0) > (counts[open] ?? 0) {
                    counts[close, default: 0] -= 1
                    end -= 1
                }
            }
            if end == before { return end }
        }
    }

    private static func bracketCounts(in chars: [Character]) -> [Character: Int] {
        var counts: [Character: Int] = ["(": 0, ")": 0, "[": 0, "]": 0, "{": 0, "}": 0]
        for char in chars where counts[char] != nil {
            counts[char, default: 0] += 1
        }
        return counts
    }
}
