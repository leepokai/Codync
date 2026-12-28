package com.codync.android

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.unit.dp
import com.codync.android.core.Bot
import com.codync.android.core.Fallback
import com.codync.android.core.Login
import com.codync.android.core.restOf
import com.codync.android.design.*

/** An agent the bot runs besides its own (its threads', dreaming's; iOS `AgentStepRow`): its login and model picked in
 * place, as the bot's own, and its rest. [chooseAgent] moves it to another agent or login. With [run] (the threads'), the
 * chat's agent card's controls too: Fast mode, permissions and summarizing. */
@Composable internal fun AgentStepRow(title: String, state: AppState, store: AppStore, agent: Fallback, bot: Bot?, edit: (Fallback) -> Unit,
    run: RunControls? = null, chooseAgent: (Login) -> Unit) {
    val rest = bot?.restOf(agent.login)
    Field(title) {
        Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
            AgentModelPicker(state, store::agentModels, agent.backend, agent.model, agent.modelOptions, run?.fast == true, null,
                { model, options -> edit(agent.copy(model = model, modelOptions = options)) }, run?.setFast, agents = pickerSeats(agentBackends(state), agent.login),
                chooseAgent = chooseAgent, mode = run?.mode, setMode = run?.setMode, compaction = run?.compaction,
                loginProfile = agent.loginProfile, store = store, botId = if (run != null) bot?.id else null)
            if (rest != null) Text(tr(rest.line(RelativeTime.clock(rest.until))), style = Type.caption, color = Palette.secondary)
        }
    }
}

/** What an [AgentStepRow] sets besides its agent and model, as the chat's agent card does: Fast mode, the permissions'
 *  [mode] and when the conversation is summarized ([compaction], where Codync does). */
internal class RunControls(val fast: Boolean, val setFast: (Boolean) -> Unit, val mode: String?, val setMode: (String) -> Unit,
    val compaction: CompactionControl?)
