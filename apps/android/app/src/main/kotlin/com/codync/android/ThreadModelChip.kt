package com.codync.android

import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import com.codync.android.core.LinkState
import com.codync.android.core.Login
import com.codync.android.core.ThreadPick
import com.codync.android.core.ThreadSetup
import com.codync.android.core.WorkTask
import com.codync.android.design.CodyncSheet
import com.codync.android.design.Palette
import com.codync.android.design.tr
import kotlinx.coroutines.delay
import java.io.IOException

/**
 * What a thread runs on, in its composer's row, where the computer can switch it ([AppState.switchesThreadModels]; iOS
 * `ThreadModelChip`): the agent's logo and the thread's model. It opens the model panel on the thread's [agent] and
 * login, as a bot's chat's [ModelChip] does on the bot's: its agent row lists the installed agents' signed-in logins
 * ([AppState.switchesThreadAgents]; an older host keeps the thread's own), so another agent, or another login of the
 * same one, is picked there. A pick is sent a moment after it's made (`setThreadModel`) and changes only this thread: it
 * becomes the thread's own, a fallback's model included. On a fallback the chip shows ↪, and its panel's first row says why
 * and offers Switch back; on a pick of its own, Follow the bot, and on settings of its own, Use the bot's settings
 * ([ThreadFallbackStatus]). Its footer has the bot chat's controls, from a host that has them ([AppState.threadOptions]):
 * permissions, Fast mode and summarizing, each sent as it's picked ([rememberThreadOption], `setThreadOptions`): the
 * thread's own, or with Thread settings on the bot's threads'. A plan thread's panel shows its permissions as Read only
 * ([readOnly]), with nothing to change.
 */
@Composable internal fun ThreadModelChip(botId: String, task: WorkTask, agent: String, state: AppState, store: AppStore, readOnly: Boolean = false) {
    var open by remember { mutableStateOf(false) }
    val online = state.actualConnection is LinkState.Ready
    val saved = ThreadPick(Login(agent, task.loginProfile), task.model ?: ThreadSetup.Model())
    var draft by remember(botId, task.id) { mutableStateOf(saved) }
    var saveError by remember(botId, task.id) { mutableStateOf<String?>(null) }
    // The pick sent last, until the thread's row shows it: what the next pick is weighed against, so going back to
    // what the row still names is sent too.
    var sent by remember(botId, task.id) { mutableStateOf<ThreadPick?>(null) }
    // The pick the host refused, until the user picks again: not sent again on its own.
    var failed by remember(botId, task.id) { mutableStateOf<ThreadPick?>(null) }
    // A switch made elsewhere (another device) shows here unless one is being picked.
    LaunchedEffect(saved) {
        if (saved == sent) sent = null
        if (!open && sent == null) draft = saved
    }
    // The save sent last, still out: the next pick waits for it, so saves reach the host in the order picked (iOS
    // awaits it the same way). Keyed on it and the saved row too (as `ModelChip`): a pick made meanwhile is sent once
    // that save is back.
    val saving = threadModelKey(botId, task.id) in state.busy
    LaunchedEffect(draft, online, saved, saving) {
        val base = sent ?: saved
        val pick = ThreadPick.toSend(draft, saved, sent, failed, saving, online) ?: return@LaunchedEffect
        delay(600)
        sent = pick
        val login = pick.login.takeIf { it != base.login }
        val started = store.setThreadModel(botId, task.id, pick.model, login) { error ->
            if (error == null) saveError = null
            else {
                if (sent == pick) sent = null
                failed = pick
                if (open) saveError = error else store.showError(IOException(error))
            }
        }
        // Another save took the key in the meantime: this pick is weighed again once it's back.
        if (!started && sent == pick) sent = null
    }
    val ready = readySeats(state, draft.login)
    val seats = if (state.switchesThreadAgents) ready else ready.filter { it.login == draft.login }
    // Switching needs the computer, as a bot's model chip does.
    ModelChipLabel(agentRegistry(state, agent), modelChipName(state, store, saved.login, saved.model), Modifier.testTag("thread-model"), enabled = online, fallback = task.fallback != null,
        back = task.fallback?.headBack == true,
        waits = task.permissions?.waits?.let { modeWaitsLine(it, state.modelLists[modelListKey(agent, task.loginProfile)]) }) { open = true }
    val owner = state.bots.firstOrNull { it.id == botId }
    val report: (String) -> Unit = { error -> if (open) saveError = error else store.showError(IOException(error)) }
    @Composable fun <T> option(saved: T, name: String, wire: (T) -> ThreadOption?) =
        rememberThreadOption(saved, Triple(botId, task.id, name), threadOptionKey(botId, task.id, name) in state.busy, online, report) { value, done ->
            wire(value)?.let { store.setThreadOption(botId, task.id, it, done) } ?: false
        }
    val mode = option(task.permissions?.picked, "mode") { it?.let(ThreadOption::Mode) }
    val fast = option(task.fastMode, "fastMode", ThreadOption::Fast)
    // Only where Codync summarizes the bot's chat: the thread's as its row says, else the chat's.
    val compaction = option(owner?.compaction?.let { task.compaction ?: it }, "compaction") { it?.let(ThreadOption::Summarize) }
    // A plan thread is Read only, and an older host changes none of them here.
    val edits = state.threadOptions && !readOnly
    OpensForBox(open) { open = true }
    CodyncSheet(open, { open = false }) {
        val notes = buildList {
            add(tr("Changing the model starts a new agent session. Chat history is kept.") to Palette.secondary)
            saveError?.let { add(tr(it) to Palette.danger) }
        }
        ModelPanel(state, store, backend = draft.login.backend, loginProfile = draft.login.loginProfile,
            model = draft.model.id, options = draft.model.options,
            choose = { model, options -> draft = draft.copy(model = ThreadSetup.Model.of(model, options)); failed = null },
            fast = fast.value, setFast = fast.set.takeIf { edits }, bot = null,
            seats = seats, pickModel = { login, model -> draft = ThreadPick(login, model); failed = null }, notes = notes,
            // Switch back and Follow the bot close the panel, so the thread's row, not this pick, shows what it moves to.
            status = { ThreadFallbackStatus(botId, task, state, store) { open = false } },
            waiting = task.permissions?.waits?.takeIf { edits }?.let {
                WaitingMode(it, applyModeKey(botId, task.id) in state.busy) { open = false; store.applyModeNow(botId, task.id) }
            },
            seatNote = seatNotes(owner), readOnly = readOnly,
            // Its permissions as it works in them (on another agent, that agent's stand-in): one that waits isn't in effect.
            mode = if (mode.value == task.permissions?.picked) task.permissions?.mode else mode.value, setMode = mode.set.takeIf { edits && task.permissions != null }, botId = (task.thread ?: botId).takeIf { !readOnly && edits && task.permissions != null },
            // The sizes are the bot's chat's agent's.
            compaction = compaction.value?.takeIf { edits }?.let { CompactionControl(it, owner, select = compaction.set) })
    }
}
