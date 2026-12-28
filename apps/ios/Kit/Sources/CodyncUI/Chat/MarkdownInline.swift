import Foundation

/// Foundation handles Markdown first. Recover only literal, unescaped `**` pairs it left
/// behind at punctuation/space boundaries; never reinterpret code or an existing emphasis.
/// The pairing rule matches Android's `MarkdownStrong`.
enum MarkdownInline {
    private struct Delimiter {
        let range: Range<String.Index>
        let line: Int
        let link: Int?
        let canOpen: Bool
        let canClose: Bool
    }

    static func parse(_ text: String) -> AttributedString {
        let source = MarkdownLinkReferences.escapingUnbalanced(text)
        guard source.contains("**") else {
            return (try? AttributedString(markdown: source, options: .init(
                interpretedSyntax: .inlineOnlyPreservingWhitespace
            ))) ?? AttributedString(source)
        }
        guard let parsed = try? AttributedString(markdown: source, options: .init(
            interpretedSyntax: .inlineOnlyPreservingWhitespace, appliesSourcePositionAttributes: true
        )) else { return AttributedString(source) }
        let plain = String(parsed.characters)
        let pairs = pairs(literalDelimiters(in: parsed, plain: plain, source: source))
        var result = pairs.isEmpty ? parsed : applying(pairs, to: parsed, plain: plain)
        result.markdownSourcePosition = nil
        return result
    }

    /// Same line, same link, something between them, and each side allowed by its boundary.
    private static func pairs(_ delimiters: [Delimiter]) -> [(Delimiter, Delimiter)] {
        var pairs: [(Delimiter, Delimiter)] = []
        var opening: Delimiter?
        for delimiter in delimiters {
            if let start = opening, start.line == delimiter.line, start.link == delimiter.link,
               start.range.upperBound < delimiter.range.lowerBound, delimiter.canClose {
                pairs.append((start, delimiter))
                opening = nil
            } else {
                opening = delimiter.canOpen ? delimiter : nil
            }
        }
        return pairs
    }

    private static func applying(
        _ pairs: [(Delimiter, Delimiter)], to parsed: AttributedString, plain: String
    ) -> AttributedString {
        func slice(_ range: Range<String.Index>) -> AttributedString {
            guard let lower = AttributedString.Index(range.lowerBound, within: parsed),
                  let upper = AttributedString.Index(range.upperBound, within: parsed) else { return AttributedString() }
            return AttributedString(parsed[lower ..< upper])
        }
        var result = AttributedString()
        var cursor = plain.startIndex
        for (start, end) in pairs {
            result.append(slice(cursor ..< start.range.lowerBound))
            var strong = slice(start.range.upperBound ..< end.range.lowerBound)
            for run in strong.runs {
                var intent = run.inlinePresentationIntent ?? []
                intent.insert(.stronglyEmphasized)
                strong[run.range].inlinePresentationIntent = intent
            }
            result.append(strong)
            cursor = end.range.upperBound
        }
        result.append(slice(cursor ..< plain.endIndex))
        return result
    }

    private static func literalDelimiters(in text: AttributedString, plain: String, source: String) -> [Delimiter] {
        let bytes = Array(source.utf8)
        let lines = [0] + bytes.indices.filter { bytes[$0] == 10 }.map { $0 + 1 }
        var delimiters: [Delimiter] = []
        var linkContext = 0
        var previousLink: URL?
        var previousEnd = 0
        for run in text.runs {
            let intent = run.inlinePresentationIntent ?? []
            guard intent.intersection([.code, .inlineHTML, .stronglyEmphasized]).isEmpty,
                  let position = run.markdownSourcePosition,
                  let (offset, end) = byteRange(of: position, lines: lines),
                  let lower = String.Index(run.range.lowerBound, within: plain),
                  let upper = String.Index(run.range.upperBound, within: plain) else { continue }
            // Escapes and entities change the literal's bytes. Leave those to Foundation.
            guard end <= bytes.count,
                  String(decoding: bytes[offset ..< end], as: UTF8.self) == plain[lower ..< upper] else { continue }
            // Separate adjacent links even when their destinations are equal. A closing
            // label bracket in the source gap is a boundary, not part of one strong span.
            if run.link != previousLink || (run.link != nil && offset >= previousEnd
                && bytes[previousEnd ..< offset].contains(93)) { linkContext += 1 }
            previousLink = run.link
            previousEnd = end
            var cursor = lower
            var raw = offset
            var line = position.startLine
            while cursor < upper {
                let next = plain.index(after: cursor)
                if plain[cursor] == "*", next < upper, plain[next] == "*" {
                    let after = plain.index(after: next)
                    let beforeStar = raw > 0 && bytes[raw - 1] == 42
                    let afterStar = raw + 2 < bytes.count && bytes[raw + 2] == 42
                    var escape = raw
                    while escape > 0, bytes[escape - 1] == 92 { escape -= 1 }
                    if !beforeStar, !afterStar, (raw - escape).isMultiple(of: 2) {
                        let before = scalar(endingAt: raw, in: source)
                        delimiters.append(Delimiter(
                            range: cursor ..< after, line: line, link: run.link == nil ? nil : linkContext,
                            canOpen: after < plain.endIndex && !plain[after].isWhitespace
                                && opens(after: before, inLink: run.link != nil),
                            canClose: closes(after: before)
                        ))
                    }
                    raw += 2
                    cursor = after
                } else {
                    if plain[cursor] == "\n" { line += 1 }
                    raw += plain[cursor].utf8.count
                    cursor = next
                }
            }
        }
        return delimiters
    }

    /// The UTF-8 offsets a source position covers, or nil when it falls outside the source.
    private static func byteRange(of position: AttributeScopes.FoundationAttributes.MarkdownSourcePositionAttribute.Value,
                                  lines: [Int]) -> (Int, Int)? {
        guard position.startLine > 0, position.endLine <= lines.count else { return nil }
        let offset = lines[position.startLine - 1] + position.startColumn - 1
        let end = lines[position.endLine - 1] + position.endColumn
        return offset >= 0 && end >= offset ? (offset, end) : nil
    }

    private static func scalar(endingAt offset: Int, in source: String) -> Unicode.Scalar? {
        guard offset > 0 else { return nil }
        return source.unicodeScalars[..<source.utf8.index(source.utf8.startIndex, offsetBy: offset)].last
    }

    /// An ASCII letter, digit or opening bracket before `**` is code (`f(**kwargs)`, `a**(b)`, `{**a}`),
    /// except a link label's own `[`.
    private static func opens(after scalar: Unicode.Scalar?, inLink: Bool) -> Bool {
        guard let scalar else { return true }
        switch scalar {
        case "a" ... "z", "A" ... "Z", "0" ... "9", "(", "{": return false
        case "[": return inLink
        default: return true
        }
    }

    /// The boundaries CommonMark rejects in generated replies: whitespace, punctuation or a symbol
    /// (a code span's closing backtick, `C++`) right before the closing `**`.
    private static func closes(after scalar: Unicode.Scalar?) -> Bool {
        guard let scalar else { return false }
        switch scalar.properties.generalCategory {
        case .connectorPunctuation, .dashPunctuation, .openPunctuation, .closePunctuation,
             .initialPunctuation, .finalPunctuation, .otherPunctuation,
             .mathSymbol, .currencySymbol, .modifierSymbol, .otherSymbol: return true
        default: return scalar.properties.isWhitespace
        }
    }
}
