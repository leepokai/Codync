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
import com.codync.android.core.MarketConnector
import com.codync.android.core.MarketSkill
import com.codync.android.core.WorkflowSummary
import com.codync.android.core.latest
import com.codync.android.core.marketAgents
import com.codync.android.core.marketStatus
import com.codync.android.core.matching
import com.codync.android.core.workflowMatches
import com.codync.android.design.*
import com.kyant.shapes.RoundedRectangle
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.delay

/**
 * What the Extensions tab's search finds on one computer (iOS `ExtensionResults`): its workflows, then the agents,
 * skills and connectors to add. The connectors stand last, since the registry only answers once typing pauses. A row opens what
 * its own list would.
 * [found] hears whether anything matches, [opened] what kind of thing a tap opened; [openWorkflow] opens a workflow's page.
 */
@Composable internal fun ExtensionResults(query: String, state: AppState, store: AppStore, room: PaddingValues, found: (Boolean) -> Unit,
    opened: (ExtensionSearch) -> Unit, openWorkflow: (WorkflowSummary) -> Unit) {
    val catalog = remember(store) { store.connectorCatalog() }
    // The words the registry answered for.
    var answered by remember { mutableStateOf<String?>(null) }
    var skills by remember { mutableStateOf(emptyList<MarketSkill>()) }
    var error by remember { mutableStateOf<String?>(null) }
    var agent by remember { mutableStateOf<AgentBackend?>(null) }
    var skill by remember { mutableStateOf<SkillRef?>(null) }
    var connector by remember { mutableStateOf<MarketConnector?>(null) }
    LaunchedEffect(Unit) {
        try { skills = store.marketSkills() }
        catch (cancelled: CancellationException) { throw cancelled }
        catch (failure: Exception) { error = failure.message ?: "Couldn't load skills." }
    }
    LaunchedEffect(query) {
        delay(300)
        catalog.load(query)
        answered = query
    }
    val workflows = workflowMatches(state.workflows, query)
    val agents = remember(state.hello) { agentBackends(state) }.marketAgents(query)
    val foundSkills = skills.matching(query)
    val connectors = catalog.items.items
    val anything = workflows.isNotEmpty() || agents.isNotEmpty() || foundSkills.isNotEmpty() || connectors.isNotEmpty()
    SideEffect { found(anything) }
    val list = rememberLazyListState()
    val focus = LocalFocusManager.current
    // A finger that moves the list puts the keyboard away.
    LaunchedEffect(list) { list.interactionSource.interactions.collect { if (it is DragInteraction.Start) focus.clearFocus() } }
    ReturnsToStart { list.animateScrollToItem(0) }
    LazyColumn(Modifier.fillMaxSize(), list, room) {
        section("Workflows", workflows) {
            WorkflowSummaryLine(it, Modifier.plainButton { opened(ExtensionSearch.Workflow); openWorkflow(it) }.padding(vertical = Space.s8))
        }
        section("Agents", agents) {
            ResultRow(it.name, tr(it.marketStatus(state.agentSetups.latest("install", it.id))), { opened(ExtensionSearch.Agent); agent = it }, own = true) {
                AgentIcon(it.registry ?: it.id, 18.dp)
            }
        }
        section("Skills", foundSkills) {
            ResultRow(it.name, it.description, { opened(ExtensionSearch.Skill); skill = SkillRef(it) }) { Symbol("book.pages", size = 16.dp, tint = Palette.text) }
        }
        section("Connectors", connectors) {
            ResultRow(it.title, it.description ?: it.name, { opened(ExtensionSearch.Connector); connector = it }) { ServiceLogo(it.website, it.title, it.name, 32.dp) }
        }
        item {
            val problem = error ?: catalog.error
            val next = catalog.cursor
            when {
                answered != query -> Box(Modifier.fillMaxWidth().padding(vertical = Space.s16), contentAlignment = Alignment.Center) { Spinner() }
                problem != null -> Text(tr(problem), style = Type.footnote, color = Palette.danger)
                next != null -> LoadMoreRow(next, failed = false) { catalog.loadMore() }
                !anything -> EmptyState("magnifyingglass", "No results", Modifier.fillMaxWidth().padding(vertical = Space.s24))
            }
        }
    }
    CodyncSheet(agent, { agent = null }) { AgentSheet(it, state, store) }
    CodyncSheet(skill, { skill = null }) { SkillSheet(it, state, store) }
    CodyncSheet(connector, { connector = null }) { ConnectorDetailSheet(it, state, store, ConnectorFrom.Search) }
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
