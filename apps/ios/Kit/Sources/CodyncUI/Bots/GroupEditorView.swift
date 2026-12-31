import CodyncKit
import SwiftUI

/// Change a group chat's name, what it's for and who's in it: the members, and under Add Member a search and the bots
/// not in it yet.
public struct GroupEditorView: View {
    @Environment(BotStore.self) private var model
    @Environment(\.dismissModal) private var dismiss
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    let groupId: String
    @State private var name: String
    @State private var about: String
    @State private var members: [String]
    /// The bots of other computers in it, and the ones it could take in.
    @State private var remote: [RemoteBot]
    @State private var offered: [GroupCandidate] = []
    /// The group's limits on its room turns; nil from a host without them.
    @State private var limits: [String: Limit]?
    @Folded("group.limits") private var limitsFolded: Bool
    @State private var query = ""
    @State private var adding = false
    @State private var saving = false
    @State private var error: String?
    @State private var confirmDelete: Bot?

    public init(group: Bot) {
        groupId = group.id
        _name = State(initialValue: OneLine.text(group.name))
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
            GroupPage(faces: everyone) {
                Section {
                    NameField(name: $name, prompt: defaultName)
                    TextField(L10n.tr("What this group works on"), text: $about, axis: .vertical)
                        .font(.subheadline)
                        .foregroundStyle(Palette.secondary)
                }
                memberGroup
                if limits != nil { limitGroup }
                if let error {
                    Section {} footer: { Text(L10n.tr(error)).font(.footnote).foregroundStyle(Palette.danger) }
                }
                if let group = model.bots[groupId] {
                    Section {
                        Button(L10n.tr("Delete group chat"), role: .destructive) { confirmDelete = group }
                            .foregroundStyle(Palette.danger)
                    }
                }
            }
            .animation(Motion.reduced(Motion.layout, reduceMotion), value: limits)
            .scrollDismissesKeyboard(.interactively)
        }
        .task { offered = await model.groupCandidates() }
        .deleteBotConfirmation($confirmDelete) { dismiss() }
    }

    private var memberGroup: some View {
        Section {
            ForEach(picked) { bot in
                MemberRow(bot: bot) { remove(bot) { toggle(bot.id) } }
            }
            ForEach(remote) { bot in
                MemberRow(bot: bot.face, line: standing(bot)) { remove(bot.face) { toggle(bot) } }
            }
            if adding {
                addRow("magnifyingglass") {
                    TextField(L10n.tr("Search bots"), text: $query)
                        .plainTextInput()
                        .onSubmit { if let first = candidates.first { toggle(first.id) } else if let first = elsewhere.first { toggle(first.bot) } }
                }
                ForEach(candidates) { bot in
                    candidate(bot) { toggle(bot.id) }
                }
                ForEach(GroupCandidate.byComputer(elsewhere), id: \.computer) { computer, bots in
                    VStack(alignment: .leading, spacing: Space.s2) { CandidatesHeading(computer: computer, bots: bots) }
                        .listRowSeparator(.hidden, edges: .bottom)
                        .listRowInsets(.bottom, 0)
                    ForEach(bots) { one in
                        candidate(one.bot.face, line: one.online ? nil : RemoteMember.State.asking.line(on: computer)) {
                            toggle(one.bot)
                        }
                    }
                }
            } else if !candidates.isEmpty || !elsewhere.isEmpty {
                Button { Motion.animate { adding = true } } label: {
                    addRow("plus") { Text(L10n.tr("Add Member")).foregroundStyle(Palette.text) }
                }
            }
        } header: {
            SectionHeading("Members")
        } footer: {
            Text(L10n.tr("The bot that answered last replies. @mention the ones you want, or @all: of several, the last one you mention sums up."))
                .font(.caption)
                .foregroundStyle(Palette.secondary)
        }
        .listRowInsets(.vertical, Space.s10)
    }

    private var limitGroup: some View {
        Section {
            if !limitsFolded {
                ForEach(Limit.Key.group, id: \.self) { LimitRows(key: $0, limits: $limits) }
            }
        } header: {
            SectionHeading("Limits", folded: $limitsFolded, wholeLine: true)
        }
    }

    private func remove(_ bot: Bot, action: @escaping () -> Void) -> some View {
        IconButton("Remove \(bot.name)", systemImage: "xmark", action: action)
            // Its glyph at the rows' edge, and no taller than the face.
            .padding(.trailing, -Space.s8)
            .padding(.vertical, -Space.s2)
    }

    /// A row under the members that adds one, its symbol where their faces are.
    private func addRow(_ symbol: String, @ViewBuilder words: () -> some View) -> some View {
        HStack(spacing: Space.s14) {
            Image(systemName: symbol).font(.body).fixedTextSize().foregroundStyle(Palette.secondary).frame(width: 32, height: 32).accessibilityHidden(true)
            words().alignmentGuide(.listRowSeparatorLeading) { $0[.leading] }
        }
    }

    /// "Alice, Bob" when no name is typed.
    private var defaultName: String {
        let names = everyone.map(\.name)
        return names.isEmpty ? L10n.tr("Name") : names.joined(separator: ", ")
    }

    private func toggle(_ id: String) {
        Motion.animate {
            if members.contains(id) { members.removeAll { $0 == id } } else { members.append(id) }
        }
        query = ""
    }

    private func toggle(_ bot: RemoteBot) {
        Motion.animate {
            if remote.contains(where: { $0.id == bot.id }) { remote.removeAll { $0.id == bot.id } } else { remote.append(bot) }
        }
        query = ""
    }

    /// What the row of another computer's bot says under its name: how it stands, once it was added.
    private func standing(_ bot: RemoteBot) -> String {
        model.bots[groupId]?.remoteMembers.first { $0.id == bot.id }?.line() ?? RemoteMember.State.allowed.line(on: bot.computer)
    }

    private func candidate(_ bot: Bot, line: String? = nil, add: @escaping () -> Void) -> some View {
        Button(action: add) {
            MemberRow(bot: bot, line: line, dimmed: true) {
                Image(systemName: "plus.circle").font(.system(size: 18)).foregroundStyle(Palette.secondary)
            }
        }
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

/// A group's name, whole however long: the field wraps, but what it holds is one line, and Return ends the typing.
private struct NameField: View {
    @Binding var name: String
    let prompt: String
    @FocusState private var typing: Bool

    var body: some View {
        TextField(prompt, text: $name, axis: .vertical)
            .foregroundStyle(Palette.text)
            .submitLabel(.done)
            .focused($typing)
            .onChange(of: name) { old, new in
                let line = OneLine.edited(old, to: new)
                guard line != new else { return }
                // After the edit's own update: a field in a list's row doesn't show what the name becomes within it.
                Task {
                    name = line ?? old
                    if line == nil { typing = false }
                }
            }
    }
}
