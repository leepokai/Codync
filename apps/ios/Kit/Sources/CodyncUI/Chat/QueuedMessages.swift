import CodyncKit
import SwiftUI

/// The user's messages waiting behind the bot's work, above the composer: each one line, brought back to the box to edit
/// (`recallQueued`), sent now into the running turn (`steer`) or taken back. An older computer has none of these, so the
/// rows only show (one before 2.59.0 has no Edit). One for a group on another computer goes once that one answers, a bot's of
/// this computer too, which isn't the user's to edit. Under a task's thread (`workThread`) they are that thread's.
struct QueuedMessages: View {
    let entries: [Entry]
    @Environment(BotStore.self) private var model
    @Environment(\.workThread) private var thread
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    private static let verticalPadding = Space.s2
    private enum QueueEnd { case fits, more, end }
    @State private var queueEnd = QueueEnd.fits

    var body: some View {
        VStack(spacing: 0) {
            if queueEnd != .fits {
                let count = "\(L10n.tr("Queued")) · \(entries.count)"
                Text(count + (queueEnd == .more ? " ↓" : ""))
                    .font(.caption)
                    .foregroundStyle(Palette.secondary)
                    .padding(.top, Space.s4)
            }
            list
        }
        .background(Palette.surface)
        .clipShape(RoundedRectangle(cornerRadius: Radius.l, style: .continuous))
        .animation(Motion.reduced(Motion.layout, reduceMotion), value: entries.map(\.id))
    }

    private var list: some View {
        // A long queue scrolls, so every row stays in reach and the chat keeps its room.
        ScrollViewReader { proxy in
            CappedHeight(max: 190) {
                ScrollView {
                    VStack(spacing: 0) {
                        ForEach(entries) { entry in
                            row(entry).id(entry.id).transition(.move(edge: .bottom).combined(with: .opacity))
                        }
                    }
                    .padding(.vertical, Self.verticalPadding)
                }
                .onScrollGeometryChange(for: QueueEnd.self) { geometry in
                    let height = geometry.contentSize.height
                    guard height > geometry.containerSize.height + 1 else { return .fits }
                    // scrollTo anchors the row itself, leaving the stack’s bottom padding below it.
                    return geometry.visibleRect.maxY < height - Self.verticalPadding - 1 ? .more : .end
                } action: { _, now in
                    queueEnd = now
                }
                .scrollIndicators(.hidden)
                .scrollBounceBehavior(.basedOnSize)
            }
            // It stays where it is, the oldest (next to go) in view; a message sent from here shows that it arrived.
            .onChange(of: entries.last?.id) {
                guard let newest = entries.last, let nonce = newest.data.clientNonce, nonce == model.lastSentNonce else { return }
                withAnimation(Motion.reduced(Motion.layout, reduceMotion)) { proxy.scrollTo(newest.id, anchor: .bottom) }
            }
        }
    }

    private func row(_ entry: Entry) -> some View {
        let files = entry.data.attachments ?? []
        let elsewhere = entry.isUndelivered
        let text = MessagePreview.text(entry.replyQuote.text.isEmpty ? files.map(\.name).joined(separator: ", ") : entry.replyQuote.text)
        return HStack(spacing: Space.s2) {
            // Its files show as a symbol, and by name when it has no words.
            if !files.isEmpty {
                Image(systemName: files.allSatisfy(\.isImage) ? "photo" : "doc")
                    .font(.footnote)
                    .foregroundStyle(Palette.secondary)
                    .accessibilityHidden(true)
                    .padding(.trailing, Space.s4)
            }
            VStack(alignment: .leading, spacing: 0) {
                Text(entry.kind == "agent" ? "\(model.authorName(entry.data.author)): \(text)" : text)
                    .font(.subheadline)
                    .foregroundStyle(Palette.text)
                    .lineLimit(1)
                if elsewhere {
                    Text(entry.data.error.map { L10n.tr($0) } ?? L10n.fill(L10n.tr("Waits for {computer}"), ["computer": entry.data.waitsFor ?? ""]))
                        .font(.caption)
                        .foregroundStyle(entry.data.error == nil ? Palette.tertiary : Palette.danger)
                        .lineLimit(2)
                }
            }
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.vertical, model.supportsQueueActions ? 0 : Space.s8)
            if model.supportsQueueActions {
                Group {
                    if model.supportsRecall, entry.kind == "user" {
                        IconButton("Edit", systemImage: "pencil") { model.recallQueued(entry, in: thread) }
                    }
                    if !elsewhere { IconButton("Send now", systemImage: "arrow.turn.down.right") { model.steer(entry, in: thread) } }
                    IconButton("Remove", systemImage: "trash") { model.unqueue(entry, in: thread) }
                }
                .disabled(model.answering[entry.id] != nil || entry.data.steering == true)
            }
        }
        .padding(.leading, Space.s14)
        .padding(.trailing, Space.s4)
    }
}
