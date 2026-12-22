package com.codync.android.core

import kotlinx.serialization.json.JsonObject
import org.junit.Assert.*
import org.junit.Test

class BotConversationTest {
    @Test fun `same bot thread labels depend on the viewing lane`() {
        val room = talk().copy(conversation = BotConversation(counterparts = mapOf("miles" to "#1425 docs", "t" to "Tests")))
        val relay = notice("""{"from":"host","conversation":{"id":"c","name":"Bot","status":"completed"}}""").copy(kind = "user")
        assertEquals("c", relay.conversationId)
        assertEquals("#1425 docs", says(relay, talk = room).name)
        assertEquals("Tests", says(relay.copy(botId = "t"), talk = room).name)
        assertNull(link("completed").copy(kind = "user").conversationId)
    }

    private fun notice(data: String) =
        Entry("n", 1, "miles", rev = 1, kind = "notice", data = WireJson.parseToJsonElement(data) as JsonObject)
    private fun link(status: String, more: String = "") = notice("""{"conversation":{"id":"c","name":"Dex","status":"$status"$more}}""")
    private fun talk(waiting: Int = 0) =
        Bot("c", "Miles \u21c4 Dex", kind = "group", waiting = waiting, conversation = BotConversation(level = "auto"))
    private fun says(vararg run: Entry, talk: Bot? = null) = conversationCapsule(run.toList(), talk)

    @Test fun `a capsule says which way it went and what is still open`() {
        val asked = link("sent", ""","incoming":true""")
        assertEquals("From", says(asked).lead)
        assertEquals("Messaged", says(link("completed")).lead)
        assertEquals("{count} messages with", says(link("completed"), asked).lead)
        assertEquals("Working", says(link("completed"), link("sent")).state)
        assertEquals("Waiting for you", says(link("sent"), talk = talk(waiting = 1)).state)
        assertNull(says(link("completed"), talk = talk(waiting = 1)).state)
        assertTrue(says(link("failed"), link("completed")).failed)
        assertEquals("Failed", says(link("cancelled")).state)
        assertEquals(ConversationLevel.Auto, says(link("completed"), talk = talk()).level)
        val mine = says(link("completed", ""","lead":"asked","incoming":false"""))
        assertEquals(listOf("Asked", "Answered"), listOf(mine.lead, mine.state))
        // An old bot-to-bot record is a plain notice.
        assertNull(notice("""{"text":"Messaged Dex"}""").conversationId)
    }

    @Test fun `a side on another computer is named apart from it`() {
        val peer = ConversationPeer("lead@laptop", "Lead on laptop", label = "Lead", place = "laptop")
        val far = says(link("completed"), talk = Bot("c", "Miles \u21c4 Lead", kind = "group", conversation = BotConversation(peer)))
        assertEquals(listOf("Lead", "laptop"), listOf(far.name, far.place))
        assertNull(says(link("completed"), talk = talk()).place)
    }

    @Test fun `handed out work stands as its task and what it settled on closes the capsule`() {
        val handed = link("completed", ""","lead":"handedOut"""")
        val stands = says(handed, link("failed", ""","lead":"asked","incoming":true"""))
        assertEquals(Triple("Handed out", false, null), Triple(stands.lead, stands.failed, stands.state))
        val settled = notice("""{"conclusion":{"conversation":"c","from":"Dex","text":"Fine.","level":"ask"}}""")
        val done = says(handed, settled, talk = talk())
        assertEquals(Triple("Settled", ConversationLevel.Ask, "Fine."), Triple(done.state, done.level, done.conclusion?.text))
        assertTrue(listOf(handed).joinedBy(settled))
        assertFalse(listOf(handed, settled).joinedBy(handed))
        val alone = notice("""{"conclusion":{"conversation":"","from":"Dex","text":"Fine.","level":"allow"}}""")
        assertNotNull(alone.conversationId)
        assertFalse(listOf(alone).joinedBy(alone))
    }

    @Test fun `a capsule shows the mark of the side it names`() {
        // In thread `t` of Miles, unless [lane] says otherwise.
        fun side(members: List<String>, more: String, lane: String = "t", peer: ConversationPeer? = null) =
            talk().copy(members = members, conversation = BotConversation(peer)).otherSide(listOf(link("completed", more).copy(botId = lane)), "miles")
        val asked = ""","lead":"asked""""
        val answer = ""","incoming":true"""
        assertEquals("the bot's own chat", "dex", side(listOf("miles", "dex"), "", lane = "miles"))
        assertEquals("its own bot's chat", "miles", side(listOf("miles", "t"), asked))
        assertEquals("another thread", "u", side(listOf("t", "u"), answer))
        assertEquals("another bot", "dex", side(listOf("dex", "t"), ""))
        // Not a side itself: the conversation its task came from, where its own bot answers.
        assertEquals("miles", side(listOf("dex", "miles"), asked))
        assertEquals("miles", side(listOf("dex", "miles"), answer))
        assertEquals("what its bot wrote for it", "dex", side(listOf("miles", "dex"), ""))
        assertEquals("an outside app's thread", "dex", side(listOf("dex"), answer, peer = ConversationPeer("app:cursor", "Cursor")))
        assertNull("a bot on another computer", side(listOf("miles"), answer, peer = ConversationPeer("dex@desk", "Dex")))
    }

    @Test fun `a conversation survives the mirror's re-encoding`() {
        val bot = Bot("c", "Miles \u21c4 Reviewer", kind = "group", members = listOf("miles"),
            conversation = BotConversation(ConversationPeer("reviewer@desk", "Reviewer")))
        assertEquals(bot, WireJson.decodeFromString(Bot.serializer(), WireJson.encodeToString(Bot.serializer(), bot)))
    }
}
