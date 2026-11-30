package com.codync.android

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.size
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.codync.android.core.Bot
import com.codync.android.core.UsageReport
import com.codync.android.core.UsageWindow
import com.codync.android.core.WorkContext
import com.codync.android.core.WorkTask
import com.codync.android.core.fill
import com.codync.android.core.heldByUsage
import com.codync.android.design.*
import kotlin.math.roundToInt

/** How full a thread's conversation is, as a ring with the percent inside (iOS `ContextRing`, Claude's header ring): ink
 *  while there is room, amber near the window's end. */
@Composable internal fun ContextRing(context: WorkContext, size: Dp = 24.dp, modifier: Modifier = Modifier) {
    val tint = if (context.nearFull) Palette.attention else Palette.text
    val track = Palette.accentDim
    val label = tr("Context")
    val value = fill(tr("{percent}% full"), "percent" to context.percent.toString())
    Box(modifier.size(size).clearAndSetSemantics { contentDescription = "$label, $value" }, contentAlignment = Alignment.Center) {
        Canvas(Modifier.size(size)) {
            val width = maxOf(2.dp.toPx(), this.size.width / 10)
            val inset = width / 2
            val arc = Size(this.size.width - width, this.size.height - width)
            drawArc(track, 0f, 360f, false, Offset(inset, inset), arc, style = Stroke(width))
            drawArc(tint, -90f, 360f * context.percent / 100, false, Offset(inset, inset), arc, style = Stroke(width, cap = StrokeCap.Round))
        }
        Text(context.percent.toString(), style = Type.system((size.value * 0.38f)).semibold.monospacedDigit, color = tint, maxLines = 1)
    }
}

/**
 * What the thread's ring stands for, from a tap on it (iOS `ThreadUsageSheet`): how full its conversation is, what its
 * agent's plan has left (when the computer reads it), and whether the computer holds the bot to one thread at a time for it.
 */
@Composable internal fun ThreadUsageSheet(bot: Bot, task: WorkTask, state: AppState) {
    AnalyticsOnAppear(AnalyticsEvent.ScreenViewed(AnalyticsScreen.ThreadUsage))
    val report = remember(state.usage) { runCatching { UsageReport.decode(state.usage) }.getOrNull() ?: UsageReport() }
    val reading = task.agentOf(bot)?.let { report.login(it, task.loginProfile) }?.takeIf { it.second.limits.isNotEmpty() }
    Column {
        ModalHeader("Usage")
        CardForm(padding = androidx.compose.foundation.layout.PaddingValues(start = 20.dp, end = 20.dp, bottom = 20.dp)) {
            task.context?.let { context ->
                CardSection("Context") {
                    row {
                        Row(Modifier.fillMaxWidth().testTag("thread-usage-context").semantics(mergeDescendants = true) {},
                            verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(16.dp)) {
                            ContextRing(context, 52.dp)
                            Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                                Text(fill(tr("{percent}% full"), "percent" to context.percent.toString()), style = Type.body.semibold, color = Palette.text)
                                Text(context.line(translator()), style = Type.footnote, color = Palette.secondary)
                            }
                        }
                    }
                }
            }
            reading?.let { (provider, login) ->
                CardSection(fill(tr("{agent} plan"), "agent" to provider.name)) {
                    for (window in login.limits) row { PlanWindow(window) }
                }
            }
            // ponytail: links to the usage guard's off switch once that setting ships.
            if (heldByUsage(bot.work)) Row(Modifier.testTag("thread-usage-held"), verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                Symbol("pause.circle", size = 15.dp, tint = Palette.secondary)
                Text(tr("Running one thread at a time: near the usage limit"), style = Type.footnote, color = Palette.secondary)
            }
        }
    }
}

/** One plan window: its name and how much is used, the ticks, and when it resets. */
@Composable private fun PlanWindow(window: UsageWindow) {
    val percent = window.reportedPercent
    Column(Modifier.semantics(mergeDescendants = true) {}, verticalArrangement = Arrangement.spacedBy(6.dp)) {
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
            Text(tr(window.title), Modifier.weight(1f), style = Type.subheadline.medium, color = Palette.text, maxLines = 1)
            Text(percent?.let { tr("{percent}% used").replace("{percent}", "${it.roundToInt()}") } ?: "—", style = Type.footnote.monospacedDigit, color = Palette.secondary)
        }
        percent?.let {
            val tint = if (it >= WorkContext.NEAR_FULL) Palette.attention else Palette.text
            UsageTicks(it, tint, 10.dp, full = Palette.attention)
        }
        window.resetsShort()?.let { Text(resetLine(it), style = Type.caption, color = Palette.tertiary) }
    }
}
