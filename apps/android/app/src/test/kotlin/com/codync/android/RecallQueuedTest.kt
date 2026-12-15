package com.codync.android

import com.codync.android.core.WireJson
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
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

    @Test fun aChatRecallDoesNotRequireThreadIdentity() {
        assertEquals(setOf("botId", "entryId", "via", "draftMerged"), queuedEditRequest("bot", "entry", true).keys)
    }
}
