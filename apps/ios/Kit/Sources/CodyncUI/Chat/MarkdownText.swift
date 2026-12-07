import CodyncKit
import SwiftUI

/// The iPhone's Markdown renderer for messages (`MarkdownBlocks`: tables, rules, nested lists
/// too); inline styling comes from `AttributedString(markdown:)`.
/// Equatable so a reply that didn't change skips its body.
public struct MarkdownText: View, Equatable {
    let source: String

    public init(_ source: String) {
        self.source = source
    }

    public var body: some View {
        let blocks = MarkdownBlocks.parse(source)
        VStack(alignment: .leading, spacing: 8) {
            ForEach(Array(blocks.enumerated()), id: \.offset) { _, block in
                MarkdownBlock(block: block)
            }
        }
        .textSelection(.enabled)
        .trackedLinks(.markdown)
    }

    /// Underlines keep links distinct in the monochrome theme; inline code gets a soft tint.
    /// Only web and mail links stay links: a path on the computer can't open on the phone (#779).
    /// Bare `http(s)` URLs link like Markdown ones, except inside code or a link that already is one.
    static func inline(_ s: String) -> AttributedString {
        let protected = MarkdownBareLinks.protectingMarkdown(in: s)
        var text = MarkdownBareLinks.restoringMarkdown(in: MarkdownInline.parse(protected.text), base: protected.base)
        // Collected before the non-web strip below: a Markdown link's label never bare-linkifies,
        // even when its destination can't open and the link itself drops — as on the other clients.
        var blocked: [Range<AttributedString.Index>] = []
        for run in text.runs {
            if run.link != nil || run.inlinePresentationIntent?.contains(.code) == true {
                blocked.append(run.range)
            }
        }
        for run in text.runs {
            guard let link = run.link else { continue }
            if ["http", "https", "mailto"].contains(link.scheme?.lowercased()) {
                text[run.range].underlineStyle = .single
            } else {
                text[run.range].link = nil
            }
        }
        for run in text.runs where run.inlinePresentationIntent?.contains(.code) == true {
            text[run.range].backgroundColor = Palette.text.opacity(0.08)
        }
        let plain = String(text.characters)
        var plainCursor = plain.startIndex
        // An emphasis boundary is a URL boundary too: once Markdown removes `**`, the prose after
        // it would otherwise glue itself to the bare address (`**https://a.dev**正文`).
        for run in text.runs {
            let piece = String(text[run.range].characters)
            for range in MarkdownBareLinks.renderedLinks(in: piece) {
                let lowerOffset = piece.distance(from: piece.startIndex, to: range.lowerBound)
                let upperOffset = piece.distance(from: piece.startIndex, to: range.upperBound)
                guard let plainLower = plain.index(plainCursor, offsetBy: lowerOffset, limitedBy: plain.endIndex),
                      let plainUpper = plain.index(plainCursor, offsetBy: upperOffset, limitedBy: plain.endIndex),
                      let lower = AttributedString.Index(plainLower, within: text),
                      let upper = AttributedString.Index(plainUpper, within: text) else { continue }
                let linkRange = lower ..< upper
                guard !blocked.contains(where: { $0.overlaps(linkRange) }),
                      let url = URL(string: String(piece[range])) else { continue }
                text[linkRange].link = url
                text[linkRange].underlineStyle = .single
            }
            guard let next = plain.index(plainCursor, offsetBy: piece.count, limitedBy: plain.endIndex) else { break }
            plainCursor = next
        }
        return text
    }
}

/// One block of a reply.
private struct MarkdownBlock: View {
    let block: MarkdownBlocks.Block

    @ViewBuilder var body: some View {
        switch block {
        case let .paragraph(t):
            Text(MarkdownText.inline(t))
                .font(.body)
                .foregroundStyle(Palette.text)
        case let .heading(t, level):
            Text(MarkdownText.inline(t))
                .font(level == 1 ? .title3.bold() : level == 2 ? .headline : .subheadline.bold())
                .foregroundStyle(Palette.text)
        case let .bullet(t, marker, depth):
            HStack(alignment: .firstTextBaseline, spacing: 6) {
                Text(marker).foregroundStyle(Palette.secondary).monospacedDigit()
                Text(MarkdownText.inline(t)).foregroundStyle(Palette.text)
            }
            .font(.body)
            .padding(.leading, CGFloat(depth) * 16)
        case .rule:
            Rectangle().fill(Palette.border).frame(height: 1).padding(.vertical, 4)
        case let .table(header, rows):
            MarkdownTable(header: header, rows: rows)
        case let .quote(t):
            Text(MarkdownText.inline(t))
                .font(.body)
                .foregroundStyle(Palette.secondary)
                .padding(.leading, 10)
                .overlay(alignment: .leading) { Rectangle().fill(Palette.border).frame(width: 3) }
        case let .code(t, _):
            ScrollView(.horizontal, showsIndicators: false) {
                Text(t)
                    .font(.system(.footnote, design: .monospaced))
                    .foregroundStyle(Palette.text)
                    .padding(10)
            }
            .background(Palette.codeBackground, in: RoundedRectangle(cornerRadius: 8))
        }
    }
}

/// A Markdown table: a bold header and hairlines between rows, scrolling sideways when wide.
private struct MarkdownTable: View {
    let header: [String]
    let rows: [[String]]

    var body: some View {
        let columns = max(header.count, rows.map(\.count).max() ?? 0)
        ScrollView(.horizontal, showsIndicators: false) {
            Grid(alignment: .leading, horizontalSpacing: 16, verticalSpacing: 7) {
                GridRow {
                    ForEach(0 ..< columns, id: \.self) { i in
                        Text(MarkdownText.inline(i < header.count ? header[i] : "")).fontWeight(.semibold)
                    }
                }
                ForEach(Array(rows.enumerated()), id: \.offset) { _, row in
                    Rectangle().fill(Palette.border).frame(height: 1).gridCellUnsizedAxes(.horizontal)
                    GridRow {
                        ForEach(0 ..< columns, id: \.self) { i in
                            Text(MarkdownText.inline(i < row.count ? row[i] : ""))
                        }
                    }
                }
            }
            .font(.body)
            .foregroundStyle(Palette.text)
            .fixedSize()
            .padding(.vertical, 2)
        }
    }
}
