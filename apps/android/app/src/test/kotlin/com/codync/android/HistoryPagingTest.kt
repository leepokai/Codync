package com.codync.android

import com.codync.android.core.Entry
import com.codync.android.core.SharedFile
import com.codync.android.core.WireJson
import com.codync.android.core.call
import com.codync.android.core.hidingCalls
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.encodeToString
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.buildJsonArray
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.longOrNull
import kotlinx.serialization.json.put
import kotlinx.serialization.json.putJsonObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test

class HistoryPagingTest {
    @Test fun `paging waits until the earlier row is on screen and a page would move the chat`() {
        assertFalse(pageEarlier(settled = false, visible = true, loading = false, shown = 10, floor = 40, askedShown = -1, askedFloor = Long.MAX_VALUE))
        assertFalse(pageEarlier(settled = true, visible = false, loading = false, shown = 10, floor = 40, askedShown = -1, askedFloor = Long.MAX_VALUE))
        assertFalse(pageEarlier(settled = true, visible = true, loading = true, shown = 10, floor = 40, askedShown = -1, askedFloor = Long.MAX_VALUE))
        assertTrue(pageEarlier(settled = true, visible = true, loading = false, shown = 10, floor = 40, askedShown = -1, askedFloor = Long.MAX_VALUE))
        assertFalse(pageEarlier(settled = true, visible = true, loading = false, shown = 10, floor = 40, askedShown = 10, askedFloor = 40))
        assertTrue(pageEarlier(settled = true, visible = true, loading = false, shown = 10, floor = 20, askedShown = 10, askedFloor = 40))
        assertTrue(pageEarlier(settled = true, visible = true, loading = false, shown = 12, floor = 40, askedShown = 10, askedFloor = 40))
    }

    @Test fun `a page of only tool or thought rows still moves the window`() {
        // A full window of chat rows, and below it a page from the computer holding no chat row.
        val chatStart = Residency.PAGE + 1L
        val chat = (chatStart until chatStart + Residency.DEFAULT_WINDOW).map { row(it, "user") }
        val page = (1L..Residency.PAGE.toLong()).map { row(it, if (it % 2 == 0L) "tool" else "thought") }
        val stored = (page + chat).sortedByDescending { it.seq }.map { WireJson.encodeToString(it) }
        fun floor(residency: Residency) =
            windowRows(stored.asSequence().map(::storedRow), residency.limit("a"), Long.MAX_VALUE).map { it.entry }.minOf { it.seq }
        val open = Residency(setOf("a"))
        assertEquals(chatStart, floor(open))
        assertEquals(1L, floor(open.copy(windows = mapOf("a" to open.widened("a")))))
    }

    @Test fun `a window stops once its rows pass the byte budget, its newest row always kept`() {
        val stored = (10L downTo 1L).map { WireJson.encodeToString(row(it, "user")) }
        val threeRows = stored.take(3).sumOf { it.length }.toLong()
        assertEquals((8L..10L).toList(), windowRows(stored.asSequence().map(::storedRow), 10, threeRows).map { it.entry }.map { it.seq })
        assertEquals(listOf(10L), windowRows(stored.asSequence().map(::storedRow), 10, 1).map { it.entry }.map { it.seq })
        assertEquals((6L..10L).toList(), windowRows(stored.asSequence().map(::storedRow), 5, Long.MAX_VALUE).map { it.entry }.map { it.seq })
    }

    @Test fun `an oversized newest payload stays one short row and keeps its seq`() {
        val filler = "F".repeat(PER_MESSAGE_CHARS + 1)
        val huge = WireJson.encodeToString(row(10, "user").copy(data = buildJsonObject { put("text", filler) }))
        assertTrue(huge.length > PER_MESSAGE_CHARS)
        val kept = windowRows(sequenceOf(storedRow(huge)), 10, PER_MESSAGE_CHARS.toLong() + 1_000).map { it.entry }
        assertEquals(listOf(10L), kept.map { it.seq })
        assertFalse(filler in kept.single().text)
        assertTrue(kept.single().text.length < 200)
        assertTrue(kept.single().isStoredStub)
        assertEquals(STORED_STUB_ID, kept.single().text)
        assertEquals(storedStubText(huge.length.toLong()), kept.single().text)
        assertFalse(kept.single().text.contains(' '))
        assertEquals(huge.length.toLong(), kept.single().data["storedChars"]?.jsonPrimitive?.longOrNull)
    }

    @Test fun `windowRows keeps an oversized row as the mirror's two slices`() {
        val filler = "F".repeat(PER_MESSAGE_CHARS + 1)
        val payload = WireJson.encodeToString(row(10, "user").copy(data = buildJsonObject { put("text", filler) }))
        val mirrorRow = storedRow(payload)
        assertEquals(PAYLOAD_HEAD_CHARS, mirrorRow.text.length)
        assertEquals(PAYLOAD_TAIL_CHARS, mirrorRow.tail!!.length)
        assertEquals(payload.length.toLong(), mirrorRow.chars)
        val kept = windowRows(sequenceOf(mirrorRow), 10, PER_MESSAGE_CHARS.toLong() + 1_000).single()
        assertTrue(kept.entry.isStoredStub)
        assertFalse(filler in kept.entry.text)
        assertEquals(STORED_STUB_ID, kept.entry.text)
    }

    @Test fun `an oversized reply past the window edge keeps the quote it answers`() {
        val filler = "F".repeat(PER_MESSAGE_CHARS + 1)
        // Longer than the 128-character tail: only the projection from the whole row can reach it.
        val quoted = "q".repeat(300)
        val quote = buildJsonObject { put("id", "e-42"); put("author", "user"); put("text", quoted) }
        // The host writes `replyTo` after the body, so neither the head nor the tail of an oversized row holds it.
        val payload = WireJson.encodeToString(row(10, "agent").copy(data = buildJsonObject {
            put("text", filler)
            put("final", true)
            put("replyTo", quote)
        }))
        val mirror = storedRow(payload)
        assertFalse("replyTo" in mirror.text)
        val kept = windowRows(sequenceOf(mirror), 10, PER_MESSAGE_CHARS.toLong() + 1_000).single().entry
        assertTrue(kept.isStoredStub)
        assertEquals("e-42", kept.replyTo?.id)
        assertEquals("user", kept.replyTo?.author)
        assertEquals(quoted, kept.replyTo?.text)
        assertTrue("the kept quote is charged to the window", retainedStubChars(kept) >= quoted.length)
    }

    @Test fun `a quote cut off inside its text still gives the id it answered`() {
        val fragment = "\"replyTo\":{\"id\":\"e-7\",\"author\":\"bot-b\",\"text\":\"" +
            "x".repeat(REPLY_TO_FRAGMENT_CHARS)
        val quote = stubReplyTo(fragment)
        assertEquals("e-7", quote?.get("id")?.jsonPrimitive?.content)
        assertEquals("bot-b", quote?.get("author")?.jsonPrimitive?.content)
        assertNull("the text value never finished", quote?.get("text"))
    }

    @Test fun `a quote with no id is not kept`() {
        assertNull(stubReplyTo("\"replyTo\":{\"author\":\"u\",\"text\":\"hi\"}"))
        assertNull(stubReplyTo("\"replyTo\":{\"id\":\"\",\"text\":\"hi\"}"))
    }

    @Test fun `a quote that holds a null field still gives the fields after it`() {
        val quote = stubReplyTo("\"replyTo\":{\"id\":\"e-9\",\"artifact\":null,\"text\":\"t\",\"part\":true}")
        assertEquals("e-9", quote?.get("id")?.jsonPrimitive?.content)
        assertEquals("t", quote?.get("text")?.jsonPrimitive?.content)
        assertEquals(true, quote?.get("part")?.jsonPrimitive?.content?.toBoolean())
    }

    @Test fun `a normal row is not a stub and a tool row shows its output`() {
        val hello = row(1, "user").copy(data = buildJsonObject { put("text", "hello") })
        assertFalse(hello.isStoredStub)
        assertEquals("hello", hello.storedDisplayText())
        val tool = row(2, "tool").copy(data = buildJsonObject { put("output", "tool output") })
        assertEquals("tool output", tool.storedDisplayText())
    }

    @Test fun `a patch-only tool row opens with the patches it made`() {
        val tool = row(2, "tool").copy(data = buildJsonObject {
            put("toolKind", "edit")
            put("title", "Edit two files")
            put("diffs", buildJsonArray {
                add(buildJsonObject { put("path", "src/a.kt"); put("patch", "- old\n+ new") })
                add(buildJsonObject { put("path", "src/b.kt"); put("patch", "+ added") })
            })
        })
        val shown = tool.storedDisplayText()
        assertTrue(shown.contains("src/a.kt"))
        assertTrue(shown.contains("- old\n+ new"))
        assertTrue(shown.contains("src/b.kt"))
        assertTrue(shown.contains("+ added"))
        // Nothing to show of a diff is still not a sheet of nothing: the row's name stands.
        val unnamed = row(3, "tool").copy(data = buildJsonObject { put("title", "Edit") })
        assertEquals("Edit", unnamed.storedDisplayText())
    }

    @Test fun `a stubbed final reply is still a chat row the thread keeps`() {
        val filler = "R".repeat(PER_MESSAGE_CHARS)
        val reply = row(3, "agent").copy(data = buildJsonObject { put("text", filler); put("final", true) })
        val payload = WireJson.encodeToString(reply)
        assertTrue(payload.length > PER_MESSAGE_CHARS)
        assertTrue("\"final\" is after the body, so the tail is what keeps it", payload.takeLast(PAYLOAD_TAIL_CHARS).contains("\"final\""))
        val kept = windowRows(sequenceOf(storedRow(payload)), 10, PER_MESSAGE_CHARS.toLong() + 1_000).map { it.entry }.single()
        assertTrue(kept.isStoredStub)
        assertEquals("true", kept.data["final"]?.jsonPrimitive?.content)
        assertTrue("a thread lists its rows by isChat, so a stub reply has to stay one", kept.isChat)
    }

    @Test fun `a stubbed group reply keeps the bot that wrote it`() {
        val filler = "G".repeat(PER_MESSAGE_CHARS)
        val reply = row(3, "agent").copy(data = buildJsonObject {
            put("author", "bot-b")
            put("text", filler)
            put("final", true)
        })
        val payload = WireJson.encodeToString(reply)
        assertTrue(payload.length > PER_MESSAGE_CHARS)
        val kept = windowRows(sequenceOf(storedRow(payload)), 10, PER_MESSAGE_CHARS.toLong() + 1_000).map { it.entry }.single()
        assertTrue(kept.isStoredStub)
        assertEquals("a group reply names its author, not a deleted bot", "bot-b", kept.data["author"]?.jsonPrimitive?.content)
    }

    @Test fun `a stubbed reply keeps its kind when a large member follows its final flag`() {
        val filler = "R".repeat(PER_MESSAGE_CHARS)
        // The host writes `final` after the body, then the quoted reply, which is large too: neither the head nor the
        // tail of the row holds the flag.
        val reply = row(3, "agent").copy(data = buildJsonObject {
            put("text", filler)
            put("final", true)
            putJsonObject("replyTo") {
                put("id", "e-1")
                put("kind", "user")
                put("text", "Q".repeat(4_000))
            }
        })
        val payload = WireJson.encodeToString(reply)
        assertTrue(payload.length > PER_MESSAGE_CHARS)
        assertFalse("the head stops inside the body", "\"final\"" in payload.take(PAYLOAD_HEAD_CHARS))
        assertFalse("the tail holds the end of the quote", "\"final\"" in payload.takeLast(PAYLOAD_TAIL_CHARS))
        val kept = windowRows(sequenceOf(storedRow(payload)), 10, PER_MESSAGE_CHARS.toLong() + 2_000).map { it.entry }.single()
        assertTrue(kept.isStoredStub)
        assertEquals("true", kept.data["final"]?.jsonPrimitive?.content)
        assertTrue("the reply stays in the thread whatever the row writes after its flag", kept.isChat)

        // The same for a tool row's bookkeeping flag, written before the files it produced.
        val tool = row(5, "tool").copy(turn = 1, data = buildJsonObject {
            put("toolKind", "execute")
            put("output", filler)
            put("bookkeeping", false)
            put("files", buildJsonArray { add(buildJsonObject { put("name", "F".repeat(4_000)) }) })
        })
        val toolPayload = WireJson.encodeToString(tool)
        assertFalse("\"bookkeeping\"" in toolPayload.take(PAYLOAD_HEAD_CHARS))
        assertFalse("\"bookkeeping\"" in toolPayload.takeLast(PAYLOAD_TAIL_CHARS))
        val keptTool = windowRows(sequenceOf(storedRow(toolPayload)), 10, PER_MESSAGE_CHARS.toLong() + 2_000).map { it.entry }.single()
        assertTrue(keptTool.isStoredStub)
        assertEquals("false", keptTool.data["bookkeeping"]?.jsonPrimitive?.content)
        assertTrue("the tool stays a working step", keptTool.isWorkingStep)
    }

    @Test fun `a stubbed tool row is still one of the working steps`() {
        val filler = "T".repeat(PER_MESSAGE_CHARS)
        val tool = row(4, "tool").copy(turn = 1, data = buildJsonObject {
            put("toolKind", "execute")
            put("title", "npm test")
            put("output", filler)
            put("bookkeeping", false)
        })
        val payload = WireJson.encodeToString(tool)
        assertTrue(payload.length > PER_MESSAGE_CHARS)
        val kept = windowRows(sequenceOf(storedRow(payload)), 10, PER_MESSAGE_CHARS.toLong() + 1_000).map { it.entry }.single()
        assertTrue(kept.isStoredStub)
        assertTrue("a tool is a step only when bookkeeping is explicitly false", kept.isWorkingStep)
        assertEquals(listOf(kept.seq), workingSteps(listOf(kept)).map { it.seq })
        // The bot's own bookkeeping stays out of the steps, stub or not.
        val bookkeeping = kept.copy(data = JsonObject(kept.data + ("bookkeeping" to JsonPrimitive(true))))
        assertFalse(bookkeeping.isWorkingStep)
    }

    @Test fun `an oversized newest row stays a stub and an older row still loads`() {
        val filler = "F".repeat(PER_MESSAGE_CHARS + 1)
        val huge = WireJson.encodeToString(row(10, "user").copy(data = buildJsonObject { put("text", filler) }))
        val older = WireJson.encodeToString(row(9, "user"))
        val kept = windowRows(sequenceOf(storedRow(huge), storedRow(older)), 10, PER_MESSAGE_CHARS.toLong()).map { it.entry }
        assertEquals(listOf(9L, 10L), kept.map { it.seq })
        assertFalse(filler in kept.last().text)
        assertEquals("user", kept.first().kind)
    }

    @Test fun `a normal row that does not fit is left out once the window has a row`() {
        val stored = (10L downTo 1L).map { WireJson.encodeToString(row(it, "user")) }
        val one = stored.first().length.toLong()
        assertEquals(listOf(10L), windowRows(stored.asSequence().map(::storedRow), 10, one).map { it.entry }.map { it.seq })
    }

    @Test fun `a huge tool row does not count toward the shown chat rows`() {
        val filler = "T".repeat(PER_MESSAGE_CHARS + 8)
        val tool = WireJson.encodeToString(row(5, "tool").copy(data = buildJsonObject { put("text", filler) }))
        val users = (4L downTo 1L).map { WireJson.encodeToString(row(it, "user")) }
        val window = windowRows((sequenceOf(tool) + users.asSequence()).map(::storedRow), 2, Long.MAX_VALUE).map { it.entry }
        assertEquals(listOf(3L, 4L, 5L), window.map { it.seq })
        assertEquals(2, window.count { it.isChat })
        assertEquals("tool", window.last().kind)
        assertFalse(filler in window.last().text)
    }

    @Test fun `a head without a seq is dropped instead of kept as zero`() {
        val broken = "x".repeat(PER_MESSAGE_CHARS + 1)
        val older = WireJson.encodeToString(row(4, "user"))
        assertEquals(listOf(4L), windowRows(sequenceOf(storedRow(broken), storedRow(older)), 10, Long.MAX_VALUE).map { it.entry }.map { it.seq })
    }

    @Test fun `an oversized row keeps its times so it stays where it was written`() {
        val filler = "F".repeat(PER_MESSAGE_CHARS + 1)
        val huge = WireJson.encodeToString(row(10, "user").copy(createdAt = 1_700_000_000_000, updatedAt = 1_700_000_001_000,
            data = buildJsonObject { put("text", filler) }))
        val kept = windowRows(sequenceOf(storedRow(huge)), 10, PER_MESSAGE_CHARS.toLong() + 1_000).map { it.entry }.single()
        assertTrue(kept.isStoredStub)
        assertEquals(1_700_000_000_000, kept.createdAt)
        assertEquals(1_700_000_001_000, kept.updatedAt)
    }

    @Test fun `a normal row keeps the times it was stored with`() {
        val kept = windowRows(sequenceOf(storedRow(WireJson.encodeToString(row(3, "user").copy(createdAt = 42)))), 10, Long.MAX_VALUE).map { it.entry }.single()
        assertFalse(kept.isStoredStub)
        assertEquals(42, kept.createdAt)
    }

    @Test fun `a stubbed approval is marked so its whole row is read before it is answered`() {
        val filler = "D".repeat(PER_MESSAGE_CHARS + 1)
        val approval = WireJson.encodeToString(row(2, "permission").copy(data = buildJsonObject { put("title", "Edit"); put("detail", filler) }))
        val kept = windowRows(sequenceOf(storedRow(approval)), 10, PER_MESSAGE_CHARS.toLong() + 1_000).map { it.entry }.single()
        assertTrue(kept.isStoredStub)
        assertTrue(kept.isApprovalStub)
        assertFalse(row(3, "user").isApprovalStub)
    }

    @Test fun `a malformed short approval becomes a readable stub instead of aborting the snapshot`() {
        val approval = row(2, "permission").copy(data = buildJsonObject { put("title", "Edit"); put("status", "pending") })
        val broken = WireJson.encodeToString(approval).dropLast(1)
        val kept = windowRows(sequenceOf(storedRow(broken)), 10, Long.MAX_VALUE).map { it.entry }.single()
        assertEquals(2L, kept.seq)
        assertTrue(kept.isStoredStub)
        assertTrue(kept.isApprovalStub)
    }

    @Test fun `a host approval keeps its separately stored thread when the marker follows a large body`() {
        val approval = row(2, "permission").copy(botId = "b", data = buildJsonObject {
            put("detail", """A detail that mentions "thread":{"id":"not-the-thread"} and then keeps going: ${"D".repeat(40_000)}""")
            put("title", "Edit")
            put("status", "pending")
            put("author", "b")
            putJsonObject("thread") { put("id", "thread-1"); put("title", "A card from its thread") }
            put("task", "task-1")
        })
        val broken = WireJson.encodeToString(approval).dropLast(1)
        assertTrue(broken.length > PER_MESSAGE_CHARS)
        // A marker in the tail is not routing evidence: without metadata the stub stays in the owner chat.
        val unstored = windowRows(sequenceOf(storedRow(broken)), 10, Long.MAX_VALUE).map { it.entry }.single()
        assertTrue(unstored.isStoredStub)
        assertEquals(null, unstored.data["thread"])
        // Routing stored beside the payload is, wherever in the row the marker sits.
        val kept = windowRows(sequenceOf(StoredRow(
            broken.take(PAYLOAD_HEAD_CHARS),
            broken.length.toLong(),
            broken.takeLast(PAYLOAD_TAIL_CHARS),
            "thread-1",
        )), 10, Long.MAX_VALUE).single().entry
        assertTrue(kept.isStoredStub)
        assertTrue(kept.isApprovalStub)
        val card = threadChatItems(emptyList(), listOf(kept.withApprovalReadFailure()), "thread-1", emptyList(), live = false)
            .filterIsInstance<ChatItem.Message>().single().entry
        assertEquals("e-2", card.id)
        assertTrue(card.approvalReadFailed)
        assertEquals("thread-1", ((card.data["thread"] as kotlinx.serialization.json.JsonObject)["id"] as kotlinx.serialization.json.JsonPrimitive).content)
    }

    @Test fun `only a nonblank string thread id is routing metadata`() {
        fun routed(id: JsonElement?) = row(2, "permission").copy(data = buildJsonObject {
            if (id == null) putJsonObject("thread") { put("title", "No id") }
            else putJsonObject("thread") { put("id", id); put("title", "A thread") }
        }).routingThreadId()

        assertEquals("thread-1", routed(JsonPrimitive("thread-1")))
        assertEquals(null, routed(JsonPrimitive("")))
        assertEquals(null, routed(JsonPrimitive("   ")))
        assertEquals(null, routed(JsonNull))
        assertEquals(null, routed(buildJsonObject { put("nested", "thread-2") }))
        assertEquals(null, routed(buildJsonArray { add(JsonPrimitive("thread-2")) }))
        assertEquals(null, routed(JsonPrimitive(7)))
        assertEquals(null, routed(JsonPrimitive(true)))
        assertEquals(null, routed(null))
        assertEquals(null, row(2, "permission").routingThreadId())
    }

    @Test fun `an unreadable approval keeps the route stored beside it and shows there as a warning`() {
        val approval = row(2, "permission").copy(botId = "b", data = buildJsonObject {
            putJsonObject("thread") { put("id", "thread-1") }
            put("title", "Edit")
            put("status", "pending")
        })
        val broken = WireJson.encodeToString(approval).dropLast(1)
        // The route is the column the schema stored with the row, so a payload that no longer decodes still has one.
        val kept = windowRows(sequenceOf(StoredRow(broken, broken.length.toLong(), null, "thread-1")),
            10, Long.MAX_VALUE).single().entry
        assertTrue(kept.isStoredStub)
        assertTrue(kept.isApprovalStub)
        val thread = kept.data["thread"] as kotlinx.serialization.json.JsonObject
        assertEquals("thread-1", (thread["id"] as kotlinx.serialization.json.JsonPrimitive).content)
        val warning = kept.withApprovalReadFailure()
        val card = threadChatItems(emptyList(), listOf(warning), "thread-1", emptyList(), live = false)
            .filterIsInstance<ChatItem.Message>().single().entry
        assertEquals("e-2", card.id)
        assertTrue(card.approvalReadFailed)
        assertTrue(card.isApprovalStub)
        assertEquals("thread-1", ((card.data["thread"] as kotlinx.serialization.json.JsonObject)["id"] as kotlinx.serialization.json.JsonPrimitive).content)
    }

    @Test fun `a short row is never routed by a thread marker in its text`() {
        val approval = row(2, "permission").copy(data = buildJsonObject {
            putJsonObject("thread") { put("id", "thread-in-text") }
            put("status", "pending")
        })
        val payload = WireJson.encodeToString(approval)
        // The route is the column stored beside the row; a row with none has no route, whatever its text says.
        val kept = windowRows(sequenceOf(StoredRow(payload, payload.length.toLong())), 10, Long.MAX_VALUE).single().entry
        assertEquals(null, kept.data["thread"])
    }

    @Test fun `an approval whose payload disagrees with its stored route keeps no answers`() {
        val approval = row(2, "permission").copy(data = buildJsonObject {
            putJsonObject("thread") { put("id", "thread-b") }
            put("status", "pending")
            put("options", buildJsonArray {
                add(buildJsonObject { put("optionId", "allow"); put("name", "Allow"); put("kind", "allow_once") })
            })
        })
        val payload = WireJson.encodeToString(approval)
        val kept = windowRows(sequenceOf(StoredRow(payload, payload.length.toLong(), null, "thread-a")),
            10, Long.MAX_VALUE).single().entry
        assertTrue("an unproven route keeps the card a stub", kept.isStoredStub)
        assertEquals("thread-a", ((kept.data["thread"] as JsonObject)["id"] as JsonPrimitive).content)
        assertTrue("no answers under a route the row does not name", kept.data["options"] == null)
        // The same row, routed the way it names itself, reads whole and keeps its answers.
        val agree = windowRows(sequenceOf(StoredRow(payload, payload.length.toLong(), null, "thread-b")),
            10, Long.MAX_VALUE).single().entry
        assertFalse(agree.isStoredStub)
        assertEquals("thread-b", ((agree.data["thread"] as JsonObject)["id"] as JsonPrimitive).content)
        assertEquals("pending", agree.status)
    }

    @Test fun `a preview that does not fit is dropped whole and a later one still joins`() {
        val rows = mapOf(
            "priority" to listOf(KeptRow(row(1, "user"), 1), KeptRow(row(2, "user"), 1)),
            "later" to listOf(KeptRow(row(3, "user"), 1)),
        )
        assertEquals(listOf(1L, 2L), previewsWithin(listOf("priority", "later"), 2) { rows.getValue(it) }.map { it.seq })
        assertTrue(previewsWithin(emptyList(), 10) { rows.getValue(it) }.isEmpty())
    }

    @Test fun `an unopened chat whose preview does not fit is left out and a smaller one still joins`() {
        val rows = mapOf(
            "tooBig" to listOf(KeptRow(row(1, "user"), 2), KeptRow(row(2, "user"), 2)),
            "small" to listOf(KeptRow(row(3, "user"), 2)),
        )
        assertTrue(previewsWithin(listOf("tooBig"), 3) { rows.getValue(it) }.isEmpty())
        assertEquals(listOf(3L), previewsWithin(listOf("tooBig", "small"), 3) { rows.getValue(it) }.map { it.seq })
    }

    @Test fun `a preview the budget refuses is left out of the kept ones`() {
        val rows = mapOf(
            "first" to listOf(KeptRow(row(1, "user"), 3)),
            "second" to listOf(KeptRow(row(2, "user"), 3)),
        )
        val asked = mutableListOf<String>()
        val kept = previewsWithin(listOf("first", "second"), 3) { asked += it; rows.getValue(it) }
        assertEquals("each chat's rows are read as its turn comes", listOf("first", "second"), asked)
        assertEquals(listOf(1L), kept.map { it.seq })
    }

    @Test fun `the chats the reader opened come first in the preview order`() {
        assertEquals(listOf("c", "a", "b"), previewOrder(listOf("c", "gone"), listOf("a", "b", "c")))
        assertEquals(listOf("a", "c"), previewOrder(listOf("a", "a", "c"), listOf("a", "c", "a")))
        assertEquals(listOf("a"), previewOrder(emptyList(), listOf("a")))
    }

    @Test fun `a page that failed is asked for again once the row shows anew, never in a loop`() {
        val paging = EarlierPaging()
        assertTrue(paging.ask(settled = true, visible = true, loading = false, shown = 10, floor = 40))
        assertFalse(paging.ask(settled = true, visible = true, loading = true, shown = 10, floor = 40))
        paging.failed()
        // The load ended with the row still up: no second request right away.
        assertFalse(paging.ask(settled = true, visible = true, loading = false, shown = 10, floor = 40))
        assertFalse(paging.ask(settled = true, visible = false, loading = false, shown = 10, floor = 40))
        assertTrue(paging.ask(settled = true, visible = true, loading = false, shown = 10, floor = 40))
        // A page that loaded but moved nothing isn't asked for again when the row comes back.
        assertFalse(paging.ask(settled = true, visible = false, loading = false, shown = 10, floor = 40))
        assertFalse(paging.ask(settled = true, visible = true, loading = false, shown = 10, floor = 40))
    }

    @Test fun `a failed page is asked for again after the list dropped its row unseen`() {
        val paging = EarlierPaging()
        assertTrue(paging.ask(settled = true, visible = true, loading = false, shown = 10, floor = 40))
        paging.failed()
        // Scrolled far away: the row leaves composition without ever asking while hidden.
        paging.left()
        assertTrue(paging.ask(settled = true, visible = true, loading = false, shown = 10, floor = 40))
        // Leaving after a page that loaded asks nothing more.
        paging.left()
        assertFalse(paging.ask(settled = true, visible = true, loading = false, shown = 10, floor = 40))
    }

    @Test fun `opening an item's card pages back until the chat holds it, never past the end or five pages`() = runBlocking {
        var pages = 0
        pageUntil(found = { pages == 2 }, more = { true }) { pages++ }
        assertEquals("found in the second page", 2, pages)
        pages = 0
        pageUntil(found = { false }, more = { pages < 1 }) { pages++ }
        assertEquals("the chat's history ended", 1, pages)
        pages = 0
        pageUntil(found = { false }, more = { true }) { pages++ }
        assertEquals("never found", 5, pages)
    }

    @Test fun `an oversized pending approval stub keeps its status and options`() {
        val filler = "F".repeat(PER_MESSAGE_CHARS)
        val approval = row(2, "permission").copy(data = buildJsonObject {
            put("status", "pending")
            put("options", buildJsonArray {
                add(buildJsonObject { put("optionId", "allow"); put("name", "Allow"); put("kind", "allow_once") })
                add(buildJsonObject { put("optionId", "deny"); put("name", "Deny"); put("kind", "reject_once") })
            })
            put("detail", filler)
        })
        val payload = WireJson.encodeToString(approval)
        assertTrue(payload.length > PER_MESSAGE_CHARS)
        val kept = windowRows(sequenceOf(storedRow(payload)), 10, PER_MESSAGE_CHARS.toLong() + 1_000).map { it.entry }.single()
        assertTrue(kept.isStoredStub)
        assertEquals(storedStubText(payload.length.toLong()), kept.text)
        assertFalse(filler in kept.text)
        assertEquals("pending", kept.status)
        val options = kept.data["options"] as JsonArray
        assertEquals(listOf("allow", "deny"), options.map { (it as JsonObject).text("optionId") })

        // A queued message carries its action fields after the body. The stub must still be queued.
        val queuedPayload = WireJson.encodeToString(row(3, "user").copy(data = buildJsonObject {
            put("text", filler)
            put("clientNonce", "nonce-1")
            put("status", "queued")
        }))
        val queued = windowRows(sequenceOf(storedRow(queuedPayload)), 10, PER_MESSAGE_CHARS.toLong() + 1_000).map { it.entry }.single()
        assertEquals(storedStubText(queuedPayload.length.toLong()), queued.text)
        assertFalse(filler in queued.text)
        assertEquals("queued", queued.status)
        assertEquals("nonce-1", queued.clientNonce)
        assertTrue(queued.isQueued)
    }

    @Test fun `a stubbed pending approval keeps the title and tool kind that name it`() {
        val filler = "F".repeat(PER_MESSAGE_CHARS)
        val approval = row(2, "permission").copy(data = buildJsonObject {
            put("status", "pending")
            put("toolKind", "execute")
            put("title", "npm test")
            put("options", buildJsonArray {
                add(buildJsonObject { put("optionId", "allow"); put("name", "Allow"); put("kind", "allow_once") })
            })
            put("detail", filler)
        })
        val payload = WireJson.encodeToString(approval)
        assertTrue(payload.length > PER_MESSAGE_CHARS)
        val kept = windowRows(sequenceOf(storedRow(payload)), 10, PER_MESSAGE_CHARS.toLong() + 1_000).map { it.entry }.single()
        assertEquals("npm test", kept.data.text("title"))
        assertEquals("execute", kept.data.text("toolKind"))
        assertEquals(null, kept.data["detail"])
        assertEquals(null, kept.data["command"])
        assertEquals("Wants to run a command", approvalHeadline(kept.data.text("toolKind")))
        assertTrue("a stubbed pending card draws the placeholder, never the answers", kept.drawsStoredApproval)
        assertTrue(kept.withApprovalReadFailure().approvalReadFailed)
        assertTrue("a card that could not be read stays a stub", kept.withApprovalReadFailure().drawsStoredApproval)

        val plain = row(4, "permission").copy(data = buildJsonObject {
            put("status", "pending")
            put("options", buildJsonArray {
                add(buildJsonObject { put("optionId", "allow"); put("name", "Allow"); put("kind", "allow_once") })
            })
            put("detail", filler)
        })
        val generic = windowRows(sequenceOf(storedRow(WireJson.encodeToString(plain))), 10, Long.MAX_VALUE).map { it.entry }.single()
        assertEquals(null, generic.data.text("title"))
        assertEquals(null, generic.data.text("toolKind"))
        assertEquals("Wants to use a tool", approvalHeadline(generic.data.text("toolKind")))

        // The name sits after the body, so only the tail can see it. It is not copied from there.
        val late = row(5, "permission").copy(data = buildJsonObject {
            put("detail", filler)
            put("title", "npm test")
            put("toolKind", "execute")
        })
        val latePayload = WireJson.encodeToString(late)
        assertTrue(latePayload.takeLast(PAYLOAD_TAIL_CHARS).contains("\"title\""))
        assertFalse(latePayload.take(PAYLOAD_HEAD_CHARS).contains("\"title\""))
        val fromTail = windowRows(sequenceOf(StoredRow(
            latePayload.take(PAYLOAD_HEAD_CHARS), latePayload.length.toLong(), latePayload.takeLast(PAYLOAD_TAIL_CHARS),
        )), 10, Long.MAX_VALUE).single().entry
        assertEquals(null, fromTail.data.text("title"))
        assertEquals(null, fromTail.data.text("toolKind"))

        val older = WireJson.encodeToString(row(1, "user"))
        val named = windowRows(sequenceOf(
            StoredRow(payload.take(PAYLOAD_HEAD_CHARS), payload.length.toLong(), payload.takeLast(PAYLOAD_TAIL_CHARS)),
            StoredRow(older, older.length.toLong()),
        ), 10, kept.storedStubSentence()!!.length + older.length.toLong())
        assertEquals(listOf(2L), named.map { it.entry.seq })
        assertEquals(
            kept.storedStubSentence()!!.length + "pending".length + "execute".length + "npm test".length +
                "allow".length + "Allow".length + "allow_once".length,
            named.single().cost,
        )
        // What the walk counted is what its budget enforces: one character less and the older row stays out, the
        // whole of it and the row joins. (Comparing the cost against its own definition would prove nothing.)
        val stubRow = StoredRow(payload.take(PAYLOAD_HEAD_CHARS), payload.length.toLong(), payload.takeLast(PAYLOAD_TAIL_CHARS))
        val olderRow = StoredRow(older, older.length.toLong())
        assertEquals(listOf(2L),
            windowRows(sequenceOf(stubRow, olderRow), 10, named.single().cost.toLong()).map { it.entry.seq })
        assertEquals(listOf(1L, 2L),
            windowRows(sequenceOf(stubRow, olderRow), 10, named.single().cost.toLong() + older.length).map { it.entry.seq })
    }

    @Test fun `a stub's counted cost is the sentence plus every key it kept`() {
        val filler = "F".repeat(PER_MESSAGE_CHARS)
        val threadId = "thread-retained"
        val approval = row(7, "permission").copy(data = buildJsonObject {
            put("status", "pending")
            put("selected", "allow")
            put("clientNonce", "nonce-retained")
            put("removed", false)
            put("toolKind", "execute")
            put("title", "npm test")
            put("options", buildJsonArray {
                add(buildJsonObject { put("optionId", "allow"); put("name", "Allow"); put("kind", "allow_once") })
            })
            put("detail", filler)
            putJsonObject("thread") { put("id", "not-the-column") }
        })
        val payload = WireJson.encodeToString(approval)
        assertTrue(payload.length > PER_MESSAGE_CHARS)
        val kept = windowRows(sequenceOf(StoredRow(
            payload.take(PAYLOAD_HEAD_CHARS), payload.length.toLong(), payload.takeLast(PAYLOAD_TAIL_CHARS), threadId,
        )), 10, Long.MAX_VALUE).single()
        val entry = kept.entry
        assertEquals("pending", entry.data.text("status"))
        assertEquals("allow", entry.data.text("selected"))
        assertEquals("nonce-retained", entry.clientNonce)
        assertEquals(false, entry.isRemoved)
        assertEquals("execute", entry.data.text("toolKind"))
        assertEquals("npm test", entry.data.text("title"))
        assertEquals(listOf("allow"), (entry.data["options"] as JsonArray).map { (it as JsonObject).text("optionId") })
        assertEquals(threadId, entry.routingThreadId())
        assertEquals("the body is not kept on the stub", null, entry.data["detail"])
        val expected = entry.storedStubSentence()!!.length +
            "pending".length + "allow".length + "nonce-retained".length + "false".length +
            "execute".length + "npm test".length +
            "allow".length + "Allow".length + "allow_once".length +
            threadId.length
        assertEquals(expected, kept.cost)
        assertEquals(expected, retainedStubChars(entry))
        val withoutNonce = entry.copy(data = JsonObject(entry.data.filterKeys { it != "clientNonce" }))
        assertEquals(expected - "nonce-retained".length, retainedStubChars(withoutNonce))
        val withBody = entry.copy(data = JsonObject(entry.data + ("detail" to JsonPrimitive(filler))))
        assertEquals("a key the stub does not keep is not counted", expected, retainedStubChars(withBody))
    }

    @Test fun `stub copy is an id and every catalog has the sentence and the sheet title`() {
        val keys = listOf("Stored message", STORED_STUB_CAPTION)
        val dir = java.io.File("../../ios/Kit/Sources/CodyncKit/Resources/Languages")
        for (tag in listOf("zh-Hans", "zh-Hant", "ja", "ko", "fr", "de", "es", "pt-BR", "ru", "it")) {
            val table = Json.parseToJsonElement(java.io.File(dir, "$tag.json").readText()).jsonObject
            for (key in keys) assertTrue("$tag is missing $key", table.containsKey(key))
        }
    }

    @Test fun `a pending approval older than the rows that fill the budget is still kept`() {
        // The open chat's ceiling is 480,000 characters, and 300 rows of ~1,900 fill it well before the oldest row.
        val conversation = (2L..301L).map { seq ->
            WireJson.encodeToString(row(seq, "user").copy(createdAt = seq, data = buildJsonObject { put("text", "x".repeat(1_800)) }))
        }
        val approval = WireJson.encodeToString(row(1, "permission").copy(createdAt = 1, data = buildJsonObject {
            put("status", "pending")
            put("toolKind", "execute")
            put("title", "npm test")
            put("options", buildJsonArray {
                add(buildJsonObject { put("optionId", "allow"); put("name", "Allow"); put("kind", "allow_once") })
            })
        }))
        // Newest first, as SQLite hands the rows over: the approval is past the rows that fill the budget.
        val stored = (listOf(approval) + conversation).reversed()
        // The open chat's first window: 80 chat rows, 160,000 characters.
        val kept = windowRows(stored.asSequence().map(::storedRow), Residency.DEFAULT_WINDOW, 160_000).map { it.entry }
        val card = kept.singleOrNull { it.kind == "permission" }
        assertNotNull("a pending card older than the budget's rows is still in the window", card)
        assertEquals("pending", card!!.status)
        assertEquals("the card is older than every row that fills the budget", 1L, card.seq)
        assertEquals("the card is still the oldest row the chat shows", 1L, kept.first().seq)
        assertTrue("the card is marked as kept past the budget's edge", card.isBeyondWindow)
        assertTrue("the chat still stops at the budget's edge", kept.size < conversation.size + 1)
        assertEquals("only the card is past the edge", 1, kept.count { it.isBeyondWindow })
    }

    @Test fun `queued messages past the 480_000 character cap keep send and remove`() {
        // Seventeen bodies of about 30,000 characters exceed the open chat's ceiling. The oldest used to leave the
        // resident entries, and the queue strip reads only those, so Send now and Remove went with them.
        val body = "q".repeat(29_000)
        fun queued(seq: Long, resolved: String? = null): StoredRow {
            val payload = WireJson.encodeToString(row(seq, "user").copy(
                id = "q-$seq",
                data = buildJsonObject {
                    put("text", body)
                    put("clientNonce", "nonce-$seq")
                    put("status", "queued")
                },
            ))
            assertTrue(payload.length in 1..PER_MESSAGE_CHARS)
            return if (resolved == null) storedRow(payload) else StoredRow(payload, payload.length.toLong(), resolvedStatus = resolved)
        }
        val payloads = (1000L..1016L).map { queued(it) }
        assertTrue(17L * payloads.first().chars > 480_000L)
        val kept = windowRows(
            (payloads.asReversed() + listOf(
                queued(950, resolved = "queued"),
                storedRow(WireJson.encodeToString(row(901, "permission").copy(data = buildJsonObject {
                    put("status", "pending")
                    put("toolKind", "execute")
                    put("title", "npm test")
                }))),
                storedRow(WireJson.encodeToString(row(900, "user").copy(data = buildJsonObject { put("text", "plain") }))),
            )).asSequence(),
            Residency.MAX_WINDOW,
            480_000,
        )
        val entries = kept.map { it.entry }
        val queuedEntries = entries.filter { it.isQueued }
        assertEquals((1000L..1016L).map { "q-$it" }.toSet() + "q-950", queuedEntries.map { it.id }.toSet())
        assertTrue(queuedEntries.all { it.status == "queued" && it.botId == "a" && it.clientNonce == "nonce-${it.seq}" })
        val aside = queuedEntries.filter { it.isQueuedOutsideWindow }
        assertTrue("at least the oldest queued body does not fit", aside.isNotEmpty())
        assertTrue(aside.all { it.isStoredStub && it.text == storedStubText(it.storedChars!!) && "qqqq" !in it.text && !it.isBeyondWindow })
        val charged = kept.filterNot { it.entry.isQueuedOutsideWindow || it.entry.isBeyondWindow }.sumOf { it.cost.toLong() }
        assertTrue(charged <= 480_000L)
        val inWindow = queuedEntries.filterNot { it.isQueuedOutsideWindow }
        assertEquals(inWindow.minOf { it.seq }, entries.windowFloor())
        assertTrue(entries.any { it.kind == "permission" && it.isBeyondWindow })
        assertFalse(entries.any { it.id == "e-900" })
    }

    @Test fun `a full transcript does not evict older queued messages or pin the floor on them`() {
        val transcript = (20L..44L).map { seq ->
            val payload = WireJson.encodeToString(row(seq, "user").copy(data = buildJsonObject { put("text", "x".repeat(20_000)) }))
            storedRow(payload)
        }
        assertTrue(transcript.first().chars in 1..PER_MESSAGE_CHARS)
        assertTrue(transcript.sumOf { it.chars } > 480_000L)
        val queued = (1L..3L).map { seq ->
            val payload = WireJson.encodeToString(row(seq, "user").copy(
                id = "q-$seq",
                data = buildJsonObject {
                    put("text", "q".repeat(29_000))
                    put("clientNonce", "nonce-$seq")
                    put("status", "queued")
                },
            ))
            storedRow(payload)
        }
        val kept = windowRows((transcript.asReversed() + queued.asReversed()).asSequence(), Residency.MAX_WINDOW, 480_000)
        val entries = kept.map { it.entry }
        assertEquals(setOf("q-1", "q-2", "q-3"), entries.filter { it.isQueued }.map { it.id }.toSet())
        assertTrue(entries.filter { it.isQueued }.all { it.isQueuedOutsideWindow && it.isStoredStub && it.clientNonce == "nonce-${it.seq}" })
        val floor = entries.windowFloor()
        assertNotNull(floor)
        assertTrue(floor!! >= 20L)
        assertTrue(kept.filterNot { it.entry.isQueuedOutsideWindow }.sumOf { it.cost.toLong() } <= 480_000L)
    }

    @Test fun `a pending agent sign-in card older than the rows that fill the budget is still kept`() {
        // A thread's sign-in card lives in its bot's chat, not in the thread, so a card the 480,000-character cap
        // dropped could never be reached again: paging stops at MemoryFull with no Sign in left to press.
        val conversation = (2L..301L).map { seq ->
            WireJson.encodeToString(row(seq, "user").copy(createdAt = seq, data = buildJsonObject { put("text", "x".repeat(1_800)) }))
        }
        fun signIn(seq: Long, status: String): String = WireJson.encodeToString(row(seq, "notice").copy(createdAt = seq, data = buildJsonObject {
            put("text", "Needs you to sign in.")
            put("connectionRequest", buildJsonObject {
                put("kind", "agent")
                put("status", status)
                put("title", "Claude Code")
                put("botId", "a")
                put("backend", "claude")
            })
            put("thread", buildJsonObject { put("id", "thread-1") })
        }))
        val kept = windowRows((listOf(signIn(1, "pending")) + conversation).reversed().asSequence().map(::storedRow),
            Residency.DEFAULT_WINDOW, 160_000)
        val entries = kept.map { it.entry }
        val card = entries.singleOrNull { it.data["connectionRequest"] != null }
        assertNotNull("a pending sign-in card older than the budget's rows is still in the window", card)
        assertEquals(1L, card!!.seq)
        // It is kept as the host wrote it, not as a stub: the screen decodes the request to offer Sign in.
        assertFalse(card.isStoredStub)
        assertEquals("Claude Code", (card.data["connectionRequest"] as JsonObject).text("title"))
        assertEquals("pending", (card.data["connectionRequest"] as JsonObject).text("status"))
        assertEquals("Needs you to sign in.", card.text)
        assertEquals("thread-1", card.routingThreadId())
        assertTrue("the card is marked as kept outside the transcript window", card.isSignInOutsideWindow)
        assertFalse(card.isBeyondWindow)
        assertFalse(card.isQueuedOutsideWindow)
        assertTrue("the chat still stops at the budget's edge", kept.filterNot { it.entry.isSignInOutsideWindow }.size < conversation.size)
        // Its seq is the smallest in the chat, and it must not pin what the earlier-messages row pages from.
        val floor = entries.windowFloor()
        assertNotNull(floor)
        assertTrue("the card does not pin the paging floor", floor!! > 1L)
        // Only a pending card: a settled one has no Sign in left to offer, so it is left out like any other row.
        val settled = windowRows((listOf(signIn(1, "ready")) + conversation).reversed().asSequence().map(::storedRow),
            Residency.DEFAULT_WINDOW, 160_000).map { it.entry }
        assertTrue(settled.none { it.seq == 1L })
        // And a sign-in's card is not an approval: it takes neither the reserve nor the unproven slice.
        val requestOnly = windowRows((listOf(signIn(1, "pending")) + conversation).reversed().asSequence().map(::storedRow),
            Residency.DEFAULT_WINDOW, 160_000, approvalReserve = 0, unprovenReserve = 0)
        assertTrue("a spent reserve does not drop it", requestOnly.any { it.entry.seq == 1L && it.entry.isSignInOutsideWindow })
    }

    @Test fun `a pending sign-in card at the budget's edge is kept as itself`() {
        // The card is the row that trips the edge, not one behind it: the same place a queued message takes.
        val before = WireJson.encodeToString(row(3, "user").copy(data = buildJsonObject { put("text", "x".repeat(600)) }))
        val card = WireJson.encodeToString(row(2, "notice").copy(data = buildJsonObject {
            put("text", "Needs you to sign in.")
            put("connectionRequest", buildJsonObject {
                put("kind", "agent"); put("status", "pending"); put("title", "Codex"); put("botId", "a"); put("backend", "codex")
            })
        }))
        val older = WireJson.encodeToString(row(1, "user").copy(data = buildJsonObject { put("text", "older") }))
        val kept = windowRows(sequenceOf(before, card, older).map(::storedRow), 10, before.length.toLong()).map { it.entry }
        val keptCard = kept.singleOrNull { it.data["connectionRequest"] != null }
        assertNotNull("the card at the edge joins the window", keptCard)
        assertEquals(2L, keptCard!!.seq)
        assertFalse(keptCard.isStoredStub)
        assertTrue(keptCard.isSignInOutsideWindow)
        assertTrue("the row past the card still waits its page", kept.none { it.seq == 1L })
    }

    @Test fun `a pending sign-in card the host grew past the bound keeps its small fields`() {
        // The host writes the request's small fields in SIGN_IN_FIELDS order, appends every message that waits to
        // `entryIds`, and then writes `loginProfile` AFTER that list (market/agent_sign_in.rs, invite_saying). A card
        // that waited a long time therefore passes PER_MESSAGE_CHARS with `loginProfile` past the head: Sign in must
        // still open the profile the card names, not the computer's own login.
        val held = (1L..2_000L).map { "entry-$it-with-a-reasonably-long-id" }
        val huge = WireJson.encodeToString(row(2, "notice").copy(data = buildJsonObject {
            put("text", "Needs you to sign in. Your message goes out again once you're signed in.")
            put("connectionRequest", buildJsonObject {
                put("kind", "agent"); put("status", "pending"); put("title", "Claude Code")
                put("botId", "a"); put("backend", "claude")
                put("entryIds", JsonArray(held.map(::JsonPrimitive)))
                put("loginProfile", "work")
            })
        }))
        assertTrue("the fixture is over the per-row bound", huge.length > PER_MESSAGE_CHARS)
        val before = WireJson.encodeToString(row(3, "user").copy(data = buildJsonObject { put("text", "x".repeat(600)) }))
        // The card is the row that trips the edge, with the row that fills the budget already kept.
        val kept = windowRows(sequenceOf(before, huge).map(::storedRow), 10, before.length.toLong())
        val card = kept.map { it.entry }.singleOrNull { it.data["connectionRequest"] != null }
        assertNotNull("a sign-in card past the bound is not dropped", card)
        val request = card!!.data["connectionRequest"] as JsonObject
        assertEquals("Claude Code", request.text("title"))
        assertEquals("agent", request.text("kind"))
        assertEquals("pending", request.text("status"))
        assertEquals("claude", request.text("backend"))
        assertEquals("the login profile after the host's list still reaches the card", "work", request.text("loginProfile"))
        assertEquals("the card's sentence is kept", "Needs you to sign in. Your message goes out again once you're signed in.", card.text)
        assertTrue(card.isSignInOutsideWindow)
        assertFalse(card.isBeyondWindow)
        // The record is the card's small fields, not the row: the budget and the reservation stay untouched.
        val cost = kept.single { it.entry.isSignInOutsideWindow }.cost
        assertTrue("the kept record is far smaller than the row it stands for", cost < huge.length / 4)
        assertTrue("and it is inside its own slice", cost <= SIGN_IN_RESERVE_CHARS)
        // The list is reduced to what fits, so the record cannot grow with the row.
        assertTrue("the ids kept are bounded", (request["entryIds"] as JsonArray).size < held.size)
        // Rebuilt, not flagged as a stored message: nothing downstream reads it as a large body.
        assertFalse(card.isStoredStub)
        assertNull(card.data["storedChars"])
    }

    @Test fun `an oversized pending sign-in card before the budget edge is not turned into a stub`() {
        // The ordinary oversized path stubs a large row with boundedEntry, which keeps no `connectionRequest`. A card
        // found while the window still has room must not go that way, or Sign in disappears before the edge is reached.
        val filler = "F".repeat(40_000)
        val card = WireJson.encodeToString(row(2, "notice").copy(data = buildJsonObject {
            put("text", "Needs you to sign in.")
            put("connectionRequest", buildJsonObject {
                put("kind", "agent"); put("status", "pending"); put("title", "Codex")
                put("botId", "a"); put("backend", "codex"); put("note", filler)
            })
        }))
        assertTrue(card.length > PER_MESSAGE_CHARS)
        // Only this row in the window: nothing has filled the budget yet, so the edge is not reached.
        val kept = windowRows(sequenceOf(storedRow(card)), Residency.DEFAULT_WINDOW, 480_000).map { it.entry }
        val shown = kept.singleOrNull()
        assertNotNull("the card is kept", shown)
        assertNotNull("with the request Sign in decodes", shown!!.data["connectionRequest"])
        assertEquals("Codex", (shown.data["connectionRequest"] as JsonObject).text("title"))
        assertFalse("and not as a generic stored stub", shown.isStoredStub)
    }

    @Test fun `a whole pending sign-in card that fits the slice is kept, not refused`() {
        // A card between the slice and the per-row bound must still be kept: its own small fields are what the slice
        // pays for, whatever the row's length.
        val conversation = (2L..301L).map { seq ->
            WireJson.encodeToString(row(seq, "user").copy(createdAt = seq, data = buildJsonObject { put("text", "x".repeat(1_800)) }))
        }
        val big = WireJson.encodeToString(row(1, "notice").copy(createdAt = 1, data = buildJsonObject {
            put("text", "Needs you to sign in.")
            put("connectionRequest", buildJsonObject {
                put("kind", "agent"); put("status", "pending"); put("title", "Claude Code")
                put("botId", "a"); put("backend", "claude"); put("loginProfile", "work")
                put("entryIds", JsonArray((1L..700L).map { JsonPrimitive("entry-$it-a-long-identifier-for-the-test") }))
            })
        }))
        assertTrue("the fixture runs past the slice", big.length > SIGN_IN_RESERVE_CHARS)
        assertTrue("and is under the per-row bound", big.length < PER_MESSAGE_CHARS)
        val kept = windowRows((listOf(big) + conversation).reversed().asSequence().map(::storedRow),
            Residency.DEFAULT_WINDOW, 160_000)
        val card = kept.map { it.entry }.singleOrNull { it.data["connectionRequest"] != null }
        assertNotNull("a card longer than the slice is still kept", card)
        val request = card!!.data["connectionRequest"] as JsonObject
        assertEquals("work", request.text("loginProfile"))
        assertEquals("Claude Code", request.text("title"))
        assertTrue(card.isSignInOutsideWindow)
        assertTrue("and it stays inside the slice", kept.single { it.entry.isSignInOutsideWindow }.cost <= SIGN_IN_RESERVE_CHARS)
    }


    @Test fun `every pending sign-in card past the edge is kept, however many a chat has`() {
        // One bot's chat holds a card per waiting thread. Dropping the older ones is the failure being fixed, so the
        // count is not what is bounded: each record is small, and all of them are kept.
        val conversation = (2L..301L).map { seq ->
            WireJson.encodeToString(row(seq, "user").copy(createdAt = seq, data = buildJsonObject { put("text", "x".repeat(1_800)) }))
        }
        fun signIn(seq: Long, ids: Int): String = WireJson.encodeToString(row(seq, "notice").copy(createdAt = seq, data = buildJsonObject {
            put("text", "Needs you to sign in.")
            put("connectionRequest", buildJsonObject {
                put("kind", "agent"); put("status", "pending"); put("title", "Codex")
                put("botId", "a"); put("backend", "codex")
                put("entryIds", JsonArray((1L..ids.toLong()).map { JsonPrimitive("entry-$it-a-long-identifier-for-the-test") }))
            })
        }))
        val approval = WireJson.encodeToString(row(1, "permission").copy(createdAt = 1, data = buildJsonObject {
            put("status", "pending"); put("toolKind", "execute"); put("title", "npm test")
        }))
        // Ten cards, each with a host-grown id list far past the bound.
        val cards = (900L..909L).map { signIn(it, 700) }
        val kept = windowRows((cards + approval + conversation).reversed().asSequence().map(::storedRow),
            Residency.DEFAULT_WINDOW, 160_000)
        val entries = kept.map { it.entry }
        assertEquals("every pending card past the edge is kept", cards.size, entries.count { it.isSignInOutsideWindow })
        assertEquals("each with its own seq", (900L..909L).toSet(),
            entries.filter { it.isSignInOutsideWindow }.map { it.seq }.toSet())
        val keptCards = kept.filter { it.entry.isSignInOutsideWindow }
        assertTrue("each record is bounded, not the row: ${keptCards.map { it.cost }}",
            keptCards.all { it.cost <= SIGN_IN_RESERVE_CHARS })
        assertTrue("the pending approval still got its own reserve", entries.any { it.kind == "permission" && it.isBeyondWindow })
        assertTrue("the budget the chat counted still holds",
            kept.filterNot { it.entry.isBeyondWindow || it.entry.isSignInOutsideWindow }.sumOf { it.cost.toLong() } <= 160_000L)
        val floor = entries.windowFloor()
        assertNotNull(floor)
        assertTrue("no card pins the paging floor: $floor",
            entries.filterNot { it.isSignInOutsideWindow || it.isBeyondWindow }.any { it.seq == floor })
    }

    @Test fun `a card's own notice fields do not make it a sign-in, and a tail-only member still reads`() {
        // A notice that carries a `status` of its own must not be read as a pending card: only the request's members
        // count. The fixture holds a `connectionRequest` too, so a search that read the outer status would pass this
        // wrongly and be caught.
        val outside = WireJson.encodeToString(row(1, "notice").copy(data = buildJsonObject {
            put("text", "Something else entirely")
            put("status", "pending")
            put("title", "Not a card")
            put("connectionRequest", buildJsonObject {
                put("kind", "app"); put("status", "ready"); put("title", "Linear"); put("botId", "a")
            })
        }))
        assertFalse("an outer pending status does not make an app request a pending card",
            windowRows(sequenceOf(storedRow(outside)), 10, 1_000).any { it.entry.isSignInOutsideWindow })
        // An oversized card whose `loginProfile` the host wrote after a long list, so only a slice beyond the head has
        // it: the tail and the media suffix are read for it.
        val held = (1L..2_000L).map { "entry-$it-with-a-reasonably-long-id" }
        val big = WireJson.encodeToString(row(2, "notice").copy(data = buildJsonObject {
            put("text", "Needs you to sign in.")
            put("connectionRequest", buildJsonObject {
                put("kind", "agent"); put("status", "pending"); put("title", "Claude Code")
                put("botId", "a"); put("backend", "claude")
                put("entryIds", JsonArray(held.map(::JsonPrimitive)))
                put("loginProfile", "work")
            })
        }))
        val kept = windowRows(sequenceOf(storedRow(big)), 10, 1_000).map { it.entry }
        val card = kept.singleOrNull { it.data["connectionRequest"] != null }
        assertNotNull("the card is kept", card)
        assertEquals("work", (card!!.data["connectionRequest"] as JsonObject).text("loginProfile"))
    }

    @Test fun `an approval kept past the window's edge does not pin the chat's paging floor`() {
        // The same production state as the test above: a small pending card older than the rows that fill the window,
        // admitted past its edge from the approval reserve. Its `seq` is now the smallest in the chat.
        val conversation = (2L..301L).map { seq ->
            WireJson.encodeToString(row(seq, "user").copy(createdAt = seq, data = buildJsonObject { put("text", "x".repeat(1_800)) }))
        }
        val approval = WireJson.encodeToString(row(1, "permission").copy(createdAt = 1, data = buildJsonObject {
            put("status", "pending")
            put("toolKind", "execute")
            put("title", "npm test")
            put("options", buildJsonArray {
                add(buildJsonObject { put("optionId", "allow"); put("name", "Allow"); put("kind", "allow_once") })
            })
        }))
        val stored = (listOf(approval) + conversation).reversed()
        val kept = windowRows(stored.asSequence().map(::storedRow), Residency.DEFAULT_WINDOW, 160_000).map { it.entry }
        val card = kept.single { it.kind == "permission" }
        assertTrue("the card the reserve kept sits past the window's edge", card.isBeyondWindow)
        assertEquals("and before every row the chat shows", 1L, kept.minOf { it.seq })
        // What the chat's earlier-messages row pages from: the window's own oldest row, never the reserved card.
        val floor = kept.windowFloor()
        assertNotNull("a window with rows has a floor", floor)
        assertEquals("the floor is the oldest row the window itself holds", kept.filterNot { it.isBeyondWindow }.minOf { it.seq }, floor)
        assertTrue("which is not the card's seq", floor!! > 1L)
        // The window grows over an older page. Its own floor moves back; the card's seq does not.
        val wider = windowRows(stored.asSequence().map(::storedRow), Residency.DEFAULT_WINDOW * 2, 160_000).map { it.entry }
        val widerFloor = wider.windowFloor()!!
        assertTrue("a page of older rows moves the floor back", widerFloor < floor)
        val shown = kept.size
        // A page whose rows a queued removal hides leaves the count the screen shows where it was, so the floor is the
        // only thing that can say a page arrived. Pinned at the card's seq it never moves and paging stops there.
        assertTrue("the window's own floor moving asks for the next page", pageEarlier(
            settled = true, visible = true, loading = false, shown = shown, floor = widerFloor, askedShown = shown, askedFloor = floor))
        assertFalse("the card's seq as the floor never does", pageEarlier(
            settled = true, visible = true, loading = false, shown = shown, floor = 1L, askedShown = shown, askedFloor = 1L))
    }

    @Test fun `removed in-window rows do not freeze paging when the store floor moved`() {
        // The raw window keeps a reserved card and the removed rows that fill it. The screen drops the removed
        // rows, so it is left with only the card, and that card is not a floor. The store's floor still moves.
        val card = row(1, "permission").copy(data = buildJsonObject { put("beyondWindow", true) })
        val removed = (163L..242L).map { seq -> row(seq, "user").copy(data = buildJsonObject { put("removed", true) }) }
        val raw = listOf(card) + removed
        assertEquals("the raw window's floor still counts the removed rows", 163L, raw.windowFloor())
        assertNull("the removal-filtered window has no floor", withRemovals(raw, emptyMap()).windowFloor())
        assertFalse("a floor taken from that filtered window never asks again", pageEarlier(
            settled = true, visible = true, loading = false, shown = 1, floor = Long.MAX_VALUE, askedShown = 1, askedFloor = Long.MAX_VALUE))
        val wider = listOf(card) + (83L..242L).map { seq -> row(seq, "user").copy(data = buildJsonObject { put("removed", true) }) }
        assertEquals("a wider raw window moves the store floor back", 83L, wider.windowFloor())
        assertTrue("the store floor moving asks for the next page", pageEarlier(
            settled = true, visible = true, loading = false, shown = 1, floor = 83L, askedShown = 1, askedFloor = 163L))
    }

    @Test fun `an approval whose status sits in the middle the walk cannot read is still a candidate`() {
        // The host writes `status` after `command`, `detail` and `diffs`, then the thread marker, so a long request
        // followed by a long marker leaves `status` in neither the head nor the tail the bounded walk keeps.
        val approval = row(0, "permission").copy(data = buildJsonObject {
            put("title", "npm test")
            put("toolKind", "execute")
            put("command", "c".repeat(40_000))
            put("detail", "d".repeat(4_000))
            put("status", "pending")
            putJsonObject("thread") { put("id", "t".repeat(200)); put("title", "t".repeat(200)) }
        })
        val payload = WireJson.encodeToString(approval)
        assertTrue(payload.length > PER_MESSAGE_CHARS)
        assertFalse("the head does not reach its status", "\"status\"" in payload.take(PAYLOAD_HEAD_CHARS))
        assertFalse("the tail does not reach it either", "\"status\"" in payload.takeLast(PAYLOAD_TAIL_CHARS))
        // One production state: the default window of 80 chat rows, its 160,000-character budget, and the read budget
        // residentEntries gives a window that kept a card past the edge. The card is the row after the window's own,
        // and small rows leave the room its whole row needs.
        val conversation = (1L..80L).map { seq ->
            WireJson.encodeToString(row(seq, "user").copy(createdAt = seq, data = buildJsonObject { put("text", "x".repeat(120)) }))
        }
        val budget = 160_000L
        // Newest first, as SQLite hands them over: the window's own 80 rows, then the card.
        val rows = (conversation.reversed() + listOf(payload)).map(::storedRow)
        val kept = windowRows(rows.asSequence(), Residency.DEFAULT_WINDOW, budget)
        val card = kept.singleOrNull { it.entry.kind == "permission" }?.entry
        assertNotNull("a card the computer waits on joins even with no status to read", card)
        assertNull("the stub itself could not see the status", card!!.status)
        assertTrue("it is kept past the window's edge, from the approval reserve", card.isBeyondWindow)
        // The bounded whole-row read settles it, so the card that reaches the chat is the pending one.
        val thread = "t".repeat(200)
        val readBudget = budget + BEYOND_EDGE_READ_CHARS
        val answered = answerableRows(kept.filter { it.entry.id == card.id }.map { KeptRow(it.entry, it.cost, thread) },
            readBudget) { _, _ -> payload }.single().entry
        assertEquals("pending", answered.status)
        assertEquals(0L, answered.seq)
        assertTrue("a card kept past the edge keeps its marker when it is read whole", answered.isBeyondWindow)
    }

    @Test fun `an approval that itself trips the budget is kept from the reserve, not dropped`() {
        // A window the oversized rows before the card have filled down to an exact multiple of their stub cost, so the
        // card is the row that crosses the edge. It must be offered the reserve instead of being left behind.
        val filler = WireJson.encodeToString(row(2, "user").copy(data = buildJsonObject {
            put("text", "x".repeat(PER_MESSAGE_CHARS))
        }))
        val fillerCost = windowRows(sequenceOf(storedRow(filler)), Residency.DEFAULT_WINDOW, Long.MAX_VALUE).single().cost
        val budget = fillerCost.toLong() * 5
        val approval = WireJson.encodeToString(row(1, "permission").copy(createdAt = 1, data = buildJsonObject {
            put("title", "npm test")
            put("status", "pending")
            put("command", "c".repeat(PER_MESSAGE_CHARS))
        }))
        val rows = (1..5).map { filler } + approval
        val kept = windowRows(rows.asSequence().map(::storedRow), Residency.DEFAULT_WINDOW, budget)
        val card = kept.singleOrNull { it.entry.kind == "permission" }?.entry
        assertNotNull("the row that trips the budget is offered the reserve like the rows behind it", card)
        assertEquals("pending", card!!.status)
        assertTrue("it is kept past the edge", card.isBeyondWindow)
        assertTrue("the chat still stops at the budget the rows before it counted", kept.count { !it.entry.isBeyondWindow } == 5)
    }

    @Test fun `a card whose status the stub could not read cannot take the room one that says it is pending needs`() {
        // The window's own 80 rows, then four candidates the head and the tail cannot settle, then the card that says
        // it is pending. The unproven ones draw on their own half of the reserve, so the proven card still has room.
        fun unproven(seq: Long) = WireJson.encodeToString(row(seq, "permission").copy(createdAt = seq, data = buildJsonObject {
            put("title", "Approve")
            put("detail", "d".repeat(PER_MESSAGE_CHARS))
        }))
        val proven = WireJson.encodeToString(row(0, "permission").copy(data = buildJsonObject {
            put("title", "Approve")
            put("status", "pending")
            put("detail", "d".repeat(PER_MESSAGE_CHARS))
        }))
        val window = (1L..80L).map { seq ->
            WireJson.encodeToString(row(seq, "user").copy(createdAt = seq, data = buildJsonObject { put("text", "x".repeat(120)) }))
        }
        val reserve = 200L
        val stored = (window.reversed() + (2L..5L).map(::unproven) + proven).map(::storedRow)
        val kept = windowRows(stored.asSequence(), Residency.DEFAULT_WINDOW, 160_000, approvalReserve = reserve)
        val unprovenKept = kept.filter { it.entry.isBeyondWindow && it.entry.status == null }
        assertTrue("the unproven slice is not overspent", unprovenKept.sumOf { it.cost.toLong() } <= reserve / 2)
        assertTrue("the unproven candidates did ask for it", unprovenKept.isNotEmpty())
        val card = kept.singleOrNull { it.entry.status == "pending" }?.entry
        assertNotNull("the card that says it is pending keeps its room", card)
        assertTrue("and the unproven ones did not take it", card!!.isBeyondWindow)
    }

    @Test fun `sixteen cards already answered cannot take the room the one still pending past the edge needs`() {
        // Astra's counterexample (2026-11-29): the window's own 80 rows, then sixteen cards the bounded stub cannot
        // settle that the computer settled long ago, then the one card it is still waiting on, which the stub cannot
        // settle either. Each stub costs 1,000 characters, so sixteen of them fill the 16,000-character unproven slice
        // exactly: a walk that admitted a candidate before knowing whether it is still pending would refuse the card
        // behind them and leave the computer waiting on a card the phone never shows.
        fun card(seq: Long, status: String, titleChars: Int) = WireJson.encodeToString(row(seq, "permission").copy(
            createdAt = seq, data = buildJsonObject {
                put("title", "A".repeat(titleChars))
                put("command", "c".repeat(PER_MESSAGE_CHARS))
                put("status", status)
                // Written after the status, so the stored tail never reaches it either.
                put("trailer", "t".repeat(400))
            }))
        val window = (18L..97L).map { seq ->
            WireJson.encodeToString(row(seq, "user").copy(createdAt = seq, data = buildJsonObject { put("text", "x".repeat(120)) }))
        }
        // One stub's cost, from the walk itself, pads the title so each card costs exactly 1,000 characters.
        val probe = windowRows(sequenceOf(storedRow(card(0, "answered", 0))), Residency.DEFAULT_WINDOW, Long.MAX_VALUE).single().cost
        val stubCost = windowRows(sequenceOf(storedRow(card(0, "answered", 1_000 - probe))), Residency.DEFAULT_WINDOW,
            Long.MAX_VALUE).single().cost
        assertEquals("each candidate's stub costs 1,000 characters", 1_000, stubCost)
        assertEquals("so sixteen of them fill the unproven slice exactly", 16L * stubCost, UNPROVEN_RESERVE_CHARS)
        val settled = (17L downTo 2L).map { card(it, "answered", 1_000 - probe) }
        val pending = card(1, "pending", 1_000 - probe)
        assertEquals("the reserve plus the unproven slice is the documented past-edge read", 48_000L, BEYOND_EDGE_READ_CHARS)
        assertNull("the stub cannot settle the card that says pending", windowRows(sequenceOf(storedRow(pending)),
            Residency.DEFAULT_WINDOW, Long.MAX_VALUE).single().entry.status)
        assertEquals("and the row itself can", "pending", statusOf(pending))
        val rows = window.reversed() + settled + listOf(pending)
        val kept = windowRows(rows.asSequence().map(::storedRow), Residency.DEFAULT_WINDOW, 160_000)
        val card = kept.singleOrNull { it.entry.kind == "permission" }?.entry
        assertNotNull("the card the computer still waits on joins past the edge", card)
        assertEquals("it is the pending card, not one of the sixteen the computer settled", 1L, card!!.seq)
        assertTrue("it is kept past the window's edge, from the approval reserve", card.isBeyondWindow)
        assertEquals("an answered card does not join past the edge", 0, kept.count { it.entry.seq in 2L..17L })
        // The bounded whole-row read settles it, so the card on screen is answerable: the read budget is the window's
        // own 160,000 plus both slices.
        val answered = answerableRows(kept.map { KeptRow(it.entry, it.cost) },
            160_000 + BEYOND_EDGE_READ_CHARS) { _, _ -> pending }.single { it.entry.kind == "permission" }.entry
        assertEquals("pending", answered.status)
        assertEquals(1L, answered.seq)
    }

    @Test fun `a stubbed reply keeps the call it was said in`() {
        // The host marks a call's replies with a small `call` id, and `hidingCalls` reads it to keep them out of the
        // main transcript. A stub that dropped it would show there as an unrelated placeholder.
        val reply = row(3, "agent").copy(data = buildJsonObject {
            put("text", "R".repeat(PER_MESSAGE_CHARS))
            put("call", "call-17")
            put("final", true)
        })
        val payload = WireJson.encodeToString(reply)
        assertTrue(payload.length > PER_MESSAGE_CHARS)
        val kept = windowRows(sequenceOf(storedRow(payload)), 10, PER_MESSAGE_CHARS.toLong() + 2_000).map { it.entry }.single()
        assertTrue(kept.isStoredStub)
        assertEquals("call-17", kept.call)
        assertEquals("a call's reply stays in the call, not in the main chat", 0, listOf(kept).hidingCalls().size)
        assertEquals("the id is counted in what the stub costs",
            kept.storedStubSentence()!!.length + "call-17".length + "true".length, retainedStubChars(kept))
    }

    @Test fun `a stored approval and a long plan open with the text they asked with`() {
        val approval = row(2, "permission").copy(data = buildJsonObject {
            put("title", "npm test")
            put("toolKind", "execute")
            put("command", "npm test -- --watch")
            put("detail", "Runs the whole suite")
        })
        val shown = approval.storedDisplayText()
        assertTrue("the sheet carries the request, not only the title", shown.contains("npm test -- --watch"))
        assertTrue(shown.contains("Runs the whole suite"))

        // A plan over the stub limit shows its steps from `data.entries[].content`, where the host writes them.
        val plan = row(3, "plan").copy(data = buildJsonObject {
            put("entries", buildJsonArray {
                add(buildJsonObject { put("content", "Read the failing test"); put("status", "completed") })
                add(buildJsonObject { put("content", "Fix the window edge"); put("status", "in_progress") })
            })
        })
        assertEquals("Read the failing test\nFix the window edge", plan.storedDisplayText())
    }

    @Test fun `a row past the sheet's bound opens with the readable start of its request or its steps`() {
        // The sheet reads one message's characters, so it decodes the front of the row closed at its last whole field.
        // A request and a plan both sit outside the row's `text`, and both must survive that read.
        val approval = row(4, "permission").copy(data = buildJsonObject {
            put("title", "npm test")
            put("toolKind", "execute")
            put("command", "npm test -- --watch " + "c".repeat(PER_MESSAGE_CHARS * 2))
        })
        val asked = storedTextOfPayload(
            WireJson.encodeToString(approval).take(PER_MESSAGE_CHARS), approval.id, complete = false)
        assertTrue("the sheet shows the start of the request", asked.startsWith("npm test -- --watch"))
        assertTrue("and says the rest of the row was not read", asked.endsWith(STORED_CUT_MARK))
        assertTrue("it does not spend more than the bound", asked.length <= PER_MESSAGE_CHARS)

        val plan = row(5, "plan").copy(data = buildJsonObject {
            put("entries", buildJsonArray {
                for (step in 1..400) add(buildJsonObject {
                    put("content", "Step $step: " + "s".repeat(90)); put("status", "pending")
                })
            })
        })
        val whole = WireJson.encodeToString(plan)
        assertTrue(whole.length > PER_MESSAGE_CHARS)
        val steps = storedTextOfPayload(whole.take(PER_MESSAGE_CHARS), plan.id, complete = false)
        assertTrue("the plan's steps open instead of nothing", steps.startsWith("Step 1: sss"))
        assertTrue("the cut is where the sheet's read stopped", steps.endsWith(STORED_CUT_MARK))
    }

    @Test fun `a quoted group reply keeps its author past its body`() {
        // The host writes the body, then who wrote it, then the quoted reply (replies.rs:46-50): neither the head nor
        // the tail of the row holds the author.
        val reply = row(3, "agent").copy(data = buildJsonObject {
            put("text", "R".repeat(PER_MESSAGE_CHARS))
            put("author", "bot-b")
            putJsonObject("replyTo") {
                put("id", "e-1")
                put("author", "bot-a")
                put("text", "Q".repeat(600))
            }
            put("final", true)
        })
        val payload = WireJson.encodeToString(reply)
        assertTrue(payload.length > PER_MESSAGE_CHARS)
        assertFalse("the head does not hold the author", "\"author\"" in payload.take(PAYLOAD_HEAD_CHARS))
        assertFalse("the tail does not hold the author", "\"author\"" in payload.takeLast(PAYLOAD_TAIL_CHARS))
        val kept = windowRows(sequenceOf(storedRow(payload)), 10, PER_MESSAGE_CHARS.toLong() + 2_000).map { it.entry }.single()
        assertTrue(kept.isStoredStub)
        assertEquals("a group reply still names the bot that wrote it", "bot-b", kept.data["author"]?.jsonPrimitive?.content)
    }

    @Test fun `a user's quote is not the row's author`() {
        // The host writes a user's quote as `replyTo` on data that carries no `author` of its own (api/bots.rs:373-388),
        // so the first `"author"` in the row is the quoted bot's. It must not become the row's: a message the user sent
        // would name the bot it answers.
        val quoted = row(3, "user").copy(data = buildJsonObject {
            put("text", "U".repeat(PER_MESSAGE_CHARS))
            put("clientNonce", "")
            putJsonObject("replyTo") {
                put("id", "e-1")
                put("author", "bot-a")
                put("text", "Q".repeat(600))
            }
        })
        val payload = WireJson.encodeToString(quoted)
        assertTrue(payload.length > PER_MESSAGE_CHARS)
        assertNull("the quoted bot is not the row's author", authorOf(payload))
        val kept = windowRows(sequenceOf(storedRow(payload)), 10, PER_MESSAGE_CHARS.toLong() + 2_000).map { it.entry }.single()
        assertTrue(kept.isStoredStub)
        assertFalse("the stub names no author for a message the user sent", kept.data.containsKey("author"))
    }

    @Test fun `a short quote's author stays out of the row's author`() {
        // A quote short enough to sit inside the row's 128-character tail puts the quoted bot's `author` there. The
        // backward walk over the tail finds that key, but neither the head nor the tail can tell it from the row's own,
        // so neither is a source for it.
        val quoted = row(3, "user").copy(data = buildJsonObject {
            put("text", "U".repeat(PER_MESSAGE_CHARS))
            put("clientNonce", "")
            put("attachments", buildJsonArray {})
            putJsonObject("replyTo") {
                put("id", "e-1")
                put("author", "bot-a")
                put("text", "ok")
            }
        })
        val payload = WireJson.encodeToString(quoted)
        assertTrue("the tail holds the quoted bot's author", "\"author\"" in payload.takeLast(PAYLOAD_TAIL_CHARS))
        val kept = windowRows(sequenceOf(storedRow(payload)), 10, PER_MESSAGE_CHARS.toLong() + 2_000).map { it.entry }.single()
        assertTrue(kept.isStoredStub)
        assertFalse("the stub names no author for a message the user sent", kept.data.containsKey("author"))
    }

    @Test fun `an approval over the window budget is not read`() {
        // The window is nearly full when the card comes up: its stored length alone refuses it, so its body is never
        // materialized. A read here would decode the whole row on every snapshot only to throw it away.
        val filler = row(10, "user")
        val stub = Entry("ask", 1, "a", rev = 1, kind = "permission", data = buildJsonObject {
            put("storedOnly", true)
            put("text", STORED_STUB_ID)
            put("storedChars", 300_000)
            put("status", "pending")
        })
        var reads = 0
        val kept = answerableRows(listOf(KeptRow(filler, 400_000), KeptRow(stub, 60)), 480_000) { _, _ ->
            reads++
            "x".repeat(300_000)
        }
        assertEquals("the over-budget row's body is never materialized", 0, reads)
        assertSame("the card stays the stub the window built", stub, kept.last().entry)
    }

    @Test fun `a card kept past the budget edge keeps its marker when its row is read whole`() {
        val stub = Entry("ask", 1, "a", rev = 1, kind = "permission", data = buildJsonObject {
            put("storedOnly", true)
            put("text", STORED_STUB_ID)
            put("storedChars", 200)
            put("status", "pending")
            put("beyondWindow", true)
        })
        val payload = WireJson.encodeToString(Entry("ask", 1, "a", rev = 1, kind = "permission",
            data = buildJsonObject { put("status", "pending"); put("title", "npm test") }))
        val kept = answerableRows(listOf(KeptRow(stub, 60)), 480_000) { _, _ -> payload }
        assertFalse("the whole row replaces the stub", kept.single().entry.isStoredStub)
        assertTrue("the marker survives the whole-row read", kept.single().entry.isBeyondWindow)
    }

    @Test fun `a pending approval that fits is read whole through answerableRows`() {
        val stub = Entry("ask", 1, "a", rev = 1, kind = "permission", data = buildJsonObject {
            put("storedOnly", true)
            put("text", STORED_STUB_ID)
            put("storedChars", 40)
            put("status", "pending")
        })
        val full = Entry("ask", 1, "a", rev = 1, kind = "permission", data = buildJsonObject {
            put("status", "pending")
            put("title", "npm test")
            put("text", "the whole request")
        })
        val payload = WireJson.encodeToString(full)
        var reads = 0
        val kept = answerableRows(listOf(KeptRow(stub, 60)), 480_000) { bot, id ->
            reads++
            check(bot == "a" && id == "ask")
            payload
        }
        assertEquals("the whole row is read once through answerableRows", 1, reads)
        assertFalse("the stub is replaced by the row that was read", kept.single().entry.isStoredStub)
        assertEquals("the whole request", kept.single().entry.text)
        assertEquals("npm test", kept.single().entry.data["title"]?.jsonPrimitive?.content)
    }

    @Test fun `a pending card that is not a stored stub is not read whole`() {
        val inline = Entry("say", 1, "a", rev = 1, kind = "permission", data = buildJsonObject {
            put("text", "inline")
            put("status", "pending")
            put("title", "npm test")
        })
        var reads = 0
        val kept = answerableRows(listOf(KeptRow(inline, 60)), 480_000) { _, _ ->
            reads++
            WireJson.encodeToString(inline)
        }
        assertEquals("only a stored approval stub is read whole", 0, reads)
        assertEquals("inline", kept.single().entry.text)
    }

    @Test fun `a long voice note keeps its player and download metadata`() {
        val id = "11111111-1111-1111-1111-111111111111"
        val sha = "ab".repeat(32)
        val file = SharedFile(id, "note.m4a", 380_030, sha, playsInChat = true)
        val payload = voiceNotePayload(3, file, "V".repeat(PER_MESSAGE_CHARS))
        assertTrue(payload.length > PER_MESSAGE_CHARS)
        assertFalse("the head stops inside the caption", "\"voiceNote\"" in payload.take(PAYLOAD_HEAD_CHARS))
        assertFalse("the 128-character tail does not hold the file", "\"files\"" in payload.takeLast(PAYLOAD_TAIL_CHARS))
        val kept = windowRows(sequenceOf(storedRow(payload)), 10, Long.MAX_VALUE).single()
        val entry = kept.entry
        assertTrue(entry.isStoredStub)
        assertTrue(entry.isChat)
        assertEquals(file, entry.voiceNote)
        assertEquals(listOf(file), entry.files)
        assertFalse("the caption stays in storage", "V".repeat(32) in entry.text)
        val sentence = "Large message kept in storage (${payload.length} characters)."
        val expected = sentence.length + "true".length + "true".length +
            id.length + "note.m4a".length + "380030".length + sha.length + "true".length
        assertEquals(expected, kept.cost)
        assertEquals(expected, retainedStubChars(entry))
        val older = WireJson.encodeToString(row(1, "user"))
        val voice = storedRow(payload)
        val olderRow = storedRow(older)
        assertEquals(listOf(3L),
            windowRows(sequenceOf(voice, olderRow), 10, kept.cost.toLong()).map { it.entry.seq })
        assertEquals(listOf(1L, 3L),
            windowRows(sequenceOf(voice, olderRow), 10, kept.cost.toLong() + older.length).map { it.entry.seq })
    }

    @Test fun `a voice note caption that mentions files does not replace the real file`() {
        val id = "22222222-2222-2222-2222-222222222222"
        val decoy = """"files":[{"id":"wrong","name":"nope.m4a","size":1,"sha256":"${"0".repeat(64)}","playsInChat":true}]"""
        val file = SharedFile(id, "note.m4a", 380_030, "cd".repeat(32), playsInChat = true)
        val payload = voiceNotePayload(4, file, "V".repeat(PER_MESSAGE_CHARS) + decoy)
        val entry = windowRows(sequenceOf(storedRow(payload)), 10, Long.MAX_VALUE).single().entry
        assertEquals(id, entry.voiceNote?.id)
        assertEquals(listOf(id), entry.files.map { it.id })
    }

    @Test fun `a voice note quoted at the host maximum still keeps the file`() {
        val id = "33333333-3333-3333-3333-333333333333"
        val name = "\"".repeat(200)
        val file = SharedFile(id, name, 380_030, "ef".repeat(32), playsInChat = true)
        val reply = row(5, "agent").copy(data = voiceNoteData(file, "V".repeat(PER_MESSAGE_CHARS)).let { data ->
            JsonObject(data + ("replyTo" to buildJsonObject {
                put("id", "e-1")
                put("author", "user")
                put("text", "Q".repeat(500))
            }))
        })
        val payload = WireJson.encodeToString(reply)
        assertTrue(payload.length > PER_MESSAGE_CHARS)
        assertTrue("the quote and the escaped name still end inside the media suffix",
            payload.length - payload.lastIndexOf("\"files\"") <= STUB_MEDIA_CHARS)
        val entry = windowRows(sequenceOf(storedRow(payload)), 10, Long.MAX_VALUE).single().entry
        assertEquals(file, entry.voiceNote)
    }

    @Test fun `a non-playable file on a long message stays downloadable without a player`() {
        val file = SharedFile("44444444-4444-4444-4444-444444444444", "notes.txt", 380_030, "12".repeat(32))
        val payload = voiceNotePayload(6, file, "V".repeat(PER_MESSAGE_CHARS), flagged = true)
        val entry = windowRows(sequenceOf(storedRow(payload)), 10, Long.MAX_VALUE).single().entry
        assertNull(entry.voiceNote)
        assertEquals(listOf(file), entry.files)
    }

    @Test fun `an oversized row with no file does not grow a files key`() {
        val payload = WireJson.encodeToString(row(7, "agent").copy(data = buildJsonObject {
            put("text", "V".repeat(PER_MESSAGE_CHARS))
            put("final", true)
        }))
        val kept = windowRows(sequenceOf(storedRow(payload)), 10, Long.MAX_VALUE).single()
        assertTrue(kept.entry.files.isEmpty())
        assertNull(kept.entry.data["voiceNote"])
        val sentence = "Large message kept in storage (${payload.length} characters)."
        assertEquals(sentence.length + "true".length, kept.cost)
        assertEquals(kept.cost, retainedStubChars(kept.entry))
    }

    @Test fun `a pending choice older than the rows that fill the budget is still kept`() {
        val conversation = (2L..301L).map { seq ->
            WireJson.encodeToString(row(seq, "user").copy(createdAt = seq, data = buildJsonObject { put("text", "x".repeat(1_800)) }))
        }
        fun choice(seq: Long, status: String) = WireJson.encodeToString(row(seq, "notice").copy(createdAt = seq, data = buildJsonObject {
            put("decision", true)
            put("status", status)
            put("question", "Which branch?")
            put("choices", buildJsonArray { add(JsonPrimitive("Ship")); add(JsonPrimitive("Wait")) })
            put("text", "Which branch?")
        }))
        val kept = windowRows((listOf(choice(1, "pending")) + conversation).reversed().asSequence().map(::storedRow),
            Residency.DEFAULT_WINDOW, 160_000)
        val entries = kept.map { it.entry }
        val card = entries.singleOrNull { it.isDecision }
        assertNotNull("a pending choice older than the budget's rows is still in the window", card)
        assertEquals("pending", card!!.status)
        assertEquals(1L, card.seq)
        assertTrue(card.isBeyondWindow)
        assertFalse(card.isQueuedOutsideWindow)
        assertTrue(card.isStoredStub)
        val charged = kept.filterNot { it.entry.isBeyondWindow || it.entry.isQueuedOutsideWindow }.sumOf { it.cost.toLong() }
        assertTrue(charged <= 160_000L)
        val floor = entries.windowFloor()
        assertNotNull(floor)
        assertTrue("the choice does not pin the paging floor", floor!! > 1L)
        val answered = windowRows((listOf(choice(1, "answered")) + conversation).reversed().asSequence().map(::storedRow),
            Residency.DEFAULT_WINDOW, 160_000).map { it.entry }
        assertTrue(answered.none { it.seq == 1L || it.isDecision })
        val plain = WireJson.encodeToString(row(1, "notice").copy(data = buildJsonObject { put("text", "hello") }))
        val plainKept = windowRows((listOf(plain) + conversation).reversed().asSequence().map(::storedRow),
            Residency.DEFAULT_WINDOW, 160_000).map { it.entry }
        assertTrue(plainKept.none { it.seq == 1L })
    }

    @Test fun `a pending choice kept past the edge is read whole and keeps the marker`() {
        val stub = Entry("ask", 1, "a", rev = 1, kind = "notice", data = buildJsonObject {
            put("storedOnly", true)
            put("text", STORED_STUB_ID)
            put("storedChars", 80)
            put("status", "pending")
            put("decision", true)
            put("beyondWindow", true)
        })
        val full = Entry("ask", 1, "a", rev = 1, kind = "notice", data = buildJsonObject {
            put("decision", true)
            put("status", "pending")
            put("question", "Which branch?")
            put("choices", buildJsonArray { add(JsonPrimitive("Ship")); add(JsonPrimitive("Wait")) })
            put("text", "Which branch?")
        })
        val payload = WireJson.encodeToString(full)
        var reads = 0
        val kept = answerableRows(listOf(KeptRow(stub, 40)), 480_000) { bot, id ->
            reads++
            check(bot == "a" && id == "ask")
            payload
        }
        assertEquals(1, reads)
        val card = kept.single().entry
        assertFalse(card.isStoredStub)
        assertTrue(card.isBeyondWindow)
        assertTrue(card.isDecision)
        assertEquals("Which branch?", card.data["question"]?.jsonPrimitive?.content)
        assertEquals(listOf("Ship", "Wait"), card.choices)
        val huge = Entry("ask", 1, "a", rev = 1, kind = "notice", data = buildJsonObject {
            put("storedOnly", true)
            put("text", STORED_STUB_ID)
            put("storedChars", 300_000)
            put("status", "pending")
            put("decision", true)
        })
        var refused = 0
        val stayed = answerableRows(listOf(KeptRow(row(10, "user"), 400_000), KeptRow(huge, 60)), 480_000) { _, _ ->
            refused++
            "x".repeat(300_000)
        }
        assertEquals("a choice the read budget cannot hold is never materialized", 0, refused)
        assertTrue(stayed.last().entry.isStoredStub)
    }

    @Test fun `a long user message keeps its attachment cards`() {
        val id = "55555555-5555-5555-5555-555555555555"
        val name = "p".repeat(180) + ".png"
        val size = 120_034L
        val payload = WireJson.encodeToString(row(3, "user").copy(data = buildJsonObject {
            put("text", "U".repeat(PER_MESSAGE_CHARS))
            put("attachments", buildJsonArray {
                add(buildJsonObject { put("id", id); put("name", name); put("size", size) })
            })
        }))
        assertTrue(payload.length > PER_MESSAGE_CHARS)
        assertFalse("the head stops inside the message", "\"attachments\"" in payload.take(PAYLOAD_HEAD_CHARS))
        assertFalse("the 128-character tail does not hold the cards", "\"attachments\"" in payload.takeLast(PAYLOAD_TAIL_CHARS))
        assertTrue("the cards still end inside the media suffix",
            payload.length - payload.lastIndexOf("\"attachments\"") <= STUB_MEDIA_CHARS)
        val kept = windowRows(sequenceOf(storedRow(payload)), 10, Long.MAX_VALUE).single()
        val entry = kept.entry
        assertTrue(entry.isStoredStub)
        assertEquals(id, entry.attachments.single().id)
        assertEquals(name, entry.attachments.single().name)
        assertEquals(size, entry.attachments.single().size)
        assertFalse("the message stays in storage", "U".repeat(32) in entry.text)
        val sentence = "Large message kept in storage (${payload.length} characters)."
        val expected = sentence.length + id.length + name.length + size.toString().length
        assertEquals(expected, kept.cost)
        assertEquals(expected, retainedStubChars(entry))
        val older = WireJson.encodeToString(row(1, "user"))
        val photo = storedRow(payload)
        val olderRow = storedRow(older)
        assertEquals(listOf(3L), windowRows(sequenceOf(photo, olderRow), 10, kept.cost.toLong()).map { it.entry.seq })
        assertEquals(listOf(1L, 3L),
            windowRows(sequenceOf(photo, olderRow), 10, kept.cost.toLong() + older.length).map { it.entry.seq })
    }

    @Test fun `a caption that mentions attachments does not replace the real cards`() {
        val id = "66666666-6666-6666-6666-666666666666"
        val decoy = """"attachments":[{"id":"wrong","name":"nope.png","size":1}]"""
        val payload = WireJson.encodeToString(row(4, "user").copy(data = buildJsonObject {
            put("text", "U".repeat(PER_MESSAGE_CHARS) + decoy)
            put("attachments", buildJsonArray {
                add(buildJsonObject { put("id", id); put("name", "shot.png"); put("size", 12) })
            })
        }))
        val entry = windowRows(sequenceOf(storedRow(payload)), 10, Long.MAX_VALUE).single().entry
        assertEquals(id, entry.attachments.single().id)
        assertEquals("shot.png", entry.attachments.single().name)
    }

    @Test fun `an oversized user message with no upload does not grow an attachments key`() {
        val payload = WireJson.encodeToString(row(7, "user").copy(data = buildJsonObject {
            put("text", "U".repeat(PER_MESSAGE_CHARS))
        }))
        val kept = windowRows(sequenceOf(storedRow(payload)), 10, Long.MAX_VALUE).single()
        assertTrue(kept.entry.attachments.isEmpty())
        assertNull(kept.entry.data["attachments"])
        val sentence = "Large message kept in storage (${payload.length} characters)."
        assertEquals(sentence.length, kept.cost)
        assertEquals(kept.cost, retainedStubChars(kept.entry))
    }

    @Test fun `an oversized compaction notice keeps a marker and does not take a chat row`() {
        val summary = "S".repeat(PER_MESSAGE_CHARS)
        val payload = WireJson.encodeToString(row(2, "notice").copy(data = buildJsonObject {
            put("text", "Earlier context was summarized to make room.")
            put("compaction", buildJsonObject {
                put("summary", summary)
                put("byHost", true)
            })
        }))
        assertTrue(payload.length > PER_MESSAGE_CHARS)
        val stub = windowRows(sequenceOf(storedRow(payload)), 10, 4_000).single().entry
        assertTrue(stub.isStoredStub)
        assertEquals(STORED_STUB_ID, stub.text)
        assertFalse("a compaction stub is not a chat row", stub.isChat)
        val marker = stub.data["compaction"] as? JsonObject
        assertNotNull(marker)
        assertFalse("summary" in marker!!)
        assertFalse(summary.take(32) in WireJson.encodeToString(stub.data))
        assertTrue(retainedStubChars(stub) < 500)

        val user = WireJson.encodeToString(row(1, "user").copy(data = buildJsonObject { put("text", "hi") }))
        val both = windowRows(sequenceOf(storedRow(payload), storedRow(user)), 1, 4_000)
        assertEquals(listOf(1L, 2L), both.map { it.entry.seq })
    }

    @Test fun `a compaction notice of exactly 32000 characters stays whole`() {
        val summary = "S".repeat(64)
        val payload = compactionPayloadOfLength(PER_MESSAGE_CHARS, summary)
        val entry = windowRows(sequenceOf(storedRow(payload)), 10, PER_MESSAGE_CHARS + 1_000L).single().entry
        assertFalse(entry.isStoredStub)
        assertFalse(entry.isChat)
        val compaction = entry.data["compaction"] as JsonObject
        assertEquals(summary, compaction["summary"]?.jsonPrimitive?.content)
    }

    @Test fun `a compaction notice one character over 32000 keeps a marker`() {
        val summary = "S".repeat(64)
        val payload = compactionPayloadOfLength(PER_MESSAGE_CHARS + 1, summary)
        val stub = windowRows(sequenceOf(storedRow(payload)), 10, 4_000).single().entry
        assertTrue(stub.isStoredStub)
        assertFalse("a compaction stub is not a chat row", stub.isChat)
        val marker = stub.data["compaction"] as? JsonObject
        assertNotNull(marker)
        assertFalse("summary" in marker!!)
        assertTrue(retainedStubChars(stub) < 500)
    }

    @Test fun `an oversized notice that is not a compaction stays in the chat`() {
        val payload = WireJson.encodeToString(row(4, "notice").copy(data = buildJsonObject {
            put("text", "N".repeat(PER_MESSAGE_CHARS))
        }))
        assertTrue(payload.length > PER_MESSAGE_CHARS)
        val stub = windowRows(sequenceOf(storedRow(payload)), 10, 4_000).single().entry
        assertTrue(stub.isStoredStub)
        assertTrue(stub.isChat)
        assertNull(stub.data["compaction"])
    }

    @Test fun `the word compaction inside a notice is not a marker`() {
        val payload = WireJson.encodeToString(row(5, "notice").copy(data = buildJsonObject {
            put("text", "He wrote \"compaction\": no " + "N".repeat(PER_MESSAGE_CHARS))
        }))
        val stub = windowRows(sequenceOf(storedRow(payload)), 10, 4_000).single().entry
        assertTrue(stub.isStoredStub)
        assertTrue(stub.isChat)
        assertNull(stub.data["compaction"])
    }

    @Test fun `an oversized queued message keeps steering so the queue buttons stay off`() {
        val payload = queuedUserPayload("U".repeat(PER_MESSAGE_CHARS), steering = true)
        assertTrue(payload.length > PER_MESSAGE_CHARS)
        assertFalse("the head stops inside the message", "\"steering\"" in payload.take(PAYLOAD_HEAD_CHARS))
        assertTrue("the host writes steering last, so the tail holds it", "\"steering\"" in payload.takeLast(PAYLOAD_TAIL_CHARS))
        val stub = windowRows(sequenceOf(storedRow(payload)), 10, 4_000).single().entry
        assertTrue(stub.isStoredStub)
        assertTrue(stub.isQueued)
        assertTrue("Edit, Send now and Remove stay off while the agent decides", stub.isSteering)
        assertEquals(true, stub.data["steering"]?.jsonPrimitive?.booleanOrNull)
        assertFalse("the message stays in storage", "U".repeat(32) in stub.text)
        val sentence = "Large message kept in storage (${payload.length} characters)."
        assertEquals(sentence.length + "queued".length + "true".length, retainedStubChars(stub))
    }

    @Test fun `an oversized queued message without steering does not gain the flag`() {
        val payload = queuedUserPayload("U".repeat(PER_MESSAGE_CHARS), steering = null)
        assertTrue(payload.length > PER_MESSAGE_CHARS)
        val stub = windowRows(sequenceOf(storedRow(payload)), 10, 4_000).single().entry
        assertTrue(stub.isStoredStub)
        assertTrue(stub.isQueued)
        assertFalse(stub.isSteering)
        assertNull(stub.data["steering"])
        val sentence = "Large message kept in storage (${payload.length} characters)."
        assertEquals(sentence.length + "queued".length, retainedStubChars(stub))
    }

    @Test fun `the word steering inside a queued message is not the flag`() {
        val payload = queuedUserPayload("He wrote \"steering\":true " + "U".repeat(PER_MESSAGE_CHARS), steering = null)
        val stub = windowRows(sequenceOf(storedRow(payload)), 10, 4_000).single().entry
        assertTrue(stub.isStoredStub)
        assertTrue(stub.isQueued)
        assertFalse(stub.isSteering)
        assertNull(stub.data["steering"])
    }

    @Test fun `a queued message of exactly 32000 characters stays whole and keeps steering`() {
        val payload = queuedUserPayloadOfLength(PER_MESSAGE_CHARS, "kept")
        val entry = windowRows(sequenceOf(storedRow(payload)), 10, PER_MESSAGE_CHARS + 1_000L).single().entry
        assertFalse(entry.isStoredStub)
        assertTrue(entry.isSteering)
        assertEquals("kept", entry.text)
        assertEquals("queued", entry.status)
    }

    /** A queued user row in the host's order: body, then `status`, then `steering` when the agent is still deciding. */
    private fun queuedUserPayload(text: String, steering: Boolean?): String =
        WireJson.encodeToString(row(11, "user").copy(data = buildJsonObject {
            put("text", text)
            put("status", "queued")
            if (steering != null) put("steering", steering)
        }))

    /** A queued user row whose encoded payload is [length] characters, with steering set. */
    private fun queuedUserPayloadOfLength(length: Int, text: String): String {
        fun payload(pad: String) = WireJson.encodeToString(row(12, "user").copy(data = buildJsonObject {
            put("text", text)
            put("status", "queued")
            put("steering", true)
            put("pad", pad)
        }))
        val bare = payload("")
        val overhead = payload("x").length - bare.length - 1
        val pad = length - bare.length - overhead
        val result = payload("x".repeat(pad))
        assertEquals(length, result.length)
        return result
    }

    private fun compactionPayload(summary: String, pad: String): String =
        WireJson.encodeToString(row(4, "notice").copy(data = buildJsonObject {
            put("text", "Earlier context was summarized to make room.")
            put("compaction", buildJsonObject {
                put("summary", summary)
                put("byHost", true)
            })
            if (pad.isNotEmpty()) put("pad", pad)
        }))

    /** A compaction notice whose encoded payload is [length] characters. [summary] stays short so the pad, not the summary, hits the bound. */
    private fun compactionPayloadOfLength(length: Int, summary: String): String {
        val bare = compactionPayload(summary, "")
        val overhead = compactionPayload(summary, "x").length - bare.length - 1
        val pad = length - bare.length - overhead
        val payload = compactionPayload(summary, "x".repeat(pad))
        assertEquals(length, payload.length)
        return payload
    }

    private fun row(seq: Long, kind: String) = Entry("e-$seq", seq, "a", rev = seq, kind = kind)

    /** `data` of one voice note, in the host's order: caption, final, files, then the flag. */
    private fun voiceNoteData(file: SharedFile, caption: String, flagged: Boolean = true) = buildJsonObject {
        put("text", caption)
        put("final", true)
        put("files", buildJsonArray {
            add(buildJsonObject {
                put("id", file.id)
                put("name", file.name)
                put("size", file.size)
                put("sha256", file.sha256)
                if (file.playsInChat) put("playsInChat", true)
            })
        })
        if (flagged) put("voiceNote", true)
    }

    private fun voiceNotePayload(seq: Long, file: SharedFile, caption: String, flagged: Boolean = true) =
        WireJson.encodeToString(row(seq, "agent").copy(data = voiceNoteData(file, caption, flagged)))

    /** One stored payload as the mirror's query hands it over: whole when short, its two slices when not. */
    private fun storedRow(payload: String): StoredRow =
        if (payload.length > PER_MESSAGE_CHARS) {
            StoredRow(payload.take(PAYLOAD_HEAD_CHARS), payload.length.toLong(), payload.takeLast(PAYLOAD_TAIL_CHARS),
                controlFlags = controlFlagsOf(payload), author = authorOf(payload), resolvedStatus = statusOf(payload),
                mediaSuffix = payload.takeLast(STUB_MEDIA_CHARS), replyTo = replyOf(payload))
        } else StoredRow(payload, payload.length.toLong())

    /** The quote the mirror projects from wherever the row holds it, as its SQL reads it: bounded, from its name. */
    private fun replyOf(payload: String): JsonObject? {
        val at = payload.indexOf("\"replyTo\"")
        if (at < 0) return null
        return stubReplyTo(payload.substring(at, minOf(payload.length, at + REPLY_TO_FRAGMENT_CHARS)))
    }
}
