import CodyncKit
import SwiftUI

/// The rows of a list that a finger is about to pick from, kept in their places: while the list is open, what only moves a
/// row (a new message, another status) shows at its next opening, or the finger lands on the row that slid under it.
/// `Arrangement`: which rows there are and how the user has them laid out; those changes show at once.
public struct HeldRows<Rows: PlacedRows, Arrangement: Equatable> {
    private var rows: Rows?
    private var arrangement: Arrangement?

    public init() {}

    /// From here on the rows stand as they do in `rows`, as long as they are arranged this way.
    public mutating func hold(_ rows: Rows, as arrangement: Arrangement) {
        self.rows = rows
        self.arrangement = arrangement
    }

    /// From here on they stand where they are at the moment.
    public mutating func release() { self = HeldRows() }

    /// `now` in the places its rows were held in, each as it is now.
    public func inPlace(_ now: Rows, as arrangement: Arrangement) -> Rows {
        guard let rows, arrangement == self.arrangement else { return now }
        return now.inPlaces(of: rows)
    }
}

public extension View {
    /// Lets the rows of a list that stays on the screen catch up (`hold`) whenever nobody has touched the app for 10 seconds.
    func catchesUp(while isShown: Bool, after rest: TimeInterval = 10, _ hold: @escaping () -> Void) -> some View {
        modifier(CatchesUp(isShown: isShown, rest: rest, hold: hold))
    }
}

private struct CatchesUp: ViewModifier {
    let isShown: Bool
    let rest: TimeInterval
    let hold: () -> Void
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    /// Goes up each time nobody touched the app for that long.
    @State private var rests = 0

    func body(content: Content) -> some View {
        content
            .task(id: isShown) {
                while isShown, await Touches.rested(for: rest) { rests += 1 }
            }
            // Out here: the task keeps the `hold` it began with, and that one the rows the list was handed by then.
            .onChange(of: rests) { withAnimation(Motion.reduced(Motion.layout, reduceMotion), hold) }
    }
}

/// Rows that can stand where an earlier copy of them does.
public protocol PlacedRows {
    func inPlaces(of held: Self) -> Self
}

extension Array: PlacedRows where Element: Identifiable {
    public func inPlaces(of held: Self) -> Self {
        let now = Dictionary(map { ($0.id, $0) }) { first, _ in first }
        return held.map { now[$0.id] ?? $0 }
    }
}

extension ThreadSections: PlacedRows {}
