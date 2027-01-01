import CodyncKit
import SwiftUI

/// A bot in the drawer's list. Under its name stands what goes on now, or what it is before its first message: the chat behind
/// it has the rest.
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
        DrawerRow(name: bot.name, chosen: chosen, pinned: bot.pinned, dot: bot.dot) {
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
        .faint(model.isUnreachable)
    }

    /// The most pressing thing (`Bot.rosterLine`): what needs the user, the chat's own activity, its work in the
    /// background, the last words of a turn that failed, or what a new one runs on.
    @ViewBuilder private var now: some View {
        switch bot.rosterLine {
        case _ where bot.ownedBy?.reach == .away:
            Text(L10n.fill(L10n.tr("{computer} is away"), ["computer": bot.ownedBy?.computer ?? ""]))
        case .needsYou:
            moving(ThinkingOrb(state: .listening, size: 16, color: Palette.warning), L10n.tr(bot.needsYouLine))
                .foregroundStyle(Palette.attention)
        case .activity: working(L10n.tr(bot.activity.isEmpty ? "Working…" : bot.activity))
        case .work:
            let work = WorkSections(bot.work)
            if work.working.isEmpty { Text(work.counts()) } else { working(work.counts()) }
        case .failed:
            Text(MessagePreview.text(bot.lastLine() ?? L10n.tr("Something went wrong"))).foregroundStyle(Palette.danger)
        case .fresh where bot.isGroup: Text(L10n.fill(L10n.tr("{count} bots"), ["count": "\(bot.memberCount)"]))
        case .fresh: Text("\(model.backendName(bot.backend)) · \(bot.folderName)")
        case nil: EmptyView()
        }
    }

    private func working(_ text: String) -> some View { moving(ThinkingOrb(size: 13, color: Palette.secondary), text) }

    private func moving(_ orb: ThinkingOrb, _ text: String) -> some View {
        HStack(spacing: Space.s6) {
            orb
            Text(text)
        }
    }
}
