package com.codync.android

import com.codync.android.core.Bot
import com.codync.android.core.WorkAction
import com.codync.android.core.WorkStatus
import com.codync.android.core.WorkTask
import com.codync.android.core.WhereKind
import com.codync.android.core.whereLine
import com.codync.android.core.wherePath
import com.codync.android.core.workActions
import com.codync.android.design.MenuItem

/**
 * Where a thread's menu goes and what it runs. A place leaves out what it shows already (null): the thread's page has no
 * Open thread, the Threads row no Details; and what only one has: Usage opens on the thread's page.
 */
internal class ThreadMenuActions(
    val enabled: Boolean,
    val openThread: (() -> Unit)? = null,
    val openChat: (() -> Unit)? = null,
    val details: (() -> Unit)? = null,
    /** How much of its plan its account has used, in the app's language ("Weekly · 42% used"), which it opens in full. */
    val usage: StatusAction? = null,
    val rename: (() -> Unit)? = null,
    /** The computer renames a routine's run too ([WorkTask.canRename]). */
    val routineRunsTalk: Boolean,
    val openLink: (String) -> Unit,
    val run: (WorkAction) -> Unit,
    /** Back to the login its thread fell back from, while it runs on a fallback: its title names that login, in English
     *  ("Switch back to Claude Code"), which the menu translates. */
    val switchBack: StatusAction? = null,
    /** The computer's home folder, which the where item shows as `~`. */
    val home: String,
    val copy: (String) -> Unit,
)

/**
 * What can be done to a thread, in its row's touch-and-hold menu and its page's ⋯ (iOS `ThreadMenu`, the desktop's
 * `threadMenuItems` as far as the phone goes): where it goes (its thread, its pull request in the browser, its bot's chat
 * and details, its account's usage) and renaming it, Switch back on a fallback, what its bot's box does with it, what can be
 * copied, and Drop last.
 */
internal fun threadMenuItems(task: WorkTask, bot: Bot, on: ThreadMenuActions): List<MenuItem> {
    val go = listOfNotNull(
        on.openThread?.let { MenuItem("Open thread", icon = "arrow.triangle.branch", action = it) },
        on.rename?.takeIf { task.canRename(on.routineRunsTalk) }?.let { MenuItem("Rename", icon = "pencil", enabled = on.enabled, action = it) },
        task.pr?.let { pr -> MenuItem("Open pull request", icon = "arrow.triangle.pull") { on.openLink(pr.url) } },
        // The box of threads without a bot has no chat of its own.
        on.openChat?.takeIf { !bot.plain }?.let { MenuItem(if (task.asksInChat) "Answer in chat" else "Open chat", icon = "bubble.left", action = it) },
        on.details?.takeIf { !bot.plain }?.let { MenuItem("Details", icon = "sidebar.right", action = it) },
        on.usage?.let { MenuItem("Usage", icon = "chart.bar.fill", detail = it.title, action = it.run) },
        on.switchBack?.takeIf { task.fallback != null }?.let { MenuItem(it.title, icon = "arrow.counterclockwise", enabled = on.enabled, action = it.run) },
    )
    val actions = workActions(task, bot.work, bot.maxThreads, bot.slowNearLimit)
    val inBox = actions.filter { it != WorkAction.Drop }.mapIndexed { index, action ->
        MenuItem(action.title, icon = action.symbol, destructive = action.destructive, divider = index == 0 && go.isNotEmpty(), enabled = on.enabled) { on.run(action) }
    }
    val copies = listOfNotNull(MenuItem("Copy title", icon = "doc.on.doc", divider = true) { on.copy(task.title) },
        whereItem(task, on))
    // Drop takes it out of the box for good: last, apart, in red.
    val drop = listOfNotNull(MenuItem("Drop", icon = "xmark", destructive = true, divider = true, enabled = on.enabled) { on.run(WorkAction.Drop) }
        .takeIf { WorkAction.Drop in actions })
    return go + inBox + copies + drop
}

/** Where its thread works (its worktree's branch, else its folder) over Copy path; a tap copies the full path. */
private fun whereItem(task: WorkTask, on: ThreadMenuActions): MenuItem? {
    // An empty folder names no place: nothing to show or copy.
    val path = task.wherePath ?: return null
    val place = whereLine(task, on.home) ?: return null
    // "Own folder" is a phrase to translate; a branch or a folder is shown as it is.
    return MenuItem(place.text, icon = place.kind.symbol, verbatim = place.kind != WhereKind.Own, detail = "Copy path") { on.copy(path) }
}
