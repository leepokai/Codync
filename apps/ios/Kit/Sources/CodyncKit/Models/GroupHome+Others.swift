import Foundation

public extension GroupHomes.Computer {
    /// A computer of the user's that only the networks of the ones the app reaches know.
    struct Other: Sendable {
        public let computer: GroupHomes.Computer
        /// Who was asked for its bots, and what that one calls it (`desk`, or `desk.home` in one of several networks).
        public let knownTo: GroupHomes.Computer.ID
        public let address: String
    }

    /// The ones `reached` computers name beside themselves. None while one of `reached` never said its own name in its
    /// networks: it may be that one. One without bots counts too: its first may have come since they last heard of it.
    static func others(_ reached: [GroupHomes.Computer]) -> [Other] {
        guard reached.allSatisfy({ $0.networks != nil }) else { return [] }
        var known = Set(reached.flatMap { ($0.networks ?? []).compactMap { Place(network: $0, computer: $0.computer) } })
        return reached.filter { $0.live && $0.takes }.flatMap { asked -> [Other] in
            let networks = asked.networks ?? []
            return networks.flatMap { network in
                (network.computers ?? []).compactMap { row -> Other? in
                    guard !row.me, row.own == true,
                          let place = Place(network: network, computer: row.name), known.insert(place).inserted else { return nil }
                    let alone = NetworkView.Network(id: network.id, key: place.key, name: network.name, computer: row.name)
                    return Other(computer: .init(id: "\(place.key)/\(row.name)", name: row.name, live: false, takes: true, networks: [alone]),
                                 knownTo: asked.id, address: networks.count > 1 ? "\(row.name).\(network.name)" : row.name)
                }
            }
        }
    }

    /// Which computer it is, whoever names it: its name in a network, by that network's key.
    private struct Place: Hashable {
        let key: String
        let computer: String

        init?(network: NetworkView.Network, computer: String?) {
            guard let key = network.key, let computer else { return nil }
            (self.key, self.computer) = (key, computer)
        }
    }
}
