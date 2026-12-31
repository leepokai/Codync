import CodyncKit
import SwiftUI

/// What can be done to a thread, in its row's long press and its page's ⋯ (the desktop's `threadMenuItems`, Android's
/// `threadMenuItems`): where it goes (its thread, its pull request, its bot's chat and details, its account's usage) and
/// renaming it, what its bot's box does with it (Switch back first, while its thread runs on a fallback), what can be
/// copied, and Drop last. A place leaves out what it shows already.
@MainActor struct ThreadMenu {
    let task: WorkTask
    let bot: Bot
    /// The computer's home folder, which the where item shows as `~`.
    let home: String
    /// Off while offline: what asks the computer waits.
    let enabled: Bool
    /// The computer renames a routine's run too (`WorkTask.canRename`).
    let routineRunsTalk: Bool
    var openThread: (() -> Void)?
    var openChat: (() -> Void)?
    var details: (() -> Void)?
    /// Opens how much of its plan its account has used; only its own page has that sheet.
    var usage: (() -> Void)?
    /// Nil where the computer can't rename threads (an older host).
    var rename: (() -> Void)?
    let openPull: (PullRequest) -> Void
    let act: (WorkAction) -> Void
    /// "Switch back to Claude Code" while its thread runs on a fallback (`BotStore.switchBack(of:)`).
    var switchBack: (title: String, action: () -> Void)?

    /// Where its thread works (its worktree's branch, else its folder) over Copy path; a tap copies the full path.
    private var whereItem: MenuItem? {
        guard let place = task.whereLine(home: home), let path = place.path else { return nil }
        return MenuItem(place.text, icon: place.kind.symbol, verbatim: true, detail: L10n.tr("Copy path")) { Pasteboard.copy(path) }
    }

    var items: [MenuItem] {
        let actions = WorkSections(bot.work).actions(for: task, maxThreads: bot.maxThreads, slowNearLimit: bot.slowNearLimit)
        var go: [MenuItem] = []
        if let openThread { go.append(MenuItem("Open thread", icon: "arrow.triangle.branch", action: openThread)) }
        if let rename, task.canRename(routineRunsTalk: routineRunsTalk) {
            go.append(MenuItem("Rename", icon: "pencil", enabled: enabled, action: rename))
        }
        if let pr = task.pr { go.append(MenuItem("Open pull request", icon: "arrow.triangle.pull") { openPull(pr) }) }
        // The box of threads without a bot has no chat of its own.
        if !bot.plain, let openChat {
            go.append(MenuItem(task.asksInChat ? "Answer in chat" : "Open chat", icon: "bubble.left", action: openChat))
        }
        if !bot.plain, let details { go.append(MenuItem("Details", icon: "sidebar.right", action: details)) }
        if let usage, let plan = task.plan { go.append(MenuItem("Usage", icon: "chart.bar.fill", detail: plan.line(), action: usage)) }
        let back = switchBack.map { [MenuItem($0.title, icon: "arrow.uturn.backward", verbatim: true, enabled: enabled, action: $0.action)] } ?? []
        let inBox = back + actions.filter { $0 != .drop }.map { action in
            MenuItem(action.title, icon: action.symbol, destructive: action.destructive, enabled: enabled) { act(action) }
        }
        let copy = [MenuItem("Copy title", icon: "doc.on.doc") { Pasteboard.copy(task.title) }]
            + (whereItem.map { [$0] } ?? [])
        let drop = actions.contains(.drop) ? [MenuItem("Drop", icon: "xmark", destructive: true, enabled: enabled) { act(.drop) }] : []
        return [go, inBox, copy, drop].filter { !$0.isEmpty }.enumerated().flatMap { index, part in
            var part = part
            if index > 0 { part[0].divider = true }
            return part
        }
    }
}
