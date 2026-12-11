package com.codync.android

import com.codync.android.core.Entry
import com.codync.android.core.WireJson
import java.io.File
import kotlinx.serialization.encodeToString
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.put
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** `recallQueued`'s answer, read for the message box: files that stay on the computer, or why the message stays queued. */
class RecallQueuedTest {
    private fun read(json: String) = recalled(WireJson.parseToJsonElement(json).jsonObject as JsonObject)

    @Test fun aRecalledMessageBringsItsFilesBackByTheirUploadIds() {
        val back = read("""{"text":"update the README","attachments":[{"id":"u1","name":"shot.png","size":12}],
            "replyTo":{"id":"m1","author":"Builder","text":"hi"},"pasted":["p"]}""")
        assertNull(back.refused)
        assertEquals("update the README", back.text)
        assertEquals(listOf("u1"), back.files.map { it.upload })
        assertEquals("a file on the computer is told apart by its upload id", listOf("u1"), back.files.map { it.key })
        assertEquals(12L, back.files.single().size)
        assertEquals("m1", back.reply?.id)
        assertEquals(listOf("p"), back.pasted)
    }

    @Test fun aRefusalSaysWhyAndBringsNothing() {
        val back = read("""{"refused":"sending"}""")
        assertEquals(RecallRefused.Sending, back.refused)
        assertEquals("Handing it to the bot. Try again in a moment.", refusalText(back.refused!!))
        assertEquals("a refusal this app doesn't know reads as gone", RecallRefused.Gone, read("""{"refused":"somethingNew"}""").refused)
    }

    @Test fun aStoredQueuedMessageIsCheckedWithItsRealText() {
        val text = "x".repeat(40_000)
        val entry = Entry("q", 1, "bot", 1, "user", data = buildJsonObject {
            put("text", text)
            put("status", "queued")
        })
        val payload = WireJson.encodeToString(entry)
        val complete = payload.length <= RECALL_TEXT_SCAN_CHARS
        val scanned = storedTextForRecall(payload.take(RECALL_TEXT_SCAN_CHARS), complete)
        assertEquals("the whole stored text is what the box would get", text, scanned)
        // 40 KiB of queued text plus a 30 KiB draft does not fit: the host must not take the message out first.
        val merged = refilled(scanned.orEmpty(), "y".repeat(30_000))
        assertTrue(merged.toByteArray().size > DraftBook.TEXT_BYTES)
        val book = DraftBook(File("unused"), "fixture-computer-00001")
        val error = runCatching {
            book.validate(listOf(ComposerDraft("bot", text = merged)), checkPaths = false)
        }.exceptionOrNull()
        assertEquals("Draft messages must be 64 KiB or smaller.", error?.message)
    }

    @Test fun storedTextCutByTheScanIsNotRecalled() {
        val entry = Entry("q", 1, "bot", 1, "user", data = buildJsonObject {
            put("text", "x".repeat(RECALL_TEXT_SCAN_CHARS + 100))
            put("status", "queued")
        })
        val payload = WireJson.encodeToString(entry)
        assertNull(storedTextForRecall(payload.take(RECALL_TEXT_SCAN_CHARS), complete = false))
    }

    @Test fun aCompleteStoredRowWithoutTextIsAFileOnlyMessage() {
        val entry = Entry("q", 1, "bot", 1, "user", data = buildJsonObject { put("status", "queued") })
        val payload = WireJson.encodeToString(entry)
        assertEquals("", storedTextForRecall(payload, complete = true))
    }
}
