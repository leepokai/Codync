package com.codync.android

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.animateContentSize
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import com.codync.android.core.Bot
import com.codync.android.core.BotDraft
import com.codync.android.core.Fallback
import com.codync.android.design.*

/**
 * "Thread settings", only from a host that has it: the switch, and under it while it's on the threads' own agent, as the
 * chat's: from a host that has them ([AppState.threadOptions]) with their permissions, Fast mode and summarizing, each the
 * chat's until changed here. The threads' fallbacks are a card of their own.
 */
@Composable internal fun ThreadSettings(state: AppState, store: AppStore, draft: BotDraft, change: (BotDraft) -> Unit, bot: Bot?) {
    if (draft.threadFallbacks == null) return
    val modes = draft.threadAgent?.takeIf { state.threadOptions }?.let { rememberModelCatalog(state, store::agentModels, it.backend, it.loginProfile, bot?.id) }
    CardSection("Threads", modifier = Modifier.animateContentSize(Motion.layoutSize), fold = "bot.threads") {
        row {
            SwitchRow("Thread settings", "Threads run on an agent, model and fallbacks of their own, apart from the chat's.",
                draft.threadAgent != null, { change(draft.withThreadSettings(it, agentBackends(state), state.threadOptions)) })
        }
        draft.threadAgent?.let { agent ->
            val run = if (modes == null) null else RunControls(draft.threadFastShown, { change(draft.copy(threadFastMode = it)) },
                draft.threadModeShown, { change(draft.copy(threadMode = it)) }, modes,
                // Only where Codync summarizes the bot's chat; the sizes are its agent's.
                draft.threadCompactionShown?.let { c -> CompactionControl(c, bot) { change(draft.copy(threadCompaction = it)) } })
            agentSettingsRows(state, store, agent, { change(draft.copy(threadAgent = it)) }, bot, { change(draft.withThreadAgent(it)) },
                AgentPanelPlace.Threads, run)
        }
    }
    // Folding away, the threads' fallbacks keep their last setup and take no edits.
    val last = lastOf(draft.threadAgent?.let { it to draft.threadFallbacks.orEmpty() })
    AnimatedVisibility(draft.threadAgent != null, enter = fadeIn(Motion.fade()) + expandVertically(Motion.layoutSize),
        exit = fadeOut(Motion.fade()) + shrinkVertically(Motion.layoutSize)) {
        last?.let { (agent, list) ->
            FallbackList(state, store, agent, list, bot, { next: List<Fallback> -> if (draft.threadAgent != null) change(draft.copy(threadFallbacks = next)) }, threads = true)
        }
    }
}
