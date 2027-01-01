package com.codync.android.screenshots

import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.onLast
import com.codync.android.LinkPage
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.long
import org.junit.Assert.assertEquals
import org.junit.Test

/** A probe, never merged: how the Threads list reads a computer's older threads, 65 of them on three pages, and where Back leaves it. */
class OlderThreadsPagedTest : Screens() {
    @Test fun `older-threads-recent`() = screen(twist = { if (name == MAC) older(null) }) {
        page(LinkPage.Threads)
        told("the tab shows")
        assertEquals(listOf(FIRST), pages())
        reach("Show more")
        tap("Show more")
        told("Show more was tapped")
        assertEquals("the end is far below", listOf(FIRST), pages())
        reach("Old 30")
        told("at the first page's last row")
        assertEquals(listOf(FIRST, SECOND), pages())
        reach("Old 60")
        told("at the second page's last row")
        assertEquals(listOf(FIRST, SECOND, THIRD), pages())
        reach("Old 65")
        told("at the last row of all")
        assertEquals("none are left", listOf(FIRST, SECOND, THIRD), pages())
    }

    @Test fun `older-threads-folded`() = screen(twist = { if (name == MAC) older(ATTIC) }) {
        page(LinkPage.Threads)
        told("the tab shows")
        assertEquals("the open group reaches past the screen", listOf(FIRST), pages())
        reach("attic")
        tap("attic")
        told("the group is folded, the end in view")
        assertEquals("rows that land in a folded group leave the end in view", listOf(FIRST, SECOND, THIRD), pages())
        tap("attic")
        reach("Old 65")
        told("unfolded, at the last row of all")
    }

    @Test fun `older-threads-back`() = screen(twist = { if (name == MAC) { older(ATTIC); opened(20) } }) {
        page(LinkPage.Threads)
        reach("Old 20")
        val before = place("Old 20")
        tap("Old 20")
        told("its thread is open")
        back()
        println("PROBE older-threads-back | Old 20 stood at $before and stands at ${place("Old 20")} after Back")
        assertEquals("Back leads to where the list was", before, place("Old 20"))
    }

    /** Two pages that hold only what the bots' own work has; only the third brings rows. */
    @Test fun `older-threads-known`() = screen(twist = { if (name == MAC) known() }) {
        page(LinkPage.Threads)
        told("the tab shows")
    }

    private fun place(row: String) = compose.onAllNodes(hasText(row)).onLast().fetchSemanticsNode().positionInRoot.y

    private fun StoryApp.pages(): List<Long?> = computers.first { it.name == MAC }.calls.filter { it.method == "olderThreads" }.map { it.body["before"]?.jsonPrimitive?.long }

    private fun StoryApp.told(moment: String) = println("PROBE ${test.methodName} | $moment | pages asked: " + pages().map { NAMES[it] ?: "before $it" })

    private fun StoryComputer.older(folder: String?) {
        answer("olderThreads", page(1..30, more = true, folder))
        answer("olderThreads", page(31..60, more = true, folder), """{"before": $SECOND}""")
        answer("olderThreads", page(61..65, more = false, folder), """{"before": $THIRD}""")
    }

    private fun StoryComputer.opened(row: Int) {
        answer("threadEntries", """{"entries": []}""", """{"threadId": "old-thread-$row"}""")
        answer("refreshThreadPr", """{"pr": null}""", """{"threadId": "old-thread-$row"}""")
    }

    private fun StoryComputer.known() {
        fun row(bot: String, thread: String, title: String, ended: Long) = """{"botId": "$bot", "id": "task-thread-$thread", "title": "$title", "status": "done", "thread": "thread-$thread",
            "createdAt": ${ended - 240_000}, "endedAt": $ended}"""
        answer("olderThreads", """{"threads": [${row("relay", "notes", "Draft the 1.4 release notes", 1781687400000)}, ${row("scout", "chart", "Add a weekly pace chart", 1781687220000)}], "more": true}""")
        answer("olderThreads", """{"threads": [${row("relay", "readme", "Update the README for weekly totals", 1781682240000)}], "more": true}""", """{"before": 1781687220000}""")
        answer("olderThreads", page(1..5, more = false, null), """{"before": 1781682240000}""")
    }

    private fun page(rows: IntRange, more: Boolean, folder: String?) = rows.joinToString(", ", """{"threads": [""", """], "more": $more}""") { row ->
        """{"botId": "scout", "id": "old-$row", "title": "Old ${row.toString().padStart(2, '0')}", "status": "done", "thread": "old-thread-$row", "createdAt": ${ended(row) - 60_000},
            "endedAt": ${ended(row)}, "folder": ${folder?.let { "\"$it\"" }}}"""
    }

    private companion object {
        const val MAC = "MacBook Pro"
        const val ATTIC = "/Users/demo/code/attic"
        fun ended(row: Int): Long = Story.now - 8 * 86_400_000L - row * 3_600_000L
        val FIRST: Long? = null
        val SECOND: Long? = ended(30)
        val THIRD: Long? = ended(60)
        val NAMES = mapOf(FIRST to "first", SECOND to "second", THIRD to "third")
    }
}
