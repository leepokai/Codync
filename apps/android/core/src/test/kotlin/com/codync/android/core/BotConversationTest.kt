package com.codync.android.core

import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import org.junit.Assert.*
import org.junit.Test

class BotConversationTest {
    private fun link(status: String, incoming: Boolean = false) = Entry("n", 1, "miles", rev = 1, kind = "notice", data = buildJsonObject {
        put("text", "Review the fix.")
        put("conversation", buildJsonObject { put("id", "c"); put("name", "Dex"); put("status", status); put("incoming", incoming) })
    }).conversationLink!!

    @Test fun `a line says which way it went and what is still open`() {
        assertEquals("Message from", listOf(link("sent", incoming = true)).lead)
        assertEquals("Messaged", listOf(link("completed")).lead)
        assertEquals("{count} messages with", listOf(link("completed"), link("sent", incoming = true)).lead)
        assertEquals("Working", listOf(link("completed"), link("sent")).state(waiting = false))
        assertEquals("Waiting for you", listOf(link("sent")).state(waiting = true))
        assertNull(listOf(link("completed")).state(waiting = true))
        assertFalse(listOf(link("completed")).failed)
        assertTrue(listOf(link("failed"), link("completed")).failed)
        assertTrue(listOf(link("cancelled")).failed)
        // An old bot-to-bot record is a plain notice.
        assertNull(Entry("o", 2, "miles", rev = 1, kind = "notice", data = buildJsonObject { put("text", "Messaged Dex") }).conversationLink)
    }

    @Test fun `a conversation survives the mirror's re-encoding`() {
        val bot = Bot("c", "Miles \u21c4 Reviewer", kind = "group", members = listOf("miles"),
            conversation = BotConversation(ConversationPeer("reviewer@desk", "Reviewer")))
        assertEquals(bot, WireJson.decodeFromString(Bot.serializer(), WireJson.encodeToString(Bot.serializer(), bot)))
    }
}
