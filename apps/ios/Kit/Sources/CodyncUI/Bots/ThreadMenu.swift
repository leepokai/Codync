import CodyncKit
import SwiftUI

/// What can be done to a thread, in its row's long press and its page's ⋯ (the desktop's `threadMenuItems`, Android's
/// `threadMenuItems`): where it goes (its thread, its pull request, its bot's chat and details) and renaming it, what
/// its bot's box does with it, what can be copied, and Drop last. A place leaves out what it shows already.
@MainActor struct ThreadMenu {
    let task: WorkTask
    let bot: Bot
    let store: BotStore
    var openThread: (() -> Void)?
    var openChat: (() -> Void)?
    var details: (() -> Void)?
    var rename: (() -> Void)?
    let openPull: (PullRequest) -> Void
    let act: (WorkAction) -> Void

    var items: [MenuItem] {
        let actions = WorkSections(bot.work).actions(for: task, maxThreads: bot.maxThreads)
        let offline = store.isOffline
        var go: [MenuItem] = []
        if let openThread { go.append(MenuItem("Open thread", icon: "arrow.triangle.branch", action: openThread)) }
        if let rename, task.canRename, store.renamesThreads {
            go.append(MenuItem("Rename", icon: "pencil", enabled: !offline, action: rename))
        }
        if let pr = task.pr { go.append(MenuItem("Open pull request", icon: "arrow.triangle.pull") { openPull(pr) }) }
        // The box of threads without a bot has no chat of its own.
        if !bot.plain, let openChat {
            go.append(MenuItem(task.status == .needsYou ? "Answer in chat" : "Open chat", icon: "bubble.left", action: openChat))
        }
        if !bot.plain, let details { go.append(MenuItem("Details", icon: "sidebar.right", action: details)) }
        let inBox = actions.filter { $0 != .drop }.map { action in
            MenuItem(action.title, icon: action.symbol, destructive: action.destructive, enabled: !offline) { act(action) }
        }
        let copy = [MenuItem("Copy title", icon: "doc.on.doc") { Pasteboard.copy(task.title) }]
            + (task.wherePath.map { path in [MenuItem("Copy folder path", icon: "folder") { Pasteboard.copy(path) }] } ?? [])
        let drop = actions.contains(.drop) ? [MenuItem("Drop", icon: "xmark", destructive: true, enabled: !offline) { act(.drop) }] : []
        return [go, inBox, copy, drop].filter { !$0.isEmpty }.enumerated().flatMap { index, part in
            var part = part
            if index > 0 { part[0].divider = true }
            return part
        }
    }
}
