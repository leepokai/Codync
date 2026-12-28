package com.codync.android.core

/** The bot of the side [id] of this conversation: itself, or a thread's. */
fun Bot.sideBot(id: String): String = conversation?.threads?.firstOrNull { it.id == id }?.botId ?: id

/** Whether the sides are of two bots, so a thread's title alone doesn't say whose it is. A group's members always are. */
val Bot.hasTwoBots: Boolean get() = conversation?.takeIf { it.peer == null } == null || members.map(::sideBot).toSet().size > 1

/** What a chat is called in one piece: a conversation's two sides face each other, more are a list (iOS `talkName`). */
val Bot.talkName: String get() {
    val sides = conversation?.sides.orEmpty()
    return if (sides.size < 2) name else sides.joinToString(if (sides.size == 2) " \u21c4 " else ", ") { it.name }
}
