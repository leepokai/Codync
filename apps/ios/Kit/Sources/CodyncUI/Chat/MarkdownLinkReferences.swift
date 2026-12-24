import Foundation

/// CommonMark counts a link reference definition (`[label]: destination`) only when the parentheses
/// in its bare destination are balanced; Foundation's parser accepts unbalanced ones too. Escaping
/// the label's `[` keeps such a line as text, as Android's commonmark-java parses it.
enum MarkdownLinkReferences {
    /// Computed: `Regex` isn't `Sendable`, and a literal costs nothing to make.
    private static var definition: Regex<(Substring, Substring)> { /^[ \t]*\[(?:[^\]\\]|\\.)+\]:[ \t]*(\S*)/ }

    static func escapingUnbalanced(_ source: String) -> String {
        guard source.contains("]:") else { return source }
        // Definitions only open a paragraph, one after another.
        var atParagraphStart = true
        let lines = source.split(separator: "\n", omittingEmptySubsequences: false).map { line -> Substring in
            if line.allSatisfy(\.isWhitespace) {
                atParagraphStart = true
                return line
            }
            guard atParagraphStart, let match = line.prefixMatch(of: definition) else {
                atParagraphStart = false
                return line
            }
            guard !isBalanced(match.1), let bracket = line.firstIndex(of: "[") else { return line }
            atParagraphStart = false
            return Substring(line[..<bracket] + "\\" + line[bracket...])
        }
        return lines.joined(separator: "\n")
    }

    /// A destination in angle brackets may hold any parentheses; a bare one only balanced, unescaped ones.
    private static func isBalanced(_ destination: Substring) -> Bool {
        if destination.hasPrefix("<") { return true }
        var depth = 0
        var escaped = false
        for character in destination {
            if escaped { escaped = false; continue }
            switch character {
            case "\\": escaped = true
            case "(": depth += 1
            case ")": depth -= 1; if depth < 0 { return false }
            default: break
            }
        }
        return depth == 0
    }
}
