import CodyncKit
import SwiftUI

/// "on laptop" beside a group's name: the computer that has it.
struct OnComputer: View {
    let owner: GroupOwner

    var body: some View {
        Text(L10n.fill(L10n.tr("on {computer}"), ["computer": owner.computer])).foregroundStyle(Palette.secondary).lineLimit(1)
    }
}

/// Over the bots of a computer that a group can take in: its name, and who else reads the group then.
struct CandidatesHeading: View {
    let computer: String
    let bots: [GroupCandidate]

    var body: some View {
        Text(verbatim: computer).font(.footnote.weight(.medium)).foregroundStyle(Palette.secondary).lineLimit(1)
        if bots.contains(where: \.cloud) {
            Text(L10n.tr("A cloud computer: its provider can read what is said in the group."))
                .font(.caption)
                .foregroundStyle(Palette.tertiary)
                .fixedSize(horizontal: false, vertical: true)
        }
    }
}

/// A member or candidate: avatar, name (what it says of itself under it), and a trailing control (Grok Bot's member list).
struct MemberRow<Trailing: View>: View {
    let bot: Bot
    var line: String?
    var dimmed = false
    @ViewBuilder let trailing: Trailing

    var body: some View {
        HStack(spacing: Space.s14) {
            CharacterAvatar(bot: bot, size: 32, animated: false)
            VStack(alignment: .leading, spacing: Space.s2) {
                Text(bot.name).foregroundStyle(dimmed ? Palette.secondary : Palette.text).lineLimit(1)
                if let line { Text(line).font(.caption).foregroundStyle(Palette.secondary).lineLimit(1) }
            }
            Spacer(minLength: 0)
            trailing
        }
        .frame(minHeight: 48)
        .contentShape(Rectangle())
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
            ScrollView {
                VStack(alignment: .leading, spacing: Space.s32) {
                    VStack(spacing: Space.s10) {
                        GroupAvatar(members: model.members(of: group), size: 84)
                        Text(group.name).font(.title2.weight(.semibold)).foregroundStyle(Palette.text).multilineTextAlignment(.center)
                        Text(L10n.fill(L10n.tr("This group is on {computer}: change it there."), ["computer": owner.computer]))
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
                        ForEach(group.members.compactMap(model.bot)) { MemberRow(bot: $0) {} }
                        ForEach(group.remoteMembers) { MemberRow(bot: $0.bot.face, line: $0.line()) {} }
                    }
                    Button(L10n.tr("Delete group chat"), role: .destructive) { confirmDelete = group }
                        .foregroundStyle(Palette.danger)
                        .buttonStyle(PressScale())
                }
                .padding(.horizontal, Space.s20)
                .padding(.top, Space.s8)
                .padding(.bottom, Space.s24)
            }
        }
        .background(Palette.background)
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
