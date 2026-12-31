@testable import CodyncUI
import Testing

/// A list open under a finger keeps its rows in their places.
struct HeldRowsTests {
    private struct Row: Identifiable, Equatable {
        let id: String
        var line = ""
    }

    @Test func aNewMessageChangesARowButNotItsPlace() {
        var held = HeldRows<[Row], Int>()
        held.hold([Row(id: "a"), Row(id: "b"), Row(id: "c")], as: 1)
        // "c" got a message, which puts it first in the list's own order.
        let now = [Row(id: "c", line: "Working…"), Row(id: "a"), Row(id: "b")]
        #expect(held.inPlace(now, as: 1) == [Row(id: "a"), Row(id: "b"), Row(id: "c", line: "Working…")])
        // The next opening shows the new order.
        held.hold(now, as: 1)
        #expect(held.inPlace(now, as: 1).map(\.id) == ["c", "a", "b"])
    }

    @Test func whatTheUserArrangesShowsAtOnce() {
        var held = HeldRows<[Row], Int>()
        held.hold([Row(id: "a"), Row(id: "b")], as: 1)
        // A pin, a fold, a filter, or a bot that came or went.
        #expect(held.inPlace([Row(id: "b"), Row(id: "a")], as: 2).map(\.id) == ["b", "a"])
        #expect(held.inPlace([Row(id: "a")], as: 3).map(\.id) == ["a"])
    }

    @Test func aHeadingThatIsGoneKeepsItsRoomUntilTheNextOpening() {
        var held = HeldRows<[Row], Int>()
        held.hold([Row(id: "working"), Row(id: "a"), Row(id: "idle"), Row(id: "b")], as: 1)
        // "a" is done, so nothing works any more: its row stays where the finger expects it.
        #expect(held.inPlace([Row(id: "idle"), Row(id: "a", line: ""), Row(id: "b")], as: 1).map(\.id) == ["working", "a", "idle", "b"])
    }

    @Test func aClosedListIsNotHeld() {
        var held = HeldRows<[Row], Int>()
        let now = [Row(id: "b"), Row(id: "a")]
        #expect(held.inPlace(now, as: 1) == now)
        held.hold([Row(id: "a"), Row(id: "b")], as: 1)
        held.release()
        #expect(held.inPlace(now, as: 1) == now)
    }
}
