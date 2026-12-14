package com.codync.android

import com.codync.android.core.Entry
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Test

/** iOS `aRoutinesRunsInARowAreOneCountedLine`. */
class RoutineRunsTest {
    private var seq = 0L
    private fun notice(text: String, routine: String, extra: Map<String, JsonPrimitive> = emptyMap(), after: Long = 0): Entry {
        seq += 1
        val data = mapOf("text" to JsonPrimitive(text), "routineId" to JsonPrimitive(routine)) + extra
        return Entry("e$seq", seq, "b", seq, "notice", 1, JsonObject(data), createdAt = seq * 1000 + after)
    }
    private val runId = mapOf("runId" to JsonPrimitive("r"))
    private fun run(routine: String, name: String, after: Long = 0) = notice("Routine · $name", routine, runId, after)
    private fun lines(entries: List<Entry>) = chatItems(entries, emptyList()).map {
        when (it) {
            is ChatItem.Message -> it.entry.text + if (it.runs > 1) " (${it.runs})" else ""
            is ChatItem.Separator -> "—"
            else -> error("unexpected $it")
        }
    }

    @Test fun `a routine's runs in a row are one counted line under its latest name`() {
        val scouts = List(12) { run("a", "Scout") } + run("a", "Scout triage")
        assertEquals(listOf("—", "Routine · Scout triage (13)"), lines(scouts))
        assertEquals(scouts.first().id, chatItems(scouts, emptyList()).last().id)
    }

    @Test fun `anything between them, and a gap over an hour, starts a new line`() {
        val entries = listOf(run("a", "A"), run("a", "A"), run("b", "B"), run("a", "A"),
            notice("Routine could not finish: no", "a", runId + ("retry" to JsonPrimitive(false))), run("a", "A"),
            notice("Updated routine: A", "a"), run("a", "A"),
            run("a", "A", after = 4_000_000))
        assertEquals(listOf("—", "Routine · A (2)", "Routine · B", "Routine · A", "Routine could not finish: no", "Routine · A",
            "Updated routine: A", "Routine · A", "—", "Routine · A"), lines(entries))
    }

    @Test fun `an older host's failure notice, which has no retry key, stays its own line`() {
        val first = run("a", "A")
        val failed = notice("Routine could not finish: old", "a", runId + ("style" to JsonPrimitive("error")))
        assertEquals(listOf("—", "Routine · A", "Routine could not finish: old"), lines(listOf(first, failed)))
    }

    @Test fun `Show routine runs off hides a run's line and its automatic retry, nothing else`() {
        val workflow = Entry("w", 99, "b", 99, "notice", 1, JsonObject(mapOf("text" to JsonPrimitive("Workflow · Release"),
            "workflowId" to JsonPrimitive("w"), "runId" to JsonPrimitive("wr"), "notice" to JsonPrimitive("workflow"))), createdAt = 99_000)
        val entries = listOf(notice("Created routine: A", "a"), run("a", "A"),
            notice("Routine could not finish: limit. Trying again in 5 minutes.", "a", runId + ("retry" to JsonPrimitive(false)) + ("style" to JsonPrimitive("info"))),
            notice("Routine could not finish: timed out", "a", runId + ("retry" to JsonPrimitive(true)) + ("style" to JsonPrimitive("error"))),
            workflow)
        assertEquals(listOf("Created routine: A", "Routine could not finish: timed out", "Workflow · Release"),
            entries.filterNot { it.isRoutineStatus }.map { it.text })
    }

    @Test fun `an hourly routine's runs, a moment over an hour apart, stay on one line`() {
        assertEquals(listOf("—", "Routine · A (2)"), lines(listOf(run("a", "A"), run("a", "A", after = 3_599_500))))
    }

    @Test fun `requests in a row in one conversation between bots are one line`() {
        fun asked(id: String, conversation: String, at: Long) = Entry(id, at, "b", at, "notice", 1,
            JsonObject(mapOf("conversation" to JsonObject(mapOf("id" to JsonPrimitive(conversation))))), createdAt = at)
        val runs = chatItems(listOf(asked("a", "dex", 1), asked("b", "dex", 2), asked("c", "owen", 3), asked("d", "dex", 4)), emptyList())
            .filterIsInstance<ChatItem.Conversation>().map { item -> item.entries.map { it.id } }
        assertEquals(listOf(listOf("a", "b"), listOf("c"), listOf("d")), runs)
    }
}
