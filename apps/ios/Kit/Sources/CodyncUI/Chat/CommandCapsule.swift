import CodyncKit
import SwiftUI

/// A command leading a sent message as one token: the symbol of where it comes from and its title, on a fill step, no line.
struct CommandCapsule: View {
    let command: SlashCommand
    /// The registry id of an agent (`BotStore.agentRegistry`), for its logo.
    let agentRegistry: (String) -> String

    var body: some View {
        HStack(spacing: 4) {
            CommandIcon(command: command, agentRegistry: agentRegistry, font: .footnote, size: 14)
            Text(command.title).font(.body.weight(.medium)).lineLimit(1)
        }
        .foregroundStyle(Palette.text)
        .padding(.horizontal, 8)
        .padding(.vertical, 2)
        .background(Palette.field, in: Capsule())
        .accessibilityElement(children: .combine)
        .accessibilityLabel("/\(command.name)")
    }
}

/// A command's icon in the `/` list and a sent bubble's capsule: its source's symbol, or the agent's logo for the agent's own
/// commands and skills.
struct CommandIcon: View {
    let command: SlashCommand
    let agentRegistry: (String) -> String
    let font: Font
    let size: CGFloat

    var body: some View {
        if let agent = command.logo {
            AgentIcon(registry: agentRegistry(agent), size: size)
        } else {
            Image(systemName: command.icon).font(font)
        }
    }
}

/// Reads the computer's skills, which a skill's capsule names (the box's and a sent bubble's), once it is reachable: in a
/// bot's chat and a thread alike.
private struct ReadsInstalledSkills: ViewModifier {
    @Environment(BotStore.self) private var model

    func body(content: Content) -> some View {
        content.task(id: model.connection == .online) {
            if model.connection == .online, model.installedSkills.isEmpty { await model.refreshPlugins() }
        }
    }
}

extension View {
    /// The computer's skills read once it is reachable (`ReadsInstalledSkills`).
    func readsInstalledSkills() -> some View { modifier(ReadsInstalledSkills()) }
}
