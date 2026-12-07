import CodyncKit
import SwiftUI

/// A message to rewind to: in a task's thread, or the bot's chat.
struct RewindTarget: Identifiable {
    let entry: Entry
    let thread: WorkThread?
    var id: String { entry.id }
}

extension View {
    /// Asks before a rewind: the message and everything after it leave the chat, its text comes back to the message
    /// box, and what left the chat stays. When the bot's folder has a version from then, a second button takes it back
    /// too.
    func rewindDialog(_ target: Binding<RewindTarget?>) -> some View {
        modifier(RewindDialog(target: target))
    }
}

private struct RewindDialog: ViewModifier {
    @Binding var target: RewindTarget?
    @State private var folder = false
    @Environment(BotStore.self) private var model

    func body(content: Content) -> some View {
        content
            .codyncDialog("Rewind to this message?", isPresented: presented, message: message) {
                guard let target else { return [] }
                let withFolder = DialogAction("Rewind with folder") { model.rewind(target.entry, folder: true, in: target.thread) }
                return (folder ? [withFolder] : []) + [DialogAction("Rewind") { model.rewind(target.entry, folder: false, in: target.thread) }]
            }
            .task(id: target?.id) {
                folder = false
                guard let target else { return }
                folder = await model.rewindPoint(target.entry, in: target.thread)
            }
    }

    private var presented: Binding<Bool> {
        Binding(get: { target != nil }, set: { if !$0 { target = nil } })
    }

    private var message: String {
        var lines = [
            L10n.tr("This message and everything after it leave the chat, and its text comes back to your message box."),
            L10n.tr("Messages to other bots, tasks, routines and files made since stay."),
        ]
        if folder { lines.append(L10n.tr("Rewind with folder also brings the bot's folder back to how it was then.")) }
        return lines.joined(separator: " ")
    }
}
