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
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.codync.android.core.CommandExecution
import com.codync.android.core.ContextEvent
import com.codync.android.core.FamilyRow
import com.codync.android.core.FileActivity
import com.codync.android.core.OccupancyPoint
import com.codync.android.core.SessionContext
import com.codync.android.core.cacheHitLine
import com.codync.android.core.fill
import com.codync.android.design.*
import kotlin.math.max
import kotlin.math.min
import kotlinx.coroutines.CancellationException

/**
 * What this session is carrying, without a model turn (iOS `ContextSheet`): occupancy, last turn's cache, and the
 * folds the host builds from facts it owns. Never a reconstruction of the assembled request.
 */
@Composable internal fun ContextSheet(botId: String, threadId: String?, store: AppStore) {
    AnalyticsOnAppear(AnalyticsEvent.ScreenViewed(AnalyticsScreen.Context))
    var insight by remember(botId, threadId) { mutableStateOf<SessionContext?>(null) }
    var failed by remember(botId, threadId) { mutableStateOf(false) }
    LaunchedEffect(botId, threadId) {
        try {
            insight = store.sessionContext(botId, threadId)
            failed = false
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (_: Exception) {
            failed = true
        }
    }
    Column {
        ModalHeader("Context")
        CardForm(padding = PaddingValues(start = 20.dp, end = 20.dp, bottom = 20.dp)) {
            val shown = insight
            when {
                shown != null -> {
                    shown.occupancy?.let { context ->
                        CardSection("Context") {
                            row {
                                Row(Modifier.fillMaxWidth().testTag("chat-usage-context").semantics(mergeDescendants = true) {},
                                    verticalAlignment = Alignment.CenterVertically) {
                                    Text(fill(tr("{percent}% full"), "percent" to context.percent.toString()), Modifier.weight(1f),
                                        style = Type.subheadline.medium, color = Palette.text)
                                    Text(context.line(translator()), style = Type.footnote.monospacedDigit, color = Palette.secondary)
                                }
                            }
                        }
                    }
                    CardSection("Cache") {
                        row {
                            Column(Modifier.testTag("chat-usage-cache"), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                                Text(tr(shown.lastTurn?.cacheLine ?: "No cache reading"), style = Type.subheadline.medium, color = Palette.text)
                                (shown.sessionHitRate ?: shown.lastTurn?.hitRate)?.let { rate ->
                                    Text(cacheHitLine(rate, translator()), style = Type.footnote.monospacedDigit, color = Palette.secondary)
                                }
                            }
                        }
                    }
                    if (shown.ttl != null || shown.compactions != null || shown.snapshotBytes != null) {
                        CardSection("Session") {
                            row {
                                Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                                    shown.ttl?.warmFor?.let { warm ->
                                        Text(fill(tr("Cache warm for {minutes} min"), "minutes" to warm.toString()),
                                            style = Type.footnote, color = Palette.secondary)
                                    }
                                    shown.compactions?.let { n ->
                                        Text(fill(tr("Compacted {count} times"), "count" to n.toString()),
                                            style = Type.footnote, color = Palette.secondary)
                                    }
                                    shown.snapshotBytes?.let { bytes ->
                                        Text(fill(tr("Codync's instructions: {bytes} bytes"), "bytes" to bytes.toString()),
                                            style = Type.footnote, color = Palette.secondary)
                                    }
                                }
                            }
                        }
                    }
                    if (shown.rebasePending) {
                        CardSection("Instructions") {
                            row {
                                Text(tr("Codync's instructions have changed and wait for a rebase"),
                                    style = Type.footnote, color = Palette.secondary)
                            }
                        }
                    }
                    if (shown.series.isNotEmpty()) SeriesSection(shown.series)
                    if (shown.events.isNotEmpty()) EventsSection(shown.events)
                    if (shown.files.isNotEmpty()) FilesSection(shown.files)
                    if (shown.commands.isNotEmpty()) CommandsSection(shown.commands)
                    if (threadId == null && shown.family.size > 1) FamilySection(shown.family)
                }
                failed -> Text(tr("Couldn't load context"), style = Type.body, color = Palette.secondary)
                else -> Spinner()
            }
        }
    }
}

@Composable private fun SeriesSection(points: List<OccupancyPoint>) {
    CardSection("This session") {
        row {
            Text(points.joinToString(" · ") { point ->
                val size = max(point.size, 1)
                "${min(100, point.used * 100 / size)}%"
            }, style = Type.footnote.monospacedDigit, color = Palette.secondary)
        }
    }
}

@Composable private fun EventsSection(events: List<ContextEvent>) {
    CardSection("Window") {
        row {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                for (event in events) Text(event.kind, style = Type.footnote, color = Palette.text)
            }
        }
    }
}

@Composable private fun FilesSection(files: List<FileActivity>) {
    CardSection("Files") {
        for (file in files) row {
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                Text(file.path, Modifier.weight(1f), style = Type.footnote, color = Palette.text, maxLines = 1, overflow = TextOverflow.Ellipsis)
                Text("+${file.added} −${file.removed}", style = Type.caption.monospacedDigit, color = Palette.secondary)
            }
        }
    }
}

@Composable private fun CommandsSection(commands: List<CommandExecution>) {
    CardSection("Commands") {
        for (command in commands) row {
            Text(command.command ?: command.title ?: tr("Command"), style = Type.footnote, color = Palette.text, maxLines = 2, overflow = TextOverflow.Ellipsis)
        }
    }
}

@Composable private fun FamilySection(rows: List<FamilyRow>) {
    CardSection("Family") {
        for (member in rows) row {
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                Text(member.name ?: member.id, Modifier.weight(1f), style = Type.footnote, color = Palette.text)
                member.context?.let { context ->
                    Text(fill(tr("{percent}% full"), "percent" to context.percent.toString()),
                        style = Type.caption.monospacedDigit, color = Palette.secondary)
                }
            }
        }
    }
}
