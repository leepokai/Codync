package com.codync.android

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextAlign
import com.codync.android.core.DEFAULT_MAX_THREADS
import com.codync.android.core.UNLIMITED_THREADS
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.testTagsAsResourceId
import androidx.compose.ui.unit.dp
import com.codync.android.core.BRAKE_PERCENTS
import com.codync.android.core.BRAKE_STEP
import com.codync.android.core.BotDraft
import com.codync.android.core.GROUP_LIMITS
import com.codync.android.core.Limit
import com.codync.android.core.LimitSpec
import com.codync.android.core.LimitUnit
import com.codync.android.core.NEAR_LIMIT_LIMITS
import com.codync.android.core.WORK_LIMITS
import com.codync.android.core.fill
import com.codync.android.design.*

/**
 * A bot's Limits section (iOS `BotLimits`): its brakes, each off by default, with the number it holds to
 * (docs/features/usage-limits.md#usage-brakes), under Near usage limit and Work without you. Only the ones the host has
 * (its bots say).
 */
@Composable internal fun BotLimits(state: AppState, draft: BotDraft, change: (BotDraft) -> Unit) {
    val limits = draft.limits.orEmpty()
    val near = NEAR_LIMIT_LIMITS.filter { it.key in limits }
    val work = WORK_LIMITS.filter { it.key in limits }
    val hasNear = draft.slowNearLimit != null || draft.pauseNearLimit != null || near.isNotEmpty()
    // Threads at once is only from a host that has the box (its bots say).
    val messaging = draft.agentMessaging != null
    if (!hasNear && work.isEmpty() && draft.maxThreads == null && !messaging) return
    val set = { key: String, limit: Limit -> change(draft.copy(limits = limits + (key to limit))) }
    CardSection("Limits", fold = "bot.limits") {
        threadsRow(state, draft, change)
        if (hasNear) row { LimitsHeading("Near usage limit") }
        brakeRow("brake-slow", "Slow down near usage limit", "Near the agent's usage limit, run one thread at a time. Off: up to Threads at once.",
            draft.slowNearLimit, draft.slowNearLimitPercent, { change(draft.copy(slowNearLimit = it)) }) { change(draft.copy(slowNearLimitPercent = it)) }
        brakeRow("brake-pause", "Pause bot-to-bot work near usage limit",
            "Near an agent's usage limit, work bots hand each other without you pauses until you press Continue.",
            draft.pauseNearLimit, draft.pauseNearLimitPercent, { change(draft.copy(pauseNearLimit = it)) }) { change(draft.copy(pauseNearLimitPercent = it)) }
        for (spec in near) limitRow(spec, limits.getValue(spec.key)) { set(spec.key, it) }
        if (work.isNotEmpty() || messaging) row { LimitsHeading("Work without you") }
        for (spec in work) limitRow(spec, limits.getValue(spec.key)) { set(spec.key, it) }
        // Only for an agent with its own session messaging Codync can close (its bot says); a switch with no number.
        draft.agentMessaging?.let { allowed ->
            row {
                Column(Modifier.semantics { testTagsAsResourceId = true }.testTag("agent-messaging")) {
                    SwitchRow("Allow the agent's own session messaging",
                        "The agent's own tools can message its other sessions on this computer, outside Codync, where you don't see them. Off: bots and threads talk only through Codync.",
                        allowed, { change(draft.copy(agentMessaging = it)) })
                }
            }
        }
    }
}

/**
 * Threads at once: Unlimited (the default) or Specific number, typed straight in (1 to the host's limit). Where the host has
 * no Unlimited (`hello.unlimitedThreads`) only the number shows. A number applies as it is typed; on Done or when the
 * field loses focus, empty, 0 or too big goes back to the one it had. Choosing Specific starts at [DEFAULT_MAX_THREADS].
 */
private fun CardRows.threadsRow(state: AppState, draft: BotDraft, change: (BotDraft) -> Unit) {
    val count = draft.maxThreads ?: return
    val specific = count != UNLIMITED_THREADS
    row {
        Column(verticalArrangement = Arrangement.spacedBy(Space.s12)) {
            Column(verticalArrangement = Arrangement.spacedBy(Space.s2)) {
                Text(tr("Threads at once"), style = Type.body, color = Palette.text)
                Text(tr(if (specific) "At most this many run at once; the rest wait" else "Every task starts as soon as it's handed over"),
                    style = Type.caption, color = Palette.secondary)
            }
            if (state.unlimitedThreads) SegmentedChoice(specific, listOf(false to "Unlimited", true to "Specific number"),
                // A tap on the choice it already has keeps the number typed.
                { if (it != specific) change(draft.copy(maxThreads = if (it) DEFAULT_MAX_THREADS.coerceAtMost(state.maxThreadsLimit) else UNLIMITED_THREADS)) })
            AnimatedVisibility(specific, enter = fadeIn(Motion.fade()) + expandVertically(Motion.layoutSize),
                exit = fadeOut(Motion.fade()) + shrinkVertically(Motion.layoutSize)) {
                ValueRow("At most") {
                    ThreadsNumber(count.coerceAtLeast(1), state.maxThreadsLimit) { change(draft.copy(maxThreads = it)) }
                }
            }
        }
    }
}

/**
 * The number field of Specific number: [count] is what it holds now; [set] gets a whole number within 1 to [limit]. The tap
 * that focuses it selects the whole number, so what's typed replaces it: the caret landed before the old digit, turning a
 * typed 12 into 123 on an old 3.
 */
@Composable private fun ThreadsNumber(count: Int, limit: Int, set: (Int) -> Unit) {
    val shown = { n: Int -> TextFieldValue(n.toString(), TextRange(n.toString().length)) }
    var value by remember { mutableStateOf(shown(count)) }
    var selectOnTap by remember { mutableStateOf(false) }
    val typed = { value.text.toIntOrNull()?.takeIf { it in 1..limit } }
    val apply = { if (typed() == null) value = shown(count) }
    // A number set elsewhere shows; one being typed keeps its caret.
    LaunchedEffect(count) { if (typed() != count) value = shown(count) }
    // Save doesn't end the typing, so a number that fits counts as it is typed.
    PlainTextField(value, { changed ->
        val digits = changed.text.filter(Char::isDigit)
        // Until something is typed, the caret a tap places becomes the whole number selected.
        val retyped = digits != value.text
        value = if (selectOnTap && !retyped) changed.copy(digits, TextRange(0, digits.length)) else changed.copy(digits)
        if (retyped) selectOnTap = false
        typed()?.let(set)
    },
        Modifier.semantics { testTagsAsResourceId = true }.testTag("threads-at-once").width(64.dp).pill(Palette.background)
            .onFocusChanged { selectOnTap = it.isFocused; if (!it.isFocused) apply() },
        "$count", singleLine = true, style = Type.body.copy(textAlign = TextAlign.Center),
        keyboard = KeyboardOptions(keyboardType = KeyboardType.Number, imeAction = ImeAction.Done),
        actions = KeyboardActions(onDone = { apply() }))
}

/** A group's Limits card: its room turns' rounds and replies, each off by default. Only the ones the host has. */
@Composable internal fun GroupLimits(limits: Map<String, Limit>?, change: (Map<String, Limit>) -> Unit) {
    val shown = GROUP_LIMITS.filter { it.key in limits.orEmpty() }
    if (shown.isEmpty()) return
    CardSection("Limits") {
        for (spec in shown) limitRow(spec, limits.orEmpty().getValue(spec.key)) { change(limits.orEmpty() + (spec.key to it)) }
    }
}

/** A subheading inside the Limits card. */
@Composable private fun LimitsHeading(title: String) =
    Text(tr(title), Modifier.semantics { heading() }, style = Type.subheadline.semibold, color = Palette.secondary)

/** One limit of [spec]'s: its switch, and while it's on, its number unfolding under it; the row's test tag is `limit-<key>`. */
internal fun CardRows.limitRow(spec: LimitSpec, limit: Limit, set: (Limit) -> Unit) {
    row {
        Column {
            SwitchRow(spec.title, spec.detail, limit.on, { set(limit.copy(on = it)) })
            AnimatedVisibility(limit.on, enter = fadeIn(Motion.fade()) + expandVertically(Motion.layoutSize),
                exit = fadeOut(Motion.fade()) + shrinkVertically(Motion.layoutSize)) {
                ValueRow(spec.label, Modifier.padding(top = Space.s16).semantics { testTagsAsResourceId = true }.testTag("limit-${spec.key}")) {
                    val at = limit.at.coerceIn(spec.min, spec.max)
                    Stepper(at / spec.step, spec.min / spec.step..spec.max / spec.step, { set(limit.copy(at = it * spec.step)) },
                        label = { limitValue(spec, it * spec.step) })
                }
            }
        }
    }
}

/** [at] as [spec]'s stepper shows it. */
@Composable private fun limitValue(spec: LimitSpec, at: Int): String = when (spec.unit) {
    LimitUnit.Percent -> "$at%"
    LimitUnit.Minutes -> fill(tr("{count} min"), mapOf("count" to at.toString()))
    LimitUnit.Count, LimitUnit.PerHour -> "$at"
}

/**
 * One usage brake kept as its own fields: its switch, and while it's on, the percent it starts at unfolding under it.
 * [tag] names its Starts at row, so a test reaches that row's stepper, not Threads at once's (iOS `BotLimits`).
 */
private fun CardRows.brakeRow(tag: String, title: String, detail: String, on: Boolean?, percent: Int?, setOn: (Boolean) -> Unit, setPercent: (Int) -> Unit) {
    on ?: return
    row {
        Column {
            SwitchRow(title, detail, on, setOn)
            if (percent != null) AnimatedVisibility(on, enter = fadeIn(Motion.fade()) + expandVertically(Motion.layoutSize),
                exit = fadeOut(Motion.fade()) + shrinkVertically(Motion.layoutSize)) {
                ValueRow("Starts at", Modifier.padding(top = Space.s16).semantics { testTagsAsResourceId = true }.testTag(tag)) {
                    Stepper(percent / BRAKE_STEP, BRAKE_PERCENTS.first / BRAKE_STEP..BRAKE_PERCENTS.last / BRAKE_STEP,
                        { setPercent(it * BRAKE_STEP) }, label = { "${it * BRAKE_STEP}%" })
                }
            }
        }
    }
}
