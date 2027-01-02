import Foundation
import Testing
@testable import CodyncKit
@testable import CodyncUI

@Test func sectionOrderPersistsPerComputerAndKeepsRenamesInPlace() {
    var order = RosterSectionOrder(data: Data())
    order.set(["", "Work", "Home"], on: "mac")
    order.set(["Home", "Work", ""], on: "other")
    order.rename("Work", to: "Work", on: "mac")
    order = RosterSectionOrder(data: order.data)
    #expect(order.saved(on: "mac") == ["", "Work", "Home"])
    #expect(order.saved(on: "other") == ["Home", "Work", ""])
    order.rename("Work", to: "Play", on: "mac")
    #expect(order.saved(on: "mac") == ["", "Play", "Home"])
    order.rename("Play", to: "Home", on: "mac")
    #expect(order.saved(on: "mac") == ["", "Home"])
}

@Test func sectionsMoveAcrossBotsWithoutMovingPinnedBots() throws {
    let bots = try [#"{"id":"pin","pinned":true}"#, #"{"id":"a","section":"Work"}"#, #"{"id":"b","section":"Work"}"#, #"{"id":"loose"}"#]
        .map { try JSONDecoder().decode(Bot.self, from: Data($0.utf8)) }
    func shown(_ names: [String], folded: Set<String> = []) -> [String] {
        RosterSection.lines(bots, folded: folded, order: names) { $0 }.compactMap {
            if case let .bot(bot) = $0 { bot.id } else { nil }
        }
    }
    #expect(shown(["", "Work"]) == ["pin", "loose", "a", "b"])
    #expect(shown(["Work", ""]) == ["pin", "a", "b", "loose"])
    #expect(shown(["", "Work"], folded: ["Work"]) == ["pin", "loose"])
    // A view of every bot (all bots' work) keeps that order, and lists the bots of a folded section too.
    #expect(RosterSection.onScreen(bots, order: ["Work", ""]) { $0 }.map(\.id) == ["pin", "a", "b", "loose"])
    #expect(RosterSection.onScreen(bots, order: ["", "Work"]) { $0 }.map(\.id) == ["pin", "loose", "a", "b"])
    #expect(RosterSection.onScreen(bots) { $0 }.map(\.id) == shown([]))
}

@Test func searchFindsBotsByNameInTheListsOrderFoldedSectionsIncluded() throws {
    let bots = try [#"{"id":"a","name":"Alpha","section":"Work"}"#, #"{"id":"b","name":"Beta"}"#, #"{"id":"g","name":"Gamma","section":"Work"}"#]
        .map { try JSONDecoder().decode(Bot.self, from: Data($0.utf8)) }
    #expect(RosterSection.onScreen(bots, order: ["", "Work"], matching: "ma") { $0 }.map(\.id) == ["g"])
    #expect(RosterSection.onScreen(bots, order: ["Work", ""], matching: "A") { $0 }.map(\.id) == ["a", "g", "b"])
    #expect(RosterSection.onScreen(bots, matching: "zeta") { $0 }.isEmpty)
}

@Test func mergingIntoANewGroupKeepsItsDisplayedPosition() {
    var order = RosterSectionOrder(data: Data())
    order.set(["Work", ""], on: "mac")
    let displayed = ComputerOrder(ids: order.saved(on: "mac")).orderedIDs(["Home", "Work", ""])
    order.set(displayed, on: "mac")
    order.rename("Work", to: "Home", on: "mac")
    #expect(order.saved(on: "mac") == ["", "Home"])
}

@Test func groupByStatusStandsTheBotsInNoSectionByStatusGroupEachInItsOrderWhilePinsAndSectionsStay() throws {
    let bots = try [#"{"id":"idle1"}"#, #"{"id":"pin","status":"needsYou","pinned":true}"#, #"{"id":"work","status":"working"}"#,
                    #"{"id":"sec","status":"needsYou","section":"Work"}"#, #"{"id":"asks","status":"needsYou"}"#,
                    #"{"id":"new","dot":"unread"}"#, #"{"id":"idle2"}"#]
        .map { try JSONDecoder().decode(Bot.self, from: Data($0.utf8)) }
    let lines = RosterSection.lines(bots, folded: [], byStatus: { $0.statusGroup }) { $0 }.map { line in
        switch line {
        case let .header(section): "[\(section.name)]"
        case .label: "[Bots]"
        case let .status(group, count): "\(group.rawValue) \(count)"
        case let .bot(bot): bot.id
        }
    }
    #expect(lines == ["pin", "[Work]", "sec", "[Bots]", "needsYou 1", "asks", "unread 1", "new", "working 1", "work", "rest 2", "idle1", "idle2"])
    // Off: the roster's order, no headings.
    #expect(RosterSection.lines(bots, folded: [], byStatus: nil) { $0 }.filter { if case .status = $0 { true } else { false } }.isEmpty)
}
