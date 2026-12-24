package com.codync.android

import androidx.compose.animation.animateContentSize
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.codync.android.core.LinkState
import com.codync.android.core.UsageProvider
import com.codync.android.core.UsageReport
import com.codync.android.core.UsageWindow
import com.codync.android.design.*
import com.kyant.shapes.RoundedRectangle
import kotlin.math.roundToInt
import kotlinx.serialization.json.JsonObject

/**
 * One computer's usage, opened from the Settings tab's Usage card (iOS `UsageSheet` + `UsageView`): its name, what its agents
 * have used, and behind a button which agents show and in what order. Pull down to refresh.
 */
@Composable fun UsageScreen(state: AppState?, refresh: (force: Boolean) -> Unit, reload: suspend () -> Unit,
    setShown: (id: String, shown: Boolean) -> Unit, setOrder: suspend (ids: List<String>) -> Unit, trailing: @Composable () -> Unit = {}) {
    val dismiss = LocalDismissModal.current
    val report = rememberUsageReport(state?.usage)
    val online = state?.actualConnection is LinkState.Ready
    // Opening Usage asks the computer for a current report (it answers from cache when it can).
    LaunchedEffect(online) { if (online) refresh(false) }
    Column(Modifier.fillMaxSize()) {
        ScreenHeader(leading = { IconButton("Close", "xmark", action = dismiss) },
            title = { Text(tr("Usage"), style = Type.body.semibold, color = Palette.text) }, trailing = { trailing() })
        if (state == null) {
            EmptyState("chart.bar", "No computer yet", Modifier.fillMaxWidth().padding(top = Space.s40), "Usage shows up once a computer is connected.")
            return@Column
        }
        PullToRefresh({ if (online) reload() }, Modifier.weight(1f)) { UsageSection(state, report, setShown, setOrder) }
    }
}

@Composable private fun UsageSection(state: AppState, report: UsageReport, setShown: (id: String, shown: Boolean) -> Unit, setOrder: suspend (ids: List<String>) -> Unit) {
    var arranging by rememberSaveable { mutableStateOf(false) }
    val canArrange = report.services.isNotEmpty()
    val editing = arranging && canArrange
    val list = rememberLazyListState()
    val reorder = rememberUsageReorder(report, list, setOrder)
    val services = report.servicesIn(reorder.shown)
    LazyColumn(Modifier.fillMaxSize(), list, PaddingValues(Space.s16)) {
        item(key = "heading") { UsageHeading(state, canArrange, editing) { arranging = !editing } }
        when {
            editing -> chooserRows(report, services, reorder, setShown)
            report.providers.isEmpty() -> item(key = "none") {
                Text(tr("No usage information yet."), trading().padding(start = Space.s16, top = Space.s8), style = Type.subheadline, color = Palette.secondary)
            }
            else -> item(key = "limits") { UsageLimits(report.providers, trading()) }
        }
    }
}

/** The computer's name, and the one button that swaps the readings for the list of agents. */
@Composable private fun UsageHeading(state: AppState, canArrange: Boolean, editing: Boolean, toggle: () -> Unit) {
    // The start lines up with the mascots below, and the 44 dp target's glyph with the switches' edge.
    Row(Modifier.fillMaxWidth().heightIn(min = 44.dp).padding(start = Space.s16, end = Space.s4, bottom = Space.s8), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s6)) {
        ComputerBadge(state.hello?.text("device"), 20.dp, state.computer.color)
        Text(state.hostName, Modifier.weight(1f), style = Type.subheadline.semibold, color = Palette.text, maxLines = 1, overflow = TextOverflow.Ellipsis)
        if (canArrange) IconButton(if (editing) "Done" else "Choose and arrange", if (editing) "checkmark" else "slider.horizontal.3", Modifier.size(44.dp), action = toggle)
    }
}

@Composable private fun UsageLimits(providers: List<UsageProvider>, modifier: Modifier) {
    Column(modifier.fillMaxWidth().clip(RoundedRectangle(Radius.l)).background(Palette.surface).animateContentSize(Motion.layoutSize)) {
        for (provider in providers) key(provider.id) { ProviderLimits(provider) }
    }
}

@Composable private fun ProviderLimits(provider: UsageProvider) {
    val tint = provider.widgetTint()
    Column(Modifier.padding(horizontal = Space.s16, vertical = Space.s14), verticalArrangement = Arrangement.spacedBy(Space.s12)) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s8)) {
            ProviderMascot(provider, 20.dp)
            Text(provider.name, style = Type.subheadline.semibold, color = Palette.text, maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
        val logins = provider.logins
        for (login in logins) key(login.id.orEmpty()) {
            if (logins.size > 1) {
                Text(login.name ?: tr("Default login profile"), style = Type.footnote, color = Palette.secondary, maxLines = 1, overflow = TextOverflow.Ellipsis)
                if (login.windows.isEmpty()) Text(tr("No reading yet"), style = Type.subheadline, color = Palette.secondary, maxLines = 1)
            }
            for (window in login.windows) key(window.id) { WindowLimit(window, tint) }
            if (login.isOutOfDate) Text(tr("Out of date"), style = Type.subheadline, color = Palette.secondary, maxLines = 1)
        }
    }
}

/**
 * The Settings tab's Usage card (iOS `UsageSummary`): each shown agent's tightest limit (the weekly one, most often)
 * as a bar, so how much is left shows without opening anything; a tap opens the whole Usage sheet.
 */
@Composable internal fun UsageSummary(state: AppState) {
    val report = rememberUsageReport(state.usage)
    Column(verticalArrangement = Arrangement.spacedBy(Space.s16)) {
        RowLabel("Usage limits", "chart.bar.fill", chevron = true)
        val limits = report.providers.mapNotNull { provider -> provider.tightest?.let { provider to it } }
        if (limits.isEmpty()) Text(tr("No usage information yet."), style = Type.subheadline, color = Palette.secondary)
        for ((provider, window) in limits) key(provider.id) {
            Column(verticalArrangement = Arrangement.spacedBy(Space.s8)) {
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s8)) {
                    ProviderMascot(provider, 20.dp)
                    Text(provider.name, style = Type.subheadline.semibold, color = Palette.text, maxLines = 1, overflow = TextOverflow.Ellipsis)
                }
                WindowLimit(window, provider.widgetTint())
            }
        }
    }
}

/** The computer's usage report, or an empty one when it can't be read (logged once per report). */
@Composable internal fun rememberUsageReport(usage: JsonObject?): UsageReport = remember(usage) {
    usage?.let { runCatching { UsageReport.decode(it) }.onFailure { android.util.Log.w("Codync", "Couldn't read the usage report", it) }.getOrNull() } ?: UsageReport()
}

/** A limit's name and when it resets, how much is used, and under them the bar; or the note an agent gives instead. */
@Composable private fun WindowLimit(window: UsageWindow, tint: Color) {
    val note = window.text?.takeIf { it.isNotBlank() }
    Column(verticalArrangement = Arrangement.spacedBy(Space.s6)) {
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s8)) {
            if (note != null) {
                Text(tr(window.title), style = Type.subheadline, color = Palette.text, maxLines = 1, overflow = TextOverflow.Ellipsis)
                Text(tr(note), Modifier.weight(1f), style = Type.subheadline, color = Palette.secondary, maxLines = 1, overflow = TextOverflow.Ellipsis, textAlign = TextAlign.End)
            } else {
                Row(Modifier.weight(1f), horizontalArrangement = Arrangement.spacedBy(Space.s8)) {
                    Text(tr(window.title), Modifier.weight(1f, fill = false), style = Type.subheadline, color = Palette.text, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    Text(window.resetsShort()?.let { resetLine(it) }.orEmpty(), style = Type.subheadline, color = Palette.secondary, maxLines = 1, overflow = TextOverflow.Ellipsis)
                }
                PercentUsed(window.reportedPercent)
            }
        }
        if (note == null) window.reportedPercent?.let { UsageTicks(it, tint, 5.dp) }
    }
}

/** "33%", read out as "33% used"; a dash when the agent didn't say, never a zero. */
@Composable private fun PercentUsed(percent: Double?) {
    val spoken = usedText(percent)
    Text(percent?.let { "${it.roundToInt()}%" } ?: "—", Modifier.semantics { contentDescription = spoken }, style = Type.subheadline.medium.monospacedDigit, color = Palette.text)
}

/** "62% used": the share of the cap already spent, said so (a bare percent reads as what's left). */
@Composable internal fun usedText(value: Double?) =
    value?.let { tr("{percent}% used").replace("{percent}", "${it.roundToInt()}") } ?: "—"
