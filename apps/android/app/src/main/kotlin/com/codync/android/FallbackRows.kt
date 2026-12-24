package com.codync.android

import androidx.compose.animation.animateContentSize
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.Spring
import androidx.compose.animation.core.spring
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.onPlaced
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.layout.positionInParent
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.compose.ui.zIndex
import com.codync.android.core.AgentStep
import com.codync.android.core.Bot
import com.codync.android.core.Fallback
import com.codync.android.core.Login
import com.codync.android.core.Landing
import com.codync.android.core.addChoices
import com.codync.android.core.landing
import com.codync.android.core.fill
import com.codync.android.core.login
import com.codync.android.core.restOf
import com.codync.android.core.stepBannerPhrase
import com.codync.android.core.stepLogins
import com.codync.android.core.suggestedLogins
import com.codync.android.core.stepLoginIds
import com.codync.android.core.chainModel
import com.codync.android.design.*
import com.kyant.shapes.Capsule
import com.kyant.shapes.RoundedRectangle
import java.util.UUID
import kotlinx.coroutines.launch

// A bot's fallbacks in its Agent card: the agents that carry on, in order, when its own can't answer.

private const val ABOUT_FALLBACKS = "When this bot's agent runs out of usage, is rate limited, signed out or won't start, the next " +
    "agent here carries on in the same chat, with the same memory and workspace. The bot goes back to its own agent when it " +
    "recovers. A fallback that uses an API key costs money. An agent can come again on another model, for a plan that " +
    "counts each model's usage apart (Claude Code on Opus, then on Sonnet)."

/** The chain's steps, its first agent's ([head]) first, without step [but]'s: a login comes again on another model (the host
 *  keeps each login and model once). */
private fun taken(head: Fallback, list: List<Fallback>, but: Int): List<Fallback> = listOf(head) + list.filterIndexed { i, _ -> i != but }

/** The Agent card's first row while the bot runs on a fallback ([step]): which one, until when, and Switch back. */
@Composable internal fun FallbackBanner(state: AppState, store: AppStore, bot: Bot, step: AgentStep) {
    val name = loginNamer(state)
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s10)) {
        AgentIcon(agentRegistry(state, step.agent), 22.dp)
        // The phrase is translated before its names go in: a login profile named "Work while traveling" stays whole.
        val banner = bot.stepBannerPhrase(name, RelativeTime::clock, default = tr("Default"))
        Text(banner?.let { fill(tr(it.key), it.values) }.orEmpty(), Modifier.weight(1f), style = Type.subheadline, color = Palette.text)
        if (switchBackKey(bot.id) in state.busy) Spinner() else SecondaryButton("Switch back") { store.switchBack(bot.id) }
    }
}

/** The Fallbacks header (ⓘ and "+"), a row per fallback picked in place like the bot's own agent, touched and held to drag it
 *  to another place (TalkBack: Move up / Move down) and removed with its trash, and what they do. Changes go into the form
 *  like any other. [threads]: Thread settings', after the threads' own agent ([own]). */
@Composable internal fun FallbackList(state: AppState, store: AppStore, head: Fallback, list: List<Fallback>, bot: Bot?, change: (List<Fallback>) -> Unit,
    modifier: Modifier = Modifier, threads: Boolean = false) {
    val own = head.login
    var about by remember { mutableStateOf(false) }
    var aboutLogins by remember { mutableStateOf(false) }
    // The rows and the head's picker load their logins' lists, the only ones that tell which models are left.
    val modelsOf = { login: Login -> state.modelLists[modelListKey(login.backend, login.loginProfile)] }
    // Each row's id, which stays with its step as it moves (a step has none of its own); a list that changed length
    // elsewhere (the form reset) starts afresh. Not state: every change to it comes with a change to [list].
    val ids = remember { mutableListOf<String>() }
    if (ids.size != list.size) { ids.clear(); repeat(list.size) { ids += UUID.randomUUID().toString() } }
    // The step "+" just added: it opens on its pickers.
    var added by remember { mutableStateOf<String?>(null) }
    // The steps in the rows' new order.
    fun reorderTo(next: List<String>, via: ReorderVia) {
        val moved = FallbackRowOrder(ids.toList(), list).reordered(next) ?: return
        ids.clear(); ids += moved.ids
        change(moved.steps)
        Analytics.capture(AnalyticsEvent.FallbackReordered(via))
    }
    val haptics = LocalHapticFeedback.current
    val reorder = remember { ListReorder() }
    val positions = remember { mutableStateMapOf<String, Float>() }
    reorder.names = ids.toList()
    reorder.position = { positions[it] ?: 0f }
    reorder.beforeSwap = { haptics.performHapticFeedback(HapticFeedbackType.TextHandleMove) }
    reorder.save = { reorderTo(it, ReorderVia.Drag) }
    // The step the chat runs on, by its login and model, so "In use" goes with it when it moves; Thread settings' threads
    // each run their own.
    val running = bot?.agentStep?.takeUnless { threads }?.let { Fallback(it.agent, model = it.model, loginProfile = it.loginProfile) }
    Column(modifier.fillMaxWidth().animateContentSize(Motion.layoutSize), verticalArrangement = Arrangement.spacedBy(Space.s10)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(tr(if (threads) "Threads' fallbacks" else "Fallbacks"), style = Type.body, color = Palette.text)
            IconButton("About fallbacks", "info.circle") { about = true }
            Box(Modifier.weight(1f))
            val chain = taken(head, list, list.size)
            // The head's agent on its other logins first (it picks up the same session, Suggested), then each login on the
            // model it would add, as on the other apps; one whose list hasn't come can't be picked yet.
            val choices = addChoices(agentBackends(state), head, chain, modelsOf)
            fun add(step: Fallback, open: Boolean) {
                val id = UUID.randomUUID().toString()
                ids += id
                added = id.takeIf { open }
                change(list + step)
            }
            val names = choices.map { it.step.login }.distinct()
                // Which login, only for an agent signed in more than once.
                .associateWith { login ->
                    val agent = agentBackends(state).filter { it.id == login.backend }
                    if (agent.none { it.stepLoginIds.size > 1 }) agent.firstOrNull()?.name ?: login.backend
                    else pickerSeats(agent, login) { listOf(login.loginProfile) }.firstOrNull()?.name ?: login.backend
                }
            val unknown = tr("Model list not loaded")
            val suggested = tr("Suggested")
            val default = tr("Default")
            if (choices.isNotEmpty()) DropdownMenu({
                val firstOther = choices.indexOfFirst { !it.suggested }
                choices.mapIndexed { i, c ->
                    val detail = when {
                        c.suggested -> suggested
                        c.unknown -> unknown
                        chain.any { it.login == c.step.login } -> modelsOf(c.step.login)?.models?.firstOrNull { it.id == c.step.model }?.label ?: default
                        else -> null
                    }
                    MenuItem(names[c.step.login].orEmpty(), verbatim = true, detail = detail, enabled = !c.unknown, divider = i == firstOther && i > 0) { add(c.step, open = !c.suggested) }
                } + listOfNotNull(MenuItem("Why another login?", icon = "info.circle", divider = true) { aboutLogins = true }.takeIf { choices.any { it.suggested } })
            }, label = tr("Add fallback")) {
                Box(Modifier.padding(Space.s8)) { Symbol("plus", size = 15.dp, tint = Palette.secondary) }
            }
        }
        if (list.isEmpty()) Text(tr("No fallbacks yet."), style = Type.subheadline, color = Palette.secondary)
        // By the row's id, not its login: picking another agent keeps the row (and its open picker) where it is.
        if (list.isNotEmpty()) Column(verticalArrangement = Arrangement.spacedBy(Space.s10)) {
            val shown = reorder.shown
            for ((place, id) in shown.withIndex()) key(id) {
                val index = ids.indexOf(id)
                val fallback = list.getOrNull(index)
                if (fallback != null) {
                    val lifted = reorder.dragged == id
                    val translate = translator()
                    DisposableEffect(id) { onDispose { reorder.released(id) } }
                    Box(Modifier.onPlaced { positions[id] = it.positionInParent().y }.onSizeChanged { reorder.heights[id] = it.height }
                        .then(if (lifted) Modifier.zIndex(1f) else Modifier.makingWay())
                        .holdToDrag(list.size > 1) { haptics.performHapticFeedback(HapticFeedbackType.LongPress); reorder.handle(id) }
                        .semantics(mergeDescendants = true) { if (list.size > 1) customActions = moveActions(translate) { by -> shift(ids, list, id, by, ::reorderTo) } }) {
                        // Lifted by its shadow alone: scaled up, the card around the list would clip its place number.
                        Box(Modifier.graphicsLayer { translationY = reorder.translation(id) }.then(if (lifted) Modifier.shadow(6.dp, RoundedRectangle(Radius.m)).background(Palette.surface, RoundedRectangle(Radius.m)) else Modifier)) {
                            FallbackRow(state, store, place + 1, fallback, own, taken(head, list, index), bot, running?.sameStep(fallback) == true, added == id,
                                { if (index in list.indices) change(list.toMutableList().apply { set(index, it) }) }) {
                                FallbackRowOrder(ids.toList(), list).removing(id)?.let { left ->
                                    added = null
                                    ids.clear(); ids += left.ids
                                    change(left.steps)
                                }
                            }
                        }
                    }
                }
            }
        }
        Text((tr(if (threads) "If {agent} runs out of usage or can't answer, threads carry on with the next one."
            else "If {agent} runs out of usage or can't answer, the bot carries on with the next one. Chat, memory and workspace carry over.")
            .replace("{agent}", backendName(state, own.backend))) + (if (list.size > 1) " " + tr("Touch and hold to reorder.") else ""),
            style = Type.caption, color = Palette.secondary)
    }
    NoticeDialog("Fallbacks", about, { about = false }, ABOUT_FALLBACKS)
    NoticeDialog("Another login", aboutLogins, { aboutLogins = false }, ABOUT_SUGGESTED)
}

/** TalkBack's Move up / Move down: row [id] one place ([by]). */
private fun shift(ids: List<String>, list: List<Fallback>, id: String, by: Int, reorder: (List<String>, ReorderVia) -> Unit) {
    val at = ids.indexOf(id)
    if (at < 0 || at + by !in ids.indices || list.size != ids.size) return
    reorder(ids.toMutableList().apply { add(at + by, removeAt(at)) }, ReorderVia.Accessibility)
}

/** A row other than the held one slides from where it was to its new place as the held one passes it. */
@Composable private fun Modifier.makingWay(): Modifier {
    val shift = remember { Animatable(0f) }
    val scope = rememberCoroutineScope()
    var last by remember { mutableStateOf<Float?>(null) }
    val still = reduceMotion()
    return onPlaced {
        val y = it.positionInParent().y
        val was = last
        last = y
        if (was != null && was != y && !still) scope.launch {
            shift.snapTo(shift.value + was - y)
            shift.animateTo(0f, spring(Spring.DampingRatioNoBouncy, stiffness = 440f))
        }
    }.graphicsLayer { translationY = shift.value }
}

/** Touch and hold (the system's long-press time), then drag: once it holds, every touch after it is the drag's, so the row's
 *  picker or trash under the finger never sees a tap; moving past the touch slop before that leaves the touch to the scroll. */
private fun Modifier.holdToDrag(enabled: Boolean, lift: () -> ContextDrag): Modifier = if (!enabled) this else pointerInput(Unit) {
    awaitEachGesture {
        val down = awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
        // Let go, moved or taken by another gesture first: not a hold.
        val early = withTimeoutOrNull(viewConfiguration.longPressTimeoutMillis) {
            do {
                val change = awaitPointerEvent(PointerEventPass.Initial).changes.firstOrNull { it.id == down.id }
            } while (change != null && change.pressed && !change.isConsumed &&
                (change.position - down.position).getDistance() <= viewConfiguration.touchSlop)
        }
        if (early != null) return@awaitEachGesture
        val drag = lift()
        drag.start()
        while (true) {
            val event = awaitPointerEvent(PointerEventPass.Initial)
            val change = event.changes.firstOrNull { it.id == down.id }
            event.changes.forEach { it.consume() }
            if (change == null) return@awaitEachGesture (drag.cancel ?: drag.end)()
            if (!change.pressed) return@awaitEachGesture drag.end()
            drag.move(change.position.y - change.previousPosition.y)
        }
    }
}

/** One fallback: its place, its agent, model and login picked in place ([taken] is the rest of the chain's logins; the other
 *  logins of the chain's first agent, [head]'s, are suggested first), whether
 *  it's resting or in use ([inUse]: the bot runs on it right now), and its trash. */
@Composable private fun FallbackRow(state: AppState, store: AppStore, number: Int, fallback: Fallback, head: Login, taken: List<Fallback>, bot: Bot?, inUse: Boolean,
    expanded: Boolean, edit: (Fallback) -> Unit, remove: () -> Unit) {
    // The step as it was on its own agent while another is picked: picking that agent again brings back its model and login.
    var own by remember { mutableStateOf<Fallback?>(null) }
    val choices = agentBackends(state)
    // What picking a login makes of this step: its own model there, or one no other step runs on it.
    val before = own
    val landing = { login: Login ->
        landing(login, taken, state.modelLists[modelListKey(login.backend, login.loginProfile)],
            keep = if (login.backend == fallback.backend) fallback else before?.takeIf { it.backend == login.backend })
    }
    // Every agent's signed-in logins but those whose models all run in other steps, with its own (and the one it had on an
    // agent before).
    val agents = pickerSeats(choices, fallback.login) { backend ->
        val logins = if (backend.id == fallback.backend) backend.stepLogins(fallback.login)
            else before?.takeIf { it.backend == backend.id }?.let { backend.stepLogins(it.login) } ?: backend.stepLoginIds
        logins.filter { Login(backend.id, it) == fallback.login || landing(Login(backend.id, it)) != Landing.Used }
    }
    val rest = bot?.restOf(fallback.login)
    // The other logins of the chain's first agent, this step's own among them.
    val suggested = agentBackends(state).firstOrNull { it.id == head.backend }?.suggestedLogins(head, taken.map { it.login }).orEmpty() +
        listOfNotNull(fallback.login.takeIf { it.backend == head.backend })
    Column(verticalArrangement = Arrangement.spacedBy(Space.s2)) {
        Row(verticalAlignment = Alignment.Top, horizontalArrangement = Arrangement.spacedBy(Space.s10)) {
            // On the summary line (its 8dp padding).
            Text("$number", Modifier.padding(top = Space.s8), style = Type.subheadline.monospacedDigit, color = Palette.secondary)
            Box(Modifier.weight(1f)) {
                AgentModelPicker(state, store::agentModels, fallback.backend, fallback.model, fallback.modelOptions, false, null,
                    { model, options -> edit(fallback.copy(model = model, modelOptions = options)) }, null, agents = agents,
                    chooseAgent = { login ->
                        (landing(login) as? Landing.Step)?.let { landed ->
                            if (login.backend != fallback.backend) own = if (own?.backend == login.backend) null else own ?: fallback
                            edit(landed.step)
                        }
                    }, expanded = expanded, loginProfile = fallback.loginProfile, store = store, suggested = suggested,
                    unavailable = agents.map { it.login }.filter { it != fallback.login && landing(it) == Landing.Unknown }.toSet(),
                    taken = taken.filter { it.login == fallback.login }.map { chainModel(it.model).orEmpty() }.toSet())
            }
            if (inUse) Text(tr("In use"), Modifier.padding(top = Space.s6).clip(Capsule()).background(Palette.accentFill)
                .padding(horizontal = Space.s8, vertical = Space.s2), style = Type.caption.medium, color = Palette.onAccent)
            IconButton("Remove", "trash", action = remove)
        }
        if (rest != null) Text(tr(rest.line(RelativeTime.clock(rest.until))), style = Type.caption, color = Palette.secondary)
    }
}
