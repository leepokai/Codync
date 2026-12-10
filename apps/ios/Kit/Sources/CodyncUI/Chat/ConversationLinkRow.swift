import CodyncKit
import SwiftUI

/// A request between two bots, in the chat it came from: who this bot is talking with and how it stands. A tap opens
/// their conversation.
struct ConversationLinkRow: View {
    let entry: Entry
    let link: ConversationLink
    var open: ((String) -> Void)?
    @Environment(BotStore.self) private var model

    var body: some View {
        let conversation = model.bots[link.id]
        let state = L10n.tr(link.state(waiting: (conversation?.waiting ?? 0) > 0))
        let text = entry.data.text ?? ""
        Button { open?(link.id) } label: {
            VStack(spacing: 2) {
                HStack(spacing: 6) {
                    Text(L10n.fill(L10n.tr(link.title), ["name": link.name]))
                        .fontWeight(.semibold)
                        .foregroundStyle(Palette.text)
                    Image(systemName: "chevron.right").font(.caption2).foregroundStyle(Palette.tertiary)
                }
                HStack(spacing: 4) {
                    if !text.isEmpty { Text(text) }
                    // Never cut off: the request's text gives way to it.
                    Text(text.isEmpty ? state : "· \(state)").layoutPriority(1)
                }
                .foregroundStyle(link.status == "failed" ? Palette.danger : Palette.secondary)
                .lineLimit(1)
            }
            .font(.footnote)
            .padding(.vertical, 8)
            .frame(maxWidth: .infinity)
            .contentShape(Rectangle())
        }
        .buttonStyle(PressScale())
        .disabled(conversation == nil || open == nil)
        .accessibilityElement(children: .combine)
        .accessibilityHint("Opens the conversation")
    }
}
