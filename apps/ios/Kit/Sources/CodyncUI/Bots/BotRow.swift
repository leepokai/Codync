import CodyncKit
import SwiftUI

public struct BotRow: View {
    let bot: Bot
    /// The agent whose logo marks the avatar, if any.
    let agent: String?
    @Environment(BotStore.self) private var model
    @AppStorage(AgentPortraits.storageKey) private var portraitStyle = AgentPortraits.icon

    public init(bot: Bot, agent: String? = nil) {
        self.bot = bot
        self.agent = agent
    }

    private let avatar: CGFloat = 46
    private let rowPadding: CGFloat = 10
    private let lineSpacing: CGFloat = 4

    public var body: some View {
        let original = portraitStyle == AgentPortraits.original
        let members = model.members(of: bot)
        HStack(spacing: 12) {
            AvatarWithStatus(bot: bot, members: members, size: avatar, showsCharacter: !original)
                .background {
                    // Original picture: the agent's picture is the face on every row, a hidden one included.
                    if original && bot.isGroup {
                        GroupAgentFaces(registries: members.map { model.agentRegistry($0.runningAgent) }, size: avatar)
                    } else if original {
                        AgentIcon(registry: model.agentRegistry(bot.runningAgent), size: avatar)
                    }
                }
                .overlay(alignment: .bottomLeading) {
                    if let agent, !original {
                        AgentBadge(registry: model.agentRegistry(agent), size: avatar * 0.4)
                    }
                }
            VStack(alignment: .leading, spacing: lineSpacing) {
                HStack(alignment: .firstTextBaseline) {
                    if bot.pinned {
                        Image(systemName: "pin.fill").font(.caption2).foregroundStyle(Palette.tertiary)
                    }
                    Text(bot.name)
                        .font(.body.weight(.semibold))
                        .foregroundStyle(Palette.text)
                        .lineLimit(1)
                    if model.screen?.agentBot == bot.id {
                        Image(systemName: "cursorarrow.motionlines")
                            .font(.caption)
                            .foregroundStyle(Palette.accent)
                            .accessibilityLabel("Using the computer")
                    }
                    Spacer(minLength: 8)
                    Text(RelativeTime.day(Date(milliseconds: bot.lastAt)))
                        .font(.subheadline)
                        .foregroundStyle(bot.dot != nil ? Palette.text : Palette.tertiary)
                }
                HStack(alignment: .firstTextBaseline, spacing: 6) {
                    preview
                    Spacer(minLength: 4)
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
            line(MessagePreview.text(bot.lastMessage ?? "Something went wrong"), color: Palette.danger)
        case .lastMessage:
            line(MessagePreview.text(bot.lastMessage ?? (bot.isGroup ? "\(bot.members.count) bots" : "\(model.backendName(bot.backend)) · \(bot.folderName)")),
                 color: Palette.secondary)
        }
    }

    private func working(_ text: String) -> some View {
        HStack(spacing: 6) {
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
