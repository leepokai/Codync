package com.codync.android

import com.codync.android.core.BotComputerChange
import com.codync.android.core.BotComputers
import com.codync.android.core.MirrorEvent
import com.codync.android.core.remoteFolders
import kotlinx.coroutines.flow.update

// A bot's other computers (docs/features/remote-computers.md#the-bots-other-computers): the host asks each computer and
// sets the grants there; the phone reads the rows and sends the switches.

/** The host asks every computer (10 s each, in parallel) and then the bot's jobs (15 s): a read waits past both. */
private const val ASKS_COMPUTERS_MS = 45_000L

/** A change asks that computer first (15 s), then lists them all again. */
private const val CHANGES_COMPUTER_MS = 75_000L

/** The bot's other computers and what each lets it do, asked now. */
internal suspend fun AppStore.botComputers(botId: String): BotComputers =
    BotComputers.decode(hostQuery("botComputers", body("botId" to botId), timeoutMillis = ASKS_COMPUTERS_MS))

/** Changes one computer's switch or toggles for the bot; its answer is the rows again. */
internal suspend fun AppStore.setBotComputer(botId: String, computer: String, change: BotComputerChange): BotComputers =
    BotComputers.decode(hostQuery("setBotComputer", change.body(botId, computer), timeoutMillis = CHANGES_COMPUTER_MS))

/** Stops one of the bot's jobs on that computer. */
internal suspend fun AppStore.stopRemoteWork(botId: String, computer: String, job: String) {
    hostQuery("stopRemoteWork", body("botId" to botId, "computer" to computer, "id" to job))
}

/** The folders in [path] on that computer (full paths), or with none the folders the bot was given there. */
internal suspend fun AppStore.remoteBrowse(botId: String, computer: String, path: String?): List<String> =
    remoteFolders(hostQuery("remoteBrowse", body("botId" to botId, "computer" to computer, "path" to path)))

/** Counts each bot's `botComputers` events, which an open Computer tab reads again by. */
internal fun AppStore.receiveBotComputers(events: List<MirrorEvent>) {
    val bots = events.filterIsInstance<MirrorEvent.BotComputers>().map { it.botId }
    if (bots.isEmpty()) return
    mutableState.update { state ->
        state.copy(botComputersHeard = bots.fold(state.botComputersHeard) { heard, id -> heard + (id to (heard[id] ?: 0) + 1) })
    }
}
