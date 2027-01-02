package com.codync.android.screenshots

import com.codync.android.core.Computer
import com.codync.android.core.HostError
import com.codync.android.core.HostSide
import com.codync.android.core.PlayedComputer
import com.codync.android.text
import java.io.File
import java.util.Base64
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.long

/** The made-up story every platform's UI screenshots tell (docs/reference/fixtures/ui-story.json). */
internal object Story {
    private val file = Json.parseToJsonElement(File(requireNotNull(System.getProperty("codync.uiStory"))).readText()).jsonObject
    /** The moment every picture is taken at. */
    val now: Long = file.getValue("now").jsonPrimitive.long

    /** The story's computers, played afresh. */
    fun computers(): List<StoryComputer> = file.getValue("computers").jsonArray.mapIndexed { index, computer ->
        StoryComputer(computer.jsonObject, ByteArray(32) { (index + 1).toByte() })
    }

    /** What the story calls its bots, computers and the rest: the app may have a phrase of the same words ("Reviewer"). */
    val names: Set<String> = names(file).toSet()

    private fun names(said: JsonElement): List<String> = when (said) {
        is JsonObject -> said.flatMap { (field, value) -> if (field == "name" && value is JsonPrimitive) listOf(value.content) else names(value) }
        is JsonArray -> said.flatMap(::names)
        else -> emptyList()
    }
}

/** For [StoryComputer.tell]: a bot whose own agent is at its limit, so it answers on its first fallback. */
internal const val ON_FALLBACK = """{"agentStep": {"step": 1, "agent": "codex", "since": 1781688000000, "reason": "usageLimit",
    "headRest": {"until": 1781697900000, "reason": "usageLimit"}}, "resting": [{"agent": "claude", "until": 1781697900000, "reason": "usageLimit"}]}"""

/** For [StoryComputer.tell]: a computer whose screen can be seen, not used. */
internal const val SCREEN = """{"screen": {"enabled": true, "connected": true, "platform": "macos", "capture": true, "input": false, "permissionApp": "Codync Screen",
    "capabilities": [{"feature": "computerUse", "level": "partial", "reason": "accessibility"}, {"feature": "remoteScreen", "level": "full"}],
    "displays": [{"id": 1, "name": "Built-in Retina Display", "width": 3024, "height": 1964, "main": true}]}}"""

/** A host method the app called, and what with. */
internal data class Question(val method: String, val body: JsonObject)

/** The computer and its test key must have matching ids. */
internal class StoryComputer(story: JsonObject, override val seed: ByteArray) : PlayedComputer {
    private val side = HostSide(seed)
    private val said = run {
        val ids = mapOf(story.getValue("hello").jsonObject.getValue("computerId") to JsonPrimitive(side.computerId))
        story.mapValues { (_, value) -> value.replacing(ids) }
    }
    private var hello = JsonObject(said.getValue("hello").jsonObject + mapOf(
        "signKey" to JsonPrimitive(Base64.getUrlEncoder().withoutPadding().encodeToString(side.signKey)), "boxKey" to JsonNull))
    private var events = said.getValue("events").jsonArray.map { it.jsonObject }
    /** An answer fits every question that says at least what its own does: the story leaves out what makes no difference. */
    private var answers = said.getValue("answers").jsonArray.map { answer ->
        Question(answer.jsonObject.getValue("method").jsonPrimitive.content, answer.jsonObject.getValue("body").jsonObject) to answer.jsonObject.getValue("result")
    }

    private val refused = mutableMapOf<String, String>()
    /** Why it refuses what it refuses. */
    val refusals: Collection<String> get() = refused.values

    val id: String get() = side.computerId
    val name = hello.getValue("name").jsonPrimitive.content
    val hostName = name.lowercase().replace(' ', '-') + ".local"
    /** What the app asked, and of that what the story has no answer to. */
    val asked = mutableSetOf<Question>()
    val unanswered = mutableSetOf<Question>()

    /** This computer as a phone that paired with it keeps it. */
    fun paired() = Computer(id, LongWords.of(name, "name"), hello.getValue("signKey").jsonPrimitive.content, urls = listOf("http://$hostName:19222"))

    /** Tells the story a little differently before it starts: what its bot, thread or agent [id] says of itself as well, in the host's JSON. */
    fun tell(id: String, said: String) {
        val more = Json.parseToJsonElement(said).jsonObject
        hello = hello.with(id, more).jsonObject
        events = events.map { it.with(id, more).jsonObject }
        answers = answers.map { (question, answer) -> question to answer.with(id, more) }
    }

    /** The same for what the computer says of itself. */
    fun tell(said: String) {
        val more = Json.parseToJsonElement(said).jsonObject
        hello = JsonObject(hello + more)
        events = events.map { if (it.isHello) JsonObject(it + more) else it }
    }

    /** Leaves it alone in its networks, each under a key of its own: it shares none with another computer. */
    fun leaveNetworks() {
        hello = hello.alone(id).jsonObject
        events = events.map { it.alone(id).jsonObject }
        answers = answers.map { (question, answer) -> question to answer.alone(id) }
    }

    /** One more line the computer sends after the story's own. */
    fun send(event: String) {
        events = events + JsonObject(mapOf("rev" to events.last().getValue("rev")) + Json.parseToJsonElement(event).jsonObject)
    }

    /** Answers [method] with [said], where it asks [about] this, or whatever it asks about. */
    fun answer(method: String, said: String, about: String = "{}") {
        answers = listOf(Question(method, Json.parseToJsonElement(about).jsonObject) to Json.parseToJsonElement(said)) + answers
    }

    /** Refuses [method], as the computer says [why]. */
    fun refuse(method: String, why: String) {
        refused[method] = why
    }

    /** Leaves out the messages of [bot], or every bot there is. */
    fun forget(bot: String? = null) {
        events = events.filterNot { event -> if (bot == null) !event.isHello else event["entry"]?.jsonObject?.text("botId") == bot }
    }

    override fun events(since: Long): List<JsonObject> {
        val sent = events.filter { it.isHello || it.getValue("rev").jsonPrimitive.long > since }
        // As the host's, its hello counts what follows it here: an app waits for every one of them, also where some were left out ([forget]).
        return sent.map { if (it.isHello) JsonObject(it + ("catchUp" to JsonPrimitive(sent.size - 1))) else it }.map { LongWords.of(it).jsonObject }
    }

    override fun answer(method: String, body: JsonObject): JsonElement =
        LongWords.of(told(method, Json.parseToJsonElement(LongWords.without(body.toString())).jsonObject))

    private fun told(method: String, body: JsonObject): JsonElement {
        val question = Question(method, body)
        asked += question
        refused[method]?.let { throw HostError(409, it) }
        return when (method) {
            "hello" -> hello
            "refreshBackends" -> JsonObject(mapOf("backends" to hello.getValue("backends")))
            in TOLD -> JsonObject(emptyMap())
            else -> answers.firstOrNull { (known, _) -> known.method == method && known.body.all { (key, value) -> body[key] == value } }?.second
                ?: run { unanswered += question; throw HostError(501, "The story has no answer to $method.") }
        }
    }

    private companion object {
        /** What the app tells a computer as its screens open, with nothing to read in the answer. */
        val TOLD = setOf("markRead", "registerDevice", "unregisterDevice", "registerActivity", "unregisterActivity")
    }
}

private val JsonObject.isHello: Boolean get() = this["type"] == JsonPrimitive("hello")

private fun JsonElement.with(id: String, more: JsonObject): JsonElement = when (this) {
    is JsonObject -> JsonObject(mapValues { (_, value) -> value.with(id, more) }).let { if (it["id"] == JsonPrimitive(id)) JsonObject(it + more) else it }
    is JsonArray -> JsonArray(map { it.with(id, more) })
    else -> this
}

/** Every network in it as the computer [id] would tell of one that only it is in. */
private fun JsonElement.alone(id: String): JsonElement = when (this) {
    is JsonObject -> JsonObject(mapValues { (_, value) -> value.alone(id) }).let { network ->
        val computers = network["computers"] as? JsonArray ?: return@let network
        JsonObject(network + mapOf("key" to JsonPrimitive(id), "computers" to JsonArray(computers.filter { it.jsonObject["me"] == JsonPrimitive(true) })))
    }
    is JsonArray -> JsonArray(map { it.alone(id) })
    else -> this
}

private fun JsonElement.replacing(ids: Map<JsonElement, JsonElement>): JsonElement = when (this) {
    is JsonObject -> JsonObject(mapValues { (_, value) -> value.replacing(ids) })
    is JsonArray -> JsonArray(map { it.replacing(ids) })
    else -> ids[this] ?: this
}
