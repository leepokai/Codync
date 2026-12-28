import CodyncKit
import SwiftUI

/// The iPhone's Markdown renderer for messages (`MarkdownBlocks`: tables, rules, nested lists
/// too); inline styling comes from `AttributedString(markdown:)`.
/// Equatable so a reply that didn't change skips its body.
/// Not selectable by itself: a page read on its own adds `.textSelection(.enabled)`; a chat row offers Select Text in its
/// menu, since text selectable in place roughly doubles what a row costs as it scrolls into view.
public struct MarkdownText: View, Equatable {
    let source: String
    /// The system's, outside this view's own (which counts each link by its kind).
    @Environment(\.openURL) private var openURL

    public init(_ source: String) {
        self.source = source
    }

    public var body: some View {
        let blocks = MarkdownBlocks.parse(source)
        Group {
            if blocks.contains(where: { $0.direction == .rightToLeft }) {
                BlocksReadBothWays(blocks: blocks, direction: ReadingDirection.of(source))
            } else {
                // Nothing wraps these blocks: on each one it would add to what a row costs as it scrolls into view.
                VStack(alignment: .leading, spacing: Space.s8) {
                    ForEach(Array(blocks.enumerated()), id: \.offset) { _, block in
                        MarkdownBlock(block: block)
                    }
                }
            }
        }
        .environment(\.openURL, OpenURLAction { url in
            openURL.open(url, as: MarkdownBareLinks.isBare(url, in: source) ? .bareUrl : .markdown)
            return .handled
        })
    }

    nonisolated public static func == (lhs: Self, rhs: Self) -> Bool { lhs.source == rhs.source }

    /// Underlines keep links distinct in the monochrome theme; inline code gets a soft tint.
    /// Only web and mail links stay links: a path on the computer can't open on the phone (#779).
    /// Bare web addresses link too (`MarkdownBareLinks`).
    static func inline(_ s: String) -> AttributedString {
        var text = MarkdownInline.parse(s)
        for run in text.runs {
            guard let link = run.link else { continue }
            if ["http", "https", "mailto"].contains(link.scheme?.lowercased()) {
                text[run.range].underlineStyle = .single
            } else {
                text[run.range].link = nil
            }
        }
        for run in text.runs where run.inlinePresentationIntent?.contains(.code) == true {
            text[run.range].backgroundColor = Palette.field
        }
        return text
    }
}

/// The blocks of a reply with Arabic, Hebrew or the like in it, each read its own way.
private struct BlocksReadBothWays: View {
    let blocks: [MarkdownBlocks.Block]
    /// The whole message's.
    let direction: LayoutDirection

    var body: some View {
        VStack(alignment: .leading, spacing: Space.s8) {
            ForEach(Array(blocks.enumerated()), id: \.offset) { _, block in
                let blockDirection = block.direction
                // One that reads the other way than the message takes the width, to start at its own edge.
                MarkdownBlock(block: block)
                    .frame(maxWidth: blockDirection == direction ? nil : .infinity, alignment: .leading)
                    .environment(\.layoutDirection, blockDirection)
            }
        }
        .environment(\.layoutDirection, direction)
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
            HStack(alignment: .firstTextBaseline, spacing: Space.s6) {
                Text(marker).foregroundStyle(Palette.secondary).monospacedDigit()
                Text(MarkdownText.inline(t)).foregroundStyle(Palette.text)
            }
            .font(.body)
            .padding(.leading, CGFloat(depth) * Space.s16)
        case .rule:
            Rectangle().fill(Palette.border).frame(height: 1).padding(.vertical, Space.s4)
        case let .table(header, rows):
            MarkdownTable(header: header, rows: rows)
        case let .quote(t):
            Text(MarkdownText.inline(t))
                .font(.body)
                .foregroundStyle(Palette.secondary)
                .padding(.leading, Space.s10)
                .overlay(alignment: .leading) { Rectangle().fill(Palette.border).frame(width: 3) }
        case let .code(t, _):
            ScrollView(.horizontal, showsIndicators: false) {
                Text(t)
                    .font(.system(.footnote, design: .monospaced))
                    .foregroundStyle(Palette.text)
                    .padding(Space.s10)
            }
            .background(Palette.codeBackground, in: RoundedRectangle(cornerRadius: Radius.s))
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
            Grid(alignment: .leading, horizontalSpacing: Space.s16, verticalSpacing: Space.s8) {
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
            .fixedSize() // text-fit-ok: it scrolls sideways
            .padding(.vertical, Space.s2)
        }
    }
}
