package com.codync.android

import com.codync.android.core.Bot
import com.codync.android.core.Computer
import com.codync.android.core.Entry
import com.codync.android.core.HostError
import com.codync.android.core.HostRoute
import com.codync.android.core.LinkState
import com.codync.android.core.PendingSend
import com.codync.android.core.SendStatus
import com.codync.android.core.WireJson
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.encodeToString
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class QueuedMessagesTest {
    private fun send(nonce: String, createdAt: Long = 1, status: SendStatus = SendStatus.Sending) =
        PendingSend(nonce, "bot", "hello", createdAt, status)

    @Test fun `with no relay a message that can't go waits on the phone and goes with the same nonce`() {
        val held = afterFailure(send("n1"), null, java.io.IOException("Can't reach the computer."))
        assertEquals(SendStatus.Held, held.status)
        val pending = listOf(send("n2", 2, SendStatus.Held), held, send("n3", 3, SendStatus.Failed))
        assertEquals(listOf("n1", "n2"), readyToSend(pending, null).map { it.nonce })
        assertEquals(setOf(SendStatus.Sending), readyToSend(pending, null).map { it.status }.toSet())
    }

    @Test fun `what waits on the phone still goes after the computer joins an account, and the relay answers for the rest`() {
        val pending = listOf(send("phone", 1, SendStatus.Held), send("relay", 2, SendStatus.Waiting))
        assertEquals(listOf("phone"), readyToSend(pending, "https://api.codync.dev").map { it.nonce })
    }

    @Test fun `with no relay left, what a relay held goes too`() {
        assertEquals(listOf("relay"), readyToSend(listOf(send("relay", 1, SendStatus.Waiting)), null).map { it.nonce })
    }

    @Test fun `a message taken back while an earlier one goes doesn't go`() = runBlocking {
        val pending = mutableListOf("n1", "n2", "n3")
        val delivered = mutableListOf<String>()
        deliverInTurn(pending.map { send(it, status = SendStatus.Held) }, { it.nonce in pending }) { sent ->
            delivered += sent.nonce
            pending -= "n2"
        }
        assertEquals(listOf("n1", "n3"), delivered)
    }

    @Test fun `taking a message back touches only the phone unless a relay holds it`() {
        assertTrue(discardsOnPhone(null, SendStatus.Waiting))
        assertTrue(discardsOnPhone("https://api.codync.dev", SendStatus.Held))
        assertFalse(discardsOnPhone("https://api.codync.dev", SendStatus.Waiting))
    }

    @Test fun `with a relay or a refusal a message that can't go fails`() {
        assertEquals(SendStatus.Failed, afterFailure(send("n1"), "https://api.codync.dev", java.io.IOException("Offline")).status)
        assertEquals(SendStatus.Failed, afterFailure(send("n1"), null, HostError(403, "Turned away")).status)
        assertEquals(SendStatus.Failed, afterFailure(send("n1"), null, IllegalStateException("Bad")).status)
    }

    @Test fun `only a computer with no relay holds text on the phone, unless it turned the phone away`() {
        assertTrue(holdsOnPhone(null, LinkState.Failed("Unreachable")))
        assertTrue(holdsOnPhone(null, LinkState.Connecting))
        assertFalse(holdsOnPhone(null, LinkState.Failed("Revoked", 403)))
        assertFalse(holdsOnPhone(null, LinkState.Ready(HostRoute.Direct)))
        assertFalse(holdsOnPhone("https://api.codync.dev", LinkState.Failed("Unreachable")))
    }

    private fun user(id: String, seq: Long, status: String = "sent", nonce: String? = null) =
        Entry(id, seq, "bot", seq, "user", 1, buildJsonObject {
            put("text", id); put("status", status)
            if (nonce != null) put("clientNonce", nonce)
        }, createdAt = seq)

    private fun ids(items: List<ChatItem>) = items.filterIsInstance<ChatItem.Message>().map { it.entry.id }

    @Test fun `while the bot works its queued messages wait above the composer, oldest first`() {
        val chat = listOf(user("later", 3, "queued"), user("sent", 1), user("first", 2, "queued"))
        assertEquals(listOf("first", "later"), queuedMessages(chat, working = true).map { it.id })
        // A bot that isn't working starts them at once: they stay in the chat meanwhile.
        assertEquals(emptyList<Entry>(), queuedMessages(chat, working = false))
    }

    @Test fun `the chat leaves out what waits above the composer`() {
        val entries = listOf(user("sent", 1), user("waiting", 2, "queued"))
        assertEquals(listOf("sent"), ids(chatItems(entries, emptyList(), busy = true)))
        assertEquals(listOf("sent", "waiting"), ids(chatItems(entries, emptyList(), busy = false)))
    }

    @Test fun `a message taken back is gone until the computer's newer copy says what became of it`() {
        val waiting = user("waiting", 2, "queued")
        assertEquals(emptyList<Entry>(), withRemovals(listOf(waiting), mapOf("waiting" to waiting.rev)))
        // The agent had already taken it: the host's copy, not removed, brings it back.
        val sent = waiting.copy(rev = waiting.rev + 1, data = user("waiting", 2).data)
        assertEquals(listOf(sent), withRemovals(listOf(sent), mapOf("waiting" to waiting.rev)))
        // The computer took it back too: gone for good.
        val removed = waiting.copy(rev = waiting.rev + 1, data = buildJsonObject { put("status", "cancelled"); put("removed", true) })
        assertEquals(emptyList<Entry>(), withRemovals(listOf(removed), emptyMap()))
    }

    @Test fun `a row is brought into view by its id or its message's entry id, and none when nothing asks`() {
        val items = chatItems(listOf(user("first", 1), user("second", 2, nonce = "n")), emptyList(), busy = false)
        assertTrue(items.first() is ChatItem.Separator)
        // Opening a chat reveals nothing: it stays on the newest message.
        assertEquals(null, items.rowOf(null))
        assertEquals(items.indexOfLast { it is ChatItem.Message }, items.rowOf("second"))
        assertEquals(null, items.rowOf("gone"))
    }

    @Test fun `a send that waits on the computer doesn't show again as this phone's`() {
        val entries = listOf(user("waiting", 2, "queued", nonce = "n"))
        val pending = listOf(PendingSend("n", "bot", "waiting", 1))
        assertEquals(emptyList<ChatItem>(), chatItems(entries, pending, busy = true).filterNot { it is ChatItem.Separator })
    }

    @Test fun `a queued placeholder carrying a stored stub opens onto the text the chat's reader gives`() {
        val body = "Read this before sending.\n" + "detail ".repeat(40)
        val stored = user("waiting", 2, "queued", nonce = "n-waiting").let { row ->
            row.copy(data = buildJsonObject {
                put("text", body)
                put("status", "queued")
                put("clientNonce", "n-waiting")
            })
        }
        val payload = WireJson.encodeToString(stored)
        val stub = stored.copy(data = buildJsonObject {
            put("text", storedStubText(payload.length.toLong()))
            put("status", "queued")
            put("storedOnly", true)
            put("clientNonce", "n-waiting")
        })
        assertTrue(stub.opensQueuedStoredMessage())
        // The row opens through the sheet's own reader (StoredMessages), so that is the one this checks.
        assertEquals(body, storedTextOfPayload(payload, stub.id, complete = true))
        // Only a queued stored stub with a row to read offers the open.
        assertFalse(user("waiting", 2, "queued").opensQueuedStoredMessage())
        assertFalse(stub.copy(id = "").opensQueuedStoredMessage())
        assertFalse(stub.copy(botId = "").opensQueuedStoredMessage())
        // A row that is unreadable or blank says so instead of opening an empty sheet.
        assertTrue(runCatching { storedTextOfPayload("{", stub.id, complete = true) }.isFailure)
        assertTrue(runCatching {
            storedTextOfPayload(WireJson.encodeToString(stored.copy(data = buildJsonObject {
                put("text", "   ")
                put("status", "queued")
            })), stub.id, complete = true)
        }.isFailure)
    }

    @Test fun `a stubbed reply stays in the chat unless its row says it is not final`() {
        // A stub that lost `final` cannot be placed, so it stays a chat row; one that says it is not final is the bot's
        // narration, which the working indicator shows instead.
        fun stub(seq: Long, final: Boolean?) = Entry("e-$seq", seq, "a", rev = 1, kind = "agent", data = buildJsonObject {
            put("text", STORED_STUB_ID)
            put("storedChars", 40_000L)
            put("storedOnly", true)
            final?.let { put("final", it) }
        })
        val state = AppState(Computer("fixture", "Studio", "fixture"),
            entries = listOf(stub(1, null), stub(2, false), stub(3, true)))
        assertEquals(listOf("e-1", "e-3"), state.chatEntries(Bot("a")).map { it.id })
    }
}
