package com.codync.android

import androidx.compose.foundation.clickable
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import com.codync.android.core.*
import com.codync.android.design.*
import com.kyant.shapes.Capsule
import kotlinx.coroutines.delay
import java.io.IOException

/**
 * What a bot's chat runs on, in its message box (iOS `ModelChip`, the desktop's `BotRunOptions`): the logo of the agent it
 * runs on now and the model, with ↪ on a fallback ([FallbackMark]). It opens the agent and model picker, whose rows are the
 * installed agents' logins. A pick (agent, login or model) becomes the bot's own (`setChatModel`, [AppState.picksChatModel]):
 * the computer moves the agent it ran on to the front of its fallbacks and switches to the pick. Picks and the permissions and
 * Fast mode (on its own agent only; a fallback's panel shows them as they are) are sent a moment after they're made, so closing the sheet right after still sends
 * them. An older host takes the pick as a change to the bot's settings. Saving needs the computer, as the settings' Save does.
 */
@Composable internal fun ModelChip(bot: Bot, state: AppState, store: AppStore) {
    var open by remember { mutableStateOf(false) }
    val online = state.actualConnection is LinkState.Ready
    var saveError by remember(bot.id) { mutableStateOf<String?>(null) }
    val showError: (String) -> Unit = { error -> if (open) saveError = error else store.showError(IOException(error)) }
    val form = rememberAutosavedForm(bot, state, store) { error -> if (error == null) saveError = null else showError(error) }
    var draft by form::draft
    // What the chat runs on now, and the pick being made: sent as `ThreadModelChip` sends a thread's.
    val running = bot.chatPick
    var pick by remember(bot.id) { mutableStateOf(running) }
    // The pick sent last, until the bot shows it; the one the computer refused, until the user picks again.
    var sent by remember(bot.id) { mutableStateOf<ThreadPick?>(null) }
    var failed by remember(bot.id) { mutableStateOf<ThreadPick?>(null) }
    // A switch made elsewhere (another device, a fallback) shows here unless one is being picked.
    LaunchedEffect(running) {
        if (running == sent) sent = null
        if (!open && sent == null) pick = running
    }
    val saving = chatModelKey(bot.id) in state.busy
    if (state.picksChatModel) LaunchedEffect(pick, online, running, saving) {
        val next = ThreadPick.toSend(pick, running, sent, failed, saving, online) ?: return@LaunchedEffect
        delay(600)
        sent = next
        val started = store.setChatModel(bot, next) { error ->
            if (error == null) saveError = null
            else {
                if (sent == next) sent = null
                failed = next
                showError(error)
            }
        }
        if (!started && sent == next) sent = null
    }
    val step = bot.agentStep
    ModelChipLabel(agentRegistry(state, running.login.backend), modelChipName(state, store, running.login, running.model), enabled = online, fallback = step != null,
        back = step?.headBack == true, waits = bot.modeWaits?.let { modeWaitsLine(it, state.modelLists[modelListKey(running.login.backend, running.login.loginProfile)]) }) { open = true }
    OpensForBox(open) { open = true }
    CodyncSheet(open, { open = false }) {
        val notes = buildList {
            bot.restOf(if (state.picksChatModel) pick.login else draft.login)?.let { add(tr(it.line(appFormat().clock(it.until))) to Palette.secondary) }
            add(tr("Changing the model starts a new agent session. Chat history is kept.") to Palette.secondary)
            saveError?.let { add(tr(it) to Palette.danger) }
        }
        if (state.picksChatModel) {
            // On a fallback the permissions, Fast mode and summarizing are the bot's own, which it follows: shown as they are.
            ModelPanel(state, store, backend = pick.login.backend, loginProfile = pick.login.loginProfile, model = pick.model.id,
                options = pick.model.options, choose = { model, options -> pick = pick.copy(model = ThreadSetup.Model.of(model, options)); failed = null },
                fast = draft.fastMode ?: false, setFast = { on -> draft = draft.copy(fastMode = on) }, bot = bot,
                seats = readySeats(state, pick.login), pickModel = { login, model -> pick = ThreadPick(login, model); failed = null }, notes = notes,
                mode = if (draft.mode == bot.mode) bot.runningMode ?: draft.mode else draft.mode, setMode = { mode -> draft = draft.copy(mode = mode) },
                compaction = compactionControl(draft, bot, backendName(state, bot.backend)) { draft = it },
                status = { ChatFallbackStatus(bot, state, store) { open = false } },
                waiting = bot.modeWaits?.let { WaitingMode(it, applyModeKey(bot.id) in state.busy) { open = false; store.applyModeNow(bot.id) } }, seatNote = seatNotes(bot),
                locked = if (step == null) null else LOCKED_SETTINGS, botId = bot.id)
        } else ModelPanel(state, store, backend = draft.backend, loginProfile = draft.loginProfile, model = draft.model, options = draft.modelOptions,
            choose = { model, options -> draft = draft.copy(model = model, modelOptions = options) }, fast = draft.fastMode ?: false,
            setFast = { draft = draft.copy(fastMode = it) }, bot = bot, seats = readySeats(state, draft.login), pickModel = { login, model -> draft = draft.withAgent(login).copy(model = model.id, modelOptions = model.options) },
            notes = notes, mode = draft.mode, setMode = { draft = draft.copy(mode = it) },
            compaction = compactionControl(draft, bot, backendName(state, bot.backend)) { draft = it }, seatNote = seatNotes(bot),
            botId = bot.id)
    }
}

/**
 * [model] of [login] as its chip says it (null: the agent's default with no effort to name): its name and effort level, as the
 * desktop's chip. It has the computer give that login's model list, without waiting for a model panel to open; until it comes
 * the chip shows the id.
 */
@Composable internal fun modelChipName(state: AppState, store: AppStore, login: Login, model: ThreadSetup.Model): String? =
    rememberModelCatalog(state, store::agentModels, login.backend, login.loginProfile).catalog.chipText(model, translator())

/**
 * The model chip itself: the agent's logo ([registry]) and [model] (null: the agent's default), with ↪ while it runs on a
 * [fallback], a dot once the login it left is [back] and a clock while a picked mode [waits] for the next turn; [open]
 * opens its picker.
 */
@Composable internal fun ModelChipLabel(registry: String, model: String?, modifier: Modifier = Modifier, enabled: Boolean = true,
    fallback: Boolean = false, back: Boolean = false, waits: String? = null, open: () -> Unit) {
    val label = tr("Model")
    ChipLabel(modifier.clip(Capsule()).clickable(enabled = enabled, role = Role.Button, onClick = open).semantics { contentDescription = label }) {
        if (fallback) FallbackMark(back)
        waits?.let { Symbol("clock", size = 11.dp, tint = Palette.secondary, contentDescription = it) }
        AgentIcon(registry, 14.dp)
        Text(model ?: tr("Default"), Modifier.goneWithoutRoom(whole = model == null), style = Type.subheadline, color = Palette.secondary, maxLines = 1)
    }
}

/** Under the bot's own settings in a fallback's model panel (iOS `ModelSheet.locked`). */
internal const val LOCKED_SETTINGS = "The bot's own settings, which its fallbacks follow. Change them in Settings."
