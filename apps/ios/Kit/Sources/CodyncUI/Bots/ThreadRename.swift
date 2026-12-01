import CodyncKit
import SwiftUI

/// A thread being renamed (`renameWork`), from its ⋯ menu or its Threads row: the computer it is on, its bot and its task.
struct ThreadRename: Identifiable {
    let store: BotStore
    let botId: String
    let task: WorkTask
    var id: String { "\(botId)/\(task.id)" }
}

extension View {
    /// The sheet that asks `renaming`'s thread for its new name.
    func threadRename(_ renaming: Binding<ThreadRename?>) -> some View {
        codyncSheet(item: renaming) { target in
            RenameSheet("Rename thread", prompt: "Thread name", name: target.task.title, fieldID: "thread-rename-field") {
                try await target.store.renameWork(botId: target.botId, taskId: target.task.id, title: $0)
            }
        }
    }
}
