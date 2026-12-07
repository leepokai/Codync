import Foundation

/// Bare `http(s)` URLs in a reply's plain text: the scan ends at whitespace, `<`, a backtick or
/// a quote; trailing punctuation and closing brackets the URL doesn't open stay out. The same
/// rule as the desktop's `bareUrlLength` and the terminal's `bare_url_len` (Android uses
/// commonmark-java's autolink extension).
enum MarkdownBareLinks {
    /// The ranges of the bare web URLs `text` carries, in its own character indices.
    static func links(in text: String) -> [Range<String.Index>] {
        let chars = Array(text)
        var ranges: [Range<String.Index>] = []
        var i = 0
        while i < chars.count {
            if let (scannedEnd, urlEnd) = scan(chars, from: i) {
                ranges.append(text.index(text.startIndex, offsetBy: i) ..< text.index(text.startIndex, offsetBy: urlEnd))
                i = scannedEnd
            } else {
                i += 1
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
        for range in candidates(in: chars) where !isLinkDestination(chars, at: range.lowerBound) {
            for index in range {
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

    /// Every `http(s)://` span, even one a digit glues to a word: protection also keeps Foundation
    /// from auto-linking what the final scanner must reject. A `](` sequence ends the scan so a
    /// URL in a Markdown link label never swallows that link's destination.
    private static func candidates(in chars: [Character]) -> [Range<Int>] {
        var ranges: [Range<Int>] = []
        var index = 0
        while index < chars.count {
            guard let scheme = schemeLength(chars, at: index) else {
                index += 1
                continue
            }
            var end = index + scheme
            while end < chars.count, !stops(chars[end]), !linkBoundary(chars, at: end) { end += 1 }
            // A closing emphasis marker belongs to the Markdown around the URL, not to the URL,
            // even when prose continues right after it (`**https://a.dev**正文`). Interior markers
            // stay protected: only a marker of a kind already open before the URL can close it.
            let urlEnd = closingEmphasis(in: chars, start: index, end: end) ?? end
            let length = urlLength(chars[index ..< urlEnd])
            if length > scheme { ranges.append(index ..< index + length) }
            index = max(end, index + 1)
        }
        return ranges
    }

    private static func linkBoundary(_ chars: [Character], at index: Int) -> Bool {
        chars[index] == "]" && index + 1 < chars.count && chars[index + 1] == "("
    }

    /// The first position where an emphasis delimiter open around the candidate closes, if the
    /// scanned span carries one. The scan keeps the rest of the delimiter run outside the URL.
    private static func closingEmphasis(in chars: [Character], start: Int, end: Int) -> Int? {
        let active = activeEmphasis(in: chars, before: start)
        var closings: [Int] = []
        if active.doubleStar, let close = lastDouble(in: chars, marker: "*", from: start, end: end) { closings.append(close) }
        if active.doubleUnderscore, let close = lastDouble(in: chars, marker: "_", from: start, end: end) { closings.append(close) }
        if active.star, let close = lastSingle(in: chars, marker: "*", from: start, end: end) { closings.append(close) }
        if active.underscore, let close = lastSingle(in: chars, marker: "_", from: start, end: end) { closings.append(close) }
        return closings.min()
    }

    /// The emphasis delimiters left open before the candidate, counting unescaped single and
    /// double runs separately. This intentionally stays simple: it only keeps Markdown around a
    /// bare URL from being swallowed, while a URL outside emphasis keeps every marker it contains.
    private static func activeEmphasis(in chars: [Character], before start: Int) -> (doubleStar: Bool, doubleUnderscore: Bool, star: Bool, underscore: Bool) {
        var doubleStar = false
        var doubleUnderscore = false
        var star = false
        var underscore = false
        var index = 0
        var codeDelimiter = 0
        while index < start {
            // Backtick runs are code, not emphasis. A closing run has the same length in CommonMark.
            if chars[index] == "`", !escaped(in: chars, at: index) {
                var end = index + 1
                while end < start, chars[end] == "`" { end += 1 }
                let length = end - index
                if codeDelimiter == 0 { codeDelimiter = length }
                else if codeDelimiter == length { codeDelimiter = 0 }
                index = end
                continue
            }
            guard codeDelimiter == 0 else {
                index += 1
                continue
            }
            // Destinations and earlier bare URLs can carry `*` or `_` as ordinary address text.
            if schemeLength(chars, at: index) != nil {
                var end = index + (schemeLength(chars, at: index) ?? 0)
                while end < start, !stops(chars[end]), !linkBoundary(chars, at: end) { end += 1 }
                index = max(end, index + 1)
                continue
            }
            if chars[index] == "<" {
                var end = index + 1
                while end < start, chars[end] != ">", !chars[end].isWhitespace { end += 1 }
                if end < start, chars[end] == ">" {
                    index = end + 1
                    continue
                }
            }
            if chars[index] == "]", index + 1 < start, chars[index + 1] == "(" {
                var end = index + 2
                while end < start, chars[end] != ")" { end += 1 }
                if end < start {
                    index = end + 1
                    continue
                }
            }
            let marker = chars[index]
            guard marker == "*" || marker == "_", !escaped(in: chars, at: index) else {
                index += 1
                continue
            }
            if index + 1 < start, chars[index + 1] == marker {
                if marker == "*" { doubleStar.toggle() } else { doubleUnderscore.toggle() }
                index += 2
            } else {
                if marker == "*" { star.toggle() } else { underscore.toggle() }
                index += 1
            }
        }
        return (doubleStar, doubleUnderscore, star, underscore)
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

    private static func lastDouble(in chars: [Character], marker: Character, from start: Int, end: Int) -> Int? {
        guard end - start >= 2 else { return nil }
        var position = end - 2
        while position >= start {
            if chars[position] == marker, chars[position + 1] == marker,
               position + 2 >= end || chars[position + 2] != marker {
                return position
            }
            position -= 1
        }
        return nil
    }

    private static func lastSingle(in chars: [Character], marker: Character, from start: Int, end: Int) -> Int? {
        guard end > start else { return nil }
        var position = end - 1
        while position >= start {
            let pairedBefore = position > start && chars[position - 1] == marker
            let pairedAfter = position + 1 < end && chars[position + 1] == marker
            if chars[position] == marker, !pairedBefore, !pairedAfter { return position }
            position -= 1
        }
        return nil
    }

    /// Whether a candidate is the destination of an inline Markdown link or autolink, whose real
    /// destination must stay untouched (`[label](https://…)` and `<https://…>`).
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

    /// `(scanned end, URL end)` when a usable bare URL starts at `start`, nil otherwise. The URL
    /// end trims trailing punctuation; the scanned end is where the next scan resumes.
    private static func scan(_ chars: [Character], from start: Int) -> (Int, Int)? {
        guard let scheme = schemeLength(chars, at: start) else { return nil }
        // Only a glued ASCII letter or digit keeps it plain (`xhttps://…` is a word, not a URL);
        // glued CJK or punctuation links, as Android's autolink library treats them — CJK prose
        // doesn't space before a URL.
        if start > 0 {
            let before = chars[start - 1]
            if let ascii = before.asciiValue {
                let digit = (48 ... 57).contains(ascii)
                let letter = (65 ... 90).contains(ascii) || (97 ... 122).contains(ascii)
                if digit || letter { return nil }
            }
        }
        var end = start + scheme
        while end < chars.count, !stops(chars[end]) { end += 1 }
        guard end > start + scheme, isHostStart(chars[start + scheme]) else { return nil }
        let length = urlLength(chars[start ..< end])
        guard length > scheme else { return nil }
        return (end, start + length)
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
