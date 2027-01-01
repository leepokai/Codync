import Foundation

/// Which computer a new group is made on, and who it can take in there (docs/features/groups-across-computers.md#making-one).
/// Android's GroupHome.kt and the desktop's group-home.ts say the same, on the cases of docs/reference/fixtures/group-home.json.
/// It is the app's own, since only the app knows every computer it reaches.
public struct GroupHomes: Sendable {
    /// A computer whose bots a new group is offered.
    public struct Computer: Hashable, Identifiable, Sendable {
        /// What the app knows it by.
        public let id: String
        public let name: String
        /// The app reaches it: a group can be made there, and what it says of the others counts.
        public let live: Bool
        /// Its Codync makes groups with bots of other computers (`hello.groupsAcross`).
        public let takes: Bool
        /// Its networks as it last said, or as another computer names it in them; nil while nobody has.
        public let networks: [NetworkView.Network]?

        public init(id: String, name: String, live: Bool, takes: Bool, networks: [NetworkView.Network]?) {
            self.id = id
            self.name = name
            self.live = live
            self.takes = takes
            self.networks = networks
        }
    }

    /// A bot of one of them.
    public struct Pick: Hashable, Sendable {
        public let computer: Computer.ID
        /// Its id there; of a computer only others know, its name in the network.
        public let bot: String
        public let name: String
        /// `bot` is its name in the network already.
        public let named: Bool

        public init(computer: Computer.ID, bot: String, name: String, named: Bool = false) {
            self.computer = computer
            self.bot = bot
            self.name = name
            self.named = named
        }
    }

    /// Why two computers, or a bot and a computer, can't share a group.
    public enum Bar: Hashable, Sendable {
        case update(computer: String)
        case apart(computer: String, other: String)
        case account(computer: String, other: String)
        case away(computer: String)
        case kept(computer: String, bot: String)

        /// The gravest first: nothing else can be seen to before it.
        fileprivate var rank: Int {
            switch self {
            case .update: 0
            case .apart: 1
            case .account: 2
            case .away, .kept: 3
            }
        }
    }

    public struct Home: Hashable, Sendable {
        /// The ones that can have all the picked bots, in the order these were picked.
        public let options: [Computer]
        /// The one it is made on.
        public let computer: Computer?
        /// Why it can't be made with these bots.
        public let bar: Bar?
    }

    private let computers: [Computer]

    public init(_ computers: [Computer]) { self.computers = computers }

    /// Where a group with `picks` is made, the user having `chosen` a computer or not.
    public func home(_ picks: [Pick], chosen: Computer.ID? = nil) -> Home {
        var seen = Set<Computer.ID>()
        let all = picks.map(\.computer).filter { seen.insert($0).inserted }.compactMap(computer)
        let options = all.filter { home in picks.allSatisfy { bar($0, on: home) == nil } }
        let computer = options.first { $0.id == chosen } ?? options.first(where: \.live) ?? options.first
        guard computer == nil, let first = all.first else { return Home(options: options, computer: computer, bar: nil) }
        return Home(options: [], computer: nil, bar: picks.lazy.compactMap { bar($0, on: first) }.first)
    }

    /// Why `pick` can't join `picks`; nil while it can.
    public func bar(_ pick: Pick, with picks: [Pick], chosen: Computer.ID? = nil) -> Bar? {
        guard !picks.isEmpty else { return nil }
        let both = home(picks + [pick])
        guard both.computer == nil else { return nil }
        let now = home(picks, chosen: chosen)
        return now.computer.flatMap { bar(pick, on: $0) } ?? now.bar ?? both.bar
    }

    /// What `pick` is called in a group on `home`; nil where that computer doesn't know it.
    public func address(of pick: Pick, on home: Computer) -> String? {
        guard let computer = computer(pick.computer), let known = listed(computer, by: home), let handle = handle(of: pick) else { return nil }
        // Always with the network: the computer keeps the short form where that is enough.
        return "\(handle)@\(known.computer.name).\(known.network.name)"
    }

    private func computer(_ id: Computer.ID) -> Computer? { computers.first { $0.id == id } }

    /// Why a group on `home` can't have `pick`.
    private func bar(_ pick: Pick, on home: Computer) -> Bar? {
        guard let computer = computer(pick.computer), computer.id != home.id else { return nil }
        if let bar = between(home, computer) { return bar }
        guard computer.networks != nil else { return .away(computer: computer.name) }
        return handle(of: pick) == nil ? .kept(computer: computer.name, bot: pick.name) : nil
    }

    /// Why `one` and `other` can't share a group; nil while they can, or while neither can be asked.
    private func between(_ one: Computer, _ other: Computer) -> Bar? {
        [says(one, of: other), says(other, of: one)].compactMap(\.self).min { $0.rank < $1.rank }
    }

    /// What `computer` has against `other`; nothing while it can't be asked.
    private func says(_ computer: Computer, of other: Computer) -> Bar? {
        guard computer.live else { return nil }
        guard computer.takes else { return .update(computer: computer.name) }
        // In no network at all, it shares none with one nobody has heard from either.
        if other.networks == nil, computer.networks?.isEmpty == false { return nil }
        guard let known = listed(other, by: computer) else { return .apart(computer: computer.name, other: other.name) }
        return known.computer.own == true ? nil : .account(computer: computer.name, other: other.name)
    }

    /// A computer's row in a network; `both`: there each of the two knows the other as the user's own.
    private struct Listed {
        let network: NetworkView.Network
        let computer: NetworkView.Computer
        let both: Bool
    }

    /// `other` as `computer` lists it. A group's calls go both ways over one network, so it is the first where each that can be
    /// asked knows the other as the user's own; with none, the first where `computer` doesn't.
    private func listed(_ other: Computer, by computer: Computer) -> Listed? {
        func row(_ name: String?, in network: NetworkView.Network) -> NetworkView.Computer? {
            network.computers?.first { !$0.me && $0.name == name }
        }
        let all = (computer.networks ?? []).compactMap { network -> Listed? in
            guard let key = network.key, let there = other.networks?.first(where: { $0.key == key }),
                  let known = row(there.computer, in: network),
                  // One that can't be asked is taken to say the same.
                  let back = other.live ? row(network.computer, in: there) : known
            else { return nil }
            return Listed(network: network, computer: known, both: known.own == true && back.own == true)
        }
        return all.first(where: \.both) ?? all.first { $0.computer.own != true } ?? all.first
    }

    /// What its own computer calls `pick` in its networks; nil for a bot it keeps out of them.
    private func handle(of pick: Pick) -> String? {
        if pick.named { return pick.bot }
        let networks = computer(pick.computer)?.networks ?? []
        return networks.lazy.flatMap { $0.computers ?? [] }.filter(\.me).flatMap { $0.agents ?? [] }.first { $0.bot == pick.bot }?.id
    }
}
