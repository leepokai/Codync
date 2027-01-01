package com.codync.android

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.graphics.Color
import com.kyant.shapes.Capsule
import com.kyant.shapes.RoundedRectangle
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.codync.android.core.WorkflowRunDetail
import com.codync.android.core.WorkflowStep
import com.codync.android.core.shownTitle
import com.codync.android.core.stepStatusLabel
import com.codync.android.design.*
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

@Composable internal fun WorkflowRunsView(state: AppState, store: AppStore, id: String, back: () -> Unit, open: (String) -> Unit) {
    var runs by remember(id) { mutableStateOf<List<com.codync.android.core.WorkflowRunSummary>>(emptyList()) }
    var hasMore by remember(id) { mutableStateOf(false) }
    var error by remember(id) { mutableStateOf<String?>(null) }
    var cursor by remember(id) { mutableStateOf<com.codync.android.core.WorkflowRunSummary?>(null) }
    var stamp by remember(id) { mutableStateOf(0) }
    LaunchedEffect(id, state.workflowTick) {
        cursor = null
        stamp++
    }
    LaunchedEffect(id, stamp, cursor) {
        val before = cursor
        try {
            val page = store.workflowRuns(id, 20, before)
            ensureActive()
            runs = if (before == null) page.runs else (runs + page.runs).distinctBy { it.id }
            hasMore = page.hasMore
            error = null
        } catch (cancelled: CancellationException) { throw cancelled }
        catch (failure: Exception) { error = failure.message }
    }
    WorkflowScreen("Latest results", back) {
        Column(Modifier.weight(1f).verticalScroll(rememberScrollState()).padding(Space.s20), verticalArrangement = Arrangement.spacedBy(Space.s8)) {
            error?.let { Text(tr(it), style = Type.caption, color = Palette.danger) }
            for (run in runs) {
                Column(Modifier.fillMaxWidth().plainButton { open(run.id) }.padding(vertical = Space.s8)) {
                    Text(tr("Run {number}").replace("{number}", run.number.toString()), style = Type.body.semibold, color = Palette.text)
                    Text(workflowRunLine(run.status, run.startedAt, run.endedAt), style = Type.footnote, color = Palette.secondary)
                }
            }
            if (hasMore) LinkButton("Show older runs") { runs.lastOrNull()?.let { cursor = it } }
        }
    }
}

@Composable internal fun WorkflowRunView(state: AppState, store: AppStore, workflowId: String, runId: String, back: () -> Unit) {
    AnalyticsOnAppear(AnalyticsEvent.ScreenViewed(AnalyticsScreen.WorkflowRun))
    var run by remember(runId) { mutableStateOf<WorkflowRunDetail?>(null) }
    var error by remember(runId) { mutableStateOf<String?>(null) }
    var unfolded by remember(runId) { mutableStateOf(setOf<String>()) }
    var openOutput by remember(runId) { mutableStateOf(setOf<String>()) }
    var openInput by remember(runId) { mutableStateOf(setOf<String>()) }
    var busy by remember(runId) { mutableStateOf(false) }
    val scope = rememberCoroutineScope()
    LaunchedEffect(runId, state.workflowTick) {
        try {
            val loaded = store.fetchWorkflowRun(runId)
            ensureActive()
            run = loaded
            if (openOutput.isEmpty()) openOutput = loaded.steps.map { it.id }.toSet()
            error = null
        } catch (cancelled: CancellationException) { throw cancelled }
        catch (failure: Exception) { error = failure.message }
    }
    val shown = run
    val title = if (shown?.source == "claude") "Claude Code" else tr("Run {number}").replace("{number}", (shown?.number ?: 0).toString())
    WorkflowScreen(title, back) {
        Column(Modifier.weight(1f).verticalScroll(rememberScrollState()).padding(Space.s20), verticalArrangement = Arrangement.spacedBy(Space.s16)) {
            error?.let { Text(tr(it), style = Type.callout, color = Palette.danger) }
            if (shown == null) Text(tr("Loading…"), style = Type.body, color = Palette.secondary)
            else {
                fun control(step: String? = null) {
                    if (busy) return
                    busy = true
                    scope.launch {
                        try {
                            if (step == null) store.stopWorkflowRun(runId) else store.retryWorkflowStep(step)
                            run = store.fetchWorkflowRun(runId)
                            error = null
                        } catch (cancelled: CancellationException) { throw cancelled }
                        catch (failure: Exception) { error = failure.message }
                        finally { busy = false }
                    }
                }
                RunOverview(shown)
                if (shown.source == "claude") {
                    Text(tr("Read only"), style = Type.caption, color = Palette.secondary)
                } else if (shown.status == "running" || shown.status == "approval") {
                    SecondaryButton("Stop", enabled = !busy) { control() }
                }
                shown.error?.let { Text(tr(it), style = Type.callout, color = Palette.danger) }
                val names = state::workflowBotName
                for ((index, step) in shown.steps.withIndex()) {
                    if (step.foldedUnder?.let { it !in unfolded } == true) continue
                    step.phase?.takeIf { it.isNotBlank() && it != shown.steps.getOrNull(index - 1)?.phase }?.let {
                        Text(it, style = Type.body.semibold, color = Palette.text)
                    }
                    val node = shown.graph.nodes.firstOrNull { it.id == step.nodeId }
                    val title = node?.let { stepHeading(it, names) } ?: step.shownTitle(translator())
                    RunStep(state, step, title, step.id in openOutput, step.id in openInput, busy, onToggle = {
                        openOutput = if (step.id in openOutput) openOutput - step.id else openOutput + step.id
                    }, onToggleInput = {
                        openInput = if (step.id in openInput) openInput - step.id else openInput + step.id
                    }, onDecide = { approved ->
                        scope.decideStep(store, step.id, approved, { busy = it }, { error = it })
                    })
                    if (step.moreStates.isNotEmpty()) {
                        val translate = translator()
                        val counts = step.moreStates.toSortedMap().entries.joinToString(" · ") { (status, n) ->
                            "$n " + translate(stepStatusLabel(status))
                        }
                        val open = step.id in unfolded
                        Disclosure(tr(if (open) "Show less" else "Show more") + " · " + counts, open) {
                            unfolded = if (open) unfolded - step.id else unfolded + step.id
                        }
                    }
                    if (step.supportsActivity) StepActivity(store, step.id, step.status)
                    if (shown.canRetry(step)) {
                        IconButton("Retry", "arrow.clockwise", enabled = !busy) { control(step.id) }
                    }
                }
            }
        }
    }
}

/** A step run on its own, outside any run (its push opens it): the step alone, its approval answered in place. */
@Composable internal fun WorkflowStepView(state: AppState, store: AppStore, stepId: String, back: () -> Unit) {
    AnalyticsOnAppear(AnalyticsEvent.ScreenViewed(AnalyticsScreen.WorkflowStep))
    var step by remember(stepId) { mutableStateOf<WorkflowStep?>(null) }
    var error by remember(stepId) { mutableStateOf<String?>(null) }
    var outputOpen by remember(stepId) { mutableStateOf(true) }
    var inputOpen by remember(stepId) { mutableStateOf(false) }
    var busy by remember(stepId) { mutableStateOf(false) }
    val scope = rememberCoroutineScope()
    LaunchedEffect(stepId, state.workflowTick) {
        try {
            val loaded = store.fetchWorkflowStep(stepId)
            ensureActive()
            step = loaded
            error = null
        } catch (cancelled: CancellationException) { throw cancelled }
        catch (failure: Exception) { if (step == null) error = failure.message }
    }
    val shown = step
    WorkflowScreen(shown?.shownTitle(translator()).orEmpty(), back) {
        Column(Modifier.weight(1f).verticalScroll(rememberScrollState()).padding(Space.s20), verticalArrangement = Arrangement.spacedBy(Space.s16)) {
            error?.let { Text(tr(it), style = Type.callout, color = Palette.danger) }
            if (shown == null) { if (error == null) Text(tr("Loading…"), style = Type.body, color = Palette.secondary) }
            else {
                RunStep(state, shown, shown.shownTitle(translator()), outputOpen, inputOpen, busy, onToggle = { outputOpen = !outputOpen },
                    onToggleInput = { inputOpen = !inputOpen }, onDecide = { approved ->
                        scope.decideStep(store, shown.id, approved, { busy = it }, { error = it }) { step = store.fetchWorkflowStep(stepId) }
                    })
                if (shown.supportsActivity) StepActivity(store, shown.id, shown.status)
            }
        }
    }
}

/** Answers an approval, busy while it goes, then [after] (the screen reading the step again). */
private fun CoroutineScope.decideStep(store: AppStore, stepId: String, approved: Boolean, busy: (Boolean) -> Unit, error: (String?) -> Unit,
    after: suspend () -> Unit = {}) = launch {
    busy(true)
    try { store.decideWorkflowStep(stepId, approved); after() }
    catch (cancelled: CancellationException) { throw cancelled }
    catch (failure: Exception) { error(failure.message) }
    finally { busy(false) }
}

@Composable private fun RunOverview(run: WorkflowRunDetail) {
    val finished = run.steps.count { it.status in setOf("done", "failed", "stopped", "skipped") }
    Column(Modifier.fillMaxWidth().clip(RoundedRectangle(Radius.l)).background(Palette.surface).padding(Space.s14), verticalArrangement = Arrangement.spacedBy(Space.s12)) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s10)) {
            val ended = run.endedAt
            val time = appFormat().dateTime(ended ?: run.startedAt)
            val timing = if (ended == null) time else "$time · ${workflowDuration(run.startedAt, ended)}"
            Text(timing, Modifier.weight(1f), style = Type.subheadline, color = Palette.secondary)
            RunMark(run.status)
        }
        if (run.steps.isNotEmpty()) RunBar(finished.toFloat() / run.steps.size, run.status)
    }
}

@Composable private fun RunStep(state: AppState, step: WorkflowStep, title: String, expanded: Boolean, inputOpen: Boolean, busy: Boolean, onToggle: () -> Unit,
    onToggleInput: () -> Unit, onDecide: (Boolean) -> Unit) {
    val name = step.agents.singleOrNull()
    val logo = name?.let { label -> agentBackends(state).firstOrNull { it.name == label } }
        ?.let { it.registry ?: it.id }?.takeIf { agentIconRes(it) != null }
    val live = step.status == "running" || step.status == "stopping"
    Column(Modifier.fillMaxWidth().clip(RoundedRectangle(Radius.l)).background(if (live) Palette.bubbleUser else Palette.surface).padding(Space.s14),
        verticalArrangement = Arrangement.spacedBy(Space.s10)) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s10)) {
            RunMark(step.status)
            Text(title, modifier = Modifier.weight(1f), style = Type.body.medium, color = Palette.text,
                maxLines = if (step.status == "approval") Int.MAX_VALUE else 2, overflow = TextOverflow.Ellipsis)
            if (logo != null && name != null) {
                Box(Modifier.semantics { contentDescription = name }) { AgentIcon(logo, 16.dp) }
            }
            step.startedAt?.let { start -> step.endedAt?.let { end ->
                Text(workflowDuration(start, end), style = Type.caption, color = Palette.secondary)
            } }
        }
        if (step.agents.isNotEmpty() && logo == null) {
            Text(step.agents.joinToString(" → "), style = Type.caption, color = Palette.secondary)
        }
        step.error?.let { Text(tr(it), style = Type.caption, color = Palette.danger) }
        if (step.status == "approval" && step.input.isNotBlank() && step.input != title) Quote(step.input)
        if (step.status == "approval") Row(horizontalArrangement = Arrangement.spacedBy(Space.s8)) {
            IconButton("Reject", "xmark", enabled = !busy) { onDecide(false) }
            IconButton("Approve", "checkmark", enabled = !busy) { onDecide(true) }
        }
        if (step.input.isNotBlank() && step.status != "approval") {
            Disclosure(tr(if (inputOpen) "Hide input" else "Show input"), inputOpen, onToggleInput)
            if (inputOpen) Quote(step.input)
        }
        val output = step.output
        if (!output.isNullOrBlank()) {
            Disclosure(outputCue(step, expanded), expanded, onToggle)
            if (expanded) Quote(output)
        }
    }
}

@Composable private fun RunMark(status: String) {
    val name = when (status) {
        "done" -> "checkmark"
        "stopped" -> "stop.fill"
        "skipped" -> "minus.circle"
        "lost" -> "exclamationmark.triangle"
        "failed" -> "xmark.circle.fill"
        "approval" -> "exclamationmark.circle.fill"
        "running", "stopping" -> null
        else -> "circle"
    }
    // A run that is going: the working orb, as on every working row.
    val label = tr(stepStatusLabel(status))
    Box(Modifier.semantics { contentDescription = label }) {
        if (name == null) ThinkingOrb(size = 18.dp, color = runInk(status)) else Symbol(name, size = 18.dp, tint = runInk(status))
    }
}

@Composable private fun RunBar(fraction: Float, status: String) {
    Box(Modifier.fillMaxWidth().height(4.dp).clip(Capsule()).background(Palette.accentDim)) {
        Box(Modifier.fillMaxWidth(fraction.coerceIn(0f, 1f)).height(4.dp).background(runInk(status)))
    }
}

@Composable private fun Disclosure(title: String, open: Boolean, action: () -> Unit) {
    Row(Modifier.fillMaxWidth().plainButton(action = action), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s8)) {
        Text(title, Modifier.weight(1f), style = Type.callout, color = Palette.secondary, maxLines = 2, overflow = TextOverflow.Ellipsis)
        Symbol("chevron.right", modifier = Modifier.rotate(if (open) 90f else 0f), size = 12.dp, tint = Palette.tertiary)
    }
}

@Composable private fun Quote(text: String) {
    Text(text, Modifier.fillMaxWidth().clip(RoundedRectangle(Radius.m)).background(Palette.background).padding(Space.s12), style = Type.callout, color = Palette.text)
}

@Composable private fun runInk(status: String): Color = when (status) {
    "done" -> Palette.secondary
    "failed" -> Palette.danger
    "approval" -> Palette.attention
    "running", "stopping" -> Palette.accent
    else -> Palette.secondary
}

@Composable private fun outputCue(step: WorkflowStep, open: Boolean): String {
    val verb = tr(if (open) "Hide output" else "Show output")
    val started = step.startedAt
    val ended = step.endedAt
    if (open || started == null || ended == null) return verb
    return "$verb · ${appFormat().dateTime(ended)} · ${workflowDuration(started, ended)}"
}

@Composable private fun StepActivity(store: AppStore, id: String, status: String) {
    var open by remember(id) { mutableStateOf(false) }
    IconButton(if (open) "Show less" else "Activity", if (open) "chevron.up" else "text.bubble") { open = !open }
    if (!open) return
    var cursor by remember(id) { mutableStateOf<Long?>(null) }
    var page by remember(id) { mutableStateOf<Pair<String, Long?>?>(null) }
    var error by remember(id) { mutableStateOf<String?>(null) }
    var firstRead by remember(id) { mutableStateOf(true) }
    LaunchedEffect(id, status, cursor) {
        try {
            do {
                val opened = firstRead
                firstRead = false
                val loaded = store.workflowLog(id, cursor, opened)
                ensureActive()
                page = loaded
                error = null
                if (status != "running" || cursor != null) break
                delay(3000)
            } while (true)
        } catch (cancelled: CancellationException) { throw cancelled }
        catch (failure: Exception) { error = failure.message }
    }
    error?.let { Text(tr(it), style = Type.caption, color = Palette.danger) }
    page?.let { (text, before) ->
        if (before != null) IconButton("Load earlier messages", "arrow.up") { cursor = before }
        Quote(if (text.isEmpty()) tr("No messages yet.") else text)
    }
}
