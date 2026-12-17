import CodyncKit
import SwiftUI

/// After the author's name in a conversation between bots: the thread of theirs that asked. A tap opens it, unless the
/// host hides which it is or it is no longer here.
struct AskingThread: View {
    let from: ThreadSender
    var open: ((PushedThread) -> Void)?
    @Environment(BotStore.self) private var model

    var body: some View {
        if let open, let thread {
            Button {
                Analytics.shared.capture(.outsideThreadOpened(.question))
                open(thread)
            } label: { line(opens: true) }
                .buttonStyle(PressScale())
                .accessibilityHint(L10n.tr("Open thread"))
        } else {
            line(opens: false)
        }
    }

    private var thread: PushedThread? {
        guard from.titleHidden != true, let botId = from.botId else { return nil }
        return model.task(from.taskId, of: botId).map { PushedThread(botId: botId, task: $0) }
    }

    private func line(opens: Bool) -> some View {
        HStack(spacing: 4) {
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
