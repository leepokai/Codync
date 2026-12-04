import Foundation

/// Foundation handles Markdown first. Recover only literal, unescaped `**` pairs it left
/// behind at punctuation/space boundaries; never reinterpret code or an existing emphasis.
enum MarkdownInline {
    private struct Delimiter {
        let range: Range<String.Index>
        let line: Int
        let link: Int?
    }

    static func parse(_ source: String) -> AttributedString {
        guard let parsed = try? AttributedString(markdown: source, options: .init(
            interpretedSyntax: .inlineOnlyPreservingWhitespace, appliesSourcePositionAttributes: true
        )) else { return AttributedString(source) }
        let plain = String(parsed.characters)
        let delimiters = literalDelimiters(in: parsed, plain: plain, source: source)
        var pairs: [(Delimiter, Delimiter)] = []
        var opening: Delimiter?
        for delimiter in delimiters {
            if let start = opening, start.line == delimiter.line, start.link == delimiter.link {
                let content = plain[start.range.upperBound ..< delimiter.range.lowerBound]
                // These are the two boundaries CommonMark rejects in generated replies.
                if let last = content.last, last.isWhitespace || last.isPunctuation {
                    pairs.append((start, delimiter))
                    opening = nil
                    continue
                }
            }
            opening = delimiter.range.upperBound < plain.endIndex && !plain[delimiter.range.upperBound].isWhitespace
                ? delimiter : nil
        }
        var result = AttributedString()
        var cursor = plain.startIndex
        func slice(_ range: Range<String.Index>) -> AttributedString {
            guard let lower = AttributedString.Index(range.lowerBound, within: parsed),
                  let upper = AttributedString.Index(range.upperBound, within: parsed) else { return AttributedString() }
            return AttributedString(parsed[lower ..< upper])
        }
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
        result.markdownSourcePosition = nil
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
                  position.startLine > 0, position.endLine <= lines.count,
                  let lower = String.Index(run.range.lowerBound, within: plain),
                  let upper = String.Index(run.range.upperBound, within: plain) else { continue }
            let offset = lines[position.startLine - 1] + position.startColumn - 1
            let end = lines[position.endLine - 1] + position.endColumn
            // Escapes and entities change the literal's bytes. Leave those to Foundation.
            guard offset >= 0, end >= offset, end <= bytes.count,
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
                        delimiters.append(Delimiter(range: cursor ..< after, line: line,
                                                    link: run.link == nil ? nil : linkContext))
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
}
