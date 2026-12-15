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
import androidx.compose.material3.Text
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
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.codync.android.core.PlanDoc
import com.codync.android.core.PLAN_UNISOLATED
import com.codync.android.core.PlanHold
import com.codync.android.core.PlanLinks
import com.codync.android.core.PlanText
import com.codync.android.core.fill
import com.codync.android.core.isNoPlanYet
import com.codync.android.design.*
import kotlinx.coroutines.CancellationException

// A plan thread's pieces (docs/plans/plan-threads.md, iOS `PlanViews`): the notices that open a plan, the header's plan
// button and lines, and the sheet with the rendered plan and its versions.

/**
 * A notice that opens something of a plan, centered as the chat's notices: the chat's `Planning · …` and `Working from
 * plan · …` (they open the plan thread), and a plan thread's `Plan saved · v3 · …` (it opens that version). [open] on a tap.
 */
@Composable internal fun PlanNotice(text: String, symbol: String, open: () -> Unit) {
    Row(Modifier.fillMaxWidth().padding(top = 6.dp), horizontalArrangement = Arrangement.Center) {
        Row(Modifier.testTag("plan-notice").plainButton(action = open).padding(vertical = 8.dp), verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            Symbol(symbol, size = 15.dp, tint = Palette.secondary)
            Text(tr(text), Modifier.weight(1f, fill = false), style = Type.footnote, color = Palette.secondary, maxLines = 2, overflow = TextOverflow.Ellipsis)
        }
    }
}

/** The plan in the thread header's capsule: `doc.text` and its latest version (`v3`); [open] shows it. */
@Composable internal fun PlanButton(plan: PlanDoc, open: () -> Unit) {
    val label = tr("Plan")
    Row(Modifier.height(40.dp).testTag("thread-plan").clickable(role = Role.Button, onClick = open).semantics { contentDescription = label }
        .padding(horizontal = 8.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(4.dp)) {
        Symbol("doc.text", size = 18.dp, tint = Palette.text)
        Text("v${plan.version}", style = Type.footnote.semibold.monospacedDigit, color = Palette.text, maxLines = 1)
    }
}

/**
 * Under a plan thread's title: `Planning · read only` ([planning]), which explains on a tap what holds it ([hold]); then a
 * plan's `Working · <title>` line per thread started from it, or a working thread's `From plan · <title> · v3`, each
 * opening that thread ([open], a task id of the same bot).
 */
@Composable internal fun PlanLines(planning: Boolean, hold: PlanHold?, sandboxReason: String?, links: PlanLinks, open: (String) -> Unit) {
    var explaining by remember { mutableStateOf(false) }
    if (planning) PlanLine("lock.fill", tr("Planning · read only"), Modifier.testTag("thread-plan-read-only"),
        action = { explaining = true }.takeIf { hold != null })
    for (task in links.working) PlanLine("arrow.triangle.branch", fill(tr("Working · {title}"), "title" to task.title), Modifier.testTag("thread-plan-working")) {
        open(task.id)
    }
    links.from?.let { (plan, version) ->
        PlanLine("list.bullet.clipboard", fill(tr("From plan · {title} · v{version}"), "title" to plan.title, "version" to "$version"),
            Modifier.testTag("thread-from-plan")) { open(plan.id) }
    }
    // What holds it, and why the OS sandbox doesn't on this computer, where it doesn't.
    val unisolated = sandboxReason?.let { fill(tr(PLAN_UNISOLATED), "reason" to it) }
    NoticeDialog("Planning · read only", explaining, { explaining = false }, hold?.let { listOfNotNull(tr(it.explanation), unisolated).joinToString("\n\n") })
}

/** One of [PlanLines]: a quiet line, a tap away from [action] when there is one. */
@Composable private fun PlanLine(symbol: String, text: String, modifier: Modifier, action: (() -> Unit)?) {
    Row(modifier.then(if (action != null) Modifier.plainButton(action = action) else Modifier), verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(5.dp)) {
        Symbol(symbol, size = 11.dp, tint = Palette.tertiary)
        Text(text, style = Type.footnote, color = if (action != null) Palette.secondary else Palette.tertiary, maxLines = 1, overflow = TextOverflow.Ellipsis)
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
            Text(plan?.title?.ifEmpty { null } ?: tr("Plan"), style = Type.body.semibold, color = Palette.text, maxLines = 1, overflow = TextOverflow.Ellipsis)
        }) {
            if (plan != null && plan.versions.size > 1) PlanVersionMenu(plan) { shown = it }
        }
        Box(Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(start = 20.dp, end = 20.dp, bottom = 32.dp)) {
            when (val now = reading) {
                PlanReading.Loading -> Box(Modifier.fillMaxWidth().padding(top = 24.dp), contentAlignment = Alignment.Center) { Spinner(14.dp) }
                PlanReading.None -> Text(tr("No plan saved yet"), Modifier.fillMaxWidth().padding(top = 24.dp), style = Type.footnote,
                    color = Palette.tertiary, textAlign = TextAlign.Center)
                is PlanReading.Failed -> Column(Modifier.fillMaxWidth().padding(top = 24.dp), horizontalAlignment = Alignment.CenterHorizontally,
                    verticalArrangement = Arrangement.spacedBy(8.dp)) {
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
        Row(Modifier.height(40.dp).padding(horizontal = 8.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(4.dp)) {
            Text("v${plan.version}", style = Type.subheadline.monospacedDigit, color = Palette.secondary)
            Symbol("chevron.down", size = 9.dp, tint = Palette.tertiary)
        }
    }
}
