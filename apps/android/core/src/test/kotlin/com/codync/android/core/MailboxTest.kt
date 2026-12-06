package com.codync.android.core

import java.io.IOException
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import kotlinx.serialization.json.*
import org.junit.Assert.*
import org.junit.Test

class MailboxTest {
    private class Relay : ChannelSocket {
        val incoming = Channel<String>(16)
        val blobs = mutableListOf<String>()
        var enqueueError: String? = null
        init { incoming.trySend("""{"t":"presence","online":false}""") }
        override suspend fun receive(): String = incoming.receive()
        override suspend fun send(text: String) {
            val message = WireJson.parseToJsonElement(text).jsonObject
            val response = when (message.text("t")) {
                "mbox.put" -> { blobs.add(message.getValue("d").jsonPrimitive.content)
                    buildJsonObject { put("t", if (enqueueError == null) "mbox.ok" else "mbox.err"); put("nonce", message.getValue("nonce")); enqueueError?.let { put("code", it) } } }
                "mbox.list" -> buildJsonObject { put("t", "mbox.items"); put("items", JsonArray(emptyList())) }
                "mbox.cancel" -> buildJsonObject { put("t", "mbox.gone"); put("nonce", message.getValue("nonce")); put("state", "delivering") }
                else -> return
            }
            incoming.send(response.toString())
        }
        override fun close(code: Int) { incoming.close() }
    }
    private val boxKey = XWing.publicKey(ByteArray(32) { 2 })
    private suspend fun connect(relay: Relay): EncryptedChannel {
        val key = RelayCrypto.signingPublic(ByteArray(32) { 1 })
        val computer = Computer(RelayCrypto.computerId(key), "Computer", key.base64Url(), boxKey.base64Url())
        val channel = EncryptedChannel(relay, HostRoute.Relay, computer, DeviceIdentity(ByteArray(32) { 3 }, ByteArray(32) { 4 }), false)
        return channel.start()
    }
    @Test fun `offline mailbox retries use fresh seals without claiming a cancellation succeeded`() = runBlocking {
        val relay = Relay()
        val channel = connect(relay)
        try {
            assertTrue(channel.state.value is LinkState.ComputerOffline)
            val send = PendingSend("stable", "bot", text = "message", createdAt = 1)
            withTimeout(3_000) { channel.enqueue(send, boxKey); channel.enqueue(send, boxKey) }
            assertEquals(2, relay.blobs.size)
            // Each seal is a fresh X-Wing encapsulation: the KEM ciphertexts differ, not only the blobs.
            val (first, second) = relay.blobs.map { it.decodeBase64Url().copyOf(XWing.CIPHERTEXT_SIZE).base64Url() }
            assertNotEquals(first, second)
            val queued = channel.queued()
            assertTrue(queued.getValue("items").jsonArray.isEmpty())
            assertEquals("delivering", channel.cancelQueued(send.nonce))
        } finally { channel.close() }
    }
    @Test fun `the relay waking the computer leaves it offline but on its way`(): Unit = runBlocking {
        val relay = Relay()
        val channel = connect(relay)
        try {
            assertEquals(LinkState.ComputerOffline(null), channel.state.value)
            relay.incoming.send("""{"t":"presence","online":false,"lastSeenAt":5,"waking":9}""")
            withTimeout(3_000) { channel.state.first { it == LinkState.ComputerOffline(5, waking = true) } }
            relay.incoming.send("""{"t":"presence","online":false,"lastSeenAt":5,"waking":null}""")
            withTimeout(3_000) { channel.state.first { it == LinkState.ComputerOffline(5) } }
        } finally { channel.close() }
    }
    @Test fun `relay rejections remain explicit for host online races and limits`() = runBlocking {
        val relay = Relay().apply { enqueueError = "hostOnline" }
        val channel = connect(relay)
        try {
            try { channel.enqueue(PendingSend("stable", "bot", text = "message", createdAt = 1), boxKey); fail("Expected hostOnline") }
            catch (failure: IOException) { assertEquals("hostOnline", failure.message) }
        } finally { channel.close() }
    }
}
