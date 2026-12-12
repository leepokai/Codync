package com.codync.android.core

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class NotificationDotTest {
    private fun bot(json: String) = WireJson.decodeFromString<Bot>(json)

    private fun task(status: WorkStatus, origin: ThreadOrigin? = ThreadOrigin.User, dot: NotificationDot? = null) =
        WorkTask("t", status = status, thread = "thread-1", origin = origin, dot = dot)

    @Test fun aFailureClearsOnOpen() {
        assertEquals(true, NotificationDot.Failed.clearsOnOpen)
    }

    @Test fun amberWinsOverRedOverWhite() {
        assertEquals(NotificationDot.NeedsYou, listOf(NotificationDot.Unread, NotificationDot.NeedsYou, NotificationDot.Failed).highestDot { it })
        assertEquals(NotificationDot.Failed, listOf(NotificationDot.Unread, null, NotificationDot.Failed).highestDot { it })
        assertNull(listOf<NotificationDot?>(null).highestDot { it })
        assertEquals("dot-needsYou", NotificationDot.NeedsYou.accessibilityId)
        assertEquals(listOf(NotificationDot.Unread, NotificationDot.Failed), NotificationDot.entries.filter { it.clearsOnOpen })
    }

    private fun heading(vararg work: WorkTask, botStatus: Boolean = false) =
        ThreadGroup("g", ThreadGroupKind.Bot, "Builder", work.map { ThreadRow(Unit, it, it.statusShown(botStatus)) }).folded?.mark

    @Test fun aFoldedHeadingTakesNothingFromABotsThreadsByDefault() {
        assertEquals(ThreadMark.Dot(NotificationDot.Unread), heading(task(WorkStatus.Done, dot = NotificationDot.Unread), task(WorkStatus.Failed, ThreadOrigin.Bot)))
        // The bug: a group with only a bot's failed run kept a coral dot nobody could clear.
        assertNull(heading(task(WorkStatus.Done), task(WorkStatus.Failed, ThreadOrigin.Bot), task(WorkStatus.Working, ThreadOrigin.Bot)))
        assertNull("a failure already seen isn't news", heading(task(WorkStatus.Failed), task(WorkStatus.Working, ThreadOrigin.Bot)))
        assertEquals(ThreadMark.Status(WorkStatus.Working), heading(task(WorkStatus.NeedsYou, ThreadOrigin.Bot), task(WorkStatus.Working)))
        assertNull(heading(task(WorkStatus.Done, ThreadOrigin.Bot)))
    }

    @Test fun withTheSwitchOnAFoldedHeadingTakesTheHighestStatusOfABotsThreads() {
        assertEquals(ThreadMark.Status(WorkStatus.Working), heading(task(WorkStatus.Done), task(WorkStatus.Working, ThreadOrigin.Bot), botStatus = true))
        assertEquals(ThreadMark.Status(WorkStatus.Failed),
            heading(task(WorkStatus.Working, ThreadOrigin.Bot), task(WorkStatus.Stopped, ThreadOrigin.Bot), botStatus = true))
        assertEquals(ThreadMark.Dot(NotificationDot.Unread),
            heading(task(WorkStatus.Failed, ThreadOrigin.Bot), task(WorkStatus.Done, dot = NotificationDot.Unread), botStatus = true))
    }

    @Test fun aBotStartedThreadWaitingOnTheUserIsUnderNeedsYouOnlyWithTheSwitchOn() {
        val roster = listOf(Bot("b", name = "Builder", work = listOf(task(WorkStatus.NeedsYou, ThreadOrigin.Bot))))
        val off = threadSections(roster, { it }, { it.id }, { "Mac" }, ThreadGrouping.None)
        assertEquals(emptyList<Any>(), off.needsYou)
        assertEquals(listOf<ThreadMark?>(null), off.recent.map { it.mark })
        val on = threadSections(roster, { it }, { it.id }, { "Mac" }, ThreadGrouping.None, botStatus = { true })
        assertEquals(listOf<ThreadMark?>(ThreadMark.Status(WorkStatus.NeedsYou)), on.needsYou.map { it.mark })
    }

    @Test fun aBotsChatDotIsTheHostsElseWorkedOutForAnOlderHost() {
        assertEquals(NotificationDot.NeedsYou, bot("""{"id":"b","unread":3,"waiting":1,"dot":"needsYou"}""").dot)
        assertEquals(NotificationDot.Unread, bot("""{"id":"b","unread":2,"dot":"unread"}""").dot)
        // A host before dots: the same rule from the counts.
        assertEquals(NotificationDot.NeedsYou, bot("""{"id":"b","unread":1,"waiting":1}""").dot)
        assertEquals(NotificationDot.Unread, bot("""{"id":"b","unread":2}""").dot)
        assertNull(bot("""{"id":"b"}""").dot)
        // One this app doesn't know (a newer host's) shows none.
        assertNull(bot("""{"id":"b","unread":2,"dot":"sparkle"}""").dot)
    }

    @Test fun aTaskSaysWhoStartedItAndItsDotLeniently() {
        val work = bot("""{"id":"b","work":[
            {"id":"a","status":"done","thread":"thread-a","origin":"user","dot":"unread"},
            {"id":"b","status":"failed","origin":"bot","dot":"failed"},
            {"id":"c","status":"done","origin":"someone","dot":"sparkle"},
            {"id":"d","status":"working"}]}""").work
        assertEquals(listOf(ThreadOrigin.User, ThreadOrigin.Bot, null, null), work.map { it.origin })
        // A thread a bot started has no dot, even if a host sent it one.
        assertEquals(listOf(NotificationDot.Unread, null, null, null), work.map { it.dot })
        // Read back from the phone's own copy.
        assertEquals(work, WireJson.decodeFromString<Bot>(WireJson.encodeToString(Bot.serializer(), Bot("b", work = work))).work)
    }

    @Test fun aThreadABotStartedNeverCountsInTheThreadsTab() {
        val roster = listOf(bot("""{"id":"b","work":[{"id":"t","status":"done","thread":"thread-1","origin":"bot","dot":"unread"}]}"""))
        assertNull(threadsDot(roster) { it })
        val mine = Bot("p", plain = true, work = listOf(task(WorkStatus.Failed, dot = NotificationDot.Failed), task(WorkStatus.Done, dot = NotificationDot.Unread)))
        assertEquals(NotificationDot.Failed, threadsDot(roster + mine) { it })
    }

    @Test fun anOlderHostsThreadsHaveNoDots() {
        val older = bot("""{"id":"b","work":[{"id":"t","status":"failed","thread":"thread-1","dot":"failed"}]}""").work[0]
        assertNull(older.dot)
        assertEquals(ThreadMark.Status(WorkStatus.Failed), older.threadMark(botStatus = false))
    }

    @Test fun aThreadRowHasOneMarkAtItsEnd() {
        // The user's: the dot while unseen, the coral mark dimmed once a failure is seen, nothing once done is seen.
        assertEquals(ThreadMark.Dot(NotificationDot.Unread), task(WorkStatus.Done, dot = NotificationDot.Unread).threadMark(botStatus = false))
        assertEquals(ThreadMark.Dot(NotificationDot.NeedsYou), task(WorkStatus.NeedsYou, dot = NotificationDot.NeedsYou).threadMark(botStatus = false))
        assertEquals(ThreadMark.SeenFailure(WorkStatus.Stopped), task(WorkStatus.Stopped).threadMark(botStatus = false))
        assertNull(task(WorkStatus.Done).threadMark(botStatus = false))
        // Working keeps its spinner, even with something unread.
        assertEquals(ThreadMark.Status(WorkStatus.Working), task(WorkStatus.Working, dot = NotificationDot.Unread).threadMark(botStatus = false))
        // A bot's, by default: no mark at all.
        for (status in listOf(WorkStatus.Failed, WorkStatus.Stopped, WorkStatus.Done, WorkStatus.NeedsYou, WorkStatus.Working, WorkStatus.Waiting)) {
            assertNull(status.name, task(status, ThreadOrigin.Bot).threadMark(botStatus = false))
        }
        // With the switch on: its plain mark, never dimmed, and still never a dot.
        assertEquals(ThreadMark.Status(WorkStatus.Failed), task(WorkStatus.Failed, ThreadOrigin.Bot).threadMark(botStatus = true))
        assertEquals(ThreadMark.Status(WorkStatus.Working), task(WorkStatus.Working, ThreadOrigin.Bot).threadMark(botStatus = true))
        assertNull(task(WorkStatus.Done, ThreadOrigin.Bot).threadMark(botStatus = true))
        assertEquals("mark-failed-seen", ThreadMark.SeenFailure(WorkStatus.Failed).accessibilityId)
        assertEquals("mark-failed", ThreadMark.Status(WorkStatus.Stopped).accessibilityId)
        assertEquals("mark-needsYou", ThreadMark.Status(WorkStatus.NeedsYou).accessibilityId)
    }
}
