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

/** The line a bot's chat keeps for a request in a conversation (`data.conversation` of a notice). */
data class ConversationLink(val id: String, val name: String, val status: String) {
    val open: Boolean get() = status == "queued" || status == "sent"
    val failed: Boolean get() = status == "failed"

    /** The row's title, `{name}` to be filled in once translated. */
    val title: String get() = if (open) "Talking with {name}" else "Conversation with {name}"

    /** How the request stands; [waiting]: a card in the conversation waits on the user. */
    fun state(waiting: Boolean): String = when {
        open -> if (waiting) "Waiting for you" else "Working"
        status == "completed" -> "Replied"
        status == "cancelled" -> "Cancelled"
        else -> "Didn't complete"
    }
}

val Entry.conversationLink: ConversationLink? get() {
    val link = data["conversation"] as? JsonObject ?: return null
    if (kind != "notice") return null
    fun field(name: String) = link[name]?.jsonPrimitive?.contentOrNull
    return ConversationLink(field("id") ?: return null, field("name").orEmpty(), field("status").orEmpty())
}
