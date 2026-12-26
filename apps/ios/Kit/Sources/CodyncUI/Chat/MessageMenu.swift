import CodyncKit
import SwiftUI

/// A message's long-press menu: its quick reactions, then Copy, then the rest (Reply…). A picture
/// in the message, in the chat or its viewer, shows the same menu with Copy image and Copy name in Copy's place.
/// Its text's menu has Select Text right after Copy (`textItems`).
struct MessageMenu {
    let entry: Entry
    let reactions: ReactionPick
    /// What follows Copy.
    let actions: [MenuItem]
    /// Opens the message's text to select a part of it; nil where it has none of its own.
    var selectText: (() -> Void)?

    /// The plain Copy: the message's text, as it is shown.
    var textCopy: [MenuItem] { Self.copyItems(entry.data.sentText()) }

    /// Copy for `text`, and Select Text where it can be opened.
    static func copyItems(_ text: String?, selectText: (() -> Void)? = nil) -> [MenuItem] {
        [MenuItem("Copy", icon: "square.on.square") { Pasteboard.copy(text) }]
            + (selectText.map { [MenuItem("Select Text", icon: "character.cursor.ibeam", action: $0)] } ?? [])
    }

    func items(copy: [MenuItem]) -> [MenuItem] { copy + actions }

    /// A message's text: Copy, Select Text when the row offers it, then `more` and the rest.
    func textItems(more: [MenuItem] = []) -> [MenuItem] {
        items(copy: Self.copyItems(entry.data.sentText(), selectText: selectText) + more)
    }

    /// The menu of a message's row: Reply where it takes one, then `more`; Select Text where `offersSelectText`.
    static func of(_ entry: Entry, reactions: ReactionPick, reply: (() -> Void)?, selectText: (() -> Void)?,
                   more: [MenuItem] = []) -> MessageMenu {
        let replies = reply.map { [MenuItem("Reply", icon: "arrowshape.turn.up.left", action: $0)] } ?? []
        return MessageMenu(entry: entry, reactions: reactions, actions: replies + more,
                           selectText: offersSelectText(entry) ? selectText : nil)
    }

    /// Select Text goes on every message with text of its own (an artifact card's is only its title), also one that takes
    /// no reply: a chat's rows can't be selected in place.
    static func offersSelectText(_ entry: Entry) -> Bool {
        entry.data.artifact == nil && !(entry.data.text ?? "").trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    /// The menu inside the picture's viewer: what leaves the viewer (Reply) closes it first, and
    /// the reactions are the message's current ones.
    func inViewer(reactions: ReactionPick, close: @escaping () -> Void) -> MessageMenu {
        let actions = actions.map { item in
            var item = item
            let run = item.action
            item.action = { close(); run() }
            return item
        }
        return MessageMenu(entry: entry, reactions: reactions, actions: actions)
    }
}
