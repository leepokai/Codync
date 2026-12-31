package com.codync.android

import com.codync.android.core.Bot
import com.codync.android.core.SourceKind
import com.codync.android.core.WorkSource
import com.codync.android.core.WorkStatus
import com.codync.android.core.WorkTask
import com.codync.android.core.Worktree
import org.junit.Assert.assertEquals
import org.junit.Test

class ThreadMenuTest {
    private val copied = mutableListOf<String>()

    private fun menu(task: WorkTask, routineRunsTalk: Boolean = true, rename: (() -> Unit)? = null) = threadMenuItems(task, Bot("b", "Bot", work = listOf(task)),
        ThreadMenuActions(enabled = true, rename = rename, routineRunsTalk = routineRunsTalk, openLink = {}, run = {}, home = "/Users/me", copy = { copied += it }))

    /** The row after Copy title: where the thread works, or Drop when it names no place. */
    private fun where(task: WorkTask) = menu(task).let { items -> items[items.indexOfFirst { it.title == "Copy title" } + 1] }

    @Test fun `where it works is the copy item, its worktree's branch, else its folder with home as ~, over Copy path`() {
        val tree = where(WorkTask("w", "w", WorkStatus.Done, folder = "/w/a/i", worktree = Worktree("codync/fix-login", "/w/a/i")))
        assertEquals(listOf("codync/fix-login", "arrow.triangle.branch", "Copy path", true), listOf(tree.title, tree.icon, tree.detail, tree.verbatim))
        val folder = where(WorkTask("w", "w", WorkStatus.Done, folder = "/Users/me/code/app"))
        assertEquals(listOf("~/code/app", "folder", true), listOf(folder.title, folder.icon, folder.verbatim))
        // "Own folder" is a phrase the menu translates; the tap still copies the real path.
        val own = where(WorkTask("w", "w", WorkStatus.Done, folder = "/Users/me/.codync/threads/1", ownFolder = true))
        assertEquals(listOf("Own folder", false), listOf(own.title, own.verbatim))
        own.action()
        assertEquals(listOf("/Users/me/.codync/threads/1"), copied)
    }

    @Test fun `a thread that names no place has no where item`() {
        assertEquals(listOf("Copy title", "Drop"), menu(WorkTask("w", "w", WorkStatus.Done)).map { it.title })
        assertEquals("an empty folder names no place", listOf("Copy title", "Drop"), menu(WorkTask("w", "w", WorkStatus.Done, folder = "")).map { it.title })
        assertEquals("nor a worktree without a path", listOf("Copy title", "Drop"),
            menu(WorkTask("w", "w", WorkStatus.Done, worktree = Worktree("codync/x"))).map { it.title })
    }

    @Test fun `what its page's bar has no room for is in its menu, how much of its plan is used on Usage`() {
        val failed = WorkTask("w", "w", WorkStatus.Failed)
        var opened = false
        val items = threadMenuItems(failed, Bot("b", "Bot", work = listOf(failed)), ThreadMenuActions(enabled = true, openChat = {}, details = {},
            usage = StatusAction("Weekly · 42% used") { opened = true }, routineRunsTalk = true, openLink = {}, run = {}, home = "", copy = {}))
        assertEquals(listOf("Open chat", "Details", "Usage", "Try again", "Copy title", "Drop"), items.map { it.title })
        val usage = items.single { it.title == "Usage" }
        usage.action()
        assertEquals("Weekly · 42% used" to true, usage.detail to opened)
    }

    @Test fun `a routine's run has Rename only where its host renames it, the user's own thread wherever threads are renamed`() {
        // On a host whose routine runs take messages, then on an older one.
        fun renames(task: WorkTask) = listOf(true, false).map { runsTalk -> menu(task, runsTalk, rename = {}).any { it.title == "Rename" } }
        val own = WorkTask("w", "w", WorkStatus.Done)
        assertEquals(listOf(true, true), renames(own))
        assertEquals("a host before 2.63.0 refuses it", listOf(true, false), renames(own.copy(source = WorkSource(SourceKind.Routine, "nightly"))))
    }
}
