import SwiftUI

/// Lays its views out in rows that wrap when the width runs out.
struct WrapLayout: Layout {
    /// How items are shared between rows and where a row starts.
    enum Fill {
        /// Rows split evenly and centered (8 shapes are two rows of 4, not 7 and 1): avatars, swatches, member tiles.
        // ponytail: even split assumes same-width items; mixed widths could overflow a row.
        case balanced
        /// Each row filled before the next starts, from the leading edge: chips of different widths.
        case greedy
    }

    var spacing: CGFloat
    var fill: Fill = .balanced

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let rows = rows(subviews, width: proposal.width ?? .infinity)
        let height = rows.map(\.height).reduce(0, +) + spacing * CGFloat(max(rows.count - 1, 0))
        return CGSize(width: rows.map(\.width).max() ?? 0, height: height)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        var y = bounds.minY
        for row in rows(subviews, width: bounds.width) {
            var x = fill == .balanced ? bounds.midX - row.width / 2 : bounds.minX
            for i in row.items {
                let size = row.sizes[i]
                subviews[i].place(at: CGPoint(x: x, y: y + (row.height - size.height) / 2), proposal: .unspecified)
                x += size.width + spacing
            }
            y += row.height + spacing
        }
    }

    private struct Row {
        var items: Range<Int>
        var sizes: ArraySlice<CGSize>
        var width: CGFloat
        var height: CGFloat
    }

    private func rows(_ subviews: Subviews, width: CGFloat) -> [Row] {
        let sizes = subviews.map { $0.sizeThatFits(.unspecified) }
        let widths = sizes.map(\.width)
        let lines = fill == .balanced
            ? Self.split(widths, spacing: spacing, width: width)
            : Self.lines(widths, spacing: spacing, width: width)
        return lines.map { items in
            Row(items: items, sizes: sizes[items],
                width: sizes[items].map(\.width).reduce(0, +) + spacing * CGFloat(items.count - 1),
                height: sizes[items].map(\.height).max() ?? 0)
        }
    }

    /// Each row's items, filled greedily; an item wider than the whole width gets a row of its own.
    static func lines(_ widths: [CGFloat], spacing: CGFloat, width: CGFloat) -> [Range<Int>] {
        var lines: [Range<Int>] = []
        var start = 0
        var used: CGFloat = 0
        for (i, w) in widths.enumerated() {
            if i > start, used + spacing + w > width {
                lines.append(start..<i)
                start = i
                used = w
            } else {
                used += (i > start ? spacing : 0) + w
            }
        }
        if start < widths.count { lines.append(start..<widths.count) }
        return lines
    }

    /// Each row's items: as many rows as a greedy fill needs, the items shared out evenly between them.
    static func split(_ widths: [CGFloat], spacing: CGFloat, width: CGFloat) -> [Range<Int>] {
        let count = lines(widths, spacing: spacing, width: width).count
        guard count > 0 else { return [] }
        let perRow = (widths.count + count - 1) / count
        return stride(from: 0, to: widths.count, by: perRow).map { $0..<min($0 + perRow, widths.count) }
    }
}
