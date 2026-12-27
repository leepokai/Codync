import CodyncKit
import SwiftUI

/// Change a group chat's name, what it's for and who's in it. Bots are picked like
/// recipients: chips on top, a search, and the bots not in it yet.
public struct GroupEditorView: View {
    @Environment(BotStore.self) private var model
    @Environment(\.dismissModal) private var dismiss
    let groupId: String
    @State private var name: String
    @State private var about: String
    @State private var members: [String]
    /// The bots of other computers in it, and the ones it could take in.
    @State private var remote: [RemoteBot]
    @State private var offered: [GroupCandidate] = []
    /// The group's limits on its room turns; nil from a host without them.
    @State private var limits: [String: Limit]?
    @State private var query = ""
    @State private var adding = false
    @State private var saving = false
    @State private var error: String?
    @State private var confirmDelete: Bot?

    public init(group: Bot) {
        groupId = group.id
        _name = State(initialValue: group.name)
        _about = State(initialValue: group.description)
        _members = State(initialValue: group.members)
        _remote = State(initialValue: group.remoteMembers.map(\.bot))
        _limits = State(initialValue: group.limits)
    }

    private var picked: [Bot] { members.compactMap { model.bots[$0] } }
    private var everyone: [Bot] { picked + remote.map(\.face) }
    /// Bots that can still join, filtered by the search.
    private var candidates: [Bot] { model.roster.filter { !$0.isGroup && !members.contains($0.id) && matches($0) } }
    private var elsewhere: [GroupCandidate] { offered.filter { one in !remote.contains { $0.id == one.id } && matches(one.bot.face) } }
    private var canSave: Bool { !(members.isEmpty && remote.isEmpty) && !saving }

    private func matches(_ bot: Bot) -> Bool {
        let q = query.trimmingCharacters(in: .whitespaces)
        return q.isEmpty || bot.name.localizedCaseInsensitiveContains(q)
    }

    public var body: some View {
        VStack(spacing: 0) {
            ModalHeader("Group chat") {
                if saving {
                    Spinner()
                } else {
                    IconButton("Save", systemImage: "checkmark") { save() }
                        .disabled(!canSave)
                }
            }
            ScrollView {
                VStack(alignment: .leading, spacing: Space.s32) {
                    VStack(spacing: Space.s10) {
                        GroupAvatar(members: everyone, size: 84)
                            .animation(Motion.layout, value: everyone.map(\.id))
                        TextField(defaultName, text: $name)
                            .textFieldStyle(.plain)
                            .font(.title2.weight(.semibold))
                            .foregroundStyle(Palette.text)
                            .multilineTextAlignment(.center)
                            .padding(.top, Space.s6)
                        TextField(L10n.tr("What this group works on"), text: $about, axis: .vertical)
                            .textFieldStyle(.plain)
                            .lineLimit(1...4)
                            .font(.subheadline)
                            .foregroundStyle(Palette.secondary)
                            .multilineTextAlignment(.center)
                    }
                    .frame(maxWidth: .infinity)
                    VStack(alignment: .leading, spacing: 0) {
                        Text(L10n.tr("Members"))
                            .font(.subheadline.weight(.semibold))
                            .foregroundStyle(Palette.secondary)
                            .padding(.bottom, Space.s4)
                        ForEach(picked) { bot in
                            MemberRow(bot: bot) {
                                IconButton("Remove \(bot.name)", systemImage: "xmark") { toggle(bot.id) }
                            }
                            .transition(.opacity)
                        }
                        ForEach(remote) { bot in
                            MemberRow(bot: bot.face, line: standing(bot)) {
                                IconButton("Remove \(bot.face.name)", systemImage: "xmark") { toggle(bot) }
                            }
                            .transition(.opacity)
                        }
                        if adding {
                            TextField(L10n.tr("Search bots"), text: $query)
                                .fieldBox(fill: Palette.surface)
                                .onSubmit { if let first = candidates.first { toggle(first.id) } else if let first = elsewhere.first { toggle(first.bot) } }
                                .padding(.vertical, Space.s6)
                            ForEach(candidates) { bot in
                                candidate(bot) { toggle(bot.id) }
                            }
                            ForEach(GroupCandidate.byComputer(elsewhere), id: \.computer) { computer, bots in
                                CandidatesHeading(computer: computer, bots: bots).padding(.top, Space.s6)
                                ForEach(bots) { one in
                                    candidate(one.bot.face, line: one.online ? nil : L10n.fill(L10n.tr("Asked once {computer} is back"), ["computer": computer])) {
                                        toggle(one.bot)
                                    }
                                }
                            }
                        } else if !candidates.isEmpty || !elsewhere.isEmpty {
                            Button { withAnimation(Motion.layout) { adding = true } } label: {
                                HStack(spacing: Space.s14) {
                                    Image(systemName: "plus").font(.system(size: 16)).foregroundStyle(Palette.secondary).frame(width: 32)
                                    Text(L10n.tr("Add Member")).foregroundStyle(Palette.secondary)
                                    Spacer(minLength: 0)
                                }
                                .frame(minHeight: 48)
                                .contentShape(Rectangle())
                            }
                            .buttonStyle(PressScale())
                        }
                        Text(L10n.tr("The bot that answered last replies. @mention the ones you want, or @all: of several, the last one you mention sums up."))
                            .font(.caption)
                            .foregroundStyle(Palette.tertiary)
                            .padding(.top, Space.s10)
                    }
                    .animation(Motion.layout, value: everyone.map(\.id))
                    if limits != nil {
                        CardSection("Limits", fold: "group.limits") {
                            ForEach(Limit.Key.group, id: \.self) { LimitRows(key: $0, limits: $limits) }
                        }
                        .animation(Motion.layout, value: limits)
                    }
                    if let error {
                        Text(L10n.tr(error)).font(.footnote).foregroundStyle(Palette.danger).transition(.opacity)
                    }
                    if let group = model.bots[groupId] {
                        Button(L10n.tr("Delete group chat"), role: .destructive) { confirmDelete = group }
                            .foregroundStyle(Palette.danger)
                            .buttonStyle(PressScale())
                    }
                }
                .padding(.horizontal, Space.s20)
                .padding(.top, Space.s8)
                .padding(.bottom, Space.s24)
            }
            .scrollDismissesKeyboard(.interactively)
        }
        .background(Palette.background)
        .task { offered = await model.groupCandidates() }
        .deleteBotConfirmation($confirmDelete) { dismiss() }
    }

    /// "Alice, Bob" when no name is typed.
    private var defaultName: String {
        let names = everyone.map(\.name)
        return names.isEmpty ? L10n.tr("Name") : names.joined(separator: ", ")
    }

    private func toggle(_ id: String) {
        withAnimation(Motion.layout) {
            if members.contains(id) { members.removeAll { $0 == id } } else { members.append(id) }
        }
        query = ""
    }

    private func toggle(_ bot: RemoteBot) {
        withAnimation(Motion.layout) {
            if remote.contains(where: { $0.id == bot.id }) { remote.removeAll { $0.id == bot.id } } else { remote.append(bot) }
        }
        query = ""
    }

    /// What the row of another computer's bot says under its name: how it stands, once it was added.
    private func standing(_ bot: RemoteBot) -> String {
        model.bots[groupId]?.remoteMembers.first { $0.id == bot.id }?.line() ?? L10n.fill(L10n.tr("On {computer}"), ["computer": bot.computer])
    }

    private func candidate(_ bot: Bot, line: String? = nil, add: @escaping () -> Void) -> some View {
        Button(action: add) {
            MemberRow(bot: bot, line: line, dimmed: true) {
                Image(systemName: "plus.circle").font(.system(size: 18)).foregroundStyle(Palette.secondary)
            }
        }
        .buttonStyle(PressScale())
        .accessibilityLabel(L10n.fill(L10n.tr("Add {name}"), ["name": bot.name]))
    }

    private func save() {
        saving = true
        error = nil
        let typed = name.trimmingCharacters(in: .whitespacesAndNewlines)
        let finalName = typed.isEmpty ? defaultName : typed
        let about = about.trimmingCharacters(in: .whitespacesAndNewlines)
        Task {
            do {
                var draft = GroupDraft(name: finalName, description: about, members: members,
                                       remote: model.hello?.groupsAcross == true ? remote : nil)
                draft.id = groupId
                draft.pinned = model.bots[groupId]?.pinned
                draft.limits = limits
                try await model.updateGroup(draft)
                dismiss()
            } catch {
                withAnimation(Motion.fade) { self.error = error.localizedDescription }
            }
            saving = false
        }
    }
}
