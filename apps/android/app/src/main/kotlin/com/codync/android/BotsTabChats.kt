package com.codync.android

import com.codync.android.core.Bot
import com.codync.android.core.LinkState

// Which chats the Bots tab shows, and what it goes on with once the bot of its own is gone.

/** A chat on the Bots tab. [opening] counts the links that found it there: each closes what stood over it and starts its page anew. */
data class ShownChat(val computerId: String, val botId: String, val opening: Int = 0) {
    internal val key: String get() = "$computerId/$botId/$opening"
    internal fun sameBot(other: ShownChat?): Boolean = other != null && other.computerId == computerId && other.botId == botId
}

/** These chats once [chat] is opened [over] them, or in their place; one that is among them is gone back to. */
internal fun List<ShownChat>.opening(chat: ShownChat, over: Boolean): List<ShownChat> {
    val at = indexOfFirst(chat::sameBot)
    return if (at >= 0) take(at + 1) else if (over) this + chat else listOf(chat)
}

/** The bot whose chat is in front, if [computerId] has it: only that one's rows are loaded as far as they are read. */
internal fun List<ShownChat>.frontOn(computerId: String): String? = lastOrNull()?.takeIf { it.computerId == computerId }?.botId

/** [chat]'s bot, while its computer has it. */
internal fun List<AppState>.bot(chat: ShownChat): Bot? =
    firstOrNull { it.computer.id == chat.computerId }?.bots?.firstOrNull { it.id == chat.botId && !it.deleted }

/** What it has to say is waited for; not of a computer that is offline, turned this phone away, sleeps or needs an update (iOS `BotStore.answers`). */
internal val AppState.answers: Boolean get() = mismatch == null && (connection is LinkState.Ready || connection == LinkState.Connecting && !unanswered)

/** Its bots are on their way for the first time (iOS `BotStore.awaitsBots`). */
internal val AppState.awaitsBots: Boolean get() = answers && !rosterLoaded && showsNoBots(bots)

/** [chat]'s bot is gone as far as its computer has said (iOS `AccountStore.selectionIsGone`): one still catching up may yet send it. */
internal fun List<AppState>.isGone(chat: ShownChat): Boolean =
    bot(chat) == null && none { it.computer.id == chat.computerId && it.answers && !it.rosterIsCurrent }

/** A bot may still come where none shows: that of [own], or a computer's first ones. */
internal fun List<AppState>.waitsForBots(own: ShownChat?): Boolean = own != null && !isGone(own) || any(AppState::awaitsBots)

/**
 * The bot at the top of a list of the [shown] computers, a pinned one if there is any; with every bot hidden, the first of those.
 * Null while that isn't known, as a computer still sends its bots ([awaitsBots]; iOS `AccountStore.firstBot`).
 */
internal fun List<AppState>.firstBot(shown: List<String>): ShownChat? {
    if (any(AppState::awaitsBots)) return null
    val listed = filter { it.computer.id in shown }
    val bots = listed.flatMap { state -> roster(state.bots).map { state to it } }
    val (state, bot) = bots.firstOrNull { (_, bot) -> bot.pinned } ?: bots.firstOrNull() ?: hiddenRoster(listed) { it.bots }.firstOrNull() ?: return null
    return ShownChat(state.computer.id, bot.id)
}
