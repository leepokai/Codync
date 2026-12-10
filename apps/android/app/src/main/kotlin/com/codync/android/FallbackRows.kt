package com.codync.android

import androidx.compose.animation.animateContentSize
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.unit.dp
import com.codync.android.core.AgentStep
import com.codync.android.core.Bot
import com.codync.android.core.Fallback
import com.codync.android.core.Login
import com.codync.android.core.MAX_FALLBACKS
import com.codync.android.core.fill
import com.codync.android.core.login
import com.codync.android.core.moved
import com.codync.android.core.restOf
import com.codync.android.core.stepBannerPhrase
import com.codync.android.core.stepLogins
import com.codync.android.core.stepOn
import com.codync.android.core.suggestedLogins
import com.codync.android.core.stepLoginIds
import com.codync.android.design.*
import com.kyant.shapes.Capsule

// A bot's fallbacks in its Agent card: the agents that carry on, in order, when its own can't answer.

private const val ABOUT_FALLBACKS = "When this bot's agent runs out of usage, is rate limited, signed out or won't start, the next " +
    "agent here carries on in the same chat, with the same memory and workspace. The bot goes back to its own agent when it " +
    "recovers. A fallback that uses an API key costs money. An agent can come again on another model, for a plan that " +
    "counts each model's usage apart (Claude Code on Opus, then on Sonnet)."

/** The chain's logins, its first agent's ([own]) first, without step [but]'s: a new step goes on one it doesn't have first (a
 *  login comes again on another model). */
private fun taken(own: Login, list: List<Fallback>, but: Int): List<Login> = listOf(own) + list.filterIndexed { i, _ -> i != but }.map { it.login }

/** The Agent card's first row while the bot runs on a fallback ([step]): which one, until when, and Switch back. */
@Composable internal fun FallbackBanner(state: AppState, store: AppStore, bot: Bot, step: AgentStep) {
    val name = loginNamer(state)
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
        AgentIcon(agentRegistry(state, step.agent), 22.dp)
        // The phrase is translated before its names go in: a login profile named "Work while traveling" stays whole.
        val banner = bot.stepBannerPhrase(name, RelativeTime::clock, default = tr("Default"))
        Text(banner?.let { fill(tr(it.key), it.values) }.orEmpty(), Modifier.weight(1f), style = Type.subheadline, color = Palette.text)
        if (switchBackKey(bot.id) in state.busy) Spinner() else SecondaryButton("Switch back") { store.switchBack(bot.id) }
    }
}

/** The Fallbacks header (ⓘ and "+"), a row per fallback picked in place like the bot's own agent, and what they do. Changes
 *  go into the form like any other. [threads]: Thread settings', after the threads' own agent ([own]). */
@Composable internal fun FallbackList(state: AppState, store: AppStore, own: Login, list: List<Fallback>, bot: Bot?, change: (List<Fallback>) -> Unit,
    modifier: Modifier = Modifier, threads: Boolean = false) {
    var about by remember { mutableStateOf(false) }
    // The step "+" just added: it opens on its pickers.
    var added by remember { mutableStateOf<Int?>(null) }
    // Bumped when a move or removal renumbers the rows, so each starts afresh on the step now in its place.
    var order by remember { mutableIntStateOf(0) }
    fun renumber(next: List<Fallback>) { added = null; order++; change(next) }
    Column(modifier.fillMaxWidth().animateContentSize(Motion.layoutSize), verticalArrangement = Arrangement.spacedBy(10.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(tr(if (threads) "Threads' fallbacks" else "Fallbacks"), style = Type.body, color = Palette.text)
            IconButton("About fallbacks", "info.circle") { about = true }
            Box(Modifier.weight(1f))
            val chain = taken(own, list, list.size)
            // Another login of its own agent first (it picks up the same session), then another installed agent, as on the other
            // apps; its own login again on another model is picked in the new row's agent menu.
            val free = agentBackends(state)
            val sameAgent = free.firstOrNull { it.id == own.backend }?.suggestedLogins(own, chain)?.firstOrNull()
            val agent = free.firstOrNull { it.available && it.isEnabled && it.id != own.backend }
                ?: free.firstOrNull { it.available && it.isEnabled }
                ?: free.firstOrNull { it.available && it.id != own.backend } ?: free.firstOrNull { it.available } ?: free.firstOrNull()
            val step = sameAgent?.let { Fallback(it.backend, loginProfile = it.loginProfile) } ?: agent?.stepOn(chain)
            if (list.size < MAX_FALLBACKS && step != null) IconButton("Add fallback", "plus") {
                added = list.size
                change(list + step)
            }
        }
        if (list.isEmpty()) Text(tr("No fallbacks yet."), style = Type.subheadline, color = Palette.secondary)
        // By place, not login: picking another agent keeps the row (and its open picker) where it is.
        for ((index, fallback) in list.withIndex()) key(order, index) {
            // The chat's step; Thread settings' threads each run their own.
            // By its place: two steps on one login are two models.
            FallbackRow(state, store, index + 1, fallback, own, taken(own, list, index), bot, !threads && bot?.agentStep?.step == index + 1, added == index,
                { change(list.toMutableList().apply { set(index, it) }) }) { buildList {
                if (index > 0) add(MenuItem("Move up", icon = "arrow.up") { renumber(list.moved(index, -1)) })
                if (index < list.lastIndex) add(MenuItem("Move down", icon = "arrow.down") { renumber(list.moved(index, 1)) })
                add(MenuItem("Remove", icon = "trash", destructive = true, divider = true) { renumber(list - fallback) })
            } }
        }
        Text(tr(if (threads) "If {agent} runs out of usage or can't answer, threads carry on with the next one."
            else "If {agent} runs out of usage or can't answer, the bot carries on with the next one. Chat, memory and workspace carry over.")
            .replace("{agent}", backendName(state, own.backend)), style = Type.caption, color = Palette.secondary)
    }
    CodyncDialog("Fallbacks", about, { about = false }, ABOUT_FALLBACKS, cancel = "OK") { emptyList() }
}

/** One fallback: its place, its agent, model and login picked in place ([taken] is the rest of the chain's logins; the other
 *  logins of the chain's first agent, [head]'s, are suggested first), whether
 *  it's resting or in use ([inUse]: the bot runs on it right now), and its menu. */
@Composable private fun FallbackRow(state: AppState, store: AppStore, number: Int, fallback: Fallback, head: Login, taken: List<Login>, bot: Bot?, inUse: Boolean,
    expanded: Boolean, edit: (Fallback) -> Unit, menu: () -> List<MenuItem>) {
    // The step as it was on its own agent while another is picked: picking that agent again brings back its model and login.
    var own by remember { mutableStateOf<Fallback?>(null) }
    val choices = agentBackends(state)
    // Every agent's signed-in logins (one the chain has, on another model), with its own (and the one it had on an agent before).
    val before = own
    val agents = pickerSeats(choices, fallback.login) { backend ->
        if (backend.id == fallback.backend) backend.stepLogins(fallback.login)
        else before?.takeIf { it.backend == backend.id }?.let { backend.stepLogins(it.login) } ?: backend.stepLoginIds
    }
    val name = agents.firstOrNull { it.login == fallback.login }?.name ?: backendName(state, fallback.backend)
    val rest = bot?.restOf(fallback.login)
    // The other logins of the chain's first agent, this step's own among them.
    val suggested = agentBackends(state).firstOrNull { it.id == head.backend }?.suggestedLogins(head, taken).orEmpty() +
        listOfNotNull(fallback.login.takeIf { it.backend == head.backend })
    Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
        Row(verticalAlignment = Alignment.Top, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            // On the summary line (its 8dp padding).
            Text("$number", Modifier.padding(top = 8.dp), style = Type.subheadline.monospacedDigit, color = Palette.secondary)
            Box(Modifier.weight(1f)) {
                AgentModelPicker(state, store::agentModels, fallback.backend, fallback.model, fallback.modelOptions, false, null,
                    { model, options -> edit(fallback.copy(model = model, modelOptions = options)) }, null, agents = agents,
                    chooseAgent = { login ->
                        if (login.backend == fallback.backend) edit(fallback.copy(loginProfile = login.loginProfile))
                        else choices.firstOrNull { it.id == login.backend }?.let { next ->
                            val step = next.stepOn(taken, own)
                            own = if (step == own) null else own ?: fallback
                            edit(step.copy(loginProfile = login.loginProfile))
                        }
                    }, expanded = expanded, loginProfile = fallback.loginProfile, store = store, suggested = suggested)
            }
            if (inUse) Text("In use", Modifier.padding(top = 6.dp).clip(Capsule()).background(Palette.accentFill)
                .padding(horizontal = 8.dp, vertical = 3.dp), style = Type.caption.medium, color = Palette.onAccent)
            // A menu of one action (Remove, for the only fallback) shows as that action.
            val only = menu().singleOrNull()
            if (only != null) IconButton(only.title, only.icon ?: "trash") { only.action() }
            else DropdownMenu(menu, label = "$name actions") {
                Box(Modifier.size(36.dp), contentAlignment = Alignment.Center) { Symbol("ellipsis", size = 18.dp, tint = Palette.secondary) }
            }
        }
        if (rest != null) Text(tr(rest.line(RelativeTime.clock(rest.until))), style = Type.caption, color = Palette.secondary)
    }
}
