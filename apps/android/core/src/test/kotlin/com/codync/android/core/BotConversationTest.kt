package com.codync.android.core

import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import org.junit.Assert.*
import org.junit.Test

class BotConversationTest {
    private fun notice(status: String) = Entry("n", 1, "miles", rev = 1, kind = "notice", data = buildJsonObject {
        put("text", "Review the fix.")
        put("conversation", buildJsonObject { put("id", "c"); put("name", "Dex"); put("status", status) })
    })

    @Test fun `a link row says how its request stands`() {
        val open = notice("sent").conversationLink!!
        assertEquals("Talking with {name}", open.title)
        assertEquals("Working", open.state(waiting = false)); assertEquals("Waiting for you", open.state(waiting = true))
        val done = notice("completed").conversationLink!!
        assertEquals("Conversation with {name}", done.title); assertEquals("Replied", done.state(waiting = true))
        assertEquals("Didn't complete", notice("failed").conversationLink!!.state(false))
        assertEquals("Cancelled", notice("cancelled").conversationLink!!.state(false))
        // An old bot-to-bot record is a plain notice.
        assertNull(Entry("o", 2, "miles", rev = 1, kind = "notice", data = buildJsonObject { put("text", "Messaged Dex") }).conversationLink)
    }

    @Test fun `a conversation survives the mirror's re-encoding`() {
        val bot = Bot("c", "Miles \u21c4 Reviewer", kind = "group", members = listOf("miles"),
            conversation = BotConversation(ConversationPeer("reviewer@desk", "Reviewer")))
        assertEquals(bot, WireJson.decodeFromString(Bot.serializer(), WireJson.encodeToString(Bot.serializer(), bot)))
    }
}
