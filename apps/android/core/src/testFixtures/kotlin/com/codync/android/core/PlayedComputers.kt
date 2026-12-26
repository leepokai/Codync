package com.codync.android.core

import java.net.UnknownHostException
import java.util.concurrent.CopyOnWriteArrayList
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
 * with the real handshake and sealed frames but no network.
 */
class PlayedComputers(private val computers: Map<String, PlayedComputer>) : AutoCloseable {
    private val sockets = CopyOnWriteArrayList<PlayedSocket>()
    private val before = HostConnector.dial
    /** Whether they are there; false once they went away ([unplug]). */
    @Volatile var plugged = true
        private set

    init {
        HostConnector.dial = { request ->
            val computer = computers[request.url.host]?.takeIf { plugged }
                ?: throw UnknownHostException("Unable to resolve host \"${request.url.host}\": No address associated with hostname")
            PlayedSocket(computer).also(sockets::add)
        }
    }

    /** Every computer goes away: what was open breaks off, and none can be reached any more. */
    fun unplug() {
        plugged = false
        sockets.forEach { it.close(1006) }
    }

    override fun close() { HostConnector.dial = before }
}

/** One connection to [computer]: a frame is answered as it is sent. */
private class PlayedSocket(private val computer: PlayedComputer) : ChannelSocket {
    private val host = HostSide(computer.seed)
    private val toApp = Channel<String>(Channel.UNLIMITED)

    override suspend fun send(text: String) {
        val wire = Json.parseToJsonElement(text).jsonObject
        when (wire.text("t")) {
            "hello" -> reply(host.welcome(wire).toString())
            "f" -> host.open(wire)?.let(::requested)
        }
    }

    override suspend fun receive(): String = toApp.receive()

    override fun close(code: Int) { toApp.close(ChannelClosed(code)) }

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

    private fun reply(text: String) { toApp.trySend(text) }
}

private fun PlayedComputer.answered(method: String, body: JsonObject): Pair<String, JsonElement> =
    try { "ok" to answer(method, body) }
    catch (error: HostError) { "err" to buildJsonObject { put("status", error.status); put("message", error.message) } }
