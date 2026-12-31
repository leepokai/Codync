package com.codync.android

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.runtime.Composable
import androidx.compose.runtime.ReadOnlyComposable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import com.codync.android.core.Bot
import com.codync.android.core.UsageWindow
import com.codync.android.core.PlanRing
import com.codync.android.core.WorkTask
import com.codync.android.core.fill
import com.codync.android.core.heldByUsage
import com.codync.android.design.*

/**
 * Usage in a thread's ⋯ (iOS `ThreadUsageSheet`): every window of the plan the thread's account runs on (5-hour, weekly, a
 * model's own week) with when each resets, then how full its conversation is, and whether the computer holds the bot to
 * one thread at a time for it.
 */
@Composable internal fun ThreadUsageSheet(bot: Bot, task: WorkTask, state: AppState) {
    AnalyticsOnAppear(AnalyticsEvent.ScreenViewed(AnalyticsScreen.ThreadUsage))
    val report = rememberUsageReport(state.usage)
    val reading = task.agentOf(bot)?.let { report.login(it, task.runningLogin) }?.takeIf { it.second.limits.isNotEmpty() }
    Column {
        ModalHeader("Usage")
        CardForm(padding = PaddingValues(start = Space.s20, end = Space.s20, bottom = Space.s20)) {
            reading?.let { (provider, login) ->
                // A reading the computer couldn't refresh says so, as the Usage tab does.
                CardSection(fill(tr("{agent} plan"), "agent" to provider.name), footer = "Out of date".takeIf { login.isOutOfDate },
                    modifier = Modifier.testTag("thread-usage-plan")) {
                    for (window in login.limits) row { PlanWindow(window) }
                }
            }
            task.context?.let { context ->
                CardSection("Context") {
                    row {
                        WordsRow(Modifier.testTag("thread-usage-context").semantics(mergeDescendants = true) {}, words = {
                            Text(fill(tr("{percent}% full"), "percent" to context.percent.toString()), style = Type.subheadline.medium, color = Palette.text)
                        }) { Text(context.line(translator()), style = Type.footnote.monospacedDigit, color = Palette.secondary) }
                    }
                }
            }
            // ponytail: links to the usage guard's off switch once that setting ships.
            if (heldByUsage(bot.work)) Row(Modifier.testTag("thread-usage-held"), verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(Space.s6)) {
                Symbol("pause.circle", size = 15.dp, tint = Palette.secondary)
                Text(tr("Running one thread at a time: near the usage limit"), style = Type.footnote, color = Palette.secondary)
            }
        }
    }
}

/** One plan window: its name and how much is used, the ticks, and when it resets. */
@Composable private fun PlanWindow(window: UsageWindow) {
    val percent = window.reportedPercent
    Column(Modifier.semantics(mergeDescendants = true) {}, verticalArrangement = Arrangement.spacedBy(Space.s6)) {
        WordsRow(words = { Text(tr(window.title), style = Type.subheadline.medium, color = Palette.text) }) {
            Text(usedText(percent), style = Type.footnote.monospacedDigit, color = Palette.secondary)
        }
        percent?.let {
            val tint = PlanRing.Level.of(it).tint
            UsageTicks(it, tint, 10.dp, full = tint)
        }
        window.resetsShort()?.let { Text(resetLine(it), style = Type.caption, color = Palette.tertiary) }
    }
}

/** A plan window's color: ink, amber past the host's fixed 75%, coral used up. */
private val PlanRing.Level.tint: Color @Composable @ReadOnlyComposable get() = when (this) {
    PlanRing.Level.Low -> Palette.text
    PlanRing.Level.Near -> Palette.attention
    PlanRing.Level.Exhausted -> Palette.dotFailed
}
