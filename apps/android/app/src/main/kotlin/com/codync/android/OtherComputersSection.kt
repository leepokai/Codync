package com.codync.android

import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import com.codync.android.core.Bot
import com.codync.android.core.BotComputerChange
import com.codync.android.core.BotComputers
import com.codync.android.core.LinkState
import com.codync.android.core.OtherComputer
import com.codync.android.core.OtherComputersState
import com.codync.android.core.RemoteJob
import com.codync.android.core.fill
import com.codync.android.design.*
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch

/**
 * The Computer tab's Other computers, under the bot's own computer (iOS `OtherComputersSection`, plan A.4): each of the
 * user's other computers in this computer's networks, with a switch that turns it on for this bot ([OtherComputerRow]).
 * The host asks those computers and owns every rule; this shows what it answers, and asks again when it says a row
 * changed (`botComputers` event) or the link comes back.
 */
@Composable internal fun OtherComputersSection(bot: Bot, state: AppState, store: AppStore) {
    var shown by remember(bot.id) { mutableStateOf<OtherComputersState>(OtherComputersState.Loading) }
    var showingNetwork by remember { mutableStateOf(false) }
    val scope = rememberCoroutineScope()
    val online = state.connection is LinkState.Ready
    val heard = state.botComputersHeard[bot.id] ?: 0

    suspend fun read() {
        try { shown = OtherComputersState.Loaded(store.botComputers(bot.id)) }
        catch (cancelled: CancellationException) { throw cancelled }
        catch (failure: Exception) {
            // A list already shown stays while a later read fails offline; a row's own change reports its errors.
            if (shown is OtherComputersState.Loaded && !online) return
            shown = OtherComputersState.failure(failure.message ?: "Couldn't read the other computers.")
        }
    }
    LaunchedEffect(bot.id, heard, online) { if (online) read() }
    // Sends a change; the list comes back as it stands after it. The host's reason, when it refused.
    suspend fun change(change: BotComputerChange, computer: String): String? = try {
        shown = OtherComputersState.Loaded(store.setBotComputer(bot.id, computer, change)); null
    } catch (cancelled: CancellationException) { throw cancelled }
    catch (failure: Exception) { failure.message ?: "Couldn't change this computer." }
    suspend fun stop(job: RemoteJob, computer: String): String? = try {
        store.stopRemoteWork(bot.id, computer, job.id); read(); null
    } catch (cancelled: CancellationException) { throw cancelled }
    catch (failure: Exception) { failure.message ?: "Couldn't stop it." }

    if (shown == OtherComputersState.Unsupported) return
    CardSection("Other computers") {
        row {
            AnimatedContent(shown, transitionSpec = { fadeIn(Motion.fade()) togetherWith fadeOut(Motion.fade()) },
                contentKey = { it::class }, label = "OtherComputers") { now ->
                when (now) {
                    OtherComputersState.Loading, OtherComputersState.Unsupported ->
                        Box(Modifier.fillMaxWidth(), contentAlignment = Alignment.Center) { Spinner(20.dp) }
                    is OtherComputersState.Failed -> Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s8)) {
                        Text(tr(now.message), Modifier.weight(1f), style = Type.subheadline, color = Palette.danger)
                        IconButton("Try again", "arrow.clockwise") { scope.launch { read() } }
                    }
                    is OtherComputersState.Loaded -> when {
                        !now.computers.inNetwork -> Column(verticalArrangement = Arrangement.spacedBy(Space.s8)) {
                            Text(tr("Add this computer to a network to let its bots work on other computers."), style = Type.subheadline, color = Palette.secondary)
                            if (state.network != null) SecondaryButton({ showingNetwork = true }) {
                                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s6)) {
                                    Symbol("codync.network", size = 16.dp)
                                    Text(tr("Network"))
                                }
                            }
                        }
                        now.computers.computers.isEmpty() ->
                            Text(tr("No other computers in this computer's networks yet."), style = Type.subheadline, color = Palette.secondary)
                        else -> Column(verticalArrangement = Arrangement.spacedBy(Space.s16)) {
                            // Keyed by name: a row's prompt and its typed folder stay with its computer when the list changes.
                            for (computer in now.computers.computers) key(computer.computer) {
                                OtherComputerRow(computer, cloudWarning(now.computers, state), change = { change(it, computer.computer) }, stop = { stop(it, computer.computer) })
                            }
                        }
                    }
                }
            }
        }
    }
    state.network?.let { view -> CodyncSheet(showingNetwork, { showingNetwork = false }) { NetworkSheet(view, store) } }
}

/** What to know before a bot of a cloud computer gets access to another one, in the words of that computer's own Allow
 *  card; null on the user's own computer. */
@Composable private fun cloudWarning(computers: BotComputers, state: AppState): String? {
    val hosting = state.cloudHosting
    if (!computers.cloud && hosting == null) return null
    val provider = hosting?.providerName
        ?: return fill(tr("{computer} is a cloud computer. Its provider could use this access too, not only your bot: allow it only if you trust them."),
            "computer" to state.hostName)
    return fill(tr("{computer} is a cloud computer at {provider}. {provider} could use this access too, not only your bot: allow it only if you trust them."),
        "computer" to state.hostName, "provider" to provider)
}
