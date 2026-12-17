import CodyncKit
import SwiftUI

/// The compact line requests between a bot and another leave in its chat, or in the thread of its that asked: who, never
/// what. A tap opens their conversation.
struct ConversationLinkRow: View {
    let botId: String
    /// A run of the chat's notices in one conversation, oldest first; never empty.
    let entries: [Entry]
    var open: ((String) -> Void)?
    @Environment(BotStore.self) private var model

    var body: some View {
        let links = entries.compactMap(\.data.conversation)
        if let link = links.last { line(links, link) }
    }

    private func line(_ links: [ConversationLink], _ link: ConversationLink) -> some View {
        let conversation = model.bots[link.id]
        let peer = conversation?.members.first { $0 != botId }.flatMap { model.bots[$0] }
        let waiting = (conversation?.waiting ?? 0) > 0
        let state = links.state(waiting: waiting)
        let failed = links.failed
        return Button { open?(link.id) } label: {
            HStack(spacing: 6) {
                if failed {
                    Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(Palette.danger)
                }
                Text(L10n.fill(L10n.tr(links.lead), ["count": String(links.count)]))
                    .foregroundStyle(failed ? Palette.danger : Palette.secondary)
                if let peer { CharacterAvatar(bot: peer, size: 18, animated: false) }
                Text(link.name).fontWeight(.semibold).foregroundStyle(failed ? Palette.danger : Palette.text)
                if let state {
                    // Never cut off: the name gives way to it.
                    Text("· \(L10n.tr(state))")
                        .foregroundStyle(waiting ? Palette.attention : Palette.secondary)
                        .layoutPriority(1)
                }
                Image(systemName: "chevron.right").font(.caption2).foregroundStyle(Palette.tertiary)
            }
            .lineLimit(1)
            .font(.footnote)
            .padding(.vertical, 10)
            .frame(maxWidth: .infinity)
            .contentShape(Rectangle())
        }
        .buttonStyle(PressScale())
        .padding(.top, 2)
        .disabled(conversation == nil || open == nil)
        .accessibilityElement(children: .combine)
        .accessibilityHint("Opens the conversation")
    }
}
