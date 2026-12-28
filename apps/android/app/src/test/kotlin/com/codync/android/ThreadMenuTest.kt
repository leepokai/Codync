package com.codync.android

import com.codync.android.core.Bot
import com.codync.android.core.WorkStatus
import com.codync.android.core.WorkTask
import com.codync.android.core.Worktree
import org.junit.Assert.assertEquals
import org.junit.Test

class ThreadMenuTest {
    private val copied = mutableListOf<String>()

    private fun menu(task: WorkTask) = threadMenuItems(task, Bot("b", "Bot", work = listOf(task)),
        ThreadMenuActions(enabled = true, openLink = {}, run = {}, home = "/Users/me", copy = { copied += it }))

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
}
