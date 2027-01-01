package com.codync.android

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.testTagsAsResourceId
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.codync.android.core.PlanDoc
import com.codync.android.core.PlanLinks
import com.codync.android.core.PlanText
import com.codync.android.core.fill
import com.codync.android.core.isNoPlanYet
import com.codync.android.design.*
import kotlinx.coroutines.CancellationException

// A plan thread's pieces (docs/features/plan-threads.md, iOS `PlanViews`): the notices that open a plan, the header's plan
// button and lines, and the sheet with the rendered plan and its versions.

/**
 * A notice that opens something of a plan, centered as the chat's notices: the chat's `Planning · …` and `Working from
 * plan · …` (they open the plan thread), and a plan thread's `Plan saved · v3 · …` (it opens that version); or a manager's
 * `Created bot …` (it opens the new bot's chat). [open] on a tap.
 */
@Composable internal fun PlanNotice(text: String, symbol: String, tag: String = "plan-notice", open: () -> Unit) {
    Row(Modifier.fillMaxWidth().padding(top = Space.s6), horizontalArrangement = Arrangement.Center) {
        Row(Modifier.semantics { testTagsAsResourceId = true }.testTag(tag).plainButton(action = open).padding(vertical = Space.s8), verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(Space.s6)) {
            Symbol(symbol, size = 15.dp, tint = Palette.secondary)
            Text(tr(text), Modifier.weight(1f, fill = false), style = Type.footnote, color = Palette.secondary, maxLines = 2, overflow = TextOverflow.Ellipsis)
        }
    }
}

/** The plan in the thread header's capsule: `doc.text` and its latest version (`v3`); [open] shows it. */
@Composable internal fun PlanButton(plan: PlanDoc, open: () -> Unit) {
    val label = tr("Plan")
    Row(Modifier.height(40.dp).testTag("thread-plan").clickable(role = Role.Button, onClick = open).semantics { contentDescription = label }
        .padding(horizontal = Space.s8), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s4)) {
        Symbol("doc.text", size = 18.dp, tint = Palette.text)
        Text("v${plan.version}", style = Type.footnote.semibold.monospacedDigit, color = Palette.text, maxLines = 1)
    }
}

/**
 * Under a plan thread's title: `Planning · read only` ([planning]), which explains on a tap what holds it ([hold]; no tap
 * where the host doesn't say the OS sandbox does); then a plan's `Working · <title>` line per thread started from it, or a
 * working thread's `From plan · <title> · v3`, each opening that thread ([open], a task id of the same bot).
 */
@Composable internal fun PlanLines(planning: Boolean, hold: String?, links: PlanLinks, open: (String) -> Unit) {
    var explaining by remember { mutableStateOf(false) }
    // The header lies over the messages: at a large text size the words, folded, stood three lines down over them.
    if (planning) PlanLine("lock.fill", tr("Planning · read only"), Modifier.testTag("thread-plan-read-only"), maxLines = if (largeText()) 1 else Int.MAX_VALUE,
        action = hold?.let { { explaining = true } })
    for (task in links.working) PlanLine("arrow.triangle.branch", fill(tr("Working · {title}"), "title" to task.title), Modifier.testTag("thread-plan-working")) {
        open(task.id)
    }
    links.from?.let { (plan, version) ->
        PlanLine("list.bullet.clipboard", fill(tr("From plan · {title} · v{version}"), "title" to plan.title, "version" to "$version"),
            Modifier.testTag("thread-from-plan")) { open(plan.id) }
    }
    if (hold != null) NoticeDialog("Planning · read only", explaining, { explaining = false }, hold)
}

/** One of [PlanLines]: a quiet line, a tap away from [action] when there is one; one with a thread's title keeps to its line. */
@Composable private fun PlanLine(symbol: String, text: String, modifier: Modifier, maxLines: Int = 1, action: (() -> Unit)?) {
    Row(modifier.then(if (action != null) Modifier.plainButton(action = action) else Modifier), verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Space.s4)) {
        Symbol(symbol, size = 11.dp, tint = Palette.tertiary)
        Text(text, style = Type.footnote, color = if (action != null) Palette.secondary else Palette.tertiary, maxLines = maxLines)
    }
}

/** What the plan sheet shows while it reads the plan. */
private sealed interface PlanReading {
    data object Loading : PlanReading
    data object None : PlanReading
    data class Failed(val message: String) : PlanReading
    data class Read(val plan: PlanText) : PlanReading
}

/**
 * Plan thread [taskId]'s plan as rendered Markdown (iOS `PlanSheet`): [version] at first (null: the latest), and any other
 * from the header's version menu. A spinner while it reads, "No plan saved yet" before the first save, the failure else.
 * [latest]: the newest version the row knows, so a new save is read again.
 */
@Composable internal fun PlanSheet(botId: String, taskId: String, version: Int?, latest: Int?, store: AppStore) {
    var shown by remember(taskId, version) { mutableStateOf(version) }
    var reading by remember(taskId) { mutableStateOf<PlanReading>(PlanReading.Loading) }
    var attempt by remember { mutableIntStateOf(0) }
    LaunchedEffect(shown, latest, attempt) {
        if (reading !is PlanReading.Read) reading = PlanReading.Loading
        reading = try {
            store.readPlan(botId, taskId, shown).let { plan ->
                Analytics.capture(AnalyticsEvent.PlanViewed(plan.version))
                PlanReading.Read(plan)
            }
        } catch (cancelled: CancellationException) { throw cancelled }
        catch (failure: Exception) {
            if (isNoPlanYet(failure.message)) PlanReading.None else PlanReading.Failed(failure.message ?: "Couldn't complete the action.")
        }
    }
    val plan = (reading as? PlanReading.Read)?.plan
    Column {
        ModalHeader({
            HeaderTitle(plan?.title?.ifEmpty { null } ?: tr("Plan"))
        }) {
            if (plan != null && plan.versions.size > 1) PlanVersionMenu(plan) { shown = it }
        }
        Box(Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(start = Space.s20, end = Space.s20, bottom = Space.s32)) {
            when (val now = reading) {
                PlanReading.Loading -> Box(Modifier.fillMaxWidth().padding(top = Space.s24), contentAlignment = Alignment.Center) { Spinner(14.dp) }
                PlanReading.None -> Text(tr("No plan saved yet"), Modifier.fillMaxWidth().padding(top = Space.s24), style = Type.footnote,
                    color = Palette.tertiary, textAlign = TextAlign.Center)
                is PlanReading.Failed -> Column(Modifier.fillMaxWidth().padding(top = Space.s24), horizontalAlignment = Alignment.CenterHorizontally,
                    verticalArrangement = Arrangement.spacedBy(Space.s8)) {
                    Text(tr(now.message), style = Type.footnote, color = Palette.danger, textAlign = TextAlign.Center)
                    LinkButton("Try again") { attempt++ }
                }
                is PlanReading.Read -> Box(Modifier.testTag("plan-text")) { MarkdownText(now.plan.text) }
            }
        }
    }
}

/** The plan sheet's version menu: the one shown (`v3`), and every version with its title, newest first; [pick] reads one. */
@Composable private fun PlanVersionMenu(plan: PlanText, pick: (Int) -> Unit) {
    DropdownMenu({
        plan.versions.map { doc ->
            MenuItem("v${doc.version} · ${doc.title}", selected = doc.version == plan.version, verbatim = true) { pick(doc.version) }
        }
    }, Modifier.testTag("plan-versions"), label = tr("Versions")) {
        Row(Modifier.height(40.dp).padding(horizontal = Space.s8), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s4)) {
            Text("v${plan.version}", style = Type.subheadline.monospacedDigit, color = Palette.secondary)
            Symbol("chevron.down", size = 9.dp, tint = Palette.tertiary)
        }
    }
}
