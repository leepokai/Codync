package com.codync.android.core

import kotlinx.serialization.json.jsonObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Test

class OlderThreadsTest {
    private fun json(text: String) = WireJson.parseToJsonElement(text).jsonObject
    private fun task(id: String, endedAt: Long) = WorkTask(id, "Task $id", WorkStatus.Done, endedAt = endedAt)

    @Test fun aPageReadsEachRowWithItsBot() {
        val page = OlderThreads.decode(json("""{"threads":[
            {"botId":"b1","id":"t1","title":"One","status":"done","thread":"x","endedAt":200},
            {"botId":"b2","id":"t2","status":"spinning"},
            {"id":"t3","status":"done"},
            {"botId":"plain","id":"t4","status":"failed","endedAt":100}
        ],"more":true}"""))
        assertEquals(listOf("b1" to "t1", "plain" to "t4"), page.threads.map { it.botId to it.task.id })
        assertEquals("One", page.threads.first().task.title)
        assertEquals(true, page.more)
        assertEquals(100L, page.before)
        assertFalse(OlderThreads.decode(json("""{"threads":[]}""")).more)
        assertNull(OlderThreads().before)
    }

    @Test fun aRestartKeepsTheRowsListedUntilTheFirstPageReplacesThem() {
        val paged = OlderThreads(listOf(OlderThread("b1", task("t1", 50)), OlderThread("b1", task("t2", 40))), more = false)
            .keep("b1", listOf(task("t3", 60)), emptyList())
        val restarted = paged.restarted()
        assertNull("the next page asked is the first", restarted.before)
        assertEquals(true, restarted.more && restarted.stale)
        assertEquals("still listed, so the list keeps its order", setOf("t1", "t2", "t3"), restarted.of("b1").map { it.id }.toSet())
        // A thread leaving its bot's work during the catch-up stays over the first page.
        val first = restarted.keep("b1", listOf(task("t4", 70)), emptyList()) + OlderThreads(listOf(OlderThread("b1", task("t1", 50))), more = true)
        assertFalse(first.stale)
        assertEquals(50L, first.before)
        assertEquals("the stale rows went with the first page", listOf("t4", "t1"), first.of("b1").map { it.id })
    }

    @Test fun theMirrorsCopyReadsBackStale() {
        val paged = OlderThreads(listOf(OlderThread("plain", task("t1", 50))), more = false).keep("b1", listOf(task("t3", 60)), emptyList())
        val cached = OlderThreads.cached(paged.encode())
        assertEquals(paged.shown, cached.threads)
        assertEquals(true, cached.stale && cached.more)
        assertNull(cached.before)
    }

    @Test fun aThreadDroppedFromTheStaleRowsStaysOutOfTheFirstPage() {
        val rows = listOf(OlderThread("b1", task("t1", 50)), OlderThread("b1", task("t2", 40)))
        // The page was asked before the drop reached the computer.
        val first = OlderThreads(rows, more = true).restarted().drop("b1", "t1") + OlderThreads(rows, more = false)
        assertEquals(listOf("t2"), first.of("b1").map { it.id })
    }

    @Test fun pagesAddOnlyThreadsNotHeld() {
        val first = OlderThreads(listOf(OlderThread("b1", task("t1", 300)), OlderThread("b2", task("t1", 250))), more = true)
        val next = first + OlderThreads(listOf(OlderThread("b1", task("t1", 300)), OlderThread("b1", task("t2", 200))), more = false)
        assertEquals(listOf("b1" to "t1", "b2" to "t1", "b1" to "t2"), next.threads.map { it.botId to it.task.id })
        assertFalse(next.more)
        assertEquals(listOf("t1", "t2"), next.of("b1").map { it.id })
    }

    @Test fun aThreadThatLeavesItsBotsWorkStaysAsItLastReadWithoutMovingTheCursor() {
        val paged = OlderThreads(listOf(OlderThread("b1", task("t1", 50)), OlderThread("b1", task("t2", 40))), more = true)
        val reopened = WorkTask("t1", "Reopened", WorkStatus.Done, endedAt = 90)
        val live = WorkTask("t3", "Live", WorkStatus.Working)
        val kept = paged.keep("b1", listOf(reopened, live), listOf(live))
        assertEquals(listOf("Reopened", "Task t2"), kept.of("b1").map { it.title })
        assertEquals(40L, kept.before)
        assertEquals(kept, kept.keep("b1", listOf(live), listOf(live)))
    }

    @Test fun aDroppedThreadThatLeavesItsBotsWorkIsNotKept() {
        val dropped = OlderThreads(listOf(OlderThread("b1", task("t2", 40))), more = true).drop("b1", "t2").drop("b1", "t1")
        assertEquals(emptyList<WorkTask>(), dropped.keep("b1", listOf(task("t1", 90)), emptyList()).of("b1"))
    }

    @Test fun aRenamedOlderThreadTakesItsNameHere() {
        val list = OlderThreads(listOf(OlderThread("b1", task("t1", 50)), OlderThread("b2", task("t1", 40))), more = true)
            .keep("b1", listOf(task("t2", 90)), emptyList())
            .retitle("b1", "t1", " New\n  name ").retitle("b1", "t2", "Also new")
        assertEquals("as the computer saved it, on one line", listOf("New name", "Task t1"), list.threads.map { it.task.title })
        assertEquals(listOf("Also new"), list.kept.map { it.task.title })
    }

    @Test fun theBotsOwnRowWins() {
        val own = WorkTask("t1", "Reopened", WorkStatus.Working)
        val merged = mergedWork(listOf(own), listOf(task("t1", 100), task("t2", 50)))
        assertEquals(listOf(own, task("t2", 50)), merged)
    }

    @Test fun theChoiceFromAnotherDeviceIsHeard() {
        assertEquals(MirrorEvent.ThreadKeepDays(30), MirrorEvent.decode(json("""{"type":"threadKeepDays","days":30}""")))
        assertEquals(MirrorEvent.Ignored, MirrorEvent.decode(json("""{"type":"threadKeepDays"}""")))
    }
}
