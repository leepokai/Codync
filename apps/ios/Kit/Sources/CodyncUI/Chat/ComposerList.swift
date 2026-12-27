import CodyncKit
import SwiftUI

/// A list above the box, not a menu (the system-menu rule doesn't apply): hugs its rows and scrolls only once they're
/// taller than 280 points.
private struct ComposerList<Rows: View>: View {
    @ViewBuilder let rows: Rows

    var body: some View {
        CappedHeight(max: 280) {
            ViewThatFits(in: .vertical) {
                stack
                ScrollView { stack }.scrollIndicators(.hidden)
            }
        }
        .glass(in: RoundedRectangle(cornerRadius: Radius.xl, style: .continuous))
    }

    private var stack: some View {
        VStack(spacing: 0) { rows }.padding(.vertical, Space.s6)
    }
}

/// A row of a list above the box: its icon, name and what it is, on one line; the app's own words (`own`) show whole.
/// A tap picks it.
private struct ComposerListRow<Icon: View>: View {
    let title: String
    let detail: String
    var own = false
    let pick: () -> Void
    @ViewBuilder let icon: Icon

    var body: some View {
        Button(action: pick) {
            HStack(spacing: Space.s10) {
                icon.fixedTextSize().frame(width: 20)
                let name = Text(title).foregroundStyle(Palette.text)
                let about = Text(detail).foregroundStyle(Palette.secondary)
                if own {
                    WrapLayout(spacing: Space.s10, lineSpacing: Space.s2, fill: .greedy) { name; about }
                } else {
                    name.lineLimit(1).layoutPriority(1)
                    about.lineLimit(1)
                }
                Spacer(minLength: 0)
            }
            .font(.subheadline)
            .multilineTextAlignment(.leading)
            .padding(.horizontal, Space.s14)
            .padding(.vertical, Space.s10)
            .contentShape(Rectangle())
        }
        .buttonStyle(PressScale())
        .accessibilityLabel(title)
        .accessibilityValue(detail)
    }
}

/// The `/` list: each command's icon (the symbol of where it comes from, as its capsule), name and what it does; a tap
/// runs it. While any of the agent's own commands is listed, headings set Codync's (built-in commands, skills) apart from
/// the agent's.
struct CommandList: View {
    let commands: [SlashCommand]
    /// What the user calls an agent (`BotStore.backendName`), for its heading.
    let agentName: (String) -> String
    /// The registry id of an agent (`BotStore.agentRegistry`), for its logo.
    let agentRegistry: (String) -> String
    let pick: (SlashCommand) -> Void

    var body: some View {
        let groups = SlashCommands.groups(commands)
        ComposerList {
            ForEach(groups, id: \.agent) { group in
                if groups.count > 1 || group.agent != nil {
                    Text(group.agent.map(agentName) ?? "Codync")
                        .font(.footnote)
                        .foregroundStyle(Palette.secondary)
                        .lineLimit(1)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding(.horizontal, Space.s14)
                        .padding(.top, Space.s8)
                        .padding(.bottom, Space.s2)
                        .accessibilityAddTraits(.isHeader)
                }
                ForEach(group.commands) { command in
                    ComposerListRow(title: command.shownTitle, detail: command.shownDetail, own: command.isOwn) {
                        pick(command)
                    } icon: {
                        CommandIcon(command: command, agentRegistry: agentRegistry, font: .subheadline, size: 17)
                            .foregroundStyle(Palette.secondary)
                    }
                }
            }
        }
    }
}

/// The `@` list in a group: each member's face, name and description, or its address on another computer; a tap mentions it.
struct MentionList: View {
    let members: [Bot]
    let pick: (Bot) -> Void

    var body: some View {
        ComposerList {
            ForEach(members) { member in
                ComposerListRow(title: member.name, detail: member.description.isEmpty && member.id.contains("@") ? member.id : member.description) {
                    pick(member)
                } icon: {
                    CharacterAvatar(bot: member, size: 18, animated: false)
                }
            }
        }
    }
}
