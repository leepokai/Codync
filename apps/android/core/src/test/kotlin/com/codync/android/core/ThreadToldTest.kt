package com.codync.android.core

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class ThreadToldTest {
    private fun entry(data: String, kind: String = "user") = Entry("e1", 1, "thread-1", 1, kind, data = Json.parseToJsonElement(data).jsonObject)
    private fun line(data: String) = entry(data).toldLine { it }

    @Test fun `a quote says whose words it is, and that its turn was lowered only when the host says so`() {
        assertEquals(listOf("From Cursor's thread Release note", "Held to Ask for this turn"),
            line("""{"from":"host","held":"ask","level":"ask","fromThread":{"taskId":"t7","title":"Release note","app":{"label":"Cursor"}}}"""))
        assertEquals(listOf("From Cursor", "Held to Auto for this turn"), line("""{"held":"auto","mcp":{"label":"Cursor"}}"""))
        assertEquals(listOf("From Cursor"), line("""{"level":"ask","held":"sometimes","mcp":{"label":"Cursor"}}"""))
        assertEquals(listOf("From thread Release note"), line("""{"from":"host","fromThread":{"taskId":"t7","title":"Release note"}}"""))
        assertEquals(listOf("From the chat"), line("""{"from":"host","relay":true}"""))
        assertEquals(listOf("From another bot"), line("""{"from":"host","botReply":true}"""))
        assertEquals(emptyList<String>(), line("""{"from":"host"}"""))
    }

    @Test fun `a title the host hides never shows`() {
        assertEquals(listOf("From Cursor"), line("""{"from":"host","fromThread":{"taskId":"t7","title":"Cursor thread t7","titleHidden":true,"app":{"label":"Cursor"}}}"""))
        assertEquals(listOf("From another thread"), line("""{"from":"host","fromThread":{"taskId":"t7","title":"thread t7","titleHidden":true}}"""))
    }

    @Test fun `an outside app's message is a quote where it came, never the user's nor what the thread was told first`() {
        val app = entry("""{"text":"Fix login","status":"queued","mcp":{"label":"Cursor"}}""")
        val thread = threadTranscript(listOf(app))
        assertEquals(ThreadTranscript(null, listOf(app)), thread)
        assertEquals(emptyList<Entry>(), thread.queue(working = true))
        assertEquals(listOf(app), thread.hidingQueue(working = true))
        assertEquals(listOf("From Cursor", "Queued"), app.toldLine { it })
    }

    @Test fun `only what the user typed waits in the queue, where it can be edited, removed or sent now`() {
        val mine = entry("""{"text":"also the tests","status":"queued"}""")
        val other = entry("""{"text":"renamed","status":"queued","from":"host","fromThread":{"taskId":"t7","title":"Refactor auth"}}""")
        val app = entry("""{"text":"renamed too","status":"queued","mcp":{"label":"Cursor"}}""")
        val transcript = threadTranscript(listOf(other, app, mine))
        assertEquals(listOf(mine), transcript.queue(working = true))
        assertEquals(listOf(other, app), transcript.hidingQueue(working = true))
    }

    @Test fun `an answer to a thread the user started stays where it came`() {
        val mine = entry("""{"text":"Fix login"}""")
        for (from in listOf("relay", "botReply")) {
            val answer = entry("""{"text":"Use returnTo.","from":"host","$from":true}""")
            assertEquals(ThreadTranscript(null, listOf(mine, answer)), threadTranscript(listOf(mine, answer)))
        }
    }

    @Test fun `a thread's question names its app, a lowered answer and work still going`() {
        fun ask(more: String) = entry("""{"threadAsk":{"taskId":"t1","title":"Fix login"$more}}""", "notice").threadAsk!!
        assertEquals(listOf("Cursor", "Answer held to Ask", "Working"), ask(""","app":{"label":"Cursor"},"held":"ask","status":"working"""").details { it })
        assertEquals(emptyList<String>(), ask(""","status":"done"""").details { it })
        assertEquals(true, ask(""","status":"failed"""").failed)
        assertNull(entry("""{"text":"Message from x"}""", "notice").threadAsk)
    }
}
