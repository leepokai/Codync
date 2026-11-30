package com.codync.android.core

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class NotificationDotTest {
    private fun bot(json: String) = WireJson.decodeFromString<Bot>(json)

    private fun task(status: WorkStatus, origin: ThreadOrigin? = ThreadOrigin.User, dot: NotificationDot? = null) =
        WorkTask("t", status = status, thread = "thread-1", origin = origin, dot = dot)

    @Test fun amberWinsOverRedOverWhite() {
        assertEquals(NotificationDot.NeedsYou, listOf(NotificationDot.Unread, NotificationDot.NeedsYou, NotificationDot.Failed).highestDot { it })
        assertEquals(NotificationDot.Failed, listOf(NotificationDot.Unread, null, NotificationDot.Failed).highestDot { it })
        assertNull(listOf<NotificationDot?>(null).highestDot { it })
        assertEquals("dot-needsYou", NotificationDot.NeedsYou.accessibilityId)
        assertEquals(listOf(NotificationDot.Unread, NotificationDot.Failed), NotificationDot.entries.filter { it.clearsOnOpen })
    }

    @Test fun aFoldedHeadingShowsItsDotElseWhatFailedElseWhatWorks() {
        fun mark(vararg work: WorkTask) = ThreadGroup("g", ThreadGroupKind.Bot, "Builder", work.map { ThreadRow(Unit, it) }).foldedMark
        assertEquals(ThreadMark.Dot(NotificationDot.Unread), mark(task(WorkStatus.Done, dot = NotificationDot.Unread), task(WorkStatus.Failed, ThreadOrigin.Bot)))
        assertEquals(ThreadMark.Status(WorkStatus.Failed), mark(task(WorkStatus.Done), task(WorkStatus.Failed, ThreadOrigin.Bot), task(WorkStatus.Working, ThreadOrigin.Bot)))
        // A failure already seen stays dimmed on the heading, as on its row.
        assertEquals(ThreadMark.SeenFailure(WorkStatus.Failed), mark(task(WorkStatus.Failed), task(WorkStatus.Working, ThreadOrigin.Bot)))
        assertEquals(ThreadMark.Status(WorkStatus.Working), mark(task(WorkStatus.Done, ThreadOrigin.Bot), task(WorkStatus.Working, ThreadOrigin.Bot)))
        assertNull(mark(task(WorkStatus.Done, ThreadOrigin.Bot)))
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
        assertEquals(ThreadMark.Status(WorkStatus.Failed), older.threadMark)
    }

    @Test fun aThreadRowHasOneMarkAtItsEnd() {
        // The user's: the dot while unseen, the coral mark dimmed once a failure is seen, nothing once done is seen.
        assertEquals(ThreadMark.Dot(NotificationDot.Unread), task(WorkStatus.Done, dot = NotificationDot.Unread).threadMark)
        assertEquals(ThreadMark.Dot(NotificationDot.NeedsYou), task(WorkStatus.NeedsYou, dot = NotificationDot.NeedsYou).threadMark)
        assertEquals(ThreadMark.SeenFailure(WorkStatus.Stopped), task(WorkStatus.Stopped).threadMark)
        assertNull(task(WorkStatus.Done).threadMark)
        // Working keeps its spinner, even with something unread.
        assertEquals(ThreadMark.Status(WorkStatus.Working), task(WorkStatus.Working, dot = NotificationDot.Unread).threadMark)
        // A bot's: its plain mark, never dimmed.
        assertEquals(ThreadMark.Status(WorkStatus.Failed), task(WorkStatus.Failed, ThreadOrigin.Bot).threadMark)
        assertNull(task(WorkStatus.Done, ThreadOrigin.Bot).threadMark)
        assertEquals("mark-failed-seen", ThreadMark.SeenFailure(WorkStatus.Failed).accessibilityId)
        assertEquals("mark-failed", ThreadMark.Status(WorkStatus.Stopped).accessibilityId)
        assertEquals("mark-needsYou", ThreadMark.Status(WorkStatus.NeedsYou).accessibilityId)
    }
}
