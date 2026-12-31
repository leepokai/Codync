package com.codync.android

import com.codync.android.core.Bot
import com.codync.android.core.Computer
import com.codync.android.core.OlderThreads
import com.codync.android.core.WireJson
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class ThreadKeepDaysTest {
    private fun hello(text: String) = WireJson.parseToJsonElement(text).jsonObject

    @Test fun anOlderHostHasNoChoice() {
        assertNull(threadKeepDays(hello("""{"version":"2.60.0"}""")))
        assertNull(threadKeepDays(null))
        assertEquals(0, threadKeepDays(hello("""{"threadKeepDays":0}""")))
        assertEquals(30, threadKeepDays(hello("""{"threadKeepDays":30}""")))
    }

    @Test fun theComputersOwnNumberIsAChoiceToo() {
        assertEquals(listOf(0 to "Keep forever", 7 to "After 7 days", 30 to "After 30 days", 90 to "After 90 days"), threadKeepChoices(30))
        assertEquals(listOf(0, 7, 14, 30, 90), threadKeepChoices(14).map { it.first })
        assertEquals("After 365 days", threadKeepChoices(365).last().second)
    }

    @Test fun theComputersEventListsOlderThreadsAgainEvenUnderTheSameChoice() {
        val listed = AppState(Computer("fixture", "Studio", "fixture"), hello = hello("""{"threadKeepDays":30}"""), olderThreads = OlderThreads(emptyList(), more = true))
        assertEquals(listed, listed.withThreadKeepDays(30))
        // Still listed until the first page is read again, so the list doesn't shrink and grow back.
        assertEquals(true, listed.heardThreadKeepDays(30).olderThreads?.stale)
        // A page asked before the cleanup is let go, even when the list was not read yet.
        assertEquals(2, listed.heardThreadKeepDays(30).heardThreadKeepDays(30).olderThreadsGeneration)
        val dropped = listed.heardThreadKeepDays(30)
        assertEquals(true, dropped.takingOlderThreads(listed.olderThreadsGeneration, OlderThreads(emptyList(), more = false)).olderThreads?.stale)
        assertEquals(false, dropped.takingOlderThreads(dropped.olderThreadsGeneration, OlderThreads(emptyList(), more = false)).olderThreads?.more)
        // A page that fails is let go (and the first page asked again) only once the list was dropped since it was asked.
        assertEquals(false, listed.droppedOlderThreadsSince(listed.olderThreadsGeneration))
        assertEquals(true, dropped.droppedOlderThreadsSince(listed.olderThreadsGeneration))
        val chosen = listed.withThreadKeepDays(7)
        assertEquals(7 to true, threadKeepDays(chosen.hello) to chosen.olderThreads?.stale)
    }

    @Test fun anotherComputersDatabaseForgetsItsOlderThreadsAtOnce() {
        val listed = AppState(Computer("fixture", "Studio", "fixture"), cachedBotThreadStatus = true,
            olderThreads = OlderThreads.decode(hello("""{"threads":[{"botId":"b1","id":"t1","status":"done","endedAt":200}],"more":true}""")))
        val forgot = listed.forgettingOlderThreads()
        assertNull(forgot.olderThreads)
        assertNull(forgot.cachedBotThreadStatus)
        assertEquals(true, forgot.droppedOlderThreadsSince(listed.olderThreadsGeneration))
        assertEquals(true, forgot.wantsFirstOlderThreads)
        assertEquals(false, listed.copy(olderThreads = listed.olderThreads?.copy(stale = false)).wantsFirstOlderThreads)
    }

    @Test fun aThreadPastItsBotsWorkIsFoundPagesBack() = runBlocking {
        val asked = mutableListOf<Long?>()
        val page = { id: String, at: Int, more: Boolean -> hello("""{"threads":[{"botId":"b1","id":"$id","thread":"th-$id","status":"done","endedAt":$at}],"more":$more}""") }
        val query: suspend (Long?) -> JsonObject = { before -> asked += before; if (before == null) page("new", 200, true) else page("old", 100, false) }
        val found = findOlderThread({ it.id == "old" }, { 0 }, query)
        assertEquals("old", found?.task?.id)
        assertEquals(listOf<Long?>(null, 200), asked)
        assertEquals("a notification names it by its thread", "old", findOlderThread({ it.thread == "th-old" }, { 0 }, query)?.task?.id)
        assertNull("gone", findOlderThread({ it.id == "gone" }, { 0 }, query))
        // Deleted while its page was on its way: that page counts for nothing.
        var generation = 0
        val deleted: suspend (Long?) -> JsonObject = { if (generation++ == 0) page("old", 100, false) else { generation = 1; hello("""{"threads":[],"more":false}""") } }
        assertNull(findOlderThread({ it.id == "old" }, { generation.coerceAtMost(1) }, deleted))
        // Held where its page reads it, and the Threads list still asks for its first page.
        val state = AppState(Computer("fixture", "Studio", "fixture"), bots = listOf(Bot("b1"), Bot("b2")), olderThreads = OlderThreads(stale = true).found(found!!))
        assertEquals(listOf("old"), state.olderThreads?.of("b1")?.map { it.id })
        assertEquals(listOf("old", null), listOf("b1", "b2").map { bot -> state.heldTask(bot) { it.id == "old" }?.id })
        assertEquals(true, state.wantsFirstOlderThreads)
    }

    @Test fun aLaterPageThatFailsAfterACleanupAsksTheFirstPageAgain() = runBlocking {
        val held = OlderThreads.decode(hello("""{"threads":[{"botId":"b1","id":"t1","status":"done","endedAt":200}],"more":true}"""))
        val state = MutableStateFlow(AppState(Computer("fixture", "Studio", "fixture"), hello = hello("""{"threadKeepDays":30}"""), olderThreads = held))
        val asked = mutableListOf<Long?>()
        val taken = state.readOlderThreads(held.before, state.value.olderThreadsGeneration) { before ->
            asked += before
            if (asked.size == 1) {
                state.value = state.value.heardThreadKeepDays(30)
                error("the host went away")
            }
            hello("""{"threads":[{"botId":"b1","id":"t2","status":"done","endedAt":100}],"more":false}""")
        }
        assertEquals(listOf<Long?>(200, null), asked)
        assertEquals(listOf("t2"), state.value.olderThreads?.threads?.map { it.task.id })
        assertEquals("only the page taken, not the one let go", listOf(listOf("t2")), taken.map { page -> page.threads.map { it.task.id } })
        // A failure with the list still held is the reader's to show.
        assertEquals("kept", runCatching { state.readOlderThreads(null, state.value.olderThreadsGeneration) { error("kept") } }.exceptionOrNull()?.message)
    }
}
