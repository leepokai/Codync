package com.codync.android

import com.codync.android.core.Answering
import com.codync.android.core.Entry
import com.codync.android.core.WireJson
import kotlinx.serialization.json.jsonObject
import org.junit.Assert.assertEquals
import org.junit.Test

class GroupStepsTest {
    private fun entry(id: String, turn: Long, author: String, kind: String, data: String, at: Long = 1) =
        Entry(id, 1, "g", 1, kind, turn, WireJson.parseToJsonElement("""{"author":"$author",$data}""").jsonObject, createdAt = at)
    private fun tool(id: String, turn: Long, author: String, at: Long = 1) = entry(id, turn, author, "tool", """"bookkeeping":false""", at)
    private fun says(id: String, turn: Long, author: String, more: String = "") = entry(id, turn, author, "agent", """"text":"$id","final":true$more""")

    /** Desktop `what led to each of two answers at once is one line under its own`. */
    @Test fun `what led to each of two answers at once is one line under its own`() {
        val entries = listOf(tool("passed", 1, "b"), tool("a1", 2, "a"), tool("b1", 3, "b"), tool("a2", 2, "a"), says("b says", 3, "b"), says("a says", 2, "a"), says("b again", 4, "b"))
        fun rows(steps: Map<String, List<Entry>>) = chatItems(entries.filter { it.isChat }, emptyList(), steps = steps).mapNotNull { item ->
            when (item) {
                is ChatItem.Steps -> item.entries.joinToString(" ") { it.id }
                is ChatItem.Message -> item.id
                else -> null
            }
        }
        assertEquals(listOf("b says", "b1", "a says", "a1 a2", "b again"), rows(stepsByAnswer(entries)))
        assertEquals(listOf("b says", "a says", "b again"), rows(emptyMap()))
    }

    /** Desktop `the steps before a question on the way are with those of the answer`. */
    @Test fun `the steps before a question on the way are with those of the answer`() {
        val entries = listOf(tool("before", 2, "a"), says("asks", 0, "a", ""","request":{"to":[{"id":"b","name":"Bo"}]}"""), tool("after", 2, "a"), says("answers", 2, "a"))
        assertEquals(mapOf("answers" to listOf("before", "after")), stepsByAnswer(entries).mapValues { (_, its) -> its.map { it.id } })
    }

    @Test fun `a message that asks others, or was written elsewhere, says so over it`() {
        val to = ""","request":{"to":[{"id":"b","name":"Bo"}]}"""
        val entries = listOf("", "", to, to, ""","fromChat":true""").mapIndexed { index, more -> says("$index", 1, "a", more) }
        assertEquals(listOf(true, false, true, false, true), chatItems(entries, emptyList()).filterIsInstance<ChatItem.Message>().map { it.groupStart })
    }

    @Test fun `who answers unfolds only its own steps of the turn it is in`() {
        val entries = listOf(tool("before", 1, "a", at = 3), tool("mine", 2, "a", at = 5), tool("other", 3, "b", at = 6), tool("next", 2, "a", at = 7))
        assertEquals(listOf("mine", "next"), stepsOf(Answering("a", working = true, startedAt = 5), entries).map { it.id })
        assertEquals(emptyList<Entry>(), stepsOf(Answering("a"), entries))
    }

    @Test fun `names on one line get the same room, and what a short one leaves goes to the others`() {
        assertEquals(listOf(30, 20), evenly(100, listOf(30, 20)))
        assertEquals(listOf(80, 20), evenly(100, listOf(200, 20)))
        assertEquals(listOf(40, 20, 40), evenly(100, listOf(90, 20, 41)))
        assertEquals(emptyList<Int>(), evenly(100, emptyList()))
    }
}
