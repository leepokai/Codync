import Foundation

/// The fallback rows' ids beside the draft's steps, one per step in the same order. Another device's save or the form's
/// reset can change the steps before the rows catch up (`FallbackList`'s `onChange`), so an edit made on rows that no
/// longer match the steps does nothing.
struct FallbackRowOrder<Step> {
    var ids: [UUID]
    var steps: [Step]

    /// Row `id` and its step gone; nil when the rows don't match the steps or have no such row.
    func removing(_ id: UUID) -> Self? {
        guard ids.count == steps.count, let at = ids.firstIndex(of: id) else { return nil }
        var next = self
        next.ids.remove(at: at)
        next.steps.remove(at: at)
        return next
    }

    /// The rows in `order` with their steps; nil when the rows don't match the steps or `order` isn't these rows moved.
    func reordered(_ order: [UUID]) -> Self? {
        let from = order.compactMap { ids.firstIndex(of: $0) }
        guard ids.count == steps.count, from.count == ids.count, Set(from).count == from.count else { return nil }
        return Self(ids: order, steps: from.map { steps[$0] })
    }
}
