import CodyncKit
import SwiftUI

/// "on laptop" beside a group's name: the computer that has it.
struct OnComputer: View {
    let owner: GroupOwner

    var body: some View {
        Text(L10n.fill(L10n.tr("on {computer}"), ["computer": owner.computer])).foregroundStyle(Palette.secondary).lineLimit(1)
    }
}

/// The row over the bots of a computer that a group can take in: its name, who else reads the group where it is a `cloud`
/// one, and a note.
struct CandidatesHeading: View {
    let computer: String
    let cloud: Bool
    /// What there is to say while the computer is `away`. Its room is kept all along, over the name, so that no row moves
    /// when the computer goes or comes back; not in a large text, where it would leave a quarter of the screen empty.
    var note: String?
    var away = false
    @Environment(\.dynamicTypeSize) private var textSize

    var body: some View {
        VStack(alignment: .leading, spacing: Space.s2) {
            if let note, !away, !textSize.isAccessibilitySize { Text(note).font(.caption).hidden() }
            Text(verbatim: computer).font(.footnote.weight(.medium)).foregroundStyle(Palette.secondary)
            if cloud {
                Text(L10n.tr("A cloud computer: its provider can read what is said in the group."))
                    .font(.caption)
                    .foregroundStyle(Palette.tertiary)
                    .fixedSize(horizontal: false, vertical: true)
            }
            if let note, away { Text(note).font(.caption).foregroundStyle(Palette.tertiary) }
        }
        .listRowSeparator(.hidden, edges: .bottom)
        .listRowInsets(.bottom, 0)
    }
}

/// A member or candidate: avatar, its whole name (two can begin alike) over what it says of itself, and a trailing control
/// (Grok Bot's member list).
struct MemberRow<Trailing: View>: View {
    let bot: Bot
    var line: String?
    var dimmed = false
    @ViewBuilder let trailing: Trailing

    var body: some View {
        HStack(spacing: Space.s14) {
            CharacterAvatar(bot: bot, size: 32, animated: false)
            VStack(alignment: .leading, spacing: Space.s2) {
                Text(bot.name).foregroundStyle(dimmed ? Palette.secondary : Palette.text)
                if let line { Text(line).font(.caption).foregroundStyle(Palette.secondary) }
            }
            Spacer(minLength: 0)
            trailing
        }
    }
}

/// What a group's title opens: its editor, or who is in it where another computer has it and it is changed there.
public struct GroupSheet: View {
    let group: Bot

    public init(group: Bot) { self.group = group }

    public var body: some View {
        if let owner = group.ownedBy { GroupElsewhereView(group: group, owner: owner) } else { GroupEditorView(group: group) }
    }
}

private struct GroupElsewhereView: View {
    let group: Bot
    let owner: GroupOwner
    @Environment(BotStore.self) private var model
    @Environment(\.dismissModal) private var dismiss
    @State private var confirmDelete: Bot?

    var body: some View {
        VStack(spacing: 0) {
            ModalHeader("Group chat")
            GroupPage(faces: model.members(of: group)) {
                Section {
                    Text(group.name).foregroundStyle(Palette.text)
                    Text(L10n.fill(L10n.tr("This group is on {computer}: change it there."), ["computer": owner.computer]))
                        .font(.subheadline)
                        .foregroundStyle(Palette.secondary)
                }
                Section {
                    ForEach(group.members.compactMap(model.bot)) { MemberRow(bot: $0) {} }
                    ForEach(group.remoteMembers) { MemberRow(bot: $0.bot.face, line: $0.line()) {} }
                } header: {
                    SectionHeading("Members")
                }
                .listRowInsets(.vertical, Space.s10)
                Section {
                    Button(L10n.tr("Delete group chat"), role: .destructive) { confirmDelete = group }
                        .foregroundStyle(Palette.danger)
                }
            }
        }
        .deleteBotConfirmation($confirmDelete) { dismiss() }
    }
}

/// In place of the messages of a group whose computer can't be read now: why.
struct GroupAwayCard: View {
    let group: Bot
    let words: String
    @Environment(BotStore.self) private var model

    var body: some View {
        VStack(spacing: Space.s12) {
            GroupAvatar(members: model.members(of: group), size: 72, animated: false)
            Text(group.name).font(.title2.weight(.semibold)).foregroundStyle(Palette.text)
            Text(words).font(.subheadline).foregroundStyle(Palette.secondary).multilineTextAlignment(.center)
        }
        .frame(maxWidth: .infinity)
        .padding(.horizontal, Space.s24)
    }
}
