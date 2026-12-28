import CoreGraphics
import Testing
@testable import CodyncUI

@Suite struct RowDragTests {
    private let heights: [String: CGFloat] = ["a": 40, "b": 40, "c": 60]

    @Test func aHeldRowTradesPlacesOnlyPastItsNeighborsMiddle() {
        var drag = RowDrag(order: ["a", "b", "c"], held: "a", heights: heights, spacing: 10)
        let traded1 = drag.move(to: 20)
        #expect(!traded1)
        #expect(drag.order == ["a", "b", "c"])
        #expect(drag.offset == 20)
        let traded2 = drag.move(to: 30)
        #expect(traded2)
        #expect(drag.order == ["b", "a", "c"])
        // Still under the finger: its new place is 50 further down.
        #expect(drag.offset == -20)
    }

    @Test func aFastDragPassesMoreThanOneRow() {
        var drag = RowDrag(order: ["a", "b", "c"], held: "c", heights: heights, spacing: 10)
        let traded3 = drag.move(to: -100)
        #expect(traded3)
        #expect(drag.order == ["c", "a", "b"])
        #expect(drag.offset == 0)
    }

    @Test func aRowAtTheEndStaysThere() {
        var drag = RowDrag(order: ["a", "b"], held: "a", heights: heights, spacing: 10)
        let traded4 = drag.move(to: -200)
        #expect(!traded4)
        #expect(drag.order == ["a", "b"])
    }
}
