package com.codync.android.core

import kotlinx.serialization.json.Json
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** The thread list open under a finger: rows keep their places, whatever becomes of their threads. */
class ThreadPlacesTest {
    private fun work(id: String, status: WorkStatus = WorkStatus.Done, at: Long, folder: String? = null) = WorkTask(id, id, status, createdAt = at, folder = folder)

    private fun list(grouping: ThreadGrouping, vararg work: WorkTask): ThreadSections<Bot> =
        threadSections(listOf(Bot("b1", name = "Ada", cwd = "/a", work = work.toList())), { it }, { it.id }, { "Mac" }, grouping)

    private fun ids(rows: List<ThreadRow<Bot>>) = rows.joinToString("") { it.task.id }

    @Test fun `a thread that needs you says so where it stands`() {
        val held = list(ThreadGrouping.None, work("a", at = 1), work("b", WorkStatus.Working, at = 2), work("c", at = 3))
        val now = list(ThreadGrouping.None, work("a", at = 1), work("b", WorkStatus.NeedsYou, at = 2), work("c", at = 3))
        assertEquals("its own order puts it on top", "b", ids(now.needsYou))
        val shown = now.inPlaces(held)
        assertEquals("" to "cba", ids(shown.needsYou) to ids(shown.recent))
        assertEquals(WorkStatus.NeedsYou, shown.recent.first { it.task.id == "b" }.task.status)
    }

    @Test fun `a new thread waits while older ones come at the end`() {
        val held = list(ThreadGrouping.Folder, work("a", at = 5), work("b", at = 6, folder = "/x"))
        val now = list(ThreadGrouping.Folder, work("new", at = 9), work("newer", at = 8, folder = "/x"), work("a", at = 5), work("b", at = 6, folder = "/x"),
            work("c", at = 2), work("d", at = 1, folder = "/x"), work("e", at = 3, folder = "/y"))
        val shown = now.inPlaces(held)
        assertEquals("ac", ids(shown.recent))
        assertEquals(listOf("x:bd", "y:e"), shown.groups.map { "${it.title}:${ids(it.rows)}" })
    }

    @Test fun `a thread that is gone leaves the list with its heading`() {
        val held = list(ThreadGrouping.Status, work("a", WorkStatus.Working, at = 1), work("b", at = 2), work("c", at = 3))
        val shown = list(ThreadGrouping.Status, work("b", at = 2), work("c", at = 3)).inPlaces(held)
        assertEquals(listOf(StatusGroup.Rest to "cb"), shown.byStatus.map { (status, rows) -> status to ids(rows) })
    }

    @Test fun `a list opened before its threads came shows them`() {
        assertEquals("a", ids(list(ThreadGrouping.None, work("a", at = 1)).inPlaces(list(ThreadGrouping.None)).recent))
    }

    @Test fun `a thread is known by its task or by the bot its chat is with`() {
        val task = work("w1", at = 1).copy(thread = "t1")
        val byTask = ThreadReference("mac", "b1", ThreadReference.Name.Task("w1"))
        val byThread = ThreadReference("mac", "b1", ThreadReference.Name.Thread("t1"))
        assertTrue(byTask.names(task) && byThread.names(task))
        assertFalse(byTask.names(work("t1", at = 1)) || byThread.names(work("w1", at = 1)))
        for (reference in listOf(byTask, byThread)) assertEquals(reference, Json.decodeFromString<ThreadReference>(Json.encodeToString(reference)))
    }
}
