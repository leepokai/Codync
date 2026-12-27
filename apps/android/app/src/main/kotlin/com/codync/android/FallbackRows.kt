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
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.layout
import androidx.compose.ui.layout.onPlaced
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.layout.positionInParent
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.offset
import androidx.compose.ui.zIndex
import com.codync.android.core.Bot
import com.codync.android.core.Fallback
import com.codync.android.core.FallbackChoice
import com.codync.android.core.Landing
import com.codync.android.core.Login
import com.codync.android.core.addChoices
import com.codync.android.core.chainModel
import com.codync.android.core.fill
import com.codync.android.core.landing
import com.codync.android.core.login
import com.codync.android.core.stepLoginIds
import com.codync.android.core.stepLogins
import com.codync.android.design.*
import com.kyant.shapes.RoundedRectangle
import java.util.UUID
import kotlinx.coroutines.launch

// A bot's fallbacks in its settings: the agents that carry on, in order, when its own can't answer. Each opens its model
// panel, which also removes it.

private const val ABOUT_FALLBACKS = "When this bot's agent runs out of usage, is rate limited, signed out or won't start, the next " +
    "agent here carries on in the same chat, with the same memory and workspace. The bot goes back to its own agent when it " +
    "recovers. A fallback that uses an API key costs money. An agent can come again on another model, for a plan that " +
    "counts each model's usage apart (Claude Code on Opus, then on Sonnet)."

/** Why + suggests another login of the bot's own agent (its ⓘ). */
internal const val ABOUT_SUGGESTED = "Another login of the same agent picks up the same session, so nothing of the conversation is lost."

/** Between two rows, with the hairline in its middle: a card's own. */
private val ROW_SPACING = 28.dp

/** The chain's steps, its first agent's ([head]) first, without step [but]'s: a login comes again on another model (the host
 *  keeps each login and model once). */
private fun taken(head: Fallback, list: List<Fallback>, but: Int): List<Fallback> = listOf(head) + list.filterIndexed { i, _ -> i != but }

/** The Fallbacks card (iOS `FallbackList`): ⓘ and + on its heading's line, a row per fallback and what they do under it.
 *  Each fallback opens in the model panel like the bot's own agent, where it is also removed, and is touched and held to drag
 *  it to another place (TalkBack: Move up / Move down). Changes go into the form like any other. [threads]: Thread settings',
 *  after the threads' own agent ([head]); [more]: the card's rows after them. */
@Composable internal fun FallbackList(state: AppState, store: AppStore, head: Fallback, list: List<Fallback>, bot: Bot?, change: (List<Fallback>) -> Unit,
    threads: Boolean = false, more: CardRows.() -> Unit = {}) {
    var about by remember { mutableStateOf(false) }
    var aboutLogins by remember { mutableStateOf(false) }
    // Each row's id, which stays with its step as it moves (a step has none of its own); a list that changed length
    // elsewhere (the form reset) starts afresh. Not state: every change to it comes with a change to [list].
    val ids = remember { mutableListOf<String>() }
    if (ids.size != list.size) { ids.clear(); repeat(list.size) { ids += UUID.randomUUID().toString() } }
    // The row whose model panel is open; the one its panel removed, which goes once the panel has slid away, so the panel
    // never empties in view.
    var opened by remember { mutableStateOf<String?>(null) }
    var removing by remember { mutableStateOf<String?>(null) }
    LaunchedEffect(list.size) { if (opened !in ids) opened = null }
    fun take(next: FallbackRowOrder<Fallback>) { ids.clear(); ids += next.ids; change(next.steps) }
    fun add(step: Fallback, open: Boolean) {
        val id = UUID.randomUUID().toString()
        ids += id
        if (open) opened = id
        change(list + step)
    }
    fun remove(id: String) {
        val left = FallbackRowOrder(ids.toList(), list).removing(id) ?: return
        take(left)
        Analytics.capture(AnalyticsEvent.FallbackRemoved(left.steps.size))
    }
    val agent = backendName(state, head.backend)
    val use = fill(tr(if (list.size > 1) "Used in this order when {agent} can't answer." else "Used when {agent} can't answer."), mapOf("agent" to agent))
    CardSection(if (threads) "Threads' fallbacks" else "Fallbacks", footer = if (list.size > 1) use + " " + tr("Touch and hold to reorder.") else use,
        modifier = Modifier.animateContentSize(Motion.layoutSize), fold = if (threads) "bot.threadFallbacks" else "bot.fallbacks", accessory = {
            IconButton("About fallbacks", "info.circle") { about = true }
            AddFallback(state, head, list, { aboutLogins = true }, ::add)
        }) {
        row {
            if (list.isEmpty()) Text(tr("No fallbacks yet."), style = Type.body, color = Palette.secondary)
            else FallbackRows(state, store, ids, list, bot, threads, reorder = { order, via ->
                FallbackRowOrder(ids.toList(), list).reordered(order)?.let { take(it); Analytics.capture(AnalyticsEvent.FallbackReordered(via)) }
            }) { id ->
                opened = id
                Analytics.capture(AnalyticsEvent.AgentPanelOpened(if (threads) AgentPanelPlace.ThreadFallback else AgentPanelPlace.Fallback))
            }
        }
        more()
    }
    CodyncSheet(opened, { opened = null }) { id ->
        val gone by rememberUpdatedState { if (removing == id) { removing = null; remove(id) } }
        DisposableEffect(id) { onDispose { gone() } }
        val index = ids.indexOf(id)
        list.getOrNull(index)?.let { step ->
            FallbackPanel(state, store, step, taken(head, list, index), bot, { change(list.toMutableList().apply { set(index, it) }) }) { removing = id; opened = null }
        }
    }
    NoticeDialog("Fallbacks", about, { about = false }, ABOUT_FALLBACKS)
    NoticeDialog("Another login", aboutLogins, { aboutLogins = false }, ABOUT_SUGGESTED)
}

/** + : the chain's own agent's other logins first (it picks up the same session), as Suggested with why, then each login on
 *  the model it would add; one whose list hasn't come can't be picked yet. */
@Composable private fun AddFallback(state: AppState, head: Fallback, list: List<Fallback>, aboutLogins: () -> Unit, add: (Fallback, open: Boolean) -> Unit) {
    // The rows and the head's load their logins' lists, the only ones that tell which models are left.
    val modelsOf = { login: Login -> state.modelLists[modelListKey(login.backend, login.loginProfile)] }
    val chain = taken(head, list, list.size)
    val backends = agentBackends(state)
    val choices = addChoices(backends, head, chain, modelsOf)
    if (choices.isEmpty()) return
    // Which login, only for an agent signed in more than once.
    val accounts = choices.map { it.step.login }.distinct().associateWith { login ->
        if (backends.none { it.id == login.backend && it.stepLoginIds.size > 1 }) null else seatOf(state, login).account
    }
    val names = choices.map { it.step.backend }.distinct().associateWith { backendName(state, it) }
    val unknown = tr("Model list not loaded")
    val default = tr("Default")
    fun item(choice: FallbackChoice, note: String?, divider: Boolean): MenuItem {
        val step = choice.step
        return MenuItem(names.getValue(step.backend), verbatim = true, divider = divider, enabled = !choice.unknown,
            detail = listOfNotNull(note, accounts[step.login]).joinToString(" · ").ifEmpty { null },
            logo = { AgentIcon(agentRegistry(state, step.backend), 20.dp) }) { add(step, !choice.suggested) }
    }
    DropdownMenu({
        val (suggested, others) = choices.partition { it.suggested }
        val suggestions = if (suggested.isEmpty()) emptyList() else listOf(MenuItem("Suggested", icon = "sparkles", enabled = false)) +
            suggested.map { item(it, null, false) } + MenuItem("Why another login?", icon = "info.circle", action = aboutLogins)
        suggestions + others.mapIndexed { i, choice ->
            // A login the chain has says the model it would add.
            val note = if (choice.unknown) unknown else if (chain.none { it.login == choice.step.login }) null
                else modelsOf(choice.step.login)?.models?.firstOrNull { it.id == choice.step.model }?.label ?: default
            item(choice, note, divider = i == 0 && suggestions.isNotEmpty())
        }
    }, label = tr("Add fallback")) {
        Box(Modifier.size(36.dp), contentAlignment = Alignment.Center) { Symbol("plus", size = 18.dp, tint = Palette.secondary) }
    }
}

/** A row per fallback, in the order being dragged while one is held; by its id, not its login: picking another agent keeps
 *  the row (and its open panel) where it is. */
@Composable private fun FallbackRows(state: AppState, store: AppStore, ids: List<String>, list: List<Fallback>, bot: Bot?, threads: Boolean,
    reorder: (List<String>, ReorderVia) -> Unit, open: (String) -> Unit) {
    val haptics = LocalHapticFeedback.current
    val drag = remember { ListReorder() }
    val positions = remember { mutableStateMapOf<String, Float>() }
    drag.names = ids.toList()
    drag.position = { positions[it] ?: 0f }
    drag.beforeSwap = { haptics.performHapticFeedback(HapticFeedbackType.TextHandleMove) }
    drag.save = { reorder(it, ReorderVia.Drag) }
    // The step the chat runs on, by its login and model, so "In use" goes with it when it moves; Thread settings' threads
    // each run their own.
    val running = bot?.agentStep?.takeUnless { threads }?.fallback
    val translate = translator()
    Column(verticalArrangement = Arrangement.spacedBy(ROW_SPACING)) {
        for ((place, id) in drag.shown.withIndex()) key(id) {
            val lifted = drag.dragged == id
            DisposableEffect(id) { onDispose { drag.released(id) } }
            Box(Modifier.onPlaced { positions[id] = it.positionInParent().y }.onSizeChanged { drag.heights[id] = it.height }
                .then(if (lifted) Modifier.zIndex(1f) else Modifier.makingWay())
                .holdToDrag(list.size > 1) { haptics.performHapticFeedback(HapticFeedbackType.LongPress); drag.handle(id) }) {
                if (place > 0 && !lifted) Hairline(Modifier.offset(y = -ROW_SPACING / 2))
                list.getOrNull(ids.indexOf(id))?.let { fallback ->
                    Box(Modifier.graphicsLayer { translationY = drag.translation(id) }.then(if (lifted) Modifier.liftedCard() else Modifier)) {
                        AgentRow(state, agentStepShown(state, store, fallback, bot), inUse = running?.sameStep(fallback) == true,
                            actions = if (list.size > 1) moveActions(translate) { by -> shift(ids, list, id, by, reorder) } else emptyList()) { open(id) }
                    }
                }
            }
        }
    }
}

/** The held row's own card, 12dp out from it on every side. Lifted by its shadow alone: scaled up, the card around the list
 *  would clip it. */
@Composable private fun Modifier.liftedCard(): Modifier = layout { row, constraints ->
    val out = 12.dp.roundToPx()
    val placed = row.measure(constraints.offset(out * 2, out * 2))
    layout(placed.width - out * 2, placed.height - out * 2) { placed.place(-out, -out) }
}.shadow(6.dp, RoundedRectangle(Radius.m)).background(Palette.surface, RoundedRectangle(Radius.m)).padding(Space.s12)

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

/** Touch and hold (the system's long-press time), then drag: once it holds, every touch after it is the drag's, so the row
 *  under the finger never sees a tap; moving past the touch slop before that leaves the touch to the scroll. */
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

/** A fallback's model panel (iOS `FallbackPanel`): its agent's login, model and settings, and Remove fallback at its bottom.
 *  [taken]: the rest of the chain's steps. */
@Composable private fun FallbackPanel(state: AppState, store: AppStore, fallback: Fallback, taken: List<Fallback>, bot: Bot?, edit: (Fallback) -> Unit, remove: () -> Unit) {
    // The step as it was on its own agent while another is picked: picking that agent again brings back its model and login.
    var own by remember { mutableStateOf<Fallback?>(null) }
    // What picking a login makes of this step: its own model there, or one no other step runs on it.
    val before = own
    val landing = { login: Login ->
        landing(login, taken, state.modelLists[modelListKey(login.backend, login.loginProfile)],
            keep = if (login.backend == fallback.backend) fallback else before?.takeIf { it.backend == login.backend })
    }
    // Every agent's signed-in logins but those whose models all run in other steps, with its own (and the one it had on an
    // agent before).
    val seats = pickerSeats(agentBackends(state), fallback.login) { backend ->
        val logins = if (backend.id == fallback.backend) backend.stepLogins(fallback.login)
            else before?.takeIf { it.backend == backend.id }?.let { backend.stepLogins(it.login) } ?: backend.stepLoginIds
        logins.filter { Login(backend.id, it) == fallback.login || landing(Login(backend.id, it)) != Landing.Used }
    }
    ModelPanel(state, store, fallback.backend, fallback.loginProfile, fallback.model, fallback.modelOptions,
        { model, options -> edit(fallback.copy(model = model, modelOptions = options)) }, fast = null, setFast = null, bot = bot, seats = seats,
        pickSeat = { login ->
            (landing(login) as? Landing.Step)?.let { landed ->
                if (login.backend != fallback.backend) own = if (own?.backend == login.backend) null else own ?: fallback
                edit(landed.step)
            }
        }, seatNote = seatNotes(bot),
        unavailable = seats.map { it.login }.filter { it != fallback.login && landing(it) == Landing.Unknown }.toSet(),
        taken = taken.filter { it.login == fallback.login }.map { chainModel(it.model).orEmpty() }.toSet(), remove = remove)
}
