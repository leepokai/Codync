package com.codync.android

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import com.codync.android.core.Bot
import com.codync.android.core.SessionContext
import com.codync.android.core.UsageWindow
import com.codync.android.core.PlanRing
import com.codync.android.core.WorkTask
import com.codync.android.core.cacheHitLine
import com.codync.android.core.fill
import com.codync.android.core.heldByUsage
import com.codync.android.design.*

/**
 * What the thread's ring stands for, from a tap on it (iOS `ThreadUsageSheet`): every window of the plan the thread's
 * account runs on (5-hour, weekly, a model's own week) with when each resets, then how full its conversation is, last
 * turn's cache, and whether the computer holds the bot to one thread at a time for it.
 */
@Composable internal fun ThreadUsageSheet(bot: Bot, task: WorkTask, state: AppState, store: AppStore) {
    AnalyticsOnAppear(AnalyticsEvent.ScreenViewed(AnalyticsScreen.ThreadUsage))
    val report = rememberUsageReport(state.usage)
    val reading = task.agentOf(bot)?.let { report.login(it, task.runningLogin) }?.takeIf { it.second.limits.isNotEmpty() }
    var insight by remember(task.thread) { mutableStateOf<SessionContext?>(null) }
    LaunchedEffect(bot.id, task.thread) {
        val thread = task.thread ?: return@LaunchedEffect
        insight = try {
            store.sessionContext(bot.id, thread, detail = false)
        } catch (cancelled: kotlinx.coroutines.CancellationException) {
            throw cancelled
        } catch (_: Exception) {
            null
        }
    }
    Column {
        ModalHeader("Usage")
        CardForm(padding = PaddingValues(start = 20.dp, end = 20.dp, bottom = 20.dp)) {
            reading?.let { (provider, login) ->
                // A reading the computer couldn't refresh says so, as the Usage tab does.
                CardSection(fill(tr("{agent} plan"), "agent" to provider.name), footer = "Out of date".takeIf { login.isOutOfDate },
                    modifier = Modifier.testTag("thread-usage-plan")) {
                    for (window in login.limits) row { PlanWindow(window) }
                }
            }
            (task.context ?: insight?.occupancy)?.let { context ->
                CardSection("Context") {
                    row {
                        Row(Modifier.fillMaxWidth().testTag("thread-usage-context").semantics(mergeDescendants = true) {},
                            verticalAlignment = Alignment.CenterVertically) {
                            Text(fill(tr("{percent}% full"), "percent" to context.percent.toString()), Modifier.weight(1f),
                                style = Type.subheadline.medium, color = Palette.text)
                            Text(context.line(translator()), style = Type.footnote.monospacedDigit, color = Palette.secondary)
                        }
                    }
                }
            }
            insight?.let { shown ->
                CardSection("Cache") {
                    row {
                        Column(Modifier.testTag("thread-usage-cache"), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                            Text(tr(shown.lastTurn?.cacheLine ?: "No cache reading"), style = Type.subheadline.medium, color = Palette.text)
                            (shown.sessionHitRate ?: shown.lastTurn?.hitRate)?.let { rate ->
                                Text(cacheHitLine(rate, translator()), style = Type.footnote.monospacedDigit, color = Palette.secondary)
                            }
                        }
                    }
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
            Text(usedText(percent), style = Type.footnote.monospacedDigit, color = Palette.secondary)
        }
        percent?.let {
            // The ring's colors: ink, amber past the host's fixed 75%, coral used up.
            val tint = PlanRing.Level.of(it).tint
            UsageTicks(it, tint, 10.dp, full = tint)
        }
        window.resetsShort()?.let { Text(resetLine(it), style = Type.caption, color = Palette.tertiary) }
    }
}
