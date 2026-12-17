import CodyncKit
import SwiftUI

/// The compact line a thread's question leaves in the bot's chat: who asked, never what. A tap opens the thread.
struct ThreadAskRow: View {
    let ask: ThreadAsk
    var open: (() -> Void)?

    var body: some View {
        let details = ask.details.map { "· \($0)" }.joined(separator: " ")
        Button { open?() } label: {
            // Where it doesn't fit, what follows the title goes under it, whole.
            ViewThatFits(in: .horizontal) {
                HStack(spacing: 6) { title; tail(details) }
                VStack(spacing: 2) { HStack(spacing: 6) { title }; HStack(spacing: 6) { tail(details) } }
            }
            .font(.footnote)
            .foregroundStyle(ask.failed ? Palette.danger : Palette.secondary)
            .padding(.vertical, 10)
            .frame(maxWidth: .infinity)
            .contentShape(Rectangle())
        }
        .buttonStyle(PressScale())
        .padding(.top, 2)
        .disabled(open == nil)
        .accessibilityElement(children: .combine)
        .accessibilityHint(L10n.tr("Open thread"))
    }

    @ViewBuilder private var title: some View {
        if ask.failed { Image(systemName: "exclamationmark.triangle.fill") }
        Text(L10n.tr("Message from"))
        Image(systemName: "arrow.turn.down.right").font(.caption2)
        Text(ask.title)
            .fontWeight(.semibold)
            .foregroundStyle(ask.failed ? Palette.danger : Palette.text)
            .lineLimit(1)
    }

    @ViewBuilder private func tail(_ details: String) -> some View {
        if !details.isEmpty { Text(details).foregroundStyle(Palette.secondary) }
        Image(systemName: "chevron.right").font(.caption2).foregroundStyle(Palette.tertiary)
    }
}
