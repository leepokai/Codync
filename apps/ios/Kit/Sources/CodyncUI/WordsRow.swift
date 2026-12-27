import CodyncKit
import SwiftUI

/// Words with a value or a control at the end of their row: `beside` stands next to them while they keep the room to be
/// read, else under them (docs/design/visual-language/text-that-fits.md). Android `WordsRow`, the desktop's
/// `grow="words"`.
public struct WordsRow<Words: View, Beside: View>: View {
    private let gap: CGFloat
    private let words: Words
    private let beside: Beside
    /// The width the words keep, 8 ems of their text: under it a sentence runs down a column of single words.
    @ScaledMetric(relativeTo: .body) private var least = 8 * 17.0

    public init(spacing: CGFloat = Space.s12, @ViewBuilder words: () -> Words, @ViewBuilder beside: () -> Beside) {
        gap = spacing
        self.words = words()
        self.beside = beside()
    }

    public var body: some View {
        WordsAndBeside(gap: gap, least: least) {
            VStack(alignment: .leading, spacing: Space.s2) { words }
            HStack(spacing: gap) { beside }
        }
    }
}

/// `WordsRow`'s two parts, side by side or one under the other.
private struct WordsAndBeside: Layout {
    let gap: CGFloat
    let least: CGFloat

    private struct Plan {
        var stacked = false
        /// The width each part is offered; nil: as wide as it likes.
        var words: CGFloat?
        var beside: CGFloat?
    }

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let plan = plan(proposal.width, subviews)
        let words = subviews[0].sizeThatFits(ProposedViewSize(width: plan.words, height: nil))
        let beside = subviews[1].sizeThatFits(ProposedViewSize(width: plan.beside, height: nil))
        let between = beside.width == 0 ? 0 : (plan.stacked ? Space.s8 : gap)
        let needed = plan.stacked ? max(words.width, beside.width) : words.width + between + beside.width
        return CGSize(width: max(proposal.width ?? 0, needed),
                      height: plan.stacked ? words.height + between + beside.height : max(words.height, beside.height))
    }

    func placeSubviews(in bounds: CGRect, proposal _: ProposedViewSize, subviews: Subviews, cache _: inout ()) {
        let plan = plan(bounds.width, subviews)
        let words = ProposedViewSize(width: plan.words, height: nil)
        let beside = ProposedViewSize(width: plan.beside, height: nil)
        if plan.stacked {
            subviews[0].place(at: bounds.origin, proposal: words)
            subviews[1].place(at: CGPoint(x: bounds.minX, y: bounds.maxY), anchor: .bottomLeading, proposal: beside)
        } else {
            subviews[0].place(at: CGPoint(x: bounds.minX, y: bounds.midY), anchor: .leading, proposal: words)
            subviews[1].place(at: CGPoint(x: bounds.maxX, y: bounds.midY), anchor: .trailing, proposal: beside)
        }
    }

    private func plan(_ width: CGFloat?, _ subviews: Subviews) -> Plan {
        guard let width else { return Plan() }
        let end = min(subviews[1].sizeThatFits(.unspecified).width, width)
        let left = end == 0 ? width : width - end - gap
        guard left >= least || subviews[0].sizeThatFits(.unspecified).width <= left else {
            return Plan(stacked: true, words: width, beside: width)
        }
        return Plan(words: left, beside: end)
    }
}
