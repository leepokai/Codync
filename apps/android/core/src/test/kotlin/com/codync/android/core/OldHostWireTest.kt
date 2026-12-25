// Hosts before 2.66.0: goes when VersionMismatch.MIN_HOST reaches 2.66.0.
package com.codync.android.core

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonObject
import org.junit.Assert.assertEquals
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
            data = Json.parseToJsonElement("""{"text":"","conclusion":{"conversation":"c","from":"Owen","to":null,"text":"Done.","level":"allow"}}""").jsonObject)
        assertEquals(Conclusion(null, "Done.", null, foldable = false), notice.conclusion)
    }

    @Test
    fun `work it handed out stays in the chat as work`() {
        val work = listOf("sent", "completed", "failed").map { link(it, ""","lead":"handedOut"""") }
        assertEquals(listOf(RoundState.Waiting, RoundState.Done, RoundState.Failed), work.map { it.state })
        assertEquals(listOf(false, false, false), work.map { it.foldsAway })
    }
}
