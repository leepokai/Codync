import Foundation
import Testing
@testable import CodyncKit

/// docs/reference/fixtures/group-home.json (linked beside this file): the cases Android's and the desktop's rule run too.
private struct GroupHomeTable: Decodable, Sendable {
    /// A computer, or the same one in another state (`as`): what that leaves out is as it was.
    struct Written: Decodable, Sendable {
        let other: String?
        let name: String?
        let live, takes: Bool?
        let networks: [Network]?
        let saysNetworks: Bool

        private enum CodingKeys: String, CodingKey { case other = "as", name, live, takes, networks }

        init(from decoder: any Decoder) throws {
            let c = try decoder.container(keyedBy: CodingKeys.self)
            other = try c.decodeIfPresent(String.self, forKey: .other)
            name = try c.decodeIfPresent(String.self, forKey: .name)
            live = try c.decodeIfPresent(Bool.self, forKey: .live)
            takes = try c.decodeIfPresent(Bool.self, forKey: .takes)
            networks = try c.decodeIfPresent([Network].self, forKey: .networks)
            saysNetworks = c.contains(.networks)
        }
    }

    /// A network as far as the rule reads one; the table leaves the rest out.
    struct Network: Decodable, Sendable {
        struct Computer: Decodable, Sendable {
            struct Agent: Decodable, Sendable {
                let id: String
                let bot: String?
            }

            let name: String
            let me: Bool
            let own: Bool?
            let agents: [Agent]
        }

        let key, name, computer: String
        let computers: [Computer]

        var view: NetworkView.Network {
            .init(id: key, key: key, name: name, computer: computer, computers: computers.map { row in
                .init(name: row.name, role: .member, me: row.me, online: true, own: row.own, agents: row.agents.map { .init(id: $0.id, name: $0.id, bot: $0.bot) })
            })
        }
    }

    struct Bar: Decodable, Sendable {
        let kind, computer: String
        let other, bot: String?

        var bar: GroupHomes.Bar {
            switch kind {
            case "update": .update(computer: computer)
            case "apart": .apart(computer: computer, other: other ?? "")
            case "account": .account(computer: computer, other: other ?? "")
            case "away": .away(computer: computer)
            default: .kept(computer: computer, bot: bot ?? "")
            }
        }
    }

    struct Case: Decodable, Sendable, CustomTestStringConvertible {
        let says: String
        let of, picks, options: [String]
        let chosen, on: String?
        let asleep: Bool?
        let bar: Bar?
        let members, others: [String]?
        let barred: [String: Bar?]?
        var testDescription: String { says }
    }

    let computers: [String: Written]
    let cases: [Case]

    static let shared: GroupHomeTable? = Bundle.module.url(forResource: "group-home", withExtension: "json")
        .flatMap { try? JSONDecoder().decode(GroupHomeTable.self, from: Data(contentsOf: $0)) }

    func computer(_ name: String) throws -> GroupHomes.Computer {
        let own = try #require(computers[name])
        let base = own.other.flatMap { computers[$0] }
        return try .init(id: own.other ?? name, name: #require(own.name ?? base?.name), live: #require((own.live ?? base?.live) as Bool?),
                         takes: #require((own.takes ?? base?.takes) as Bool?), networks: (own.saysNetworks ? own.networks : base?.networks)?.map(\.view))
    }

    /// `mini/m-scout`: a bot by its id there; `desk/@review`: one only others know, by its name in the network.
    static func pick(_ at: String) throws -> GroupHomes.Pick {
        let parts = at.split(separator: "/")
        try #require(parts.count == 2)
        let bot = String(parts[1].drop { $0 == "@" })
        return .init(computer: String(parts[0]), bot: bot, name: bot, named: parts[1].hasPrefix("@"))
    }
}

@Test func theSharedGroupHomeCasesAreThere() {
    #expect((GroupHomeTable.shared?.cases.count ?? 0) > 15)
}

@Test(arguments: GroupHomeTable.shared?.cases ?? []) private func aNewGroupIsMadeWhereEveryClientMakesIt(_ one: GroupHomeTable.Case) throws {
    let table = try #require(GroupHomeTable.shared)
    let homes = try GroupHomes(one.of.map(table.computer))
    let picks = try one.picks.map(GroupHomeTable.pick)
    let home = homes.home(picks, chosen: one.chosen)
    #expect(home.computer?.id == one.on)
    #expect(home.options.map(\.id) == one.options)
    #expect(home.bar == one.bar?.bar)
    #expect((home.computer?.live == false) == (one.asleep ?? false))
    if let on = home.computer, let others = one.others {
        #expect(picks.filter { $0.computer == on.id }.map(\.bot) == one.members)
        #expect(picks.filter { $0.computer != on.id }.map { homes.address(of: $0, on: on) } == others)
    }
    for (at, bar) in one.barred ?? [:] {
        #expect(try homes.bar(GroupHomeTable.pick(at), with: picks, chosen: one.chosen) == bar?.bar, "\(at)")
    }
}

/// A computer the app reaches, called `id` in each of `networks`, which name `others` beside it.
private func reached(_ id: String, _ networks: [(name: String, me: String, others: [NetworkView.Computer])]?, live: Bool = true) -> GroupHomes.Computer {
    .init(id: id, name: id, live: live, takes: true, networks: networks?.map { network in
        .init(id: network.name, key: "k-\(network.name)", name: network.name, computer: network.me, computers: network.others)
    })
}

private func other(_ name: String, own: Bool = true, kind: String = "codync") -> NetworkView.Computer {
    .init(name: name, role: .member, me: false, online: true, own: own, agents: [.init(id: "one", name: "One", kind: kind)])
}

@Test func theUsersComputersOnlyANetworkKnowsAreFoundOnceAndNoneOfTheAppsOwn() {
    let mini = reached("1", [("home", "mini", [other("book"), other("desk"), other("friend", own: false)])])
    let book = reached("2", [("home", "book", [other("mini"), other("desk")])])
    let others = GroupHomes.Computer.others([mini, book])
    #expect(others.map(\.computer.name) == ["desk"])
    #expect(others.map(\.computer.live) == [false])
    #expect(others.flatMap(\.knownTo).map(\.id) == ["1", "2"])
    #expect(others.flatMap(\.knownTo).map(\.address) == ["desk", "desk"])
}

@Test func aComputerOnlyAnotherOneKnowsIsStillThereWhileThatOneIsAway() {
    let mini = reached("1", [("home", "mini", [other("desk")])], live: false)
    #expect(GroupHomes.Computer.others([mini]).map(\.computer.name) == ["desk"])
}

/// Who has to be asked follows from it: nobody tells mini of another computer's first bot.
@Test func oneThatHadNoBotYetWhenMiniLastHeardOfItIsFoundToo() {
    let others = GroupHomes.Computer.others([reached("1", [("home", "mini", [other("desk", kind: "claude-code")])])])
    #expect(others.map(\.computer.name) == ["desk"] && others.flatMap(\.knownTo).map(\.id) == ["1"])
}

@Test func oneOfSeveralNetworksIsPartOfWhatAComputerCallsAnother() {
    let mini = reached("1", [("home", "mini", [other("desk")]), ("work", "mini", [other("server")])])
    #expect(GroupHomes.Computer.others([mini]).flatMap(\.knownTo).map(\.address) == ["desk.home", "server.work"])
}

@Test func noneIsListedWhileOneTheAppReachesNeverSaidItsNetworks() {
    #expect(GroupHomes.Computer.others([reached("1", [("home", "mini", [other("desk")])]), reached("2", nil, live: false)]).isEmpty)
}
