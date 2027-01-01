import CodyncKit
import SwiftUI

public extension View {
    /// The one "Delete <bot>?" confirmation, used wherever a bot can be deleted.
    /// Setting `bot` presents it; `onDeleted` runs after the store deletes it.
    func deleteBotConfirmation(_ bot: Binding<Bot?>, onDeleted: @escaping () -> Void = {}) -> some View {
        modifier(DeleteBotConfirmation(bot: bot, onDeleted: onDeleted))
    }

}

public extension Bot {
    /// What deleting it leaves.
    var deleteMessage: String {
        if let ownedBy { return L10n.fill(L10n.tr("This computer's bots leave it. The group stays on {computer}."), ["computer": ownedBy.computer]) }
        return isGroup ? "Its bots and their own chats stay." : "Files it changed on your computer stay as they are."
    }
}

private struct DeleteBotConfirmation: ViewModifier {
    @Binding var bot: Bot?
    let onDeleted: () -> Void
    @Environment(BotStore.self) private var model

    func body(content: Content) -> some View {
        content.confirmation(
            L10n.fill(L10n.tr("Delete {name}?"), ["name": bot?.name ?? ""]),
            isPresented: Binding(get: { bot != nil }, set: { if !$0 { bot = nil } }),
            message: bot?.deleteMessage
        ) {
            // Captured now: the dialog clears `bot` before running the action.
            let target = bot
            return [DialogAction(target?.isGroup == true ? "Delete group chat" : "Delete bot and its conversation", destructive: true) {
                if let target { model.delete(target) }
                onDeleted()
            }]
        }
    }
}
