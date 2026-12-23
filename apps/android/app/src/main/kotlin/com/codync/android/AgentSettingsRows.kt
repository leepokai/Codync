package com.codync.android

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import com.codync.android.core.AgentStep
import com.codync.android.core.Bot
import com.codync.android.core.Fallback
import com.codync.android.core.Login
import com.codync.android.core.fallbackShort
import com.codync.android.core.fill
import com.codync.android.core.headRest
import com.codync.android.core.login
import com.codync.android.core.restOf
import com.codync.android.core.stepBannerPhrase
import com.codync.android.design.*

/** What an agent's rows set besides its agent and model, as the chat's agent card does: Fast mode, the permissions' [mode]
 *  and when the conversation is summarized ([compaction], where Codync does). */
internal class RunControls(val fast: Boolean, val setFast: (Boolean) -> Unit, val mode: String?, val setMode: (String) -> Unit,
    val compaction: CompactionControl?)

/** A custom agent's command, where its place sets it. */
internal class CommandField(val command: String, val set: (String?) -> Unit)

/**
 * An agent a bot is set to run on, in a settings card: the bot's own, its threads' or dreaming's (iOS `AgentSettingsRows`).
 * Its row opens the chat's [ModelPanel], which picks its agent, login, model and settings; Permissions, where this place
 * sets them ([run]), are a row of their own. [bot] is the saved one: its resting agents and the fallback it's on.
 * [fallbacks]: the steps behind the bot's own agent as the form has them, null for another agent; while the chat runs on a
 * fallback, the bot's own says why, with Switch back, and names the fallback unless its row, marked In use, is among them.
 */
internal fun CardRows.agentSettingsRows(state: AppState, store: AppStore, step: Fallback, edit: (Fallback) -> Unit, bot: Bot?,
    chooseAgent: (Login) -> Unit, place: AgentPanelPlace, run: RunControls? = null, command: CommandField? = null, fallbacks: List<Fallback>? = null) {
    val away = bot?.agentStep?.takeIf { fallbacks != null }
    row {
        var open by remember { mutableStateOf(false) }
        val shown = agentStepShown(state, store, step, bot, run?.fast == true, command?.command)
        val short = if (bot == null || away == null) null
            else fallbackShort(away.login, bot.login, bot.model, bot.headRest(), away.headBack, tr("Default"), RelativeTime::clock)
        val detail = short?.detail?.let { fill(tr(it.key), it.values) }
        Column(verticalArrangement = Arrangement.spacedBy(Space.s10)) {
            // The line under it says why; the row keeps only when a usage limit resets, its own model's included.
            AgentRow(state, if (away == null) shown else shown.copy(rest = detail.takeUnless { away.headBack })) {
                open = true
                Analytics.capture(AnalyticsEvent.AgentPanelOpened(place))
            }
            if (bot != null && away != null && short != null)
                FallbackReason(state, store, bot, away, tr(short.reason), detail.takeIf { away.headBack }, fallbacks.orEmpty())
        }
        CodyncSheet(open, { open = false }) {
            ModelPanel(state, store, step.backend, step.loginProfile, step.model, step.modelOptions,
                { model, options -> edit(step.copy(model = model, modelOptions = options)) }, fast = run?.fast, setFast = run?.setFast, bot = bot,
                seats = pickerSeats(agentBackends(state), step.login) + listOfNotNull(customSeat().takeIf { command != null }), pickSeat = chooseAgent, notes = agentNotes(state, step.login, bot, startsAnew = run != null),
                compaction = run?.compaction, seatNote = seatNotes(bot), command = command)
        }
    }
    if (run != null) row {
        // Only Permissions belong to one bot (Antigravity's Turbo), so only their row asks for its own list.
        val modes = rememberModelCatalog(state, store::agentModels, step.backend, step.loginProfile, bot?.id).modeCatalog
        BesideOrUnder(start = { Text(tr("Permissions"), style = Type.body, color = Palette.text) }) {
            ModeMenu(run.mode, modes, outlined = true, setMode = run.setMode)
        }
    }
}

/** Under the panel's settings: how to install the agent when it isn't, until when its login rests and, for an agent with a
 *  session to start anew ([startsAnew]: the chat's and the threads'), what changing the model does. */
@Composable private fun agentNotes(state: AppState, login: Login, bot: Bot?, startsAnew: Boolean): List<Pair<String, Color>> = listOfNotNull(
    agentBackends(state).firstOrNull { it.id == login.backend && !it.available }?.installHint?.takeIf(String::isNotBlank)?.let { it to Palette.warning },
    bot?.restOf(login)?.let { tr(it.line(RelativeTime.clock(it.until))) to Palette.secondary },
    (tr("Changing the model starts a new agent session. Chat history is kept.") to Palette.secondary).takeIf { startsAnew },
)

/** Under the bot's own agent while its chat runs on a fallback ([step]): why in short ([reason], "Usage limit"), that it is
 *  back ([back]) or what runs instead where none of the form's [listed] rows is marked In use, and Switch back. TalkBack
 *  reads the whole sentence. */
@Composable private fun FallbackReason(state: AppState, store: AppStore, bot: Bot, step: AgentStep, reason: String, back: String?, listed: List<Fallback>) {
    val name = loginNamer(state)
    val default = tr("Default")
    val detail = back ?: if (step.headBack || listed.any(step.fallback::sameStep)) null
        else fill(tr("Using {to}"), mapOf("to" to if (step.login != bot.login) name(step.login, step.agent == bot.backend)
            else step.model?.let { state.modelLists[modelListKey(step.agent, step.loginProfile)]?.chipName(it) ?: it } ?: default))
    // The phrase is translated before its names go in: a login profile named "Work while traveling" stays whole.
    val sentence = bot.stepBannerPhrase(name, RelativeTime::clock, default = default)?.let { fill(tr(it.key), it.values) }.orEmpty()
    // In line with the agent's name, past its logo.
    BesideOrUnder(Modifier.padding(start = Space.s24 + Space.s12), start = {
        Text(listOfNotNull(reason, detail).joinToString(" · "), Modifier.semantics { contentDescription = sentence },
            style = Type.footnote, color = Palette.secondary)
    }) {
        if (switchBackKey(bot.id) in state.busy) Spinner() else CompactSecondaryButton(tr("Switch back")) { store.switchBack(bot.id) }
    }
}
