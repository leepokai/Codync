package com.codync.android

import com.codync.android.core.Entry
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import kotlinx.serialization.json.putJsonObject
import org.junit.Assert.assertEquals
import org.junit.Test

/** One capsule per round, and the talks that brought nothing here in one line (the desktop's `chat-items.test.ts`). */
class TalkLinesTest {
    private val hour = 3_600_000L

    private fun round(id: String, at: Long, state: String = "answered", brought: Boolean = false, work: Boolean = false) =
        Entry(id, at, "b", at, "notice", 1, buildJsonObject {
            putJsonObject("conversation") { put("id", "dex"); put("name", "Dex"); put("state", state); if (brought) put("brought", true); if (work) put("work", true) }
        }, createdAt = at)

    private fun said(id: String, at: Long) = Entry(id, at, "b", at, "agent", 1, buildJsonObject { put("text", "Hi"); put("final", true) }, createdAt = at)

    /** A capsule as its entry, a line of talks as its entries in brackets, a time separator as a dash. */
    private fun rows(vararg entries: Entry) = chatItems(entries.toList(), emptyList()).map { item ->
        when (item) {
            is ChatItem.Conversation -> item.entry.id
            is ChatItem.Talks -> item.entries.map { it.id }.toString()
            is ChatItem.Steps -> item.id
            is ChatItem.Message -> "message ${item.entry.id}"
            is ChatItem.Separator -> "—"
            is ChatItem.Pending, is ChatItem.Requests -> error("unexpected $item")
        }
    }

    @Test fun `each round with one bot is a capsule of its own`() {
        assertEquals(listOf("—", "a", "b", "c", "d"),
            rows(round("a", 1, brought = true), round("b", 2, brought = true), round("c", 3, state = "waiting"), round("d", 4, state = "done", work = true)))
    }

    @Test fun `talks in a row that brought nothing are one line, however far apart, also a single one`() {
        assertEquals(listOf("—", "[a, b, c]"), rows(round("a", 1), round("b", 2 * hour), round("c", 5 * hour, state = "passed")))
        assertEquals(listOf("—", "[a]"), rows(round("a", 1)))
    }

    @Test fun `any other row between them starts a new line`() {
        assertEquals(listOf("—", "[a]", "message m", "[b]", "w", "[c]"),
            rows(round("a", 1), said("m", 2), round("b", 3), round("w", 4, state = "waiting"), round("c", 5)))
    }

    @Test fun `a talk in the folded line is found by its entry`() {
        val items = chatItems(listOf(said("m", 1), round("a", 2), round("b", 3)), emptyList())
        assertEquals(items.lastIndex, items.rowOf("b"))
    }
}
