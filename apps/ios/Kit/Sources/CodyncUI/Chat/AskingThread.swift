import CodyncKit
import SwiftUI

/// After the author's name in a conversation between bots: the thread of theirs that asked. A tap opens it, unless the
/// host hides which it is or its bot isn't on this computer.
struct AskingThread: View {
    let from: ThreadSender
    /// Opens the thread `task` of `bot`.
    var open: ((_ bot: String, _ task: String) -> Void)?
    @Environment(BotStore.self) private var model

    var body: some View {
        if let open, let owner {
            Button { open(owner, from.taskId) } label: { line(opens: true) }
                .buttonStyle(PressScale())
                .accessibilityHint(L10n.tr("Open thread"))
        } else {
            line(opens: false)
        }
    }

    /// The bot whose thread it is, on this computer; nil where the host hides which thread.
    private var owner: String? {
        guard from.titleHidden != true, let botId = from.botId, model.bots[botId] != nil else { return nil }
        return botId
    }

    private func line(opens: Bool) -> some View {
        HStack(spacing: Space.s4) {
            Image(systemName: "arrow.turn.down.right").font(.caption2)
            Text(from.source).lineLimit(1)
            if opens { Image(systemName: "chevron.right").font(.caption2) }
        }
        .font(.caption)
        .foregroundStyle(Palette.tertiary)
        .contentShape(Rectangle())
        .accessibilityElement(children: .combine)
    }
}
