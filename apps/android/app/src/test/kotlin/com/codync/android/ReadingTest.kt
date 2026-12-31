package com.codync.android

import com.codync.android.core.Bot
import com.codync.android.core.Entry
import com.codync.android.core.MirrorEvent
import com.codync.android.core.NotificationDot
import com.codync.android.core.ThreadOrigin
import com.codync.android.core.WorkStatus
import com.codync.android.core.WorkTask
import com.codync.android.core.Outside
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import org.junit.Assert.assertEquals
import org.junit.Test

class ReadingTest {
    private fun message(kind: String = "user", bot: String = "bot") =
        MirrorEvent.EntryChanged(Entry("e", 1, bot, 1, kind, data = buildJsonObject { put("text", "hi") }))

    @Test fun `a message is read where it lands, and a bot counting unread reads all it shows`() {
        val chats = listOf("bot")
        assertEquals(chats, readAfter(listOf(message()), chats))
        assertEquals(emptyList<String>(), readAfter(listOf(message(kind = "tool"), message(bot = "other")), chats))
        assertEquals(chats, readAfter(listOf(MirrorEvent.BotChanged(Bot("bot", unread = 2))), chats))
        assertEquals(emptyList<String>(), readAfter(listOf(MirrorEvent.BotChanged(Bot("bot", unread = 0))), chats))
        // A card still waiting isn't something to read (#366).
        assertEquals(emptyList<String>(), readAfter(listOf(MirrorEvent.BotChanged(Bot("bot", unread = 1, waiting = 1))), chats))
    }

    @Test fun `an alert goes once its chat has dealt with it, here or elsewhere`() {
        fun changed(bot: String, unread: Int, status: String = "idle") = MirrorEvent.BotChanged(Bot(bot, unread = unread, status = status))
        val alerts = mapOf("reply" to "done", "question" to "needsInput", "failure" to "failed")
        // A reply read on the computer: only the end state reaches the phone.
        assertEquals(listOf("reply"), readChats(listOf(changed("reply", 0), message()), alerts))
        assertEquals(emptyList<String>(), readChats(listOf(changed("reply", 0), changed("reply", 1)), alerts))
        // A question stays while the bot waits on it, and goes once answered.
        assertEquals(emptyList<String>(), readChats(listOf(changed("question", 0, "needsYou")), alerts))
        assertEquals(listOf("question"), readChats(listOf(changed("question", 0, "working")), alerts))
        val threadAsking = Bot("question", unread = 0, status = "idle", outside = Outside(status = "needsYou"))
        assertEquals(emptyList<String>(), readChats(listOf(MirrorEvent.BotChanged(threadAsking)), alerts))
        // A failure never counted unread; a chat with no alert has nothing to clear.
        assertEquals(emptyList<String>(), readChats(listOf(changed("failure", 0), changed("none", 0)), alerts))
    }

    private fun threadOf(dot: NotificationDot?, origin: ThreadOrigin? = ThreadOrigin.User) =
        Bot("bot", work = listOf(WorkTask("t", status = WorkStatus.Done, thread = "thread-1", origin = origin, dot = dot)))

    @Test fun aThreadOnScreenIsSeenWhenItsRowTurnsWhiteOrRedNeverAmber() {
        val reading = listOf("thread-1")
        assertEquals(reading, readAfter(listOf(MirrorEvent.BotChanged(threadOf(NotificationDot.Unread))), reading))
        assertEquals(reading, readAfter(listOf(MirrorEvent.BotChanged(threadOf(NotificationDot.Failed))), reading))
        assertEquals(emptyList<String>(), readAfter(listOf(MirrorEvent.BotChanged(threadOf(NotificationDot.NeedsYou))), reading))
        assertEquals(emptyList<String>(), readAfter(listOf(MirrorEvent.BotChanged(threadOf(null))), reading))
    }

    @Test fun aThreadsAlertGoesWithItsDotNotWithItsBotsChat() {
        val alerts = mapOf("bot" to "done", "thread-1" to "failed")
        // The bot's chat read, the thread still unseen: only the chat's alert goes.
        assertEquals(listOf("bot"), readChats(listOf(MirrorEvent.BotChanged(threadOf(NotificationDot.Failed))), alerts))
        assertEquals(listOf("bot", "thread-1"), readChats(listOf(MirrorEvent.BotChanged(threadOf(null))), alerts))
        // A thread's question stays while its card waits, and goes once answered.
        val asked = mapOf("thread-1" to "needsInput")
        assertEquals(emptyList<String>(), readChats(listOf(MirrorEvent.BotChanged(threadOf(NotificationDot.NeedsYou))), asked))
        assertEquals(listOf("thread-1"), readChats(listOf(MirrorEvent.BotChanged(threadOf(NotificationDot.Unread))), asked))
    }

    @Test fun aThreadSeenHereLosesItsWhiteOrRedDotAtOnceButKeepsAmber() {
        val seen = setOf("thread-1")
        assertEquals(null, withSeenThreads(listOf(threadOf(NotificationDot.Unread)), seen)[0].work[0].dot)
        assertEquals(null, withSeenThreads(listOf(threadOf(NotificationDot.Failed)), seen)[0].work[0].dot)
        assertEquals(NotificationDot.NeedsYou, withSeenThreads(listOf(threadOf(NotificationDot.NeedsYou)), seen)[0].work[0].dot)
        assertEquals(NotificationDot.Unread, withSeenThreads(listOf(threadOf(NotificationDot.Unread)), emptySet())[0].work[0].dot)
        // A task with no thread beside a seen one: AppStore's ConcurrentHashMap key set throws on a null lookup.
        val keySet = java.util.concurrent.ConcurrentHashMap.newKeySet<String>().apply { add("thread-1") }
        val unthreaded = Bot("bot", work = listOf(WorkTask("u", status = WorkStatus.Done, thread = null, dot = NotificationDot.Unread)))
        assertEquals(NotificationDot.Unread, withSeenThreads(listOf(unthreaded), keySet)[0].work[0].dot)
    }

    @Test fun aThreadInAHiddenTabKeepsItsTranscriptButIsNotRead() {
        val views = ThreadViews()
        views.open("thread-1")
        assertEquals(true, views.show("thread-1"))
        assertEquals(setOf("thread-1"), views.onScreen)
        // A notification opens another bot's chat: the Threads tab hides, its thread chat stays composed.
        views.hide("thread-1")
        assertEquals(emptySet<String>(), views.onScreen)
        // Back on the tab, it is read again (and seen at once).
        assertEquals(true, views.show("thread-1"))
        views.hide("thread-1")
        assertEquals(true, views.close("thread-1"))
    }

    @Test fun aThreadShownTwiceStaysReadAndHeldUntilTheLastViewGoes() {
        val views = ThreadViews()
        views.open("thread-1"); views.open("thread-1")
        assertEquals(true, views.show("thread-1"))
        assertEquals(false, views.show("thread-1"))
        views.hide("thread-1")
        assertEquals(setOf("thread-1"), views.onScreen)
        views.hide("thread-1")
        assertEquals(emptySet<String>(), views.onScreen)
        assertEquals(false, views.close("thread-1"))
        assertEquals(true, views.close("thread-1"))
    }

    @Test fun aChatIsReadWhileOneOfItsPagesIsOnScreen() {
        val chats = ViewCounts()
        assertEquals("the first shows it", true, chats.add("bot"))
        // A page of it slides away as another comes in: only the last one's end leaves it unread.
        assertEquals(false, chats.add("bot"))
        chats.remove("bot")
        assertEquals(listOf("bot"), readingNow(chats, ThreadViews()))
        chats.remove("bot")
        assertEquals("its tab is behind another", emptyList<String>(), readingNow(chats, ThreadViews()))
    }

    @Test fun aThreadOpenInAHiddenTabIsNeitherReadNorSeen() {
        val views = ThreadViews()
        val chats = ViewCounts().apply { add("bot") }
        views.open("thread-1")
        assertEquals(listOf("bot"), readingNow(chats, views))
        assertEquals(emptyList<String>(), threadsSeen(listOf("bot", "thread-1"), views))
        views.show("thread-1")
        assertEquals(listOf("bot", "thread-1"), readingNow(chats, views))
        assertEquals(listOf("thread-1"), threadsSeen(listOf("bot", "thread-1"), views))
        views.hide("thread-1")
        assertEquals(listOf("bot"), readingNow(chats, views))
        assertEquals(emptyList<String>(), threadsSeen(listOf("thread-1"), views))
    }
}
