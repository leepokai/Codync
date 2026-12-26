package com.codync.android.core

import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.longOrNull

/**
 * What a task was handed out with and what was said about it since (the host's `taskWords`,
 * host/src/chat/work/details.rs): its details on every client, the desktop's `task-words.ts`. [later] is oldest first.
 */
data class TaskWords(val brief: Said, val later: List<Said>) {
    /** Someone this app doesn't know reads as the task's bot. */
    enum class Who { User, Bot, App, Routine }

    /** Something said about a task: who ([name]: the outside app's), when ([at], ms; null for what a computer kept before it kept that), and the words. */
    data class Said(val by: Who, val name: String?, val at: Long?, val text: String) {
        /** Who said it, through [tr]: [bot] is the task's bot's name. */
        fun who(bot: String, tr: (String) -> String): String = when (by) {
            Who.User -> tr("You")
            Who.Routine -> tr("Routine")
            Who.App -> name ?: bot
            Who.Bot -> bot
        }
    }

    companion object {
        /** `taskWords`' answer; null for one this app can't read. */
        fun decode(value: JsonElement): TaskWords? {
            val fields = value as? JsonObject ?: return null
            val later = (fields["later"] as? JsonArray).orEmpty().mapNotNull { (it as? JsonObject)?.let { said -> said(said, "text") } }
            return TaskWords(said(fields, "brief"), later.filter { it.text.isNotEmpty() })
        }

        private fun said(fields: JsonObject, words: String): Said {
            fun field(name: String) = fields[name] as? JsonPrimitive
            return Said(
                by = when (field("by")?.contentOrNull) { "user" -> Who.User; "app" -> Who.App; "routine" -> Who.Routine; else -> Who.Bot },
                name = field("name")?.contentOrNull?.ifEmpty { null },
                at = field("at")?.longOrNull?.takeIf { it > 0 },
                text = field(words)?.contentOrNull.orEmpty(),
            )
        }
    }
}
