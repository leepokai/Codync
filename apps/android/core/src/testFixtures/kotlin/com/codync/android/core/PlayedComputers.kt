package com.codync.android.core

import java.net.UnknownHostException
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.atomic.AtomicLong
import kotlinx.coroutines.channels.Channel
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.long
import kotlinx.serialization.json.longOrNull
import kotlinx.serialization.json.put

/** A computer a test plays: what it says and answers. */
interface PlayedComputer {
    /** Its signing key's seed: a computer's id comes from it ([HostSide]). */
    val seed: ByteArray
    /** The event lines after [since], as `GET /events` sends them. */
    fun events(since: Long): List<JsonObject>
    /** The answer to [method]; an exception refuses it. */
    fun answer(method: String, body: JsonObject): JsonElement
}

/**
 * Computers played in memory: while this is open, every channel the app dials ends at one of [computers] (by host name),
 * with the real handshake and sealed frames but no network. [quiet] tells exactly when what was sent has been dealt with,
 * so a test needs no guess.
 */
class PlayedComputers(private val computers: Map<String, PlayedComputer>) : AutoCloseable {
    private val sockets = CopyOnWriteArrayList<PlayedSocket>()
    private val frames = AtomicLong()
    private val before = HostConnector.dial
    @Volatile private var plugged = true

    init {
        HostConnector.dial = { request ->
            val computer = computers[request.url.host]?.takeIf { plugged }
                ?: throw UnknownHostException("Unable to resolve host \"${request.url.host}\": No address associated with hostname")
            PlayedSocket(computer, frames).also(sockets::add)
        }
    }

    /** The app has read everything the computers sent and waits for more. */
    val quiet: Boolean get() = sockets.all { it.quiet }
    /** How many frames went either way: the same at two looks means nothing did in between. */
    val traffic: Long get() = frames.get()

    /** Every computer goes away: what was open breaks off, and none can be reached any more. */
    fun unplug() {
        plugged = false
        sockets.forEach { it.close(1006) }
    }

    override fun close() { HostConnector.dial = before }
}

/** One connection to [computer]: a frame is answered as it is sent. */
private class PlayedSocket(private val computer: PlayedComputer, private val frames: AtomicLong) : ChannelSocket {
    private val host = HostSide(computer.seed)
    private val toApp = Channel<String>(Channel.UNLIMITED)
    private val sent = AtomicLong()
    private var taken = 0L
    /** How many of [sent] the app has dealt with: it came back for the next one. */
    @Volatile private var handled = 0L
    @Volatile private var closed = false
    val quiet: Boolean get() = closed || handled == sent.get()

    override suspend fun send(text: String) {
        frames.incrementAndGet()
        val wire = Json.parseToJsonElement(text).jsonObject
        when (wire.text("t")) {
            "hello" -> reply(host.welcome(wire).toString())
            "f" -> host.open(wire)?.let(::requested)
        }
    }

    override suspend fun receive(): String {
        handled = taken
        return toApp.receive().also { taken++ }
    }

    override fun close(code: Int) {
        closed = true
        toApp.close(ChannelClosed(code))
    }

    private fun requested(request: JsonObject) {
        if (request["cancel"]?.jsonPrimitive?.booleanOrNull == true) return
        val id = request.getValue("id").jsonPrimitive.long
        val body = request["b"] as? JsonObject ?: JsonObject(emptyMap())
        val kind = request.text("sub")
        if (kind == null) reply(id, computer.answered(requireNotNull(request.text("m")), body))
        else {
            check(kind == "events") { "No test plays the $kind stream" }
            for (event in computer.events(body["since"]?.jsonPrimitive?.longOrNull ?: 0)) reply(id, "ev" to event)
        }
    }

    private fun reply(id: Long, content: Pair<String, JsonElement>) =
        host.seal(buildJsonObject { put("id", id); put(content.first, content.second) }).forEach(::reply)

    private fun reply(text: String) {
        frames.incrementAndGet()
        sent.incrementAndGet()
        toApp.trySend(text)
    }
}

private fun PlayedComputer.answered(method: String, body: JsonObject): Pair<String, JsonElement> =
    try { "ok" to answer(method, body) }
    catch (error: HostError) { "err" to buildJsonObject { put("status", error.status); put("message", error.message) } }
