import CodyncKit
import SwiftUI

/// Which computer a new group is made on, one of those its bots are on. Its place and height never change, so that the
/// rows under it stay where they are while bots are picked.
struct GroupComputerSection: View {
    let plan: NewGroupPlan
    @Binding var chosen: ComputerID?
    private var home: GroupHomes.Home { plan.home }
    private var picked: Bool { !plan.choices.isEmpty }

    var body: some View {
        Section {
            ZStack(alignment: .leading) {
                // As tall as the row gets, whatever it says.
                Group {
                    ValueRow("Computer") { Text(L10n.tr("Pick a bot first")) }
                    ForEach(plan.offer.places) { place in ValueRow("Computer") { picker(place.computer) } }
                }
                .hidden()
                ValueRow("Computer") { value }
            }
        } footer: {
            SteadyText(shown: line, others: lines)
                .font(.caption)
                .foregroundStyle(home.computer?.live == true || !picked ? Palette.secondary : Palette.attention)
        }
    }

    @ViewBuilder private var value: some View {
        if let computer = home.computer {
            if home.options.count > 1 { picker(computer) } else { Text(verbatim: computer.name).lineLimit(2) }
        } else {
            Text(L10n.tr(picked ? "None" : "Pick a bot first")).foregroundStyle(Palette.tertiary)
        }
    }

    /// Only its menu says which computers are offline: of the one in the pill the line under the row does.
    private func picker(_ computer: GroupHomes.Computer) -> some View {
        ChoicePicker(selection: Binding(get: { computer.id }, set: { chosen = $0 }),
                     options: home.options.map { ($0.id, $0.live ? $0.name : L10n.fill(L10n.tr("{name} (offline)"), ["name": $0.name])) },
                     verbatim: true, shown: computer.name, isEnabled: { id in home.options.contains { $0.id == id && $0.live } })
            .accessibilityLabel(L10n.tr("Computer"))
            .accessibilityValue(computer.name)
    }

    private var line: String? {
        guard picked else { return nil }
        guard let computer = home.computer else { return home.bar?.words }
        if computer.live { return Self.works(computer.name) }
        return Self.connect(computer.name, orChoose: home.options.contains(where: \.live))
    }

    /// Every sentence that can stand there. Which of them is the tallest hangs on where its lines break.
    private var lines: Set<String> {
        let places = plan.offer.places
        return Set(places.flatMap { place in
            let name = place.computer.name
            let bot = place.bots.map(\.face.name).max { $0.count < $1.count } ?? ""
            let bars: [GroupHomes.Bar] = [.update(computer: name), .kept(computer: name, bot: bot)] + places.filter { $0.id != place.id }.flatMap { other in
                [.apart(computer: name, other: other.computer.name), .account(computer: name, other: other.computer.name)]
            }
            return [Self.works(name), Self.connect(name, orChoose: true)] + bars.map(\.words)
        })
    }

    private static func works(_ computer: String) -> String {
        L10n.fill(L10n.tr("The group works only while {computer} is on and awake."), ["computer": computer])
    }

    private static func connect(_ computer: String, orChoose: Bool) -> String {
        guard orChoose else { return GroupHomes.Bar.away(computer: computer).words }
        return L10n.fill(L10n.tr("Connect {computer} to create the group, or choose another computer."), ["computer": computer])
    }
}

extension GroupHomes.Bar {
    /// What to do so that they can share a group.
    var words: String {
        switch self {
        case let .update(computer): Self.fill("Update Codync on {computer} first: its version can't share a group with other computers.", computer)
        case let .apart(computer, other): Self.fill("{computer} and {other} aren't in the same network. Set it up on a computer: Codync → Settings → Network", computer, other)
        case let .account(computer, other): Self.fill("Sign in to the same account on {computer} and {other}, and turn on Reach from anywhere on both.", computer, other)
        case let .away(computer): Self.fill("Connect {computer} to create the group.", computer)
        case let .kept(computer, bot): L10n.fill(L10n.tr("{bot} isn't offered to the network, so only a group on {computer} can have it."), ["bot": bot, "computer": computer])
        }
    }

    private static func fill(_ phrase: String, _ computer: String, _ other: String = "") -> String {
        L10n.fill(L10n.tr(phrase), ["computer": computer, "other": other])
    }
}

/// A text that changes in a box with room for each of the `others` it can be, so that nothing under it moves.
struct SteadyText: View {
    let shown: String?
    let others: Set<String>

    var body: some View {
        ZStack(alignment: .topLeading) {
            ForEach(others.sorted(), id: \.self) { Text($0).hidden() }
            if let shown { Text(shown).transition(.opacity) }
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(shown ?? "")
        .accessibilityHidden(shown == nil)
    }
}
