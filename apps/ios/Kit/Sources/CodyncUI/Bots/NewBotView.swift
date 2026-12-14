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
                VStack(alignment: .leading, spacing: 6) {
                    if computers.count > 1 {
                        ValueRow("Computer") {
                            ChoicePicker(selection: $computer, options: computers, fitsAvailableWidth: true)
                                .accessibilityLabel("Computer")
                        }
                    }
                    if model.connection != .online {
                        Text(computers.count > 1
                            ? "Connect this computer to create the bot, or choose another computer."
                            : "Connect this computer to create the bot.")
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

/// A new group chat or Shared Space, laid out like a new bot: who's in it and its name. What it works on is set
/// afterwards in the group editor.
public struct NewGroupView: View {
    @Environment(BotStore.self) private var model
    @Environment(\.dismissModal) private var dismiss
    @State private var name = ""
    @State private var members: [String] = []
    @State private var remoteMembers: [Bot.RemoteMember] = []
    @State private var saving = false
    @State private var error: String?

    public init() {}

    private var picked: [Bot] {
        members.compactMap { model.bots[$0] } + remoteMembers.map(Bot.remote)
    }
    /// "Alice, Bob" when no name is typed.
    private var defaultName: String { picked.map(\.name).joined(separator: ", ") }
    private var shared: Bool { !remoteMembers.isEmpty }
    private var remoteGroups: [NetworkView.RemoteBotGroup] {
        model.network?.remoteBotGroups(offered: model.hello?.sharedSpaces == true) ?? []
    }

    public var body: some View {
        CreateForm(
            title: shared ? "New shared space" : "New group chat",
            placeholder: picked.isEmpty ? (shared ? "Name your shared space" : "Name your group") : defaultName,
            name: $name,
            saving: saving,
            canCreate: !picked.isEmpty && !saving,
            error: error,
            create: save
        ) {
            GroupAvatar(members: picked, size: 96)
                .animation(Motion.layout, value: picked.map(\.id))
        } content: {
            let bots = model.roster.filter { !$0.isGroup }
            VStack(spacing: 14) {
                if bots.isEmpty && remoteGroups.isEmpty {
                    Text(L10n.tr("No bots yet. Create a bot first.")).font(.subheadline).foregroundStyle(Palette.secondary)
                } else {
                    if !bots.isEmpty {
                        WrapLayout(spacing: 8) {
                            ForEach(bots) { tile($0) }
                        }
                    }
                    ForEach(remoteGroups) { group in
                        VStack(spacing: 8) {
                            Text("\(group.computer) · \(L10n.tr(group.online ? "Online" : "Offline"))")
                                .font(.caption)
                                .foregroundStyle(Palette.tertiary)
                            WrapLayout(spacing: 8) {
                                ForEach(group.bots) { remoteTile($0) }
                            }
                        }
                    }
                }
                Text(L10n.tr(shared
                    ? "Shared space syncs across participating computers over codync-network."
                    : "Everyone answers in turn unless you @mention someone."))
                    .font(.caption)
                    .foregroundStyle(Palette.tertiary)
                    .multilineTextAlignment(.center)
            }
        }
    }

    /// A bot to pick: its avatar, ringed once picked, with its name under it.
    private func tile(_ bot: Bot) -> some View {
        let chosen = members.contains(bot.id)
        return Button { toggle(bot.id) } label: {
            VStack(spacing: 4) {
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

    private func remoteTile(_ remote: Bot.RemoteMember) -> some View {
        let chosen = remoteMembers.contains { $0.address.caseInsensitiveCompare(remote.address) == .orderedSame }
        return Button { toggleRemote(remote) } label: {
            VStack(spacing: 4) {
                CharacterAvatar(shape: remote.avatarShape, color: remote.avatarColor, size: 44, still: true)
                    .choiceRing(chosen)
                Text(remote.name)
                    .font(.caption)
                    .foregroundStyle(chosen ? Palette.text : Palette.secondary)
                    .lineLimit(1)
            }
            .frame(width: 64)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel("\(remote.name) (\(remote.computer))")
        .accessibilityAddTraits(chosen ? .isSelected : [])
    }

    private func toggle(_ id: String) {
        withAnimation(Motion.layout) {
            if members.contains(id) { members.removeAll { $0 == id } } else { members.append(id) }
        }
    }

    private func toggleRemote(_ remote: Bot.RemoteMember) {
        withAnimation(Motion.layout) {
            if remoteMembers.contains(where: { $0.address.caseInsensitiveCompare(remote.address) == .orderedSame }) {
                remoteMembers.removeAll { $0.address.caseInsensitiveCompare(remote.address) == .orderedSame }
            } else {
                remoteMembers.append(remote)
            }
        }
    }

    private func save() {
        guard !picked.isEmpty, !saving else { return }
        saving = true
        error = nil
        let typed = name.trimmingCharacters(in: .whitespacesAndNewlines)
        let name = typed.isEmpty ? defaultName : typed
        Task {
            do {
                let remotes = model.hello?.sharedSpaces == true ? remoteMembers : []
                _ = try await model.createGroup(name: name, members: members, remoteMembers: remotes)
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
                VStack(spacing: 28) {
                    VStack(spacing: 16) {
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
                .padding(.horizontal, 20)
                .padding(.top, 8)
                .padding(.bottom, 24)
            }
            .scrollDismissesKeyboard(.interactively)
        }
        .background(Palette.background)
        .onAppear { naming = true }
    }
}
