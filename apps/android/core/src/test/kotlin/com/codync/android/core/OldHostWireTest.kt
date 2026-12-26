// Hosts before 2.66.0: goes when VersionMismatch.MIN_HOST reaches 2.66.0.
package com.codync.android.core

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class OldHostWireTest {
    /** A capsule as a 2.65.0 host sends it. */
    private fun link(status: String, more: String = "") = Entry(id = "n", seq = 1, botId = "a", rev = 1, kind = "notice", turn = 1,
        data = Json.parseToJsonElement("""{"text":"Messaged Owen","style":"info","conversation":{"id":"c","name":"Owen","status":"$status","incoming":false$more}}""").jsonObject,
        createdAt = 0, updatedAt = 0).conversationLink!!

    @Test
    fun `on a host of 2_65_0 a talk that still waits stays in the chat and only those that are over fold`() {
        assertEquals(listOf(false, false, true, true, true), listOf("queued", "sent", "completed", "failed", "cancelled").map { link(it).foldsAway })
        assertEquals(listOf(RoundState.Waiting, RoundState.Answered, RoundState.Failed, RoundState.Stopped),
            listOf("sent", "completed", "failed", "cancelled").map { link(it).state })
    }

    @Test
    fun `what an exchange came to on a host of 2_65_0 shows under the message it ended with, once and to whom it went`() {
        val message = Entry(id = "m", seq = 1, botId = "c", rev = 1, kind = "agent", turn = 1, data = Json.parseToJsonElement("""{"text":"Agreed.","reports":[
            {"home":"a","to":"Mira","delivery":"home","level":"ask","text":"Keep four weeks.","foldable":true},
            {"home":"b","to":"Owen","delivery":"history","level":"allow","text":"Ask again in May."},
            {"home":"a","to":null,"level":null,"text":"Nobody pays."},
            {"home":"a","to":"Mira","text":" Agreed. "}]}""").jsonObject, createdAt = 0, updatedAt = 0)
        assertEquals(listOf(Conclusion("Mira", "Keep four weeks.", HeldLevel.of("ask"), foldable = true), Conclusion(null, "Ask again in May.", null, foldable = false),
            Conclusion(null, "Nobody pays.", null, foldable = false)), message.conclusionsOn)
    }

    @Test
    fun `a conclusion that names nobody still shows`() {
        val notice = Entry(id = "n", seq = 1, botId = "a", rev = 1, kind = "notice", turn = 1, createdAt = 0, updatedAt = 0,
            data = Json.parseToJsonElement("""{"text":"","conclusion":{"home":"a","to":null,"text":"Done.","level":"allow"}}""").jsonObject)
        assertEquals(Conclusion(null, "Done.", null, foldable = false), notice.conclusion)
        assertNull(notice.conversationLink)
    }

    private fun entry(kind: String, data: String) = Entry(id = "n", seq = 1, botId = "a", rev = 1, kind = kind, turn = 1, createdAt = 0, updatedAt = 0,
        data = Json.parseToJsonElement(data).jsonObject)

    @Test
    fun `what a host of 2_65_0 told a thread stays on its page as what it was told, not as a talk that is over`() {
        fun told(status: String, at: String) = entry("user", """{"text":"Fix the login.","from":"host",${if (at.isEmpty()) "" else """"conversationAnchor":"$at","""}"conversation":{"id":"c","name":"Ada","status":"$status","incoming":true}}""").conversationLink
        // They come with no anchor too.
        for (at in listOf("", "exchange:c:followup:1")) {
            val words = told("completed", at)
            assertEquals("nobody answers it", ConversationLink("c", "Ada", brought = true), words)
            assertEquals(false, words?.foldsAway)
        }
        for ((status, state) in listOf("completed" to RoundState.Answered, "failed" to RoundState.Failed, "cancelled" to RoundState.Stopped))
            assertEquals("an answer says how it ended", ConversationLink("c", "Ada", state = state, brought = true), told(status, "m1"))
    }

    @Test
    fun `what came home from a host of 2_65_0 names whose it is, how it ended and what it is held to`() {
        fun home(kind: String, more: String) = entry(kind, """{"text":"Settled with Owen: Keep…","from":"host","conclusion":{"from":"Owen","topic":"Backups","text":"Keep four weeks.","level":"ask"$more}}""").conversationLink
        val came = ConversationLink("c", "Owen", topic = "Backups", state = RoundState.Answered, level = HeldLevel.Ask, brought = true, words = "Keep four weeks.")
        for (kind in listOf("notice", "user")) assertEquals(came, home(kind, ""","conversation":"c","to":"Ada","failed":false"""))
        assertEquals("one with no page has its words", came.copy(id = null, state = RoundState.Failed), home("notice", ""","conversation":"","to":null,"failed":true"""))
    }

    @Test
    fun `work it handed out stays in the chat as work`() {
        val work = listOf("sent", "completed", "failed").map { link(it, ""","lead":"handedOut"""") }
        assertEquals(listOf(RoundState.Waiting, RoundState.Done, RoundState.Failed), work.map { it.state })
        assertEquals(listOf(false, false, false), work.map { it.foldsAway })
    }
}
