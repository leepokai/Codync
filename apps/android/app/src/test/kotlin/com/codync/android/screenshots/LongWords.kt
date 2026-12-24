package com.codync.android.screenshots

import java.io.File
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive

/**
 * The story in long words, where `-PtextFit=long` asks for it: every name, title, path and command a person or an agent
 * gave, as long as one could be. Which those are and what is added is the same for every app
 * (docs/reference/fixtures/long-words.json).
 */
internal object LongWords {
    private class Added(val more: String, val fields: Set<String>)

    private val added: List<Added> = if (System.getProperty("codync.textFit") != "long") emptyList() else
        Json.parseToJsonElement(File(System.getProperty("codync.uiStory")!!).resolveSibling("long-words.json").readText()).jsonObject.values.map { kind ->
            Added(kind.jsonObject.getValue("more").jsonPrimitive.content, kind.jsonObject.getValue("fields").jsonArray.map { it.jsonPrimitive.content }.toSet())
        }

    /** What a file's name keeps at its end: it says how the file opens. */
    private val ENDING = Regex("\\.[a-zA-Z]\\w{1,3}$")

    /** Whether the story is told in them. */
    val areTold get() = added.isNotEmpty()

    /** What a computer says, as the app hears it. A map of texts (a conversation's counterparts) keeps its field's kind for its values. */
    fun of(said: JsonElement, field: String = ""): JsonElement = when {
        added.isEmpty() -> said
        said is JsonObject -> JsonObject(said.mapValues { (name, value) -> of(value, if (field == "counterparts") field else name) })
        said is JsonArray -> JsonArray(said.map { of(it, field) })
        said is JsonPrimitive && said.isString -> JsonPrimitive(of(said.content, field))
        else -> said
    }

    fun of(text: String, field: String): String {
        val more = added.firstOrNull { field in it.fields }?.more
        if (more == null || text.isEmpty() || more in text) return text
        val end = ENDING.find(text)?.range?.first ?: text.length
        return text.replaceRange(end, end, more)
    }

    /** [text] in the story's own words: what the app asks a computer about, and what a screen's steps call things. */
    fun without(text: String): String = added.fold(text) { left, kind -> left.replace(kind.more, "") }
}
