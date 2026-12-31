import CodyncKit
import SwiftUI

public struct BotRow: View {
    let bot: Bot
    /// The agent whose logo marks the avatar, if any.
    let agent: String?
    @Environment(BotStore.self) private var model
    @AppStorage(AgentPortrait.storageKey) private var portraitStyle = AgentPortrait.icon

    public init(bot: Bot, agent: String? = nil) {
        self.bot = bot
        self.agent = agent
    }

    private let avatar: CGFloat = 46
    private let rowPadding: CGFloat = Space.s10
    private let lineSpacing: CGFloat = Space.s4

    /// Original picture: the agent's picture is the face on every row, a hidden one included (a group's, its members'
    /// agents). Otherwise the character, with `agent`'s logo in the corner.
    @ViewBuilder private var face: some View {
        let members = model.members(of: bot)
        switch portraitStyle {
        case .original where bot.isGroup:
            let registries = members.map { model.agentRegistry($0.runningAgent) }
            AvatarCluster(count: registries.count, size: avatar) { index, side in
                AgentIcon(registry: registries[index], size: side)
            }
        case .original:
            AgentIcon(registry: model.agentRegistry(bot.runningAgent), size: avatar)
        case .icon:
            BotAvatar(bot: bot, members: members, size: avatar)
                .overlay(alignment: .bottomLeading) {
                    if let agent {
                        AgentBadge(registry: model.agentRegistry(agent), size: avatar * 0.4)
                    }
                }
        }
    }

    public var body: some View {
        HStack(spacing: Space.s12) {
            AvatarWithStatus(bot: bot, size: avatar) { face }
            VStack(alignment: .leading, spacing: lineSpacing) {
                HStack(alignment: .firstTextBaseline) {
                    if bot.pinned {
                        Image(systemName: "pin.fill").font(.caption2).foregroundStyle(Palette.tertiary)
                    }
                    Text(bot.name)
                        .font(.body.weight(.semibold))
                        .foregroundStyle(Palette.text)
                        .lineLimit(1)
                    if let owner = bot.ownedBy { OnComputer(owner: owner).font(.footnote) }
                    if model.screen?.agentBot == bot.id {
                        Image(systemName: "cursorarrow.motionlines")
                            .font(.caption)
                            .foregroundStyle(Palette.accent)
                            .accessibilityLabel(L10n.tr("Using the computer"))
                    }
                    Spacer(minLength: Space.s8)
                    Text(RelativeTime.day(Date(milliseconds: bot.lastAt)))
                        .font(.subheadline)
                        .foregroundStyle(bot.dot != nil ? Palette.text : Palette.tertiary)
                }
                HStack(alignment: .firstTextBaseline, spacing: Space.s6) {
                    preview
                    Spacer(minLength: Space.s4)
                    if let dot = bot.dot { NotificationDotView(dot) }
                }
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.vertical, rowPadding)
        .contentShape(Rectangle())
        .accessibilityElement(children: .combine)
    }

    /// The most pressing thing (`Bot.rosterLine`): what needs the user, the chat's own activity, its work in the
    /// background, otherwise the last message (Grok Bot row behavior).
    @ViewBuilder private var preview: some View {
        switch bot.rosterLine {
        case _ where bot.ownedBy?.reach == .away:
            line(L10n.fill(L10n.tr("{computer} is away"), ["computer": bot.ownedBy?.computer ?? ""]), color: Palette.secondary)
        case .needsYou:
            Label {
                Text(L10n.tr(bot.needsYouLine))
            } icon: {
                ThinkingOrb(state: .listening, size: 16, color: Palette.warning)
            }
                .font(.subheadline)
                .foregroundStyle(Palette.warning)
                .lineLimit(1)
        case .activity:
            working(L10n.tr(bot.activity.isEmpty ? "Working…" : bot.activity))
        case .work:
            let work = WorkSections(bot.work)
            if work.working.isEmpty { line(work.counts(), color: Palette.secondary) } else { working(work.counts()) }
        case .lastMessage where bot.status == "failed":
            line(MessagePreview.text(bot.lastLine() ?? L10n.tr("Something went wrong")), color: Palette.danger)
        case .lastMessage:
            line(MessagePreview.text(bot.lastLine() ?? (bot.isGroup ? L10n.fill(L10n.tr("{count} bots"), ["count": "\(bot.memberCount)"]) : "\(model.backendName(bot.backend)) · \(bot.folderName)")),
                 color: Palette.secondary)
        }
    }

    private func working(_ text: String) -> some View {
        HStack(spacing: Space.s6) {
            ThinkingOrb(size: 13, color: Palette.secondary)
            Text(text).lineLimit(1)
        }
        .font(.subheadline)
        .foregroundStyle(Palette.secondary)
    }

    private func line(_ text: String, color: Color) -> some View {
        Text(text).font(.subheadline).foregroundStyle(color).lineLimit(1)
    }
}
