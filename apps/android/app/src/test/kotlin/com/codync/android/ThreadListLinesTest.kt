package com.codync.android

import com.codync.android.core.Bot
import com.codync.android.core.Computer
import com.codync.android.core.TaskKind
import com.codync.android.core.ThreadGrouping
import com.codync.android.core.ThreadOrigin
import com.codync.android.core.WorkStatus
import com.codync.android.core.WorkTask
import com.codync.android.core.threadSections
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Test

/** The thread list as it is read from the top, whatever its groups are. */
class ThreadListLinesTest {
    private fun thread(id: String, at: Long, status: WorkStatus = WorkStatus.Done, folder: String? = null, kind: TaskKind = TaskKind.Work) =
        WorkTask(id, title = id, status = status, thread = "th-$id", createdAt = at, folder = folder, origin = ThreadOrigin.User, kind = kind)

    private fun lines(vararg work: WorkTask, grouping: ThreadGrouping = ThreadGrouping.Folder, folded: Set<String> = emptySet(), showsAll: Boolean = false): List<ThreadListLine> {
        val ada = WorkingBot(AppState(Computer("mac", "Mac", "mac")), Bot("ada", name = "Ada", work = work.toList()))
        val sections = threadSections(listOf(ada), WorkingBot::bot, { "mac/ada" }, { "Mac" }, grouping)
        return threadListLines(sections, folded, counted = grouping == ThreadGrouping.Status, showsAll)
    }

    private fun read(lines: List<ThreadListLine>) = lines.joinToString(" ") { line ->
        when (line) {
            is ThreadListLine.Label -> listOfNotNull("#${line.title}", line.count).joinToString(":")
            is ThreadListLine.Group -> "${if (line.folded) ">" else "v"}${line.group.title}"
            is ThreadListLine.Plans -> "${if (line.folded) ">" else "v"}Plans"
            is ThreadListLine.Row -> line.row.task.id
            is ThreadListLine.Gap -> "-"
            ThreadListLine.More -> "more"
        }
    }

    private val work = arrayOf(thread("ask", 1, WorkStatus.NeedsYou), thread("old", 2), thread("new", 9), thread("site", 3, folder = "/code/site"),
        thread("fix", 4, folder = "/code/pace"), thread("plan", 5, folder = "/code/pace", kind = TaskKind.Plan))

    @Test fun whatNeedsTheUserComesFirstAndAGroupsPlansOverItsOtherThreads() {
        assertEquals("#Needs you ask #Folders vpace vPlans plan - fix vsite site #Recent new old", read(lines(*work)))
        assertEquals("#Needs you ask #Recent new plan fix site old", read(lines(*work, grouping = ThreadGrouping.None)))
        assertEquals("#Needs you ask #Bots vAda vPlans plan - new fix site old", read(lines(*work, grouping = ThreadGrouping.Bot)))
    }

    @Test fun aFoldedHeadingStaysWithoutItsRows() {
        assertEquals("#Needs you ask #Folders >pace vsite site #Recent new old", read(lines(*work, folded = setOf("folder:/code/pace", "plans/folder:/code/pace"))))
        assertEquals("#Needs you ask #Folders vpace >Plans - fix vsite site #Recent new old", read(lines(*work, folded = setOf("plans/folder:/code/pace"))))
    }

    @Test fun groupedByStatusEachHeadingSaysHowManyThreadsItHas() {
        assertEquals("#Needs you:1 ask #Working:1 run #Waiting:1 plan #Done:4 new fix site old",
            read(lines(*work.map { if (it.id == "plan") it.copy(status = WorkStatus.Waiting) else it }.toTypedArray(), thread("run", 7, WorkStatus.Working), grouping = ThreadGrouping.Status)))
    }

    @Test fun recentShowsItsNewestThreadsUntilAskedForAll() {
        val many = Array(SHOWN_RECENT + 2) { thread("${it + 1}", it + 1L) }
        assertEquals("#Recent 10 9 8 7 6 5 4 3 more", read(lines(*many)))
        assertEquals("#Recent 10 9 8 7 6 5 4 3 2 1", read(lines(*many, showsAll = true)))
        assertEquals("nothing is kept back", "#Recent 8 7 6 5 4 3 2 1", read(lines(*many.take(SHOWN_RECENT).toTypedArray())))
    }

    @Test fun everyLineHasAKeyOfItsOwnAndAThreadAnotherOneInAnotherPart() {
        val keys = lines(*work).map(ThreadListLine::key)
        assertEquals(keys.size, keys.toSet().size)
        fun keyOf(status: WorkStatus) = lines(thread("t", 1, status)).last().key
        assertEquals(keyOf(WorkStatus.Done), keyOf(WorkStatus.Working))
        assertNotEquals(keyOf(WorkStatus.Done), keyOf(WorkStatus.NeedsYou))
    }
}
