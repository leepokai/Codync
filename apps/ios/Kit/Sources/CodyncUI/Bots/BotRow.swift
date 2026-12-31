import CodyncKit
import SwiftUI

/// A bot in the drawer's list. What it says under its name is only what goes on now: the chat behind it has the rest.
public struct BotRow: View {
    let bot: Bot
    /// The agent whose logo marks the avatar, if any.
    let agent: String?
    /// The page shows its chat.
    let chosen: Bool
    @Environment(BotStore.self) private var model
    @AppStorage(AgentPortrait.storageKey) private var portraitStyle = AgentPortrait.icon

    public init(bot: Bot, agent: String? = nil, chosen: Bool = false) {
        self.bot = bot
        self.agent = agent
        self.chosen = chosen
    }

    private let avatar: CGFloat = 34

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
        DrawerRow(name: bot.name, chosen: chosen, dot: bot.dot) {
            AvatarWithStatus(bot: bot, size: avatar) { face }
        } beside: {
            if let owner = bot.ownedBy { OnComputer(owner: owner).font(.footnote) }
            if model.screen?.agentBot == bot.id {
                Image(systemName: "cursorarrow.motionlines")
                    .font(.caption)
                    .foregroundStyle(Palette.accent)
                    .accessibilityLabel(L10n.tr("Using the computer"))
            }
        } now: {
            now
        }
        // What it does was last known before the computer went out of reach.
        .opacity(model.isUnreachable ? 0.45 : 1)
    }

    /// The most pressing thing (`Bot.rosterLine`): what needs the user, the chat's own activity, its work in the
    /// background, or that its last turn failed.
    @ViewBuilder private var now: some View {
        switch bot.rosterLine {
        case _ where bot.ownedBy?.reach == .away:
            Text(L10n.fill(L10n.tr("{computer} is away"), ["computer": bot.ownedBy?.computer ?? ""])).foregroundStyle(Palette.secondary)
        case .needsYou: Text(L10n.tr(bot.needsYouLine)).foregroundStyle(Palette.attention)
        case .activity: working(L10n.tr(bot.activity.isEmpty ? "Working…" : bot.activity))
        case .work:
            let work = WorkSections(bot.work)
            if work.working.isEmpty { Text(work.counts()).foregroundStyle(Palette.secondary) } else { working(work.counts()) }
        case .failed: Text(L10n.tr("Something went wrong")).foregroundStyle(Palette.danger)
        case nil: EmptyView()
        }
    }

    private func working(_ text: String) -> some View {
        HStack(spacing: Space.s6) {
            ThinkingOrb(size: 13, color: Palette.secondary)
            Text(text)
        }
        .foregroundStyle(Palette.secondary)
    }
}
