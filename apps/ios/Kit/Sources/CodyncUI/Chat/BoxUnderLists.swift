import CodyncKit
import SwiftUI

/// A message box, the last of these views, under the lists that show over it: the messages that wait, what a `/` or an `@` offers.
/// Short of room (docs/guides/composer.md#on-a-small-phone) they share it evenly and one that needs less leaves the rest to the
/// others, as in a stack. Unlike a stack's, the box's share is never less than the line being typed and its buttons, which with
/// large text take more than half of a small phone's.
struct BoxUnderLists: Layout {
    private let spacing = Space.s6

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache _: inout ()) -> CGSize {
        let sizes = shares(of: proposal, subviews).map(\.size)
        let height = sizes.map(\.height).reduce(0, +) + spacing * CGFloat(max(0, sizes.count - 1))
        return CGSize(width: sizes.map(\.width).max() ?? 0, height: min(height, proposal.height ?? .infinity))
    }

    /// From the box up: what doesn't fit at all goes on over the page, never under the keyboard.
    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache _: inout ()) {
        var end = bounds.maxY
        for (view, share) in zip(subviews, shares(of: proposal, subviews)).reversed() {
            view.place(at: CGPoint(x: bounds.minX, y: end), anchor: .bottomLeading, proposal: share.offer)
            end -= share.size.height + spacing
        }
    }

    /// What a view is offered, and what it takes of that.
    private struct Share {
        let offer: ProposedViewSize
        let size: CGSize
    }

    private func shares(of proposal: ProposedViewSize, _ views: Subviews) -> [Share] {
        func share(_ view: LayoutSubview, in room: CGFloat?) -> Share {
            let offer = ProposedViewSize(width: proposal.width, height: room.map { max(0, $0) })
            return Share(offer: offer, size: view.sizeThatFits(offer))
        }
        guard let room = proposal.height, let box = views.last else { return views.map { share($0, in: nil) } }
        var left = room - spacing * CGFloat(views.count - 1)
        let own = share(box, in: left / CGFloat(views.count)).size.height
        left -= own
        let lists = views.dropLast().enumerated().map { index, list in
            let taken = share(list, in: left / CGFloat(views.count - 1 - index))
            left -= taken.size.height
            return taken
        }
        return lists + [share(box, in: own + left)]
    }
}
