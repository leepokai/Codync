import SwiftUI

/// Takes its content's own height, at most `max` points (and what it's offered): a `frame(maxHeight:)` grows to
/// the cap whenever there's room, leaving the card half empty. A `ScrollView` inside hugs what it holds and
/// scrolls once that's taller than the cap.
public struct CappedHeight: Layout {
    let max: CGFloat

    public init(max: CGFloat) { self.max = max }

    public func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        guard let content = subviews.first else { return .zero }
        let ideal = content.sizeThatFits(ProposedViewSize(width: proposal.width, height: nil))
        return CGSize(width: ideal.width, height: min(ideal.height, max, proposal.height ?? .infinity))
    }

    public func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        subviews.first?.place(at: bounds.origin, proposal: ProposedViewSize(bounds.size))
    }
}
