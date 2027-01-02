package com.codync.android

import com.codync.android.core.LinkState

/** What opens the sheet that makes a bot, or a group chat, wherever that is asked for; null while no computer can take one. */
internal class NewChats(val bot: (() -> Unit)?, val group: (() -> Unit)?)

/**
 * A new bot starts on the first of [states] online, else on one it can wait for (its sheet can move it); a group chat is
 * made on a computer that one of its bots is on, so one has to be online (iOS `AppStore.newBot`, `newGroup`).
 */
internal fun newChats(app: AccountContext, states: List<AppState>, bot: (String) -> Unit, group: (String) -> Unit): NewChats {
    val available = availableComputers(app, states)
    val online = available.firstOrNull { it.actualConnection is LinkState.Ready }
    return NewChats((online ?: available.firstOrNull())?.let { { bot(it.computer.id) } }, online?.let { { group(it.computer.id) } })
}
