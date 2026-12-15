package com.codync.android.core

import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.jsonPrimitive

/** A conversation between two bots ([Bot.conversation]): a group the lists don't show, opened from a bot's chat.
 *  [peer] is the other side when it isn't a bot of this computer. */
@Serializable
data class BotConversation(val peer: ConversationPeer? = null)

@Serializable
data class ConversationPeer(val id: String = "", val name: String = "")

/** The line a bot's chat keeps for a request in a conversation (`data.conversation` of a notice). [incoming]: the other
 *  bot asked. */
data class ConversationLink(val id: String, val name: String, val status: String, val incoming: Boolean = false) {
    val open: Boolean get() = status == "queued" || status == "sent"
    val failed: Boolean get() = status == "failed" || status == "cancelled"
}

/** What the one line for a run of requests says before the other bot's name; `{count}` is filled in once translated. */
val List<ConversationLink>.lead: String get() =
    if (size > 1) "{count} messages with" else if (firstOrNull()?.incoming == true) "Message from" else "Messaged"

/** What the line still has to show, null once nothing is open; [waiting]: a card in the conversation waits on the user. */
fun List<ConversationLink>.state(waiting: Boolean): String? =
    if (any { it.open }) { if (waiting) "Waiting for you" else "Working" } else null

val List<ConversationLink>.failed: Boolean get() = any { it.failed }

val Entry.conversationLink: ConversationLink? get() {
    val link = data["conversation"] as? JsonObject ?: return null
    if (kind != "notice") return null
    fun field(name: String) = link[name]?.jsonPrimitive?.contentOrNull
    return ConversationLink(field("id") ?: return null, field("name").orEmpty(), field("status").orEmpty(), field("incoming") == "true")
}
