package com.codync.android.core

import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.jsonPrimitive

/** The small line over a quote in a thread: who wrote it, the level its turn was lowered to, and that the thread hasn't
 *  read it, in that order; empty for the host's own words, a new brief (the desktop's `toldLine`). [tr] looks a phrase up. */
fun Entry.toldLine(tr: (String) -> String): List<String> {
    val who = toldBy(tr) ?: return emptyList()
    val notRead = when (data.text("status")) {
        "queued" -> "Queued"
        "failed" -> "Failed to send"
        "cancelled" -> "Not sent — stopped"
        else -> null
    }
    return listOfNotNull(who, heldLevel(data)?.let { fill(tr("Held to {level} for this turn"), "level" to tr(it)) }, notRead?.let(tr))
}

/** Who told the thread. */
private fun Entry.toldBy(tr: (String) -> String): String? {
    val app = (data["mcp"] as? JsonObject)?.text("label")
    return askingThread?.source(tr) ?: when {
        app != null -> fill(tr("From {app}"), "app" to app)
        data["botReply"]?.jsonPrimitive?.booleanOrNull == true -> tr("From another bot or thread")
        data["relay"]?.jsonPrimitive?.booleanOrNull == true -> tr("From the chat")
        else -> null
    }
}

/** The thread that wrote a message (`data.fromThread`): [title] is null where the host hides it, [app] the outside app that
 *  started it, [botId] the bot whose work it is (on a message in a conversation between bots). */
data class AskingThread(val taskId: String, val title: String?, val botId: String?, val app: String?) {
    fun source(tr: (String) -> String): String = when {
        app != null && title != null -> fill(tr("From {app}'s thread {name}"), "app" to app, "name" to title)
        app != null -> fill(tr("From {app}"), "app" to app)
        title != null -> fill(tr("From thread {name}"), "name" to title)
        else -> tr("From another thread")
    }
}

val Entry.askingThread: AskingThread? get() {
    val from = data["fromThread"] as? JsonObject ?: return null
    return AskingThread(from.text("taskId").orEmpty(), from.text("title")?.takeUnless { from["titleHidden"]?.jsonPrimitive?.booleanOrNull == true },
        from.text("botId"), (from["app"] as? JsonObject)?.text("label"))
}

/** The level a turn was really lowered to, as the host says it, in the words the pickers use; null for none, or a word
 *  this app doesn't know. */
private fun heldLevel(data: JsonObject): String? = when (data.text("held")) {
    "ask" -> "Ask"
    "auto" -> "Auto"
    else -> null
}
