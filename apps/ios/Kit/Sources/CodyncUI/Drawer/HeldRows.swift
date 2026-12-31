import CodyncKit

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
