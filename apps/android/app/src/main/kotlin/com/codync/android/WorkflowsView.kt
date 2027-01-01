package com.codync.android

import android.content.Context
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.MutableState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.codync.android.core.Bot
import com.codync.android.core.LinkState
import com.codync.android.core.WorkflowSummary
import com.codync.android.core.fill
import com.codync.android.core.statusLabel
import com.codync.android.core.workflowMatches
import com.codync.android.design.*
import kotlinx.coroutines.CancellationException

/**
 * One computer's workflows, a page of the More tab, view only: list, one workflow, its runs, or one run, where an
 * approval step is answered. [leave] goes back to the cards from the list, whose header has the computer's [picker]; from a
 * workflow opened [alone], which has no list under it, to what the search found.
 */
@Composable internal fun WorkflowsView(state: AppState, store: AppStore, bottomInset: Dp, alone: Boolean, leave: () -> Unit, picker: @Composable () -> Unit) {
    val route = state.workflow
    // Of this workflow alone, also when the page comes back with what it saved: another one opens on its own page.
    var runsOn by key(route.id) { rememberSaveable { mutableStateOf(false) } }
    // What the open search finds workflows by; null while it is closed. Out here: Back from a workflow returns to it, and leaving the
    // page ends it.
    val search = remember { mutableStateOf<String?>(null) }
    val back = remember { mutableStateOf<() -> Unit>({}) }
    val latest = rememberUpdatedState(route to runsOn)
    back.value = {
        val (current, runs) = latest.value
        when {
            current.runId != null || current.stepId != null -> store.showWorkflow(current.id, null)
            runs -> runsOn = false
            alone -> leave()
            else -> store.showWorkflow(null)
        }
    }
    val pages = buildList {
        if (!alone || route.id == null) add(WorkflowPage.List)
        val id = route.id ?: return@buildList
        if (id.startsWith("claude:")) {
            add(WorkflowPage.Run(id, id))
            return@buildList
        }
        add(WorkflowPage.Detail(id))
        if (runsOn) add(WorkflowPage.Runs(id))
        route.runId?.let { add(WorkflowPage.Run(id, it)) }
        route.stepId?.let { add(WorkflowPage.Step(id, it)) }
    }
    NavStack(pages, key = { it.key }, pop = { back.value() }, Modifier.fillMaxSize()) { page ->
        when (page) {
            WorkflowPage.List -> WorkflowListView(state, store, search, bottomInset, leave, picker)
            is WorkflowPage.Detail -> WorkflowDetailView(state, store, page.id, bottomInset, { back.value() }) { runsOn = true }
            is WorkflowPage.Runs -> WorkflowRunsView(state, store, page.id, bottomInset, { back.value() }) { store.showWorkflow(page.id, it) }
            is WorkflowPage.Run -> WorkflowRunView(state, store, page.id, page.runId, bottomInset) { back.value() }
            is WorkflowPage.Step -> WorkflowStepView(state, store, page.stepId, bottomInset) { back.value() }
        }
    }
}

private sealed class WorkflowPage {
    data object List : WorkflowPage()
    data class Detail(val id: String) : WorkflowPage()
    data class Runs(val id: String) : WorkflowPage()
    data class Run(val id: String, val runId: String) : WorkflowPage()
    data class Step(val id: String, val stepId: String) : WorkflowPage()
    val key: String get() = when (this) {
        List -> "list"
        is Detail -> "detail:$id"
        is Runs -> "runs:$id"
        is Run -> "run:$runId"
        is Step -> "step:$stepId"
    }
}

@Composable private fun WorkflowListView(state: AppState, store: AppStore, search: MutableState<String?>, bottomInset: Dp, leave: () -> Unit, picker: @Composable () -> Unit) {
    val context = androidx.compose.ui.platform.LocalContext.current
    var loadError by remember { mutableStateOf<String?>(null) }
    var query by search
    val shown = remember(state.workflows, query) { workflowMatches(state.workflows, query.orEmpty()) }
    val pinned = WorkflowPins.load(context, state.computer.id)
    LaunchedEffect(state.actualConnection, state.offersWorkflows) {
        if (state.actualConnection is LinkState.Ready && state.offersWorkflows) {
            try { store.refreshOpenWorkflows(); loadError = null }
            catch (cancelled: CancellationException) { throw cancelled }
            catch (error: Exception) { loadError = error.message }
        }
    }
    HeaderStage(bottomInset, {
        ListHeader({ GlassBackButton(leave) }, tr("Workflows"), TitleLine.Name(state.hostName), query != null, query.orEmpty(), { query = it }, { query = null }) {
            picker()
            HeaderButton("magnifyingglass", "Search") { query = "" }
        }
    }) { room ->
        Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(room), verticalArrangement = Arrangement.spacedBy(Space.s12)) {
            state.workflowMessage?.let { Text(tr(it), style = Type.callout, color = Palette.danger) }
            loadError?.let { Text(tr(it), style = Type.caption, color = Palette.danger) }
            if (state.workflows.isEmpty()) {
                Column(Modifier.fillMaxWidth().padding(top = Space.s40), horizontalAlignment = Alignment.CenterHorizontally,
                    verticalArrangement = Arrangement.spacedBy(Space.s16)) {
                    Text(tr("No workflows yet"), style = Type.headline, color = Palette.text)
                }
            }
            if (state.workflows.isNotEmpty() && shown.isEmpty()) Text(tr("No results"), Modifier.padding(top = Space.s8), style = Type.callout, color = Palette.secondary)
            if (shown.isNotEmpty()) CardSection(footer = "Hold a workflow to pin it on the bot list.") {
                for (workflow in shown) row {
                    WorkflowSummaryRow(workflow, workflow.id in pinned, { store.showWorkflow(workflow.id) }) {
                        WorkflowPins.toggle(context, state.computer.id, workflow.id)
                    }
                }
            }
        }
    }
}

@Composable private fun WorkflowSummaryRow(workflow: WorkflowSummary, pinned: Boolean, onOpen: () -> Unit, onTogglePin: () -> Unit) =
    WorkflowSummaryLine(workflow, Modifier.contextActions(onClick = onOpen, items = {
        if (workflow.id.startsWith("claude:")) emptyList() else listOf(MenuItem(if (pinned) "Unpin" else "Pin", icon = if (pinned) "pin.slash" else "pin", action = onTogglePin))
    }), inCard = true)

/** A workflow in a list (iOS `WorkflowSummaryLine`): its name, where it runs, its id and how its last run went. */
@Composable internal fun WorkflowSummaryLine(workflow: WorkflowSummary, modifier: Modifier, inCard: Boolean = false) {
    Row(modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s12)) {
        Box(Modifier.size(32.dp).background(if (inCard) Palette.background else Palette.surface, RoundedCornerShape(Radius.tile(32.dp))), contentAlignment = Alignment.Center) {
            Symbol("workflow", size = 16.dp, tint = Palette.text)
        }
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(Space.s2)) {
            Text(workflow.title.ifBlank { tr("Workflow") }, style = Type.body, color = Palette.text, maxLines = 1, overflow = TextOverflow.Ellipsis)
            workflow.location?.let { Text(it.project ?: tr("This computer"), style = Type.caption, color = Palette.secondary, maxLines = 1, overflow = TextOverflow.Ellipsis) }
            WorkflowIdLine(workflow.id)
            WorkflowOutcome(workflow)
        }
        Symbol("chevron.right", size = 14.dp, tint = Palette.tertiary)
    }
}

/** How a workflow's run stands, or how its last one went and when (iOS `WorkflowOutcome`). */
@Composable internal fun WorkflowOutcome(workflow: WorkflowSummary, maxLines: Int = 1) {
    val status = workflow.statusLabel()
    val ended = workflow.lastRun?.endedAt
    val line = when {
        status == null -> tr("Never run")
        workflow.running != null || ended == null -> tr(status)
        else -> "${tr(status)} · ${appFormat().date(ended)}"
    }
    val tint = when (status) {
        "Failed" -> Palette.danger
        "Needs you" -> Palette.attention
        else -> Palette.secondary
    }
    Text(line, style = Type.footnote, color = tint, maxLines = maxLines, overflow = TextOverflow.Ellipsis)
}

/** The workflow's own id, so two workflows with the same name stay distinct. */
@Composable internal fun WorkflowIdLine(id: String) {
    if (id.isBlank()) return
    Text(id.take(8), Modifier.fillMaxWidth(), style = Type.footnote.monospaced, color = Palette.tertiary, maxLines = 1)
}

@Composable internal fun WorkflowScreen(title: String, back: () -> Unit, trailing: @Composable androidx.compose.foundation.layout.RowScope.() -> Unit = {},
    content: @Composable androidx.compose.foundation.layout.ColumnScope.() -> Unit) {
    Column(Modifier.fillMaxSize().background(Palette.background).statusBarsPadding()) {
        PageHeader(title, pop = back, trailing = trailing)
        CallBarSlot(Modifier.padding(vertical = Space.s4))
        content()
    }
}

/** A name the user typed, shown as they typed it. */
@Composable internal fun WorkflowTitle(title: String, back: () -> Unit, id: String = "", trailing: @Composable androidx.compose.foundation.layout.RowScope.() -> Unit = {},
    content: @Composable androidx.compose.foundation.layout.ColumnScope.() -> Unit) {
    Column(Modifier.fillMaxSize().background(Palette.background).statusBarsPadding()) {
        ScreenHeader({ BackButton(back) }, {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s8)) {
                Text(title.ifBlank { tr("Workflow") }, Modifier.weight(1f, fill = false), style = Type.body.semibold, color = Palette.text, maxLines = 1)
                val short = id.take(8)
                if (short.isNotBlank()) Text(short, style = Type.caption.monospaced, color = Palette.tertiary, maxLines = 1)
            }
        }, trailing)
        CallBarSlot(Modifier.padding(vertical = Space.s4))
        content()
    }
}

/** What scrolls under a workflow page's header, [spacing] apart. It ends [bottomInset] over the window's end: clear of the row of tabs. */
@Composable internal fun ColumnScope.WorkflowBody(bottomInset: Dp, spacing: Dp, content: @Composable ColumnScope.() -> Unit) =
    Column(Modifier.weight(1f).verticalScroll(rememberScrollState()).padding(start = Space.s20, top = Space.s20, end = Space.s20, bottom = bottomInset),
        verticalArrangement = Arrangement.spacedBy(spacing), content = content)

internal fun AppState.workflowBotName(id: String?): String? =
    id?.let { wanted -> bots.firstOrNull { it.id == wanted && !it.deleted }?.name }

@Composable internal fun workflowDuration(startedAt: Long, endedAt: Long): String = appFormat().length(maxOf(0L, (endedAt - startedAt) / 1000))

@Composable internal fun workflowRunLine(status: String, startedAt: Long, endedAt: Long?): String {
    val label = com.codync.android.core.runStatusLabel(status)
    val ended = endedAt ?: return tr(label)
    return tr("{status} · {time} · {duration}")
        .replace("{status}", tr(label))
        .replace("{time}", appFormat().dateTime(ended))
        .replace("{duration}", workflowDuration(startedAt, ended))
}
