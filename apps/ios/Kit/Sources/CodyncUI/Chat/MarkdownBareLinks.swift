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

    /// `(scanned end, URL end)` when a usable bare URL starts at `start`, nil otherwise. The URL
    /// end trims trailing punctuation; the scanned end is where the next scan resumes.
    private static func scan(_ chars: [Character], from start: Int) -> (Int, Int)? {
        guard let scheme = schemeLength(chars, at: start) else { return nil }
        // Only a glued ASCII letter or digit keeps it plain (`xhttps://…` is a word, not a URL);
        // glued CJK or punctuation links, as Android's autolink library treats them — CJK prose
        // doesn't space before a URL.
        if start > 0 {
            let before = chars[start - 1]
            if before.asciiValue != nil, before.isLetter || before.isNumber { return nil }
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
