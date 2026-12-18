import Foundation
import Testing
@testable import CodyncUI

private let (a, b, c) = (UUID(), UUID(), UUID())

@Test func removingARowTakesItsStepWithIt() {
    let order = FallbackRowOrder(ids: [a, b, c], steps: ["opus", "sonnet", "codex"])
    let next = order.removing(b)
    #expect(next?.ids == [a, c])
    #expect(next?.steps == ["opus", "codex"])
}

@Test func reorderingMovesTheStepsWithTheirRows() {
    let order = FallbackRowOrder(ids: [a, b, c], steps: ["opus", "sonnet", "codex"])
    let next = order.reordered([c, a, b])
    #expect(next?.ids == [c, a, b])
    #expect(next?.steps == ["codex", "opus", "sonnet"])
}

/// Another device's save took a step away before the rows caught up: the trash on the old last row does nothing
/// instead of removing past the end of the steps.
@Test func removingDoesNothingOnceTheStepsChangedElsewhere() {
    let order = FallbackRowOrder(ids: [a, b, c], steps: ["opus", "sonnet"])
    #expect(order.removing(c) == nil)
    #expect(order.removing(a) == nil)
}

/// A drag let go over rows the draft no longer matches leaves the steps as the draft has them.
@Test func reorderingDoesNothingOnceTheStepsChangedElsewhere() {
    #expect(FallbackRowOrder(ids: [a, b, c], steps: ["opus", "sonnet"]).reordered([c, b, a]) == nil)
    #expect(FallbackRowOrder(ids: [a, b], steps: ["opus", "sonnet"]).reordered([b, c]) == nil)
    #expect(FallbackRowOrder(ids: [a, b], steps: ["opus", "sonnet"]).reordered([b, b]) == nil)
}

