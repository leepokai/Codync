import Foundation
import Testing
@testable import CodyncKit
@testable import CodyncUI

/// Group by computer off: one list across computers (desktop `merged-roster.test.ts`, same vectors).
private func item(_ computer: String, _ id: String, section: String? = nil, pinned: Bool = false) throws -> RosterItem {
    let sectionJSON = section.map { #","section":"\#($0)""# } ?? ""
    let bot = try JSONDecoder().decode(Bot.self, from: Data(#"{"id":"\#(id)","pinned":\#(pinned)\#(sectionJSON)}"#.utf8))
    return RosterItem(ref: BotReference(accountId: nil, computerId: computer, botId: id), bot: bot,
                      computer: Computer(id: computer, name: computer, signKey: "test"))
}

private func keys(_ items: [RosterItem]) -> [String] { items.map { MergedRoster.key($0.ref) } }

/// Each host's order as `items` has it.
private func hosts(_ items: [RosterItem]) -> (ComputerID) -> [String] {
    { computer in items.filter { $0.ref.computerId == computer }.map(\.ref.botId) }
}

@Test func mergedRosterWithNothingSavedIsComputerByComputer() throws {
    let items = try [item("A", "a1"), item("A", "a2"), item("B", "b1"), item("B", "b2")]
    #expect(keys(MergedRoster.merged(items, saved: [])) == ["A/a1", "A/a2", "B/b1", "B/b2"])
}

@Test func botDroppedAmongAnotherComputersBotsStaysThereAndNoHostOrderChanges() throws {
    let items = try [item("A", "a1"), item("A", "a2"), item("B", "b1"), item("B", "b2")]
    let list = MergedRoster.merged(items, saved: [])
    let b1 = items[2].ref
    let order = [items[0].ref, b1, items[1].ref, items[3].ref]
    let dropped = try #require(MergedRoster.dropping(b1, in: order, list: list))
    // Stored, then read back: the B bot stays between the two A bots.
    let reread = MergedRoster.merged(items, saved: MergedRoster.saved(MergedRoster.stored(dropped, over: "")))
    #expect(keys(reread) == ["A/a1", "B/b1", "A/a2", "B/b2"])
    #expect(MergedRoster.computerOrders(reread, current: hosts(items)) == ["A": ["a1", "a2"], "B": ["b1", "b2"]])
    // VoiceOver's Move up does the same.
    let moved = try #require(MergedRoster.moving(items[3].ref, by: -1, in: reread))
    #expect(keys(moved) == ["A/a1", "B/b1", "B/b2", "A/a2"])
}

/// The open list keeps its rows while a message moves a bot on its computer.
@Test func aStepPassesTheRowThatShowsNextToTheBot() throws {
    let host = try [item("A", "c"), item("A", "a"), item("A", "b")]
    let shown = [host[1].ref, host[2].ref, host[0].ref]
    #expect(try keys(#require(MergedRoster.moving(host[1].ref, by: 1, in: host, shown: shown))) == ["A/b", "A/a", "A/c"])
    #expect(MergedRoster.moving(host[1].ref, by: -1, in: host, shown: shown) == nil)
}

@Test func mergedRosterFollowsEachHostsOwnOrder() throws {
    let saved = ["A/a1", "B/b1", "A/a2", "B/b2"]
    let reordered = try [item("A", "a2"), item("A", "a1"), item("B", "b1"), item("B", "b2")]
    let merged = MergedRoster.merged(reordered, saved: saved)
    #expect(keys(merged) == ["A/a2", "B/b1", "A/a1", "B/b2"])
    #expect(MergedRoster.computerOrders(merged, current: hosts(reordered))["A"] == ["a2", "a1"])
}

@Test func newBotsFollowTheirComputerAndGoneOnesLeaveNoSlot() throws {
    let saved = ["B/b1", "A/a1", "A/gone", "B/b2"]
    let now = try [item("A", "a1"), item("A", "a3"), item("B", "b1"), item("B", "b2"), item("C", "c1")]
    #expect(keys(MergedRoster.merged(now, saved: saved)) == ["B/b1", "A/a1", "A/a3", "B/b2", "C/c1"])
}

@Test func mergedDropMovesOnlyAmongPeersAndNeedsThemAll() throws {
    let items = try [item("A", "a1", section: "Work"), item("A", "a2"), item("B", "b1", section: "Work")]
    // b1 dropped above a1 in the same-named section on another computer.
    let dropped = try #require(MergedRoster.dropping(items[2].ref, in: [items[2].ref, items[0].ref], list: items))
    #expect(keys(dropped) == ["B/b1", "A/a2", "A/a1"])
    // A peer missing from the screen (search, a folded section): nothing moves.
    #expect(MergedRoster.dropping(items[2].ref, in: [items[2].ref], list: items) == nil)
}

/// Group by status (desktop `keepPlaces`): a drag moves a bot only among its status group's places in the user's
/// order, so the groups never reach the order kept.
@Test func groupedByStatusADragStaysInItsGroupAndKeepsTheUsersOrder() throws {
    func bot(_ id: String, _ status: String = "idle") throws -> RosterItem {
        let bot = try JSONDecoder().decode(Bot.self, from: Data(#"{"id":"\#(id)","status":"\#(status)"}"#.utf8))
        return RosterItem(ref: BotReference(accountId: nil, computerId: "A", botId: id), bot: bot, computer: Computer(id: "A", name: "A", signKey: "test"))
    }
    // The user's order i1 w i2 n, shown as n | w | i1 i2; i2 dragged above i1.
    let manual = try [bot("i1"), bot("w", "working"), bot("i2"), bot("n", "needsYou")]
    let shown = [manual[3], manual[1], manual[2], manual[0]].map(\.ref)
    let dropped = try #require(MergedRoster.dropping(manual[2].ref, in: shown, list: manual, byStatus: { $0.bot.statusGroup }))
    #expect(keys(dropped) == ["A/i2", "A/w", "A/i1", "A/n"])
    // Off, the statuses shown would become the order.
    #expect(try keys(#require(MergedRoster.dropping(manual[2].ref, in: shown, list: manual))) == ["A/n", "A/w", "A/i2", "A/i1"])
    // VoiceOver's Move up passes only its own group's bots.
    #expect(try keys(#require(MergedRoster.moving(manual[2].ref, by: -1, in: manual, byStatus: { $0.bot.statusGroup }))) == ["A/i2", "A/w", "A/i1", "A/n"])
    #expect(MergedRoster.moving(manual[1].ref, by: -1, in: manual, byStatus: { $0.bot.statusGroup }) == nil)
}

/// Each host sorts its pinned bots first: a drop that left the pins' slots among the rest's would spring back.
@Test func pinnedBotsOfEveryComputerStayOnTopAndADropBelowThemHolds() throws {
    let items = try [item("A", "a1", pinned: true), item("A", "a2"), item("B", "b1", pinned: true), item("B", "b2")]
    let list = MergedRoster.merged(items, saved: [])
    #expect(keys(list) == ["A/a1", "B/b1", "A/a2", "B/b2"])
    let dropped = try #require(MergedRoster.dropping(items[3].ref, in: [items[0].ref, items[2].ref, items[3].ref, items[1].ref], list: list))
    #expect(keys(dropped) == ["A/a1", "B/b1", "B/b2", "A/a2"])
    #expect(MergedRoster.holds(dropped))
    #expect(!MergedRoster.holds([items[0], items[3], items[1], items[2]])) // A pattern across the bands springs back.
    #expect(MergedRoster.computerOrders(dropped, current: hosts(items)) == ["A": ["a1", "a2"], "B": ["b1", "b2"]])
    #expect(keys(MergedRoster.merged(items, saved: MergedRoster.saved(MergedRoster.stored(dropped, over: "")))) == keys(dropped))
    // Only B pins: its unpinned bot moves up past one of A's.
    let onlyB = try [item("A", "a1"), item("A", "a2"), item("B", "b1", pinned: true), item("B", "b2")]
    let top = try #require(MergedRoster.moving(onlyB[3].ref, by: -1, in: MergedRoster.merged(onlyB, saved: [])))
    #expect(keys(top) == ["B/b1", "A/a1", "B/b2", "A/a2"])
    #expect(MergedRoster.holds(top))
}

@Test func sameNamedSectionsAcrossComputersMoveTogether() throws {
    let items = try [item("A", "w1", section: "Work"), item("A", "w2", section: "Work"), item("B", "v1", section: "Work"), item("B", "v2")]
    let list = MergedRoster.merged(items, saved: [])
    let moved = try #require(MergedRoster.moving(items[2].ref, by: -1, in: list))
    #expect(keys(moved) == ["A/w1", "B/v1", "A/w2", "B/v2"])
    #expect(MergedRoster.holds(moved))
}

@Test func aDragWhileAComputerIsFilteredOutKeepsItsSlots() throws {
    let shown = try [item("A", "a1"), item("A", "a2"), item("B", "b1")]
    let stored = MergedRoster.stored(shown, over: ["A/a1", "C/c1", "B/b1", "C/c2", "A/a2"].joined(separator: "\n"))
    #expect(MergedRoster.saved(stored) == ["A/a1", "C/c1", "A/a2", "C/c2", "B/b1"])
}

/// A drag group is a band and a section: one computer's order changing elsewhere doesn't flip another group's interleaving.
@Test func aHostReorderingItsBotsInAnotherSectionKeepsTheOrderDraggedInThisOne() throws {
    let before = try [item("A", "a1"), item("A", "a2", section: "X"), item("B", "b4"), item("B", "b2", section: "X"), item("B", "b1")]
    let saved = ["A/a1", "B/b4", "B/b2", "A/a2", "B/b1"]
    let section = { (items: [RosterItem]) in keys(MergedRoster.merged(items, saved: saved).filter { $0.bot.section == "X" }) }
    #expect(section(before) == ["B/b2", "A/a2"])
    #expect(try section([item("A", "a1"), item("A", "a2", section: "X"), item("B", "b1"), item("B", "b4"), item("B", "b2", section: "X")]) == ["B/b2", "A/a2"])
}

/// A drop in one section tells each host only that section's new order, in the places its bots have there.
@Test func aMergedDropKeepsEachHostsOtherBotsInPlace() throws {
    let work = try [item("A", "w1", section: "Work"), item("A", "a1"), item("A", "w2", section: "Work"),
                    item("B", "v1", section: "Work"), item("B", "v2", section: "Work")]
    let list = MergedRoster.merged(work, saved: [])
    let dropped = try #require(MergedRoster.moving(work[4].ref, by: -1, in: list))
    #expect(keys(dropped) == ["A/w1", "A/w2", "B/v2", "B/v1", "A/a1"])
    let orders = MergedRoster.computerOrders(dropped, current: hosts(work))
    #expect(orders == ["A": ["w1", "a1", "w2"], "B": ["v2", "v1"]])
    #expect(MergedRoster.holds(dropped))
    // The hosts took it: the list reads back as dropped.
    let synced = try ["A", "B"].flatMap { computer in try orders[computer, default: []].map { id in try #require(work.first { $0.ref.computerId == computer && $0.ref.botId == id }) } }
    #expect(keys(MergedRoster.merged(synced, saved: MergedRoster.saved(MergedRoster.stored(dropped, over: "")))) == keys(dropped))
}

/// The open list: a bot that finished since stands under its old heading, which counts it, and moves among the rows there.
@Test func aBotWhoseStatusChangedStaysWithTheRowsOfItsHeading() throws {
    func bot(_ id: String, _ status: String = "idle") throws -> RosterItem {
        let bot = try JSONDecoder().decode(Bot.self, from: Data(#"{"id":"\#(id)","status":"\#(status)"}"#.utf8))
        return RosterItem(ref: BotReference(accountId: nil, computerId: "A", botId: id), bot: bot, computer: Computer(id: "A", name: "A", signKey: "test"))
    }
    func headings(_ items: [RosterItem], _ held: HeldStatuses) -> [String] {
        RosterSection.lines(items, folded: [], byStatus: held.group(of:)) { $0.bot }.compactMap {
            if case let .status(group, count) = $0 { "\(group) \(count)" } else { nil }
        }
    }
    var held = HeldStatuses()
    try held.hold([bot("a", "working"), bot("b", "working"), bot("c")])
    let now = try [bot("a"), bot("b", "working"), bot("c")]
    #expect(headings(now, held) == ["working 2", "rest 1"])
    #expect(try keys(#require(MergedRoster.moving(now[0].ref, by: 1, in: now, byStatus: held.group(of:)))) == ["A/b", "A/a", "A/c"])
    #expect(try keys(#require(MergedRoster.dropping(now[0].ref, in: [now[1].ref, now[0].ref, now[2].ref], list: now, byStatus: held.group(of:)))) == ["A/b", "A/a", "A/c"])
    // Held again after that move, it still stands there; a bot that came takes the group of its status.
    try held.hold(now + [bot("d", "working")])
    #expect(try headings(now + [bot("d", "working")], held) == ["working 3", "rest 1"])
    held.release()
    #expect(headings(now, held) == ["working 1", "rest 2"])
}
