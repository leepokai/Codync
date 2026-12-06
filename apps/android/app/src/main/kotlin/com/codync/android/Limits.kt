package com.codync.android

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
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
@Composable internal fun BotLimits(draft: BotDraft, change: (BotDraft) -> Unit) {
    val limits = draft.limits.orEmpty()
    val near = NEAR_LIMIT_LIMITS.filter { it.key in limits }
    val work = WORK_LIMITS.filter { it.key in limits }
    val hasNear = draft.slowNearLimit != null || draft.pauseNearLimit != null || near.isNotEmpty()
    if (!hasNear && work.isEmpty()) return
    val set = { key: String, limit: Limit -> change(draft.copy(limits = limits + (key to limit))) }
    CardSection("Limits", fold = "bot.limits") {
        if (hasNear) row { LimitsHeading("Near usage limit") }
        brakeRow("brake-slow", "Slow down near usage limit", "Near the agent's usage limit, run one thread at a time. Off: up to Threads at once.",
            draft.slowNearLimit, draft.slowNearLimitPercent, { change(draft.copy(slowNearLimit = it)) }) { change(draft.copy(slowNearLimitPercent = it)) }
        brakeRow("brake-pause", "Pause bot-to-bot work near usage limit",
            "Near an agent's usage limit, work bots hand each other without you pauses until you press Continue.",
            draft.pauseNearLimit, draft.pauseNearLimitPercent, { change(draft.copy(pauseNearLimit = it)) }) { change(draft.copy(pauseNearLimitPercent = it)) }
        for (spec in near) limitRow(spec, limits.getValue(spec.key)) { set(spec.key, it) }
        if (work.isNotEmpty()) row { LimitsHeading("Work without you") }
        for (spec in work) limitRow(spec, limits.getValue(spec.key)) { set(spec.key, it) }
    }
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
                ValueRow(spec.label, Modifier.padding(top = 16.dp).semantics { testTagsAsResourceId = true }.testTag("limit-${spec.key}")) {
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
                ValueRow("Starts at", Modifier.padding(top = 16.dp).semantics { testTagsAsResourceId = true }.testTag(tag)) {
                    Stepper(percent / BRAKE_STEP, BRAKE_PERCENTS.first / BRAKE_STEP..BRAKE_PERCENTS.last / BRAKE_STEP,
                        { setPercent(it * BRAKE_STEP) }, label = { "${it * BRAKE_STEP}%" })
                }
            }
        }
    }
}
