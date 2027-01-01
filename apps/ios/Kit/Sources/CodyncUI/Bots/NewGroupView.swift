import CodyncKit
import SwiftUI

/// A new group chat, in the look of the page it is changed on later: its name, and every bot it can take in as a row, which
/// a tap picks or leaves out. What it works on is set afterwards, in the group editor.
public struct NewGroupView: View {
    @Environment(BotStore.self) private var model
    @Environment(\.dismissModal) private var dismiss
    @State private var name = ""
    @State private var members: [String] = []
    /// The bots of the user's other computers it could take in.
    @State private var offered: [GroupCandidate] = []
    @State private var saving = false
    @State private var error: String?

    public init() {}

    private var bots: [Bot] { model.roster.filter { !$0.isGroup } }
    private var elsewhere: [RemoteBot] { offered.map(\.bot).filter { members.contains($0.id) } }
    private var picked: [Bot] { members.compactMap { model.bots[$0] } + elsewhere.map(\.face) }
    /// "Alice, Bob" when no name is typed.
    private var defaultName: String { picked.map(\.name).joined(separator: ", ") }

    public var body: some View {
        VStack(spacing: 0) {
            ModalHeader("New group chat") {
                if saving {
                    Spinner()
                } else {
                    IconButton("Create", systemImage: "checkmark", action: save)
                        .disabled(members.isEmpty)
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
            GroupPage(faces: picked) {
                Section {
                    GroupNameField(name: $name, prompt: picked.isEmpty ? L10n.tr("Name your group") : defaultName)
                }
                memberGroup
            }
        }
        .background(Palette.background)
        .task { offered = await model.groupCandidates() }
    }

    private var memberGroup: some View {
        MembersSection(note: elsewhere.isEmpty ? nil : L10n.tr("A bot on another computer takes part once you allow it there.")) {
            if bots.isEmpty, offered.isEmpty {
                Text(L10n.tr("No bots yet. Create a bot first.")).font(.subheadline).foregroundStyle(Palette.secondary)
            }
            ForEach(bots) { row($0) }
            ForEach(GroupCandidate.byComputer(offered), id: \.computer) { computer, theirs in
                CandidatesHeading(computer: computer, bots: theirs) {
                    if !theirs.contains(where: \.online) {
                        Text(RemoteMember.State.asking.line(on: computer)).font(.caption).foregroundStyle(Palette.tertiary)
                    }
                }
                ForEach(theirs) { row($0.bot.face) }
            }
        }
    }

    /// A bot to pick, ticked once it is.
    private func row(_ bot: Bot) -> some View {
        let chosen = members.contains(bot.id)
        return Button { toggle(bot.id) } label: {
            MemberRow(bot: bot) {
                Image(systemName: chosen ? "checkmark.circle.fill" : "circle")
                    .font(.system(size: 20))
                    .contentTransition(.symbolEffect(.replace))
                    .foregroundStyle(chosen ? Palette.accent : Palette.tertiary)
            }
        }
        .accessibilityLabel(bot.name)
        .accessibilityAddTraits(chosen ? .isSelected : [])
    }

    private func toggle(_ id: String) {
        Motion.animate {
            if members.contains(id) { members.removeAll { $0 == id } } else { members.append(id) }
        }
    }

    private func save() {
        guard !members.isEmpty, !saving else { return }
        saving = true
        error = nil
        let typed = name.trimmingCharacters(in: .whitespacesAndNewlines)
        let name = typed.isEmpty ? defaultName : typed
        Task {
            do {
                _ = try await model.createGroup(name: name, members: members.filter { model.bots[$0] != nil }, remote: elsewhere)
                dismiss()
            } catch {
                withAnimation(Motion.fade) { self.error = error.localizedDescription }
            }
            saving = false
        }
    }
}
