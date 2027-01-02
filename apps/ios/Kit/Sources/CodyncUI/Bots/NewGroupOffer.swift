import CodyncKit
import Foundation

/// The bots a new group can have, by the computer they are on: first the computers the app reaches, in its own order, then
/// those only their networks know.
@MainActor
struct NewGroupOffer {
    struct Place: Identifiable {
        let computer: GroupHomes.Computer
        /// Its provider can read what is said in a group with its bots.
        let cloud: Bool
        let online: Bool
        let bots: [Choice]
        var id: GroupHomes.Computer.ID { computer.id }
    }

    struct Choice: Identifiable {
        /// A bot by its computer and its id there: two computers can have bots of one name.
        struct ID: Hashable {
            let computer: GroupHomes.Computer.ID
            let bot: String
        }

        let pick: GroupHomes.Pick
        let face: Bot
        var id: ID { ID(computer: pick.computer, bot: pick.bot) }
    }

    let places: [Place]
    let homes: GroupHomes
    /// Who can be asked now for the bots of computers the app doesn't reach.
    let asks: [ComputerID]

    /// `asked` is what each computer said of the others' bots (`groupBots`).
    init(stores: [BotStore], asked: [ComputerID: [GroupCandidate]]) {
        let reached = stores.map(GroupHomes.Computer.init)
        // One that never connected shows no bots of its own yet, so nobody could be listed twice.
        let others = GroupHomes.Computer.others(zip(stores, reached).filter { !$0.roster.isEmpty || $1.networks != nil }.map(\.1))
        homes = GroupHomes(reached + others.map(\.computer))
        let now = reached.filter { one in one.live && others.contains { $0.knownTo[one.id] != nil } }.map(\.id)
        asks = now
        places = zip(stores, reached).map { store, computer in
            let bots = store.roster.filter { !$0.isGroup }
            return Place(computer: computer, cloud: store.cloudHosting != nil, online: computer.live,
                         bots: bots.map { Choice(pick: .init(computer: computer.id, bot: $0.id, name: $0.name), face: $0) })
        } + others.map { other in
            // As the first that knows them said: one that is there now, or else one that is away, whose word can be old.
            let said = (now + reached.map(\.id)).map { by in (asked[by] ?? []).filter { $0.bot.computer == other.knownTo[by] } }
            let bots = said.first { !$0.isEmpty } ?? []
            return Place(computer: other.computer, cloud: bots.contains(where: \.cloud), online: bots.contains(where: \.online), bots: bots.map { one in
                let name = String(one.id.prefix { $0 != "@" })
                return Choice(pick: .init(computer: other.computer.id, bot: name, name: one.bot.face.name, named: true), face: one.bot.face)
            })
        }
    }

    /// More than one computer there is to choose from.
    var several: Bool { places.count > 1 }

    /// The picked ones that are still there, in the order they were picked.
    func choices(_ picked: [Choice.ID]) -> [Choice] {
        let all = Dictionary(places.flatMap(\.bots).map { ($0.id, $0) }) { first, _ in first }
        return picked.compactMap { all[$0] }
    }
}

extension GroupHomes.Computer {
    @MainActor init(_ store: BotStore) {
        self.init(id: store.computer.id, name: store.hostName, live: store.connection == .online, takes: store.hello?.groupsAcross == true, networks: store.knownNetworks)
    }
}
