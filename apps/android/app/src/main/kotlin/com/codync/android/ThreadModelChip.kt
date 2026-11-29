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
 * login, as a bot's chat's [ModelChip] does on the bot's; a pick is sent a moment after it's made (`setThreadModel`) and
 * changes only this thread. Its agent and login stay: a thread keeps the one it started on.
 */
@Composable internal fun ThreadModelChip(botId: String, task: WorkTask, agent: String, state: AppState, store: AppStore) {
    var open by remember { mutableStateOf(false) }
    val online = state.actualConnection is LinkState.Ready
    val saved = task.model ?: ThreadSetup.Model()
    var draft by remember(botId, task.id) { mutableStateOf(saved) }
    var saveError by remember(botId, task.id) { mutableStateOf<String?>(null) }
    // The pick sent last, until the thread's row shows it: what the next pick is weighed against, so going back to the
    // model the row still names is sent too.
    var sent by remember(botId, task.id) { mutableStateOf<ThreadSetup.Model?>(null) }
    // The pick the host refused, until the user picks again: not sent again on its own.
    var failed by remember(botId, task.id) { mutableStateOf<ThreadSetup.Model?>(null) }
    val login = Login(agent, task.loginProfile)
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
        val pick = ThreadSetup.Model.toSend(draft, saved, sent, failed, saving, online) ?: return@LaunchedEffect
        delay(600)
        sent = pick
        val started = store.setThreadModel(botId, task.id, pick) { error ->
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
    // Switching needs the computer, as a bot's model chip does.
    ModelChipLabel(agentRegistry(state, agent), saved.id, Modifier.testTag("thread-model"), enabled = online) { open = true }
    CodyncSheet(open, { open = false }) {
        val notes = buildList {
            add(tr("Changing the model starts a new agent session. Chat history is kept.") to Palette.secondary)
            saveError?.let { add(tr(it) to Palette.danger) }
        }
        ModelPanel(state, store, backend = agent, loginProfile = task.loginProfile, model = draft.id, options = draft.options,
            choose = { model, options -> draft = ThreadSetup.Model.of(model, options); failed = null }, fast = null, setFast = null, bot = null,
            seats = readySeats(state, login).filter { it.login == login }, pickSeat = {}, notes = notes)
    }
}
