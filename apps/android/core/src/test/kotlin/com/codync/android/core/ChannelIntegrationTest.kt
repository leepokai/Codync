package com.codync.android.core

import java.io.File
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.atomic.AtomicReference
import java.io.IOException
import java.util.Base64
import java.util.concurrent.atomic.AtomicBoolean
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.async
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.isActive
import kotlinx.coroutines.flow.take
import kotlinx.coroutines.flow.toList
import kotlinx.coroutines.flow.onEach
import kotlinx.coroutines.delay
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.encodeToJsonElement
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.long
import kotlinx.serialization.json.put
import okhttp3.Response
import okhttp3.WebSocket
import okhttp3.WebSocketListener
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class ChannelIntegrationTest {
    private val server = MockWebServer()
    private val sockets = CopyOnWriteArrayList<WebSocket>()
    private val hostSeed = ByteArray(32) { 1 }
    private val hostKey = RelayCrypto.signingPublic(hostSeed)
    private val cid = RelayCrypto.computerId(hostKey)
    private val pairBody = AtomicReference<JsonObject>()
    private val cancelled = AtomicReference<Long>()
    private val retryNeedsUpdate = "Update Codync on that computer."

    private fun computer(): Computer = Computer(cid, "Computer", hostKey.base64Url(), urls = listOf(server.url("/").toString()))
    private fun identity(): DeviceIdentity = DeviceIdentity(ByteArray(32) { 3 }, ByteArray(32) { 12 })

    private fun enqueueHost(forgeSignature: Boolean = false, holdCalls: Boolean = false, burst: Int = 0, welcomeDelay: Long = 0,
        snapshotHead: Int = 5, reject: String? = null, screenBurst: Int = 0, helloUrls: List<String> = emptyList(),
        refusal: VersionRefusal? = null, closeOnHello: Int? = null, asRelay: Boolean = false,
        threadDestination: (() -> String)? = null, threadWrite: ((JsonObject) -> JsonObject)? = null) {
        server.enqueue(MockResponse().withWebSocketUpgrade(object : WebSocketListener() {
            private lateinit var opener: FrameOpener
            private lateinit var sealer: FrameSealer
            override fun onOpen(webSocket: WebSocket, response: Response) {
                sockets.add(webSocket)
                if (asRelay) webSocket.send(buildJsonObject { put("t", "presence"); put("online", true) }.toString())
            }
            override fun onMessage(webSocket: WebSocket, text: String) {
                val wire = Json.parseToJsonElement(text).jsonObject
                if (wire.text("t") == "hello") {
                    // Every hello is v2 with an X-Wing key, else the host refuses it before any cryptography.
                    assertEquals("2", wire.text("v"))
                    if (closeOnHello != null) { webSocket.close(closeOnHello, null); return }
                    if (refusal != null) {
                        // A host from 2.58.1 says its version and minApp; an older one says neither.
                        webSocket.send(buildJsonObject {
                            put("t", "reject"); put("code", "unsupportedVersion"); put("message", "Unsupported channel version.")
                            refusal.hostVersion?.let { put("version", it) }
                            refusal.minApp?.let { put("minApp", it) }
                        }.toString())
                        webSocket.close(4400, "unsupportedVersion")
                        return
                    }
                    if (reject != null) {
                        webSocket.send(buildJsonObject { put("t", "reject"); put("code", reject); put("message", "Refused: $reject") }.toString())
                        webSocket.close(4001, reject)
                        return
                    }
                    if (welcomeDelay > 0) Thread.sleep(welcomeDelay)
                    val dk = requireNotNull(wire.text("dk")).decodeBase64Url(32)
                    val ek = requireNotNull(wire.text("ek")).decodeBase64Url(XWing.PUBLIC_SIZE)
                    val nonce = requireNotNull(wire.text("n")).decodeBase64Url(32)
                    assertTrue(RelayCrypto.verify(dk, RelayCrypto.hs1Input(cid.decodeBase64Url(16), dk, ek, nonce),
                        requireNotNull(wire.text("sig")).decodeBase64Url(64)))
                    // The host side of §6.2: encapsulate to the phone's key, sign the transcript over the ciphertext.
                    val encapsulated = XWing.encapsulate(ek)
                    val transcript = RelayCrypto.transcriptHash(cid.decodeBase64Url(16), dk, ek, nonce, encapsulated.ciphertext)
                    val keys = RelayCrypto.channelKeys(encapsulated.secret, transcript)
                    opener = FrameOpener(keys.d2h, RelayCrypto.MAX_OUTBOUND)
                    sealer = FrameSealer(keys.h2d)
                    val signature = RelayCrypto.sign(hostSeed, transcript)
                    if (forgeSignature) signature[0] = (signature[0].toInt() xor 1).toByte()
                    webSocket.send(buildJsonObject { put("t", "welcome"); put("v", 2); put("ct", encapsulated.ciphertext.base64Url()); put("sig", signature.base64Url()) }.toString())
                    return
                }
                if (wire.text("t") != "f") return
                val inner = opener.open(Frame(wire.getValue("c").jsonPrimitive.long, requireNotNull(wire.text("d")).decodeBase64Url())) ?: return
                val request = Json.parseToJsonElement(inner.toString(Charsets.UTF_8)).jsonObject
                val id = request.getValue("id").jsonPrimitive.long
                if (request["cancel"]?.jsonPrimitive?.booleanOrNull == true) {
                    cancelled.set(id)
                    return
                }
                if (holdCalls) return
                if (request.text("sub") == "screenCandidates") {
                    send(webSocket, buildJsonObject { put("id", id); put("ev", buildJsonObject { put("type", "ready") }) })
                    repeat(screenBurst) { index -> send(webSocket, buildJsonObject {
                        put("id", id); put("ev", buildJsonObject {
                            put("type", "candidate"); put("candidate", "candidate:$index 1 udp 1 192.0.2.1 1234 typ host"); put("sdpMLineIndex", 0)
                        })
                    }) }
                } else if (request.text("sub") == "events") {
                    assertEquals("android", request.getValue("b").jsonObject.text("client"))
                    if (burst > 0) {
                        repeat(burst) { index -> send(webSocket, buildJsonObject {
                            put("id", id); put("ev", buildJsonObject { put("type", "future"); put("index", index) })
                        }) }
                        return
                    }
                    send(webSocket, buildJsonObject { put("id", id); put("ev", buildJsonObject {
                        put("type", "hello"); put("rev", snapshotHead)
                        if (threadDestination != null) put("catchUp", 1)
                    }) })
                    send(webSocket, buildJsonObject { put("id", id); put("ev", buildJsonObject {
                        put("type", "bot"); put("rev", 4); put("bot", buildJsonObject {
                            put("id", if (threadDestination == null) "bot-1" else "bot"); put("name", "Reviewer"); put("rev", 4)
                            threadDestination?.let {
                                put("work", WireJson.encodeToJsonElement(listOf(WorkTask("task", status = WorkStatus.Done, thread = it(), talk = true))))
                            }
                        })
                    }) })
                } else if (request.text("m") == "pair") {
                    val body = request.getValue("b").jsonObject
                    pairBody.set(body)
                    send(webSocket, buildJsonObject { put("id", id); put("ok", buildJsonObject {
                        put("computerId", cid); put("name", "Paired computer")
                        // A computer in no account signs the phone's claim.
                        body["claim"]?.let { put("claim", buildJsonObject { put("computerId", cid); put("sig", "signed") }) }
                    }) })
                    webSocket.close(4100, "paired")
                } else if (threadWrite != null && request.text("m") in
                    listOf("send", "upload", "sendToExpectedThread", "uploadToExpectedThread")) {
                    send(webSocket, JsonObject(threadWrite(request) + ("id" to JsonPrimitive(id))))
                } else {
                    send(webSocket, buildJsonObject { put("id", id); put("ok", buildJsonObject {
                        put("computerId", cid); put("signKey", hostKey.base64Url())
                        if (helloUrls.isNotEmpty()) put("urls", JsonArray(helloUrls.map { JsonPrimitive(it) }))
                    }) })
                }
            }
            private fun send(socket: WebSocket, inner: JsonObject) {
                sealer.seal(inner.toString().toByteArray()).forEach { frame ->
                    socket.send(buildJsonObject { put("t", "f"); put("c", frame.counter); put("d", frame.data.base64Url()) }.toString())
                }
            }
        }))
    }

    @Test fun `a thread retry cannot prepare a send on a different handshake`() = runBlocking {
        val writes = CopyOnWriteArrayList<JsonObject>()
        enqueueHost(threadWrite = { request -> writes.add(request); buildJsonObject { put("ok", buildJsonObject {}) } })
        val channel = HostConnector.connect(computer(), identity())
        try {
            val ready = channel.state.value as LinkState.Ready
            val pending = PendingSend("original", "bot", "Original draft", 1, expectedThreadId = "thread")
            val outcome = deliverThreadMessage(pending, "task", ThreadDelivery.Retry, ready = { channel },
                write = { method, timeout, body -> channel.callOnLink(method, ready.copy(), timeout, body) },
                beforeSend = { error("The previous handshake must not be allowed to choose a nonce") },
                cache = { _, _ -> })
            assertTrue(outcome is ThreadSendOutcome.Failed)
            assertEquals("The computer connection changed. Retry the action.", (outcome as ThreadSendOutcome.Failed).send.error)
            assertTrue(writes.isEmpty())
        } finally {
            channel.close()
        }
    }

    @Test fun `unconfirmed thread writes never fall back when the host cannot retry`() = runBlocking {
        val supportsRetry = AtomicBoolean(false)
        val dropFirstReply = AtomicBoolean(true)
        val writes = CopyOnWriteArrayList<JsonObject>()
        enqueueHost(threadWrite = { request ->
            writes.add(request)
            val method = request.text("m").orEmpty()
            val body = request.getValue("b").jsonObject
            if (method.endsWith("ToExpectedThread") && !supportsRetry.get()) {
                Json.parseToJsonElement("""{"err":{"status":404,"message":"unknown method"}}""").jsonObject
            } else if (method == "send" && dropFirstReply.getAndSet(false)) {
                Json.parseToJsonElement("""{"err":{"status":503,"message":"not confirmed"}}""").jsonObject
            } else if (method.startsWith("upload")) {
                buildJsonObject { put("ok", buildJsonObject {}) }
            } else {
                buildJsonObject {
                    put("ok", buildJsonObject {
                        put("entry", buildJsonObject {
                            put("id", "sent"); put("botId", body.text("expectedThreadId"))
                            put("seq", 1); put("rev", 1); put("kind", "user")
                            put("data", buildJsonObject { put("text", body.text("text")); put("clientNonce", body.text("clientNonce")) })
                        })
                    })
                }
            }
        })
        val channel = HostConnector.connect(computer(), identity())
        val source = File.createTempFile("thread-attachment", ".bin")
        try {
            val bytes = ByteArray(HostFiles.CHUNK_BYTES + 3) { (it % 251).toByte() }
            source.writeBytes(bytes)
            val file = OutgoingFile(source.path, "report.bin", bytes.size.toLong())
            val pending = PendingSend("original-nonce", "bot", "Original draft", 1, files = listOf(file), expectedThreadId = "original")
            suspend fun deliver(send: PendingSend, delivery: ThreadDelivery) =
                deliverThreadMessage(send, "task", delivery, { channel }) { _, _ -> }
            val unconfirmed = (deliver(pending, ThreadDelivery.New) as ThreadSendOutcome.Failed).send
            assertEquals(pending.copy(status = SendStatus.Failed, error = "not confirmed"), unconfirmed)
            val refusedFile = (deliver(unconfirmed, ThreadDelivery.Retry) as ThreadSendOutcome.Failed).send
            val refusedText = (deliver(unconfirmed.copy(files = emptyList()), ThreadDelivery.Retry) as ThreadSendOutcome.Failed).send
            assertEquals(unconfirmed.copy(error = retryNeedsUpdate), refusedFile)
            assertEquals(refusedFile.copy(files = emptyList()), refusedText)
            assertEquals(listOf("upload", "upload", "send", "uploadToExpectedThread", "sendToExpectedThread"), writes.map { it.text("m") })
            assertTrue(source.readBytes().contentEquals(bytes))

            supportsRetry.set(true)
            val sent = (deliver(refusedFile, ThreadDelivery.Retry) as ThreadSendOutcome.Sent).entry
            assertEquals("original", sent.botId)
            assertEquals(pending.nonce, sent.clientNonce)
            val retry = writes.takeLast(3)
            assertEquals(listOf("uploadToExpectedThread", "uploadToExpectedThread", "sendToExpectedThread"), retry.map { it.text("m") })
            val chunks = retry.take(2).map { it.getValue("b").jsonObject }
            assertEquals(listOf("0", HostFiles.CHUNK_BYTES.toString()), chunks.map { it.text("offset") })
            for (request in retry) {
                val body = request.getValue("b").jsonObject
                assertEquals("task", body.text("taskId"))
                assertEquals("original", body.text("expectedThreadId"))
            }
            val edited = pending.copy(nonce = "new-nonce", text = "Edited draft", expectedThreadId = "replacement", files = emptyList())
            assertEquals("replacement", (deliver(edited, ThreadDelivery.New) as ThreadSendOutcome.Sent).entry.botId)
            assertEquals("send", writes.last().text("m"))
            assertEquals("new-nonce", writes.last().getValue("b").jsonObject.text("clientNonce"))
        } finally {
            source.delete()
            channel.close()
        }
    }

    @Test(timeout = 10_000) fun `a thread retry after failing before readiness stays guarded regardless of the roster`() = runBlocking {
        val destination = AtomicReference("original")
        val supportsRetry = AtomicBoolean(false)
        val writes = CopyOnWriteArrayList<JsonObject>()
        enqueueHost(threadDestination = destination::get, threadWrite = { request ->
            writes.add(request)
            val method = request.text("m").orEmpty()
            val body = request.getValue("b").jsonObject
            if (!method.endsWith("ToExpectedThread")) {
                Json.parseToJsonElement("""{"err":{"status":400,"message":"Unexpected ordinary thread write"}}""").jsonObject
            } else if (!supportsRetry.get()) {
                Json.parseToJsonElement("""{"err":{"status":404,"message":"unknown method"}}""").jsonObject
            } else buildJsonObject {
                put("ok", buildJsonObject {
                    if (method == "sendToExpectedThread") {
                        val data = buildJsonObject { put("text", body.text("text")); put("clientNonce", body.text("clientNonce")) }
                        put("entry", WireJson.encodeToJsonElement(Entry("sent", 1, requireNotNull(body.text("expectedThreadId")), 5, "user", data = data)))
                    }
                })
            }
        })
        val channel = HostConnector.connect(computer(), identity())
        val source = File.createTempFile("thread-attachment", ".bin")
        try {
            val bytes = byteArrayOf(0, 65, -1)
            source.writeBytes(bytes)
            val file = OutgoingFile(source.path, "report.bin", bytes.size.toLong())
            val pending = PendingSend("original-nonce", "bot", "Original draft", 1, files = listOf(file), expectedThreadId = "original")
            suspend fun beforeReady(): PendingSend {
                val failure = deliverThreadMessage(pending, "task", ThreadDelivery.New, { throw IOException("Not yet connected") }) { _, _ -> }
                return (failure as ThreadSendOutcome.Failed).send
            }
            suspend fun retry(send: PendingSend) =
                deliverThreadMessage(send, "task", ThreadDelivery.Retry, { channel }) { _, _ -> }
            val rosters = listOf(
                Triple("matching", "original", "original"),
                Triple("changed", "replacement", "replacement"),
                Triple("lagging", "original", "replacement"),
            )
            val refused = rosters.map { (label, shown, current) ->
                destination.set(shown)
                assertEquals(shown, HostClient.bots(channel).single().work.single().thread)
                destination.set(current)
                val before = writes.size
                val failed = beforeReady()
                assertEquals(pending.copy(status = SendStatus.Failed, error = "Not yet connected"), failed)
                assertEquals(before, writes.size)
                val held = (retry(failed) as ThreadSendOutcome.Failed).send
                assertEquals(label, failed.copy(error = retryNeedsUpdate), held)
                val request = writes.drop(before).single()
                assertEquals(label, "uploadToExpectedThread", request.text("m"))
                assertEquals("original", request.getValue("b").jsonObject.text("expectedThreadId"))
                assertTrue(source.readBytes().contentEquals(bytes))
                held
            }

            destination.set("original")
            supportsRetry.set(true)
            val sent = (retry(refused.first()) as ThreadSendOutcome.Sent).entry
            assertEquals("original", sent.botId)
            assertEquals(pending.text, sent.text)
            assertEquals(pending.nonce, sent.clientNonce)
            val retry = writes.drop(rosters.size)
            assertEquals(listOf("uploadToExpectedThread", "sendToExpectedThread"), retry.map { it.text("m") })
            val upload = retry.first().getValue("b").jsonObject
            assertEquals(file.name, upload.text("name"))
            assertEquals(Base64.getEncoder().encodeToString(bytes), upload.text("data"))
            assertEquals(pending.body(listOf(requireNotNull(upload.text("uploadId"))), "task"), retry.last().getValue("b").jsonObject)
        } finally {
            source.delete()
            channel.close()
        }
    }

    @Test fun `an address found on the network is dialed when none saved answers`() = runBlocking {
        enqueueHost()
        val saved = computer()
        val channel = HostConnector.connect(saved.copy(urls = emptyList()), identity(), discovered = saved.urls)
        try { assertEquals(cid, channel.call("probe").jsonObject.text("computerId")) }
        finally { channel.close() }
    }

    @Test fun `screen overflow cannot block unrelated RPC responses`() = runBlocking {
        enqueueHost(screenBurst = 300)
        val channel = HostConnector.connect(computer(), identity())
        val waiting = CompletableDeferred<Unit>()
        val release = CompletableDeferred<Unit>()
        val stream = async {
            runCatching {
                channel.subscribe("screenCandidates", buildJsonObject { put("session", "screen") }).collect { event ->
                    if (event.text("type") == "ready") { waiting.complete(Unit); release.await() }
                }
            }
        }
        try {
            withTimeout(5_000) { waiting.await() }
            val response = withTimeout(5_000) { channel.call("probe") }
            assertEquals(cid, response.jsonObject.text("computerId"))
            release.complete(Unit)
            val result = withTimeout(5_000) { stream.await() }
            assertTrue(result.exceptionOrNull() is ScreenProtocolException)
            withTimeout(5_000) { while (cancelled.get() == null) delay(10) }
        } finally {
            release.complete(Unit)
            stream.cancelAndJoin()
            channel.close()
        }
    }

    @After fun shutdown() {
        sockets.forEach { it.close(1000, null) }
        server.shutdown()
    }

    @Test fun `initial roster uses the current event protocol and releases the subscription`() = runBlocking {
        enqueueHost(snapshotHead = 4)
        val channel = HostConnector.connect(computer(), identity())
        try {
            val bots = HostClient.bots(channel)
            assertEquals(listOf("Reviewer"), bots.map { it.name })
            withTimeout(2_000) { while (cancelled.get() == null) delay(10) }
        } finally { channel.close() }
    }

    private val certificate = DeviceCertificate("""{"v":1,"exp":1}""", "sig")

    @Test fun `pairing sends the Android platform and returns the pinned computer`() = runBlocking {
        enqueueHost()
        val pinned = computer()
        val result = withTimeout(5_000) { HostConnector.pair(Pairing(pinned, ByteArray(16) { 8 }.base64Url()), identity(), "Android phone", certificate) }
        assertEquals(cid, result.computer.id)
        assertEquals("Paired computer", result.computer.name)
        assertEquals(null, result.claim)
        val body = pairBody.get()
        assertEquals("android", body.text("platform"))
        assertEquals(buildJsonObject { put("payload", certificate.payload); put("sig", "sig") }, body["certificate"])
        assertEquals(null, body["claim"])
    }

    @Test fun `pairing sends the claim and returns the one the computer signed`() = runBlocking {
        enqueueHost()
        val pairing = Pairing(computer(), ByteArray(16) { 8 }.base64Url())
        val result = withTimeout(5_000) { HostConnector.pair(pairing, identity(), "Android phone", certificate, PairingClaim("clm_1", "n")) }
        assertEquals(buildJsonObject { put("claimId", "clm_1"); put("nonce", "n") }, pairBody.get()["claim"])
        assertEquals("signed", result.claim?.text("sig"))
    }

    @Test fun `encrypted RPC and event subscriptions preserve host payloads`() = runBlocking {
        enqueueHost()
        val connected = withTimeout(5_000) { HostConnector.connect(computer(), identity()) }
        try {
            val hello = connected.call("hello")
            assertEquals(cid, hello.jsonObject.text("computerId"))
            val events = withTimeout(5_000) { connected.events().take(2).toList() }
            assertEquals("hello", events.first().text("type"))
            assertEquals("Reviewer", HostClient.decodeBot(events.last())?.name)
        } finally { connected.close() }
    }

    @Test fun `a hello from a computer with many networks keeps its best sixteen addresses`() = runBlocking {
        val urls = (1..30).map { "http://172.${it + 1}.0.1:19222" }
        enqueueHost(helloUrls = urls)
        val connected = withTimeout(5_000) { HostConnector.connect(computer(), identity()) }
        try { assertEquals(urls.take(16), HostClient.hello(connected, computer()).urls) } finally { connected.close() }
    }

    @Test fun `a forged welcome never permits an encrypted request`() = runBlocking {
        enqueueHost(forgeSignature = true)
        var rejected = false
        try { withTimeout(5_000) { HostConnector.connect(computer(), identity()) } }
        catch (_: SecurityException) { rejected = true }
        assertTrue(rejected)
    }

    @Test fun `a lapsed account lease is a transient failure while a revoked device is turned away`() = runBlocking {
        enqueueHost(reject = "leaseExpired")
        enqueueHost(reject = "revoked")
        val lapsed = runCatching { HostConnector.connect(computer(), identity()) }.exceptionOrNull()
        assertTrue(lapsed is IOException && lapsed !is HostError)
        assertEquals("Refused: leaseExpired", lapsed?.message)
        val revoked = runCatching { HostConnector.connect(computer(), identity()) }.exceptionOrNull()
        assertEquals(403, (revoked as HostError).status)
    }

    @Test fun `a host from 2_58_1 that refuses this app's channel names the app's minimum`() = runBlocking {
        enqueueHost(refusal = VersionRefusal("2.70.0", "2.70.0"))
        val refused = runCatching { withTimeout(5_000) { HostConnector.connect(computer(), identity()) } }.exceptionOrNull()
        val refusal = (refused as VersionRefused).refusal
        assertEquals(426, refused.status)
        assertEquals(VersionRefusal("2.70.0", "2.70.0"), refusal)
        assertEquals(VersionMismatch.UpdateApp("2.70.0"), refusal.mismatch("2.58.1"))
    }

    @Test fun `a host from before 2_58_1 refuses the X-Wing hello without a version, and the computer needs the update`() = runBlocking {
        enqueueHost(refusal = VersionRefusal(null, null))
        val refused = runCatching { withTimeout(5_000) { HostConnector.connect(computer(), identity()) } }.exceptionOrNull()
        assertEquals(VersionRefusal(null, null), (refused as VersionRefused).refusal)
        assertEquals(VersionMismatch.UpdateHost(null, VersionMismatch.MIN_HOST), refused.refusal.mismatch("2.58.1"))
        assertEquals("Update Codync on that computer.", refused.message)
        // A close 4400 with no reject before it reads the same.
        enqueueHost(closeOnHello = 4400)
        val closed = runCatching { withTimeout(5_000) { HostConnector.connect(computer(), identity()) } }.exceptionOrNull()
        assertEquals(VersionRefusal(null, null), (closed as VersionRefused).refusal)
    }

    @Test fun `an unauthenticated direct LAN version refusal falls back to the relay on automatic route`() = runBlocking {
        enqueueHost(refusal = VersionRefusal(null, null))
        enqueueHost(asRelay = true)
        val previous = LocalCloud.allowed
        LocalCloud.allowed = true
        try {
            val cloudComputer = computer().copy(cloud = server.url("/").toString(), route = ConnectionRoute.Automatic)
            val connected = withTimeout(5_000) { HostConnector.connect(cloudComputer, identity()) }
            try {
                assertEquals(HostRoute.Relay, connected.route)
                assertEquals(LinkState.Ready(HostRoute.Relay), connected.state.value)
            } finally { connected.close() }
        } finally { LocalCloud.allowed = previous }
    }

    @Test fun `pairing a computer whose Codync refuses the X-Wing channel asks to update the computer`() = runBlocking {
        enqueueHost(refusal = VersionRefusal(null, null))
        val pairing = Pairing(computer(), ByteArray(16) { 8 }.base64Url())
        val failure = runCatching { withTimeout(5_000) { HostConnector.pair(pairing, identity(), "Android phone", certificate, appVersion = "2.58.1") } }
            .exceptionOrNull()
        assertEquals(PairingProblem.Kind.OutdatedHost, (failure as PairingProblem).kind)
    }

    @Test fun `an uncertain call timeout cancels its response without replaying the mutation`() = runBlocking {
        enqueueHost(holdCalls = true)
        val connected = withTimeout(5_000) { HostConnector.connect(computer(), identity()) }
        try {
            var timedOut = false
            try { connected.call("runRoutine", timeoutMillis = 100) }
            catch (_: IOException) { timedOut = true }
            assertTrue(timedOut)
            assertTrue(currentCoroutineContext().isActive)
            assertTrue(connected.state.value is LinkState.Ready)
            withTimeout(5_000) { while (cancelled.get() == null) kotlinx.coroutines.delay(10) }
            assertEquals(1L, cancelled.get())
        } finally { connected.close() }
    }

    @Test fun `deleted bots use the actual host tombstone format`() {
        val tombstone = Json.parseToJsonElement("""{"type":"bot","rev":6,"bot":{"id":"bot-1","deleted":true,"rev":6}}""").jsonObject
        val bot = requireNotNull(HostClient.decodeBot(tombstone))
        assertTrue(bot.deleted)
        assertEquals(6L, bot.rev)
        assertFails<IllegalArgumentException> {
            HostClient.decodeBot(Json.parseToJsonElement("""{"type":"bot","bot":{"id":"broken"}}""").jsonObject)
        }
    }

    @Test fun `cancelling the owner still cancels an in-flight request`() = runBlocking {
        enqueueHost(holdCalls = true)
        val connected = HostConnector.connect(computer(), identity())
        try {
            var cancelledByOwner = false
            try { withTimeout(100) { connected.call("hello", timeoutMillis = 5_000) } }
            catch (_: kotlinx.coroutines.TimeoutCancellationException) { cancelledByOwner = true }
            assertTrue(cancelledByOwner)
            withTimeout(5_000) { while (cancelled.get() == null) delay(10) }
            assertEquals(1L, cancelled.get())
        } finally { connected.close() }
    }

    @Test fun `a slow consumer receives catch-up larger than both bounded queues without a disconnect`() = runBlocking {
        enqueueHost(burst = 600)
        val connected = HostConnector.connect(computer(), identity())
        try {
            val events = withTimeout(8_000) { connected.events().onEach { delay(2) }.take(600).toList() }
            assertEquals((0 until 600).map(Int::toLong), events.map { it.getValue("index").jsonPrimitive.long })
            assertEquals(cid, connected.call("hello").jsonObject.text("computerId"))
        } finally { connected.close() }
    }

    @Test fun `direct-only waits for a cold handshake beyond the relay fallback budget`() = runBlocking {
        enqueueHost(welcomeDelay = 1800)
        val connected = withTimeout(5_000) { HostConnector.connect(computer().copy(route = ConnectionRoute.DirectOnly), identity()) }
        try { assertEquals(cid, connected.call("hello").jsonObject.text("computerId")) }
        finally { connected.close() }
    }
}
