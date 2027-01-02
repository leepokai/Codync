package com.codync.android

import androidx.compose.foundation.background
import androidx.compose.foundation.interaction.DragInteraction
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import com.codync.android.core.AgentBackend
import com.codync.android.core.LinkState
import com.codync.android.core.MarketConnector
import com.codync.android.core.WorkflowSummary
import com.codync.android.core.latest
import com.codync.android.core.marketAgents
import com.codync.android.core.marketStatus
import com.codync.android.core.matching
import com.codync.android.core.workflowMatches
import com.codync.android.design.*
import com.kyant.shapes.RoundedRectangle

/**
 * What the More tab's search finds on one computer (iOS `MoreResults`): its workflows, then the agents,
 * skills and connectors to add. The connectors stand last, since the registry only answers once typing pauses. A row opens what
 * its own list would.
 * [closing] hears what to record if the search is closed now, nothing opened from it, [opened] what kind of thing a tap opened;
 * [openWorkflow] opens a workflow's page.
 */
@Composable internal fun MoreResults(query: String, state: AppState, store: AppStore, room: PaddingValues, closing: (AnalyticsEvent.MoreSearched) -> Unit,
    opened: (MoreSearch) -> Unit, openWorkflow: (WorkflowSummary) -> Unit) {
    val answers = remember(store) { MoreAnswers(store.connectorCatalog()) { store.marketSkills() } }
    // Counts the taps on Try again.
    var attempt by remember { mutableIntStateOf(0) }
    var agent by remember { mutableStateOf<AgentBackend?>(null) }
    var skill by remember { mutableStateOf<SkillRef?>(null) }
    var connector by remember { mutableStateOf<MarketConnector?>(null) }
    val online = state.connection is LinkState.Ready
    LaunchedEffect(online, attempt) { answers.loadSkills() }
    LaunchedEffect(query, online, attempt) { answers.search(query) }
    val workflows = workflowMatches(state.workflows, query)
    val agents = remember(state.hello) { agentBackends(state) }.marketAgents(query)
    val skills = answers.skills.matching(query)
    val connectors = answers.connectors(query)
    val anything = workflows.isNotEmpty() || agents.isNotEmpty() || skills.isNotEmpty() || connectors.isNotEmpty()
    val closed = answers.closing(query, anything, online)
    SideEffect { closing(closed) }
    val list = rememberLazyListState()
    val focus = LocalFocusManager.current
    // A finger that moves the list puts the keyboard away.
    LaunchedEffect(list) { list.interactionSource.interactions.collect { if (it is DragInteraction.Start) focus.clearFocus() } }
    ReturnsToStart { list.animateScrollToItem(0) }
    LazyColumn(Modifier.fillMaxSize(), list, room) {
        section("Workflows", workflows) {
            WorkflowSummaryLine(it, Modifier.plainButton { opened(MoreSearch.Workflow); openWorkflow(it) }.padding(vertical = Space.s8))
        }
        section("Agents", agents) {
            ResultRow(it.name, tr(it.marketStatus(state.agentSetups.latest("install", it.id))), { opened(MoreSearch.Agent); agent = it }, own = true) {
                AgentIcon(it.registry ?: it.id, 18.dp)
            }
        }
        section("Skills", skills) {
            ResultRow(it.name, it.description, { opened(MoreSearch.Skill); skill = SkillRef(it) }) { Symbol("book.pages", size = 16.dp, tint = Palette.text) }
        }
        section("Connectors", connectors) {
            ResultRow(it.title, it.description ?: it.name, { opened(MoreSearch.Connector); connector = it }) { ServiceLogo(it.website, it.title, it.name, 32.dp) }
        }
        item { ResultsEnd(answers, query, anything) { attempt++ } }
    }
    CodyncSheet(agent, { agent = null }) { AgentSheet(it, state, store) }
    CodyncSheet(skill, { skill = null }) { SkillSheet(it, state, store) }
    CodyncSheet(connector, { connector = null }) { ConnectorDetailSheet(it, state, store, ConnectorFrom.Search) }
}

/** Under the results: what is still asked, what couldn't be answered, the registry's next page, or that there is nothing. */
@Composable private fun ResultsEnd(answers: MoreAnswers, query: String, anything: Boolean, again: () -> Unit) {
    if (answers.waitsFor(query)) return Box(Modifier.fillMaxWidth().padding(vertical = Space.s16), contentAlignment = Alignment.Center) { Spinner() }
    val error = answers.error
    val next = answers.next
    Column {
        if (error != null) Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s8)) {
            Text(tr(error), Modifier.weight(1f), style = Type.footnote, color = Palette.danger)
            IconButton("Try again", "arrow.clockwise", action = again)
        }
        when {
            // A page that fails says so above, with its Try again.
            next != null -> LoadMoreRow(next, failed = false) { answers.loadMore() }
            !anything && error == null -> EmptyState("magnifyingglass", "No results", Modifier.fillMaxWidth().padding(vertical = Space.s24))
        }
    }
}

/** What was [found] of one kind, under its [title]; nothing at all without any. */
private fun <T> LazyListScope.section(title: String, found: List<T>, row: @Composable (T) -> Unit) {
    if (found.isEmpty()) return
    item { Text(tr(title), Modifier.padding(bottom = Space.s4).semantics { heading() }, style = Type.footnote.semibold, color = Palette.tertiary) }
    items(found) { row(it) }
    item { Spacer(Modifier.height(Space.s16)) }
}

/** An agent, a skill or a connector: its [icon] on a tile, its name and a line about it. [own]: that line is the app's own words, which take the lines they need. */
@Composable private fun ResultRow(name: String, detail: String, open: () -> Unit, own: Boolean = false, icon: @Composable () -> Unit) {
    Row(Modifier.fillMaxWidth().plainButton(action = open).padding(vertical = Space.s8), verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Space.s12)) {
        Box(Modifier.size(32.dp).background(Palette.surface, RoundedRectangle(Radius.tile(32.dp))), contentAlignment = Alignment.Center) { icon() }
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(Space.s2)) {
            Text(name, style = Type.body.medium, color = Palette.text, maxLines = 1)
            Text(detail, style = Type.footnote, color = Palette.secondary, maxLines = if (own) Int.MAX_VALUE else 1)
        }
    }
}
