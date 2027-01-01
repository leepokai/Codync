@testable import CodyncUI
import SwiftUI
import Testing
import UIKit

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

    @Observable final class Roster {
        var names = ["a", "b"]
        @ObservationIgnored var shown: [String] = []
    }

    private struct Page: View {
        let roster: Roster

        var body: some View { Listed(rows: roster.names.map { Row(id: $0) }) { roster.shown = $0 } }
    }

    /// It is handed its rows, as the thread list is.
    private struct Listed: View {
        let rows: [Row]
        let shows: ([String]) -> Void
        @State private var held = HeldRows<[Row], Int>()

        var body: some View {
            let names = held.inPlace(rows, as: 1).map(\.id)
            Text(verbatim: names.joined())
                .onChange(of: names, initial: true) { shows(names) }
                .onAppear { hold() }
                .catchesUp(while: true, after: 0.1) { hold() }
        }

        private func hold() { held.hold(rows, as: 1) }
    }

    /// Nobody closes the list beside an iPad's page: a new thread never showed in it while it held the rows it began with.
    @MainActor @Test func aListThatStaysOnTheScreenCatchesUpWithTheRowsItHasByThen() async {
        let roster = Roster()
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 354, height: 700))
        window.rootViewController = UIHostingController(rootView: Page(roster: roster))
        window.isHidden = false
        defer { window.isHidden = true }

        #expect(await until { roster.shown == ["a", "b"] })
        roster.names = ["b", "a"]
        #expect(await until(5) { roster.shown == ["b", "a"] })
    }
}
