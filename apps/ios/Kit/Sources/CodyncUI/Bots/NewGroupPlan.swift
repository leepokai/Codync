import CodyncKit

/// A new group while it is put together: who is picked, which computer it is made on, and who can't join them.
@MainActor
struct NewGroupPlan {
    let offer: NewGroupOffer
    /// The picked bots that are still there, in the order they were picked.
    let choices: [NewGroupOffer.Choice]
    let home: GroupHomes.Home
    /// The user chose the computer.
    let chosen: Bool
    /// Why each bot that can't join the picked ones can't.
    let bars: [NewGroupOffer.Choice.ID: GroupHomes.Bar]

    init(_ offer: NewGroupOffer, picked: [NewGroupOffer.Choice.ID], chosen: ComputerID?) {
        self.offer = offer
        choices = offer.choices(picked)
        let picks = choices.map(\.pick)
        home = offer.homes.home(picks, chosen: chosen)
        self.chosen = chosen != nil && home.computer?.id == chosen
        bars = offer.places.flatMap(\.bots).reduce(into: [:]) { bars, choice in
            if !picked.contains(choice.id) { bars[choice.id] = offer.homes.bar(choice.pick, with: picks, chosen: chosen) }
        }
    }

    /// "Alice, Bob": what the group is called while no name is typed.
    var defaultName: String { choices.map(\.face.name).joined(separator: ", ") }

    /// The bots of the computer it is made on, and the addresses that one knows the others by.
    var members: (own: [String], remote: [String]) {
        guard let computer = home.computer else { return ([], []) }
        let picks = choices.map(\.pick)
        return (picks.filter { $0.computer == computer.id }.map(\.bot), picks.filter { $0.computer != computer.id }.compactMap { offer.homes.address(of: $0, on: computer) })
    }

    /// What there is to say under the bots: why some can't join, each reason once in the rows' order, then what one of another computer needs.
    var notes: [String] {
        var notes: [String] = []
        for words in offer.places.flatMap(\.bots).compactMap({ bars[$0.id]?.words }) where !notes.contains(words) { notes.append(words) }
        if !members.remote.isEmpty { notes.append(L10n.tr("A bot on another computer takes part once you allow it there.")) }
        return notes
    }

    /// What keeps the picked bots from being a group now, or others from joining them.
    var barriers: Set<GroupPlacement.Barrier> {
        var barriers = Set((Array(bars.values) + [home.bar].compactMap(\.self)).map(\.barrier))
        if home.computer?.live == false { barriers.insert(.offline) }
        return barriers
    }
}

private extension GroupHomes.Bar {
    var barrier: GroupPlacement.Barrier {
        switch self {
        case .update: .update
        case .apart: .apart
        case .account: .account
        case .away: .offline
        case .kept: .kept
        }
    }
}
