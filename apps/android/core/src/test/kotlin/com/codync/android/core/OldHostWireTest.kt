// Hosts before 2.66.0: goes when VersionMismatch.MIN_HOST reaches 2.66.0.
package com.codync.android.core

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonObject
import org.junit.Assert.assertEquals
import org.junit.Test

class OldHostWireTest {
    /** A capsule as a 2.64.3 host sends it. */
    private fun link(status: String) = Entry(id = "n", seq = 1, botId = "a", rev = 1, kind = "notice", turn = 1,
        data = Json.parseToJsonElement("""{"text":"Messaged Owen","style":"info","conversation":{"id":"c","name":"Owen","status":"$status","incoming":false}}""").jsonObject,
        createdAt = 0, updatedAt = 0).conversationLink!!

    @Test
    fun `on a host of 2_64_3 a talk that still waits stays in the chat and only those that are over fold`() {
        assertEquals(listOf(false, false, true, true, true), listOf("queued", "sent", "completed", "failed", "cancelled").map { link(it).foldsAway })
        assertEquals(listOf(RoundState.Waiting, RoundState.Answered, RoundState.Failed, RoundState.Stopped),
            listOf("sent", "completed", "failed", "cancelled").map { link(it).state })
    }
}
