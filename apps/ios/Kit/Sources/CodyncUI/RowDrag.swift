import CoreGraphics

/// A row held and dragged among the others of a short list: where it's drawn, and the order it makes. It trades places
/// with a neighbor once it's past that neighbor's middle.
struct RowDrag<ID: Hashable>: Equatable {
    private(set) var order: [ID]
    let held: ID
    /// Each row's height, and the space between two.
    let heights: [ID: CGFloat]
    let spacing: CGFloat
    /// Where the held row's place began when it was lifted.
    private var from: CGFloat = 0
    private var travel: CGFloat = 0

    init(order: [ID], held: ID, heights: [ID: CGFloat], spacing: CGFloat) {
        self.order = order
        self.held = held
        self.heights = heights
        self.spacing = spacing
        from = top(of: held)
    }

    /// Where row `id`'s place begins, in the order now.
    func top(of id: ID) -> CGFloat {
        order.prefix { $0 != id }.reduce(0) { $0 + (heights[$1] ?? 0) + spacing }
    }

    /// How far the held row is drawn from its place: under the finger.
    var offset: CGFloat { from + travel - top(of: held) }

    /// The finger moved `travel` from where it lifted the row; true when that made it trade places.
    mutating func move(to travel: CGFloat) -> Bool {
        self.travel = travel
        var traded = false
        while let at = order.firstIndex(of: held) {
            let next = at + (offset > 0 ? 1 : -1)
            guard order.indices.contains(next), let height = heights[order[next]], abs(offset) > (height + spacing) / 2 else { break }
            order.swapAt(at, next)
            traded = true
        }
        return traded
    }
}
