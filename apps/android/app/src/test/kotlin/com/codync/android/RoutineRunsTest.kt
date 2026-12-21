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

    @Test fun `anything between them starts a new line, and a pause alone does not`() {
        val entries = listOf(run("a", "A"), run("a", "A"), run("b", "B"), run("a", "A"),
            notice("Routine could not finish: no", "a", runId + ("retry" to JsonPrimitive(false))), run("a", "A"),
            notice("Updated routine: A", "a"), run("a", "A"),
            run("a", "A", after = 4_000_000))
        assertEquals(listOf("—", "Routine · A (2)", "Routine · B", "Routine · A", "Routine could not finish: no", "Routine · A",
            "Updated routine: A", "—", "Routine · A (2)"), lines(entries))
        assertEquals("sep-${entries[7].id}", chatItems(entries, emptyList()).let { it[it.lastIndex - 1].id })
    }

    private fun checkIn(i: Int, at: Long) = Entry("c$i", i.toLong(), "b", i.toLong(), "notice", 1, JsonObject(mapOf(
        "text" to JsonPrimitive("Routine · Check in"), "routineId" to JsonPrimitive("c"), "runId" to JsonPrimitive("r$i"))), createdAt = at)

    @Test fun `a twice-daily routine's runs, days apart, are one line under the latest run's separator`() {
        val hour = 3_600_000L
        // 5 PM and 2 AM, from Dec 10 5 PM to Dec 16 5 PM.
        val start = 1_796_922_000_000L
        val runs = List(13) { i -> checkIn(i, start + (i + 1) / 2 * 9 * hour + i / 2 * 15 * hour) }
        assertEquals(listOf(ChatItem.Separator("sep-c0", runs.last().createdAt), ChatItem.Message("c0", runs.last(), true, runs = 13)),
            chatItems(runs, emptyList()))
    }

    @Test fun `a line that starts within the hour of a message gets its own separator once a later run joins it`() {
        val said = Entry("said", 0, "b", 0, "user", 1, JsonObject(mapOf("text" to JsonPrimitive("hi"))), createdAt = 0)
        val later = checkIn(1, 9 * 3_600_000L)
        val items = chatItems(listOf(said, checkIn(0, 60_000), later), emptyList())
        assertEquals(listOf("sep-said", "said", "sep-c0", "c0"), items.map { it.id })
        assertEquals(later.createdAt, (items[2] as ChatItem.Separator).at)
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

    @Test fun `requests in a row in one conversation between bots are one line`() {
        fun asked(id: String, conversation: String, at: Long) = Entry(id, at, "b", at, "notice", 1,
            JsonObject(mapOf("conversation" to JsonObject(mapOf("id" to JsonPrimitive(conversation))))), createdAt = at)
        val runs = chatItems(listOf(asked("a", "dex", 1), asked("b", "dex", 2), asked("c", "owen", 3), asked("d", "dex", 4)), emptyList())
            .filterIsInstance<ChatItem.Conversation>().map { item -> item.entries.map { it.id } }
        assertEquals(listOf(listOf("a", "b"), listOf("c"), listOf("d")), runs)
    }
}
