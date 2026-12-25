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
    fun `work it handed out stays in the chat as work`() {
        val work = listOf("sent", "completed", "failed").map { link(it, ""","lead":"handedOut"""") }
        assertEquals(listOf(RoundState.Waiting, RoundState.Done, RoundState.Failed), work.map { it.state })
        assertEquals(listOf(false, false, false), work.map { it.foldsAway })
    }
}
