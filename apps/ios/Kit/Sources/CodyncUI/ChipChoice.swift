import CodyncKit
import SwiftUI

/// Picks one of a few short values shown all at once, as chips that wrap onto more lines when the width runs out
/// (a routine's Repeat and weekday): the chosen one on a filled capsule. The desktop's `ChipChoice`.
public struct ChipChoice<ID: Hashable>: View {
    @Binding var selection: ID
    let options: [(id: ID, label: String)]
    @Namespace private var chip
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    public init(selection: Binding<ID>, options: [(id: ID, label: String)]) {
        _selection = selection
        self.options = options
    }

    public var body: some View {
        FlowLayout(spacing: 6) {
            ForEach(options, id: \.id) { option in
                let on = option.id == selection
                Button {
                    withAnimation(Motion.reduced(Motion.morph, reduceMotion)) { selection = option.id }
                } label: {
                    Text(L10n.tr(option.label))
                        .font(.subheadline.weight(on ? .medium : .regular))
                        .foregroundStyle(on ? Palette.text : Palette.secondary)
                        .lineLimit(1)
                        .padding(.horizontal, 12)
                        .padding(.vertical, 7)
                        .background {
                            if on { Capsule().fill(Palette.bubbleUser).matchedGeometryEffect(id: "chip", in: chip) }
                        }
                        .contentShape(Capsule())
                }
                .buttonStyle(.plain)
                .accessibilityAddTraits(on ? .isSelected : [])
            }
        }
    }
}

/// Lays its views out left to right, starting a new line when the next one doesn't fit.
struct FlowLayout: Layout {
    var spacing: CGFloat

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let sizes = subviews.map { $0.sizeThatFits(.unspecified) }
        let lines = Self.lines(sizes.map(\.width), spacing: spacing, width: proposal.width ?? .infinity)
        let heights = lines.map { line in sizes[line].map(\.height).max() ?? 0 }
        let widths = lines.map { line in sizes[line].map(\.width).reduce(0, +) + spacing * CGFloat(line.count - 1) }
        return CGSize(width: widths.max() ?? 0, height: heights.reduce(0, +) + spacing * CGFloat(max(lines.count - 1, 0)))
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        let sizes = subviews.map { $0.sizeThatFits(.unspecified) }
        var y = bounds.minY
        for line in Self.lines(sizes.map(\.width), spacing: spacing, width: bounds.width) {
            let height = sizes[line].map(\.height).max() ?? 0
            var x = bounds.minX
            for i in line {
                subviews[i].place(at: CGPoint(x: x, y: y + (height - sizes[i].height) / 2), proposal: .unspecified)
                x += sizes[i].width + spacing
            }
            y += height + spacing
        }
    }

    /// Each line's items, filled greedily; an item wider than the whole width gets a line of its own.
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
}
