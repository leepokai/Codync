import CodyncKit
import SwiftUI

/// A new bot, profile first (Grok Bot's Create New Bot): its avatar and name. Everything else
/// starts on the usual defaults and is changed afterwards in the bot's Settings.
public struct NewBotView: View {
    @Environment(BotStore.self) private var model
    @Environment(\.dismissModal) private var dismiss
    @State private var draft = BotDraft()
    @State private var saving = false
    @State private var error: String?
    private let computers: [(id: ComputerID, label: String)]
    @Binding private var computer: ComputerID

    /// `computers` can take the bot; the caller swaps the `BotStore` to match `computer`.
    public init(computers: [(id: ComputerID, label: String)], computer: Binding<ComputerID>) {
        self.computers = computers
        _computer = computer
    }

    public var body: some View {
        CreateForm(title: "New bot", placeholder: "Name your bot", name: $draft.name, saving: saving,
                   canCreate: !saving && model.connection == .online, error: error, create: save) {
            CharacterAvatar(shape: draft.avatarShape, color: draft.avatarColor, size: 96)
        } content: {
            AvatarPicker(shape: $draft.avatarShape, color: $draft.avatarColor)
            if computers.count > 1 || model.connection != .online {
                VStack(alignment: .leading, spacing: Space.s6) {
                    if computers.count > 1 {
                        ValueRow("Computer") {
                            ChoicePicker(selection: $computer, options: computers)
                                .accessibilityLabel(L10n.tr("Computer"))
                        }
                    }
                    if model.connection != .online {
                        Text(L10n.tr(computers.count > 1
                            ? "Connect this computer to create the bot, or choose another computer."
                            : "Connect this computer to create the bot."))
                            .font(.caption).foregroundStyle(Palette.warning)
                    }
                }
            }
        }
    }

    private func save() {
        guard !saving, model.connection == .online else { return }
        saving = true
        error = nil
        var draft = draft
        draft.name = draft.name.trimmingCharacters(in: .whitespacesAndNewlines)
        model.fillDefaults(&draft)
        Task {
            do {
                let bot = try await model.save(draft)
                dismiss()
                model.selection = bot.id
            } catch {
                withAnimation(Motion.fade) { self.error = error.localizedDescription }
            }
            saving = false
        }
    }
}

private extension BotStore {
    /// Picks an installed agent we know (a registry agent nobody chose is never the default);
    /// empty cwd requests the bot's own folder from the host. Connectors and skills stay unset:
    /// the host turns on every one it can run.
    func fillDefaults(_ draft: inout BotDraft) {
        if hello?.backends.first(where: { $0.id == draft.backend })?.available != true,
           let first = hello?.backends.first(where: { $0.available && $0.curated == true }) {
            draft.backend = first.id
        }
    }
}

/// A new group chat, laid out like a new bot: who's in it and its name. What it works on is set
/// afterwards in the group editor.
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

    private var elsewhere: [RemoteBot] { offered.map(\.bot).filter { members.contains($0.id) } }
    private var picked: [Bot] { members.compactMap { model.bots[$0] } + elsewhere.map(\.face) }
    /// "Alice, Bob" when no name is typed.
    private var defaultName: String { picked.map(\.name).joined(separator: ", ") }

    public var body: some View {
        CreateForm(title: "New group chat", placeholder: picked.isEmpty ? "Name your group" : defaultName, name: $name,
                   saving: saving, canCreate: !members.isEmpty && !saving, error: error, create: save) {
            GroupAvatar(members: picked, size: 96)
                .animation(Motion.layout, value: members)
        } content: {
            let bots = model.roster.filter { !$0.isGroup }
            VStack(spacing: Space.s14) {
                if !bots.isEmpty {
                    WrapLayout(spacing: Space.s8) {
                        ForEach(bots) { tile($0) }
                    }
                } else if offered.isEmpty {
                    Text(L10n.tr("No bots yet. Create a bot first.")).font(.subheadline).foregroundStyle(Palette.secondary)
                }
                ForEach(GroupCandidate.byComputer(offered), id: \.computer) { computer, bots in
                    VStack(spacing: Space.s8) {
                        CandidatesHeading(computer: computer, bots: bots).multilineTextAlignment(.center)
                        if !bots.contains(where: \.online) {
                            Text(RemoteMember.State.asking.line(on: computer)).font(.caption).foregroundStyle(Palette.tertiary)
                        }
                        WrapLayout(spacing: Space.s8) {
                            ForEach(bots) { tile($0.bot.face) }
                        }
                    }
                }
                if !elsewhere.isEmpty {
                    Text(L10n.tr("A bot on another computer takes part once you allow it there."))
                        .font(.caption)
                        .foregroundStyle(Palette.tertiary)
                        .multilineTextAlignment(.center)
                }
                Text(L10n.tr("The bot that answered last replies. @mention the ones you want, or @all: of several, the last one you mention sums up."))
                    .font(.caption)
                    .foregroundStyle(Palette.tertiary)
                    .multilineTextAlignment(.center)
            }
        }
        .task { offered = await model.groupCandidates() }
    }

    /// A bot to pick: its avatar, ringed once picked, with its name under it.
    private func tile(_ bot: Bot) -> some View {
        let chosen = members.contains(bot.id)
        return Button { toggle(bot.id) } label: {
            VStack(spacing: Space.s4) {
                CharacterAvatar(bot: bot, size: 44, animated: false).choiceRing(chosen)
                Text(bot.name)
                    .font(.caption)
                    .foregroundStyle(chosen ? Palette.text : Palette.secondary)
                    .lineLimit(1)
            }
            .frame(width: 64)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(bot.name)
        .accessibilityAddTraits(chosen ? .isSelected : [])
    }

    private func toggle(_ id: String) {
        withAnimation(Motion.layout) {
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

/// The create dialogs' layout: a large preview, a centered name field (Return creates), the
/// pickers, then any save error.
private struct CreateForm<Preview: View, Content: View>: View {
    let title: String
    let placeholder: String
    @Binding var name: String
    let saving: Bool
    let canCreate: Bool
    let error: String?
    let create: () -> Void
    @ViewBuilder let preview: Preview
    @ViewBuilder let content: Content
    @FocusState private var naming: Bool

    var body: some View {
        VStack(spacing: 0) {
            ModalHeader(title) {
                if saving {
                    Spinner()
                } else {
                    IconButton("Create", systemImage: "checkmark", action: create)
                        .disabled(!canCreate)
                }
            }
            ScrollView {
                VStack(spacing: Space.s32) {
                    VStack(spacing: Space.s16) {
                        preview
                        TextField(L10n.tr(placeholder), text: $name)
                            .textFieldStyle(.plain)
                            .font(.title2.weight(.semibold))
                            .foregroundStyle(Palette.text)
                            .multilineTextAlignment(.center)
                            .submitLabel(.done)
                            .focused($naming)
                            .onSubmit(create)
                    }
                    content
                    if let error {
                        Text(L10n.tr(error))
                            .font(.footnote)
                            .foregroundStyle(Palette.danger)
                            .multilineTextAlignment(.center)
                            .transition(.opacity)
                    }
                }
                .frame(maxWidth: .infinity)
                .padding(.horizontal, Space.s20)
                .padding(.top, Space.s8)
                .padding(.bottom, Space.s24)
            }
            .scrollDismissesKeyboard(.interactively)
        }
        .background(Palette.background)
        .onAppear { naming = true }
    }
}
