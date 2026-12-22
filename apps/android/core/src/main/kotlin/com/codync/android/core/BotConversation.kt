package com.codync.android.core

import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.contentOrNull

/** A conversation between two sides, bots or threads ([Bot.conversation]): a group the lists don't show, opened from its
 *  capsule. [peer] is the other side when it isn't on this computer; [level] what its side session here runs at now;
 *  [threads] the members that are threads, which no list shows. */
@Serializable
data class BotConversation(val peer: ConversationPeer? = null, val level: String? = null, val threads: List<ConversationThread> = emptyList(),
    val topic: String? = null, val counterparts: Map<String, String> = emptyMap())

/** [label]: its name apart from [place], the computer it is on. */
@Serializable
data class ConversationPeer(val id: String = "", val name: String = "", val label: String? = null, val place: String? = null)

/** A thread that is one of the sides: [id] its row, [botId] its bot. */
@Serializable
data class ConversationThread(val id: String = "", val taskId: String = "", val title: String = "", val botId: String = "")

/** What a message was when not just a message: a thread's question to its bot, or a task the bot handed out. */
enum class ConversationLead { Asked, HandedOut }

/** The row a message of a conversation leaves in a chat or thread that is one of its sides (`data.conversation` of a
 *  notice). [incoming]: the other side began it; [app]: the outside app whose thread it is. */
data class ConversationLink(val id: String, val name: String, val status: String, val incoming: Boolean = false,
    val lead: ConversationLead? = null, val app: String? = null) {
    val open: Boolean get() = status == "queued" || status == "sent"
    val failed: Boolean get() = status == "failed" || status == "cancelled"
}

/** What a conversation settled on (`data.conclusion` of a notice); [conversation] is empty for a report that came home alone. */
data class Conclusion(val conversation: String, val from: String, val text: String, val level: String)

/** The level held in a conversation, in the pickers' word and symbol. */
enum class ConversationLevel(val label: String, val symbol: String) {
    Allow("Allow", "lock.open"), Auto("Auto", "checkmark.shield"), Ask("Ask", "hand.raised");

    companion object {
        fun of(word: String?): ConversationLevel? = entries.firstOrNull { it.name.lowercase() == word }
    }
}

/** What the capsule of a run of notices says (iOS `ConversationCapsule`): who, the level and how it stands, never what
 *  was said; and what it settled on. [name] is the other side, apart from [place], the computer it is on when not this
 *  one. [lead] (filled with [count]) and [state] are phrases to look up; a [working] one is
 *  drawn as the orb. */
data class ConversationCapsule(val lead: String, val count: Int, val name: String, val place: String?, val app: String?,
    val state: String?, val attention: Boolean, val working: Boolean, val failed: Boolean, val level: ConversationLevel?, val conclusion: Conclusion?)

/** [entries]: oldest first. [conversation]: the conversation itself, for its level and a card waiting on the user. */
fun conversationCapsule(entries: List<Entry>, conversation: Bot?): ConversationCapsule {
    val links = entries.mapNotNull { it.conversationLink }
    val conclusion = entries.lastOrNull()?.conclusion
    val handed = links.firstOrNull { it.lead == ConversationLead.HandedOut }
    val open = links.any { it.open }
    val one = links.singleOrNull()
    val asked = one?.lead == ConversationLead.Asked
    val incoming = one?.incoming ?: true
    val peer = conversation?.conversation?.peer
    val attention = open && (conversation?.waiting ?: 0) > 0
    // Handed out work stands as its task does; else one message that failed is worth a look.
    val failed = handed?.failed ?: links.any { it.failed }
    return ConversationCapsule(
        lead = when {
            handed != null -> "Handed out"
            links.size > 1 -> "{count} messages with"
            asked -> if (incoming) "Asked by" else "Asked"
            else -> if (incoming) "From" else "Messaged"
        },
        count = links.size, name = peer?.label ?: conversation?.conversation?.counterparts?.get(entries.firstOrNull()?.botId) ?: links.lastOrNull()?.name ?: conclusion?.from.orEmpty(), place = peer?.place,
        app = links.lastOrNull()?.app,
        state = when {
            attention -> "Waiting for you"
            open -> "Working"
            failed -> "Failed"
            conclusion != null -> "Settled"
            asked && !incoming && one.status == "completed" -> "Answered"
            else -> null
        },
        attention = attention, working = open && !attention, failed = failed,
        level = ConversationLevel.of(conclusion?.level ?: conversation?.conversation?.level), conclusion = conclusion,
    )
}

/** Whether [entry] goes into the capsule this run ends with: the same conversation's, until what it settled on closes it. */
fun List<Entry>.joinedBy(entry: Entry): Boolean =
    !entry.conversationId.isNullOrEmpty() && firstOrNull()?.conversationId == entry.conversationId && lastOrNull()?.conclusion == null

/** The side of this conversation the capsule of [entries] names, whose mark it shows; null for one that isn't on this
 *  computer. [owner]: the bot whose chat or thread it is in. A thread that isn't a side itself is there through its bot:
 *  what it asked in that bot's conversation the bot answered, and what the bot wrote for it went to the other side. */
fun Bot.otherSide(entries: List<Entry>, owner: String): String? {
    val lane = entries.firstOrNull()?.botId ?: owner
    val side = if (lane in members) lane else owner
    val answered = side != lane && conversation?.peer == null &&
        entries.mapNotNull { it.conversationLink }.any { it.incoming || it.lead == ConversationLead.Asked }
    return if (answered) owner else members.firstOrNull { it != side }
}

/** The message in the conversation this entry is about, where its capsule opens it. */
val Entry.conversationAnchor: String? get() = data.word("conversationAnchor")

/** The conversation this entry leads to: a message of it, or what it settled on; null for one that isn't a notice or words
 *  the host put in a thread. */
val Entry.conversationId: String? get() = conversationLink?.id ?: conclusion?.conversation

private fun JsonObject.word(name: String) = (this[name] as? JsonPrimitive)?.contentOrNull

val Entry.conversationLink: ConversationLink? get() {
    val link = (data["conversation"] as? JsonObject)?.takeIf { kind == "notice" || (kind == "user" && data.word("from") == "host") } ?: return null
    val lead = when (link.word("lead")) { "asked" -> ConversationLead.Asked; "handedOut" -> ConversationLead.HandedOut; else -> null }
    return ConversationLink(link.word("id") ?: return null, link.word("name").orEmpty(), link.word("status").orEmpty(),
        link.word("incoming") == "true", lead, (link["app"] as? JsonObject)?.word("label"))
}

val Entry.conclusion: Conclusion? get() {
    val said = (data["conclusion"] as? JsonObject)?.takeIf { kind == "notice" || (kind == "user" && data.word("from") == "host") } ?: return null
    return Conclusion(said.word("conversation").orEmpty(), said.word("from").orEmpty(), said.word("text").orEmpty(), said.word("level").orEmpty())
}
