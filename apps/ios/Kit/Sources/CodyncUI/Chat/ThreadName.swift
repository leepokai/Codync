import CodyncKit
import SwiftUI

/// A thread as the author of a message, where a bot's name stands: its title in its bot's color, then small the app that
/// started it or `owner`, its bot's name on a page with two bots'. A tap opens it, unless its bot isn't on this computer.
struct ThreadName: View {
    let from: ThreadSender
    var owner: String?
    let color: Color
    /// Opens the thread `task` of `bot`.
    var open: ((_ bot: String, _ task: String) -> Void)?
    @Environment(BotStore.self) private var model

    var body: some View {
        if let open, let botId = from.botId, model.bots[botId] != nil {
            Button { open(botId, from.taskId) } label: { line(opens: true) }
                .buttonStyle(PressScale())
                .accessibilityHint(L10n.tr("Open thread"))
        } else {
            line(opens: false)
        }
    }

    private func line(opens: Bool) -> some View {
        HStack(spacing: Space.s4) {
            Text(from.title).font(.subheadline.weight(.medium)).foregroundStyle(color)
            Group {
                if let small = from.app?.label ?? owner { Text(small).font(.caption) }
                if opens { Image(systemName: "chevron.right").font(.caption2).accessibilityHidden(true) }
            }
            .foregroundStyle(Palette.tertiary)
            .layoutPriority(1)
        }
        .lineLimit(1)
        .contentShape(Rectangle())
        .accessibilityElement(children: .combine)
    }
}
