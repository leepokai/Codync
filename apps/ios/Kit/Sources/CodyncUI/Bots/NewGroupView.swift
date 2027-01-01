import CodyncKit
import SwiftUI

/// A new group chat, in the look of the page it is changed on later: its name, the computer it is made on, and every bot it
/// can take in as a row, which a tap picks or leaves out. What it works on is set afterwards, in the group editor.
public struct NewGroupView: View {
    /// The computers it can take bots from, in the app's order.
    let stores: [BotStore]
    @Environment(\.dismissModal) private var dismiss
    @State private var name = ""
    @State private var picked: [NewGroupOffer.Choice.ID] = []
    /// The computer the user chose for it, while one of its bots is picked.
    @State private var chosen: ComputerID?
    /// What each computer said of the bots of those the app doesn't reach.
    @State private var asked: [ComputerID: [GroupCandidate]] = [:]
    /// What the form has said can't be, each counted once.
    @State private var counted: Set<GroupPlacement.Barrier> = []
    @State private var saving = false
    @State private var error: String?

    public init(stores: [BotStore]) { self.stores = stores }

    public var body: some View {
        let plan = NewGroupPlan(NewGroupOffer(stores: stores, asked: asked), picked: picked, chosen: chosen)
        VStack(spacing: 0) {
            ModalHeader("New group chat") {
                if saving {
                    Spinner()
                } else {
                    IconButton("Create", systemImage: "checkmark") { save(plan) }
                        .disabled(plan.home.computer?.live != true)
                }
            }
            if let error {
                // Over the rows, in sight however many there are.
                Text(L10n.tr(error))
                    .font(.footnote)
                    .foregroundStyle(Palette.danger)
                    .multilineTextAlignment(.center)
                    .padding(.horizontal, Space.s20)
                    .padding(.vertical, Space.s8)
                    .transition(.opacity)
            }
            ScrollViewReader { page in
                GroupPage(faces: plan.choices.map(\.face)) {
                    Section { GroupNameField(name: $name, prompt: plan.choices.isEmpty ? L10n.tr("Name your group") : plan.defaultName) }
                    if plan.offer.several { GroupComputerSection(plan: plan, chosen: $chosen) }
                    NewGroupMembers(plan: plan, toggle: toggle) { Motion.animate { page.showNotes(under: plan.offer) } }
                }
            }
        }
        .background(Palette.background)
        .task(id: plan.offer.asks) {
            // All at once: a computer that is slow to answer holds no other back.
            await withDiscardingTaskGroup { group in
                for store in stores where plan.offer.asks.contains(store.computer.id) { group.addTask { await ask(store) } }
            }
        }
        .onChange(of: plan.barriers, initial: true) { _, barriers in
            for barrier in barriers where counted.insert(barrier).inserted { capture(.blocked(barrier), plan) }
        }
    }

    private func ask(_ store: BotStore) async {
        if let said = await store.groupCandidates() { asked[store.computer.id] = said }
    }

    private func toggle(_ bot: NewGroupOffer.Choice.ID) {
        Motion.animate {
            if picked.contains(bot) { picked.removeAll { $0 == bot } } else { picked.append(bot) }
            // It goes with the last bot of its own, and the first one's is the default again.
            if !picked.contains(where: { $0.computer == chosen }) { chosen = nil }
        }
    }

    private func save(_ plan: NewGroupPlan) {
        guard !saving, let store = stores.first(where: { $0.computer.id == plan.home.computer?.id }) else { return }
        saving = true
        error = nil
        let typed = name.trimmingCharacters(in: .whitespacesAndNewlines)
        let (members, remote) = plan.members
        Task {
            do {
                _ = try await store.createGroup(name: typed.isEmpty ? plan.defaultName : typed, members: members, remote: remote)
                capture(.made(chosen: plan.chosen), plan)
                dismiss()
            } catch {
                capture(.failed(chosen: plan.chosen), plan)
                withAnimation(Motion.fade) { self.error = error.localizedDescription }
            }
            saving = false
        }
    }

    /// Where there is no choice of computers, there is nothing to learn about it.
    private func capture(_ placement: GroupPlacement, _ plan: NewGroupPlan) {
        if plan.offer.several { Analytics.shared.capture(.groupPlaced(placement, computers: plan.offer.places.count)) }
    }
}

/// Every bot offered, by computer where there are several. One that can't be in a group with the picked ones is dimmed, and
/// why stands under the rows, where a tap on it leads.
struct NewGroupMembers: View {
    let plan: NewGroupPlan
    let toggle: (NewGroupOffer.Choice.ID) -> Void
    let showNotes: () -> Void

    var body: some View {
        MembersSection(notes: plan.notes) {
            let places = plan.offer.places.filter { !$0.bots.isEmpty }
            if places.isEmpty {
                Text(L10n.tr("No bots yet. Create a bot first.")).font(.subheadline).foregroundStyle(Palette.secondary)
            }
            ForEach(places) { place in
                if plan.offer.several {
                    CandidatesHeading(computer: place.computer.name, cloud: place.cloud,
                                      note: RemoteMember.State.asking.line(on: place.computer.name), away: !place.online)
                }
                ForEach(place.bots) { row($0, on: plan.offer.several ? place.computer.name : nil) }
            }
        }
    }

    /// A bot to pick, ticked once it is.
    private func row(_ choice: NewGroupOffer.Choice, on computer: String?) -> some View {
        let ticked = plan.choices.contains { $0.id == choice.id }
        let bar = plan.bars[choice.id]
        return Button { if bar == nil { toggle(choice.id) } else { showNotes() } } label: {
            MemberRow(bot: choice.face) {
                Image(systemName: ticked ? "checkmark.circle.fill" : "circle")
                    .font(.system(size: 20))
                    .contentTransition(.symbolEffect(.replace))
                    .foregroundStyle(ticked ? Palette.accent : Palette.tertiary)
            }
            .opacity(bar == nil ? 1 : 0.4)
        }
        .accessibilityLabel(choice.face.name)
        .accessibilityValue([computer, bar?.words].compactMap(\.self).joined(separator: ", "))
        .accessibilityAddTraits(ticked ? .isSelected : [])
    }
}

extension ScrollViewProxy {
    /// Leads to why some bots can't join. A list scrolls to its rows, never to what stands under them: that follows the last bot.
    func showNotes(under offer: NewGroupOffer) {
        guard let last = offer.places.last(where: { !$0.bots.isEmpty })?.bots.last else { return }
        scrollTo(last.id, anchor: .top)
    }
}
