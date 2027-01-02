package com.codync.android

import com.codync.android.core.Bot
import com.codync.android.core.MergedBot
import com.codync.android.core.VersionMismatch
import com.codync.android.core.mergedRoster

// Which chats the Bots tab shows, what it goes on with once the bot of its own is gone, and which computers it says need an update.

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

/** [chat]'s bot is gone as far as its computer has said (iOS `AccountStore.selectionIsGone`): one still catching up may yet send it. */
internal fun List<AppState>.isGone(chat: ShownChat): Boolean =
    bot(chat) == null && none { it.computer.id == chat.computerId && it.answers && !it.rosterIsCurrent }

/** Those of the [shown] computers that wait for an update, their own or this app's. The chat on [own] says its own in the message box's
 *  place, and that this app has to update is said once (iOS `AccountStore.outdated`). */
internal fun List<AppState>.outdated(shown: List<String>, own: String? = null): List<AppState> {
    val forApp = { state: AppState -> state.mismatch.let { it != null && it !is VersionMismatch.UpdateHost } }
    val said = any { it.computer.id == own && forApp(it) }
    return filter { it.computer.id in shown && it.computer.id != own && it.mismatch != null && !(said && forApp(it)) }
}

/** A bot may still come where none shows: that of [own], or the first ones of a [shown] computer. */
internal fun List<AppState>.waitsForBots(own: ShownChat?, shown: List<String>): Boolean =
    own != null && !isGone(own) || any { it.computer.id in shown && it.awaitsBots }

/** The bot at the top of a list of the [shown] computers ([merged]: as one list, in that interleaving), a pinned one if there is any; with every bot hidden, the first of those.
 *  Null while that isn't known, as one of them still sends its bots ([awaitsBots]; iOS `AccountStore.firstBot`). */
internal fun List<AppState>.firstBot(shown: List<String>, merged: List<String>? = null): ShownChat? {
    val listed = filter { it.computer.id in shown }
    if (listed.any(AppState::awaitsBots)) return null
    val each = listed.flatMap { state -> roster(state.bots).map { MergedBot(state.computer.id, it) } }
    val bots = merged?.let { mergedRoster(each, it) } ?: each
    val first = bots.firstOrNull { it.bot.pinned } ?: bots.firstOrNull() ?: hiddenRoster(listed) { it.bots }.firstOrNull()?.let { (state, bot) -> MergedBot(state.computer.id, bot) }
    return first?.let { ShownChat(it.computerId, it.bot.id) }
}
