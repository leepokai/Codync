package com.codync.android.core

/** A side of a conversation as its page names it (iOS `ConversationSide`). [bot]: whose avatar marks it (a thread's is its
 *  bot's); null for one that isn't on this computer. */
data class ConversationSide(val name: String, val bot: String?)

/** The bot of the side [id] of this conversation: itself, or a thread's. */
fun Bot.sideBot(id: String): String = conversation?.threads?.firstOrNull { it.id == id }?.botId ?: id

/** Whether the sides are of two bots, so a thread's title alone doesn't say whose it is. A group's members always are. */
val Bot.hasTwoBots: Boolean get() = conversation?.takeIf { it.peer == null } == null || members.map(::sideBot).toSet().size > 1

/** Both sides of a conversation, named as each may be seen by the other (a title the host hides never shows); null for a
 *  host before 2.65, which only names the pair. [botName]: a bot's of this computer. */
fun Bot.sides(botName: (String) -> String?): Pair<ConversationSide, ConversationSide>? {
    val talk = conversation ?: return null
    val first = members.firstOrNull() ?: return null
    talk.peer?.let { peer ->
        val name = botName(first) ?: talk.threads.firstOrNull { it.id == first }?.title ?: return null
        return ConversationSide(name, sideBot(first)) to ConversationSide(peer.name, null)
    }
    val second = members.getOrNull(1) ?: return null
    val left = talk.counterparts[second] ?: return null
    val right = talk.counterparts[first] ?: return null
    return ConversationSide(left, sideBot(first)) to ConversationSide(right, sideBot(second))
}
