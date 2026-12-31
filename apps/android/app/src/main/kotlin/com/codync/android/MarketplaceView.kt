package com.codync.android

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.MutableState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.codync.android.core.AgentBackend
import com.codync.android.core.MarketConnector
import com.codync.android.core.MarketSkill
import com.codync.android.core.latest
import com.codync.android.design.*
import com.kyant.shapes.Capsule
import com.kyant.shapes.RoundedRectangle
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch

/**
 * Marketplace, a page of the Extensions tab (iOS `MarketplaceView`): what the computer has and its credentials, then Agents, Login
 * profiles, Connectors and Skills, one at a time, each a lazy list; the connectors load more from the registry as their end comes
 * into view. Installing happens on the computer; each bot turns connectors and skills on in its settings.
 */
@Composable internal fun MarketplaceView(state: AppState, store: AppStore, bottomInset: Dp, header: @Composable () -> Unit) {
    var showInstalled by remember { mutableStateOf(false) }
    // Out here, as on iOS: the page leaves composition while Installed shows, and comes back on the same section and search.
    val search = remember { mutableStateOf("") }
    val section = remember { mutableStateOf(MarketplaceSection.Agents) }
    val back = { showInstalled = false }
    NavStack(listOfNotNull("page", "installed".takeIf { showInstalled }), key = { it }, pop = back) { page ->
        if (page == "installed") InstalledView(state, store, bottomInset, back)
        else HeaderStage(bottomInset, header) { room -> MarketplacePage(state, store, search, section, room) { showInstalled = true } }
    }
}

@Composable private fun MarketplacePage(state: AppState, store: AppStore, searchState: MutableState<String>, sectionState: MutableState<MarketplaceSection>,
    room: PaddingValues, showInstalled: () -> Unit) {
    val scope = rememberCoroutineScope()
    var search by searchState
    val connectors = remember(store) {
        ConnectorCatalog<MarketConnector>({ it.name }) { search, cursor -> store.marketConnectors(search, cursor).let { it.items to it.nextCursor } }
    }
    var skills by remember { mutableStateOf(emptyList<MarketSkill>()) }
    var loadingSkills by remember { mutableStateOf(true) }
    var error by remember { mutableStateOf<String?>(null) }
    var viewingConnector by remember { mutableStateOf<MarketConnector?>(null) }
    var busySkill by remember { mutableStateOf<String?>(null) }
    var addingConnector by remember { mutableStateOf(false) }
    var writingSkill by remember { mutableStateOf(false) }
    var viewingSkill by remember { mutableStateOf<SkillRef?>(null) }
    var agent by remember { mutableStateOf<AgentTarget?>(null) }
    var addingNode by remember { mutableStateOf(false) }
    var showCredentials by remember { mutableStateOf(false) }
    var section by sectionState
    val query = search.trim()
    fun submit() { scope.launch { connectors.load(query) } }
    LaunchedEffect(Unit) { store.refreshPlugins(quiet = true); store.refreshBackends(quiet = true) }
    LaunchedEffect(Unit) { connectors.load(query) }
    LaunchedEffect(Unit) {
        try { skills = store.marketSkills() }
        catch (cancelled: CancellationException) { throw cancelled }
        catch (failure: Exception) { error = failure.message ?: "Couldn't load skills." }
        finally { loadingSkills = false }
    }
    val backends = agentBackends(state)
    val agents = backends.filter { it.available || it.installed || it.curated }.filter { query.isEmpty() || it.name.contains(query, ignoreCase = true) }
    val shownSkills = if (query.isEmpty()) skills else skills.filter { it.name.contains(query, true) || it.description.contains(query, true) }
    val needsNode = backends.any { it.needsNode }
    val pinned = section == MarketplaceSection.Connectors || section == MarketplaceSection.Skills ||
        (section == MarketplaceSection.Agents && (needsNode || state.setupNotices.isNotEmpty()))
    @Composable fun Pins() {
        if (section == MarketplaceSection.Agents) SetupNotices(state, store) { b ->
            if (b != null) { agent = AgentTarget(b, opensInstall = true) } else { addingNode = true }
        }
        if (section == MarketplaceSection.Agents && needsNode) NodeNotice(state) { addingNode = true }
        if (section == MarketplaceSection.Connectors) MarketRow("Custom connector", "Any MCP server: a command or a URL", added = false, addLabel = "New", own = true,
            icon = { TileIcon("point.3.connected.trianglepath.dotted") }) { addingConnector = true }
        if (section == MarketplaceSection.Skills) MarketRow("Your own skill", "Write instructions a bot can follow", added = false, addLabel = "New", own = true,
            icon = { TileIcon("square.and.pencil") }) { writingSkill = true }
    }
    /** The open section's list as lazy items, two agent tiles to a row, so a long list composes only the rows near view. */
    fun LazyListScope.lists() {
        when (section) {
            MarketplaceSection.Agents -> if (agents.isEmpty()) item {
                Text(if (query.isEmpty()) tr("No agents yet.") else tr("No agents match “{query}”.").replace("{query}", query), style = Type.body, color = Palette.secondary)
            } else items(agents.chunked(2)) { row ->
                Row(Modifier.padding(bottom = Space.s6), horizontalArrangement = Arrangement.spacedBy(Space.s10)) {
                    for (backend in row) AgentCard(backend, state.agentSetups.latest("install", backend.id), Modifier.weight(1f)) { agent = AgentTarget(backend) }
                    if (row.size == 1) Spacer(Modifier.weight(1f))
                }
            }
            // One item: each agent's card keeps its state (a browser sign-in under way) while the list scrolls.
            MarketplaceSection.Logins -> item {
                val shown = agents.filter { it.loginProfiles != null && (it.installed || it.available) }
                if (shown.isEmpty()) Text(if (query.isEmpty()) tr("No agent here takes login profiles yet.") else tr("No agents match “{query}”.").replace("{query}", query),
                    style = Type.body, color = Palette.secondary)
                else Column(verticalArrangement = Arrangement.spacedBy(Space.s24)) {
                    Text(tr("A bot picks its login profile under Agent in its settings. Bots that pick none use the default one."), style = Type.footnote, color = Palette.secondary)
                    for (backend in shown) key(backend.id) { AgentLogins(backend, state, store, openSetup = { agent = AgentTarget(backend) }) }
                }
            }
            MarketplaceSection.Connectors -> when {
                connectors.loading -> item { SkeletonRows() }
                connectors.items.items.isEmpty() && !connectors.hasMore -> item {
                    Text(if (query.isEmpty()) tr("Couldn't load connectors.") else tr("No connectors match “{query}”.").replace("{query}", query), style = Type.body, color = Palette.secondary)
                }
                else -> {
                    val rows = connectors.items.items
                    items(rows, key = { it.name }) { c ->
                        val added = state.plugins?.hasConnector(c.name) == true
                        // Its page, where Connect is: neither the row nor its Add connects anything.
                        MarketRow(c.title, c.description ?: c.name, added, open = { viewingConnector = c },
                            icon = { ServiceLogo(c.website, c.title, c.name) }) { viewingConnector = c }
                    }
                    connectors.cursor?.let { cursor -> item { LoadMoreRow(cursor, connectors.error != null) { connectors.loadMore() } } }
                }
            }
            MarketplaceSection.Skills -> if (loadingSkills) item { SkeletonRows() }
            else if (query.isNotEmpty() && shownSkills.isEmpty()) item {
                Text(tr("No skills match “{query}”.").replace("{query}", query), style = Type.body, color = Palette.secondary)
            } else items(shownSkills, key = { it.source }) { s ->
                val added = state.plugins?.hasSkill(s) == true
                MarketRow(s.name, s.description, added, busy = busySkill == s.source,
                    open = { viewingSkill = SkillRef("catalog/${s.source}", s.name, s.description, s) }, icon = { SkillGlyph() }) {
                    busySkill = s.source
                    scope.launch {
                        try { store.installSkill(s.source) }
                        catch (cancelled: CancellationException) { throw cancelled }
                        catch (failure: Exception) { error = failure.message ?: "Couldn't add ${s.name}." }
                        finally { busySkill = null }
                    }
                }
            }
        }
    }
    @Composable fun SourceLine() {
        Text(tr(section.source).replace("{name}", state.hostName), style = Type.footnote, color = Palette.tertiary)
    }
    @Composable fun Foot() {
        (error ?: connectors.error)?.let { Text(tr(it), style = Type.footnote, color = Palette.danger) }
    }
    @Composable fun Top() {
        Here(state, showInstalled) { showCredentials = true }
        SearchBox(search, { search = it }, ::submit) { search = ""; submit() }
    }
    BoxWithConstraints(Modifier.fillMaxSize()) {
        // Over the keyboard: agents and skills are found while the search is typed.
        val page = Modifier.fillMaxSize().imePadding()
        // The sections stand beside their list where there is room for that, under the card and the search too.
        if (maxWidth >= 760.dp && maxHeight >= 600.dp) Column(page.padding(start = Space.s32, top = room.calculateTopPadding(), end = Space.s32),
            verticalArrangement = Arrangement.spacedBy(Space.s20)) {
            Top()
            Row(Modifier.weight(1f), horizontalArrangement = Arrangement.spacedBy(Space.s20)) {
                SectionRail(section) { section = it }
                Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(Space.s12)) {
                    SourceLine()
                    Pins()
                    // Each section opens at its top.
                    val listState = remember(section) { LazyListState() }
                    ScrollEdges(listState, Modifier.weight(1f)) {
                        LazyColumn(Modifier.fillMaxSize(), listState, PaddingValues(bottom = room.calculateBottomPadding()), verticalArrangement = Arrangement.spacedBy(Space.s4)) {
                            lists()
                            item { Foot() }
                        }
                    }
                }
            }
        } else LazyColumn(page, contentPadding = room, verticalArrangement = Arrangement.spacedBy(Space.s4)) {
            item {
                Column(Modifier.padding(bottom = Space.s12), verticalArrangement = Arrangement.spacedBy(Space.s20)) {
                    Top()
                    Column(verticalArrangement = Arrangement.spacedBy(Space.s8)) {
                        TabChoice(section, MarketplaceSection.entries.map { it to it.title }, { section = it })
                        SourceLine()
                    }
                }
            }
            if (pinned) item { Column(Modifier.padding(bottom = Space.s12), verticalArrangement = Arrangement.spacedBy(Space.s12)) { Pins() } }
            lists()
            item { Foot() }
        }
    }
    CodyncSheet(viewingConnector, { viewingConnector = null }) { ConnectorDetailSheet(it, state, store, ConnectorFrom.Extensions) { submit() } }
    CodyncSheet(showCredentials, { showCredentials = false }) { CredentialsView(state, store) }
    CodyncSheet(addingConnector, { addingConnector = false }) { CustomConnectorSheet(state, store) }
    CodyncSheet(viewingSkill, { viewingSkill = null }) { SkillSheet(it, state, store) }
    CodyncSheet(writingSkill, { writingSkill = false }) { NewSkillSheet(store) }
    CodyncSheet(agent, { agent = null }) { AgentSheet(it.backend, state, store, opensInstall = it.opensInstall) }
    CodyncSheet(addingNode, { addingNode = false }) { InstallSheet(null, "node", state, store) { addingNode = false } }
}

/** The agent sheet Marketplace shows; [opensInstall]: on its install's progress (a notice). */
private data class AgentTarget(val backend: AgentBackend, val opensInstall: Boolean = false)

/** What the computer has already, and the keys kept there. */
@Composable private fun Here(state: AppState, showInstalled: () -> Unit, showCredentials: () -> Unit) {
    val connectors = state.plugins?.connectors.orEmpty()
    val skills = state.plugins?.skills.orEmpty()
    val count = connectors.size + skills.size
    CardSection {
        if (count > 0) row(showInstalled) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s12)) {
                Row(horizontalArrangement = Arrangement.spacedBy(-Space.s8)) {
                    for (c in connectors.take(3)) ServiceLogo(null, c.name, c.registryName, 26.dp)
                    repeat(minOf(skills.size, maxOf(0, 3 - connectors.size))) {
                        Box(Modifier.size(26.dp)) { SkillGlyph() }
                    }
                }
                Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(Space.s2)) {
                    Text(tr("{count} installed").replace("{count}", "$count"), style = Type.body, color = Palette.text)
                    Text(tr("Connectors & skills"), style = Type.footnote, color = Palette.secondary)
                }
                Symbol("chevron.right", size = 13.dp, tint = Palette.tertiary)
            }
        }
        row(showCredentials) { RowLabel("Credentials", "lock.shield", chevron = true) }
    }
}

@Composable private fun SearchBox(text: String, onChange: (String) -> Unit, submit: () -> Unit, clear: () -> Unit) {
    val clearSearch = tr("Clear search")
    // Search closes the keyboard, as Return does on iOS, so the results aren't left under it.
    val keyboard = LocalSoftwareKeyboardController.current
    Row(Modifier.fillMaxWidth().height(38.dp).clip(Capsule()).background(Palette.bubbleAgent).padding(horizontal = Space.s14),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s10)) {
        Symbol("magnifyingglass", size = 18.dp, tint = Palette.secondary)
        PlainTextField(text, onChange, Modifier.weight(1f), "Search agents, connectors and skills", singleLine = true,
            keyboard = plainKeyboard(ImeAction.Search), actions = KeyboardActions(onSearch = { keyboard?.hide(); submit() }))
        if (text.isNotEmpty()) Box(Modifier.plainButton(action = clear).semantics { contentDescription = clearSearch }) {
            Symbol("xmark.circle.fill", size = 18.dp, tint = Palette.tertiary)
        }
    }
}

/** Above the agents while some of them run on Node.js and the computer has none: one place to add Codync's copy for all. */
@Composable private fun NodeNotice(state: AppState, add: () -> Unit) {
    Row(Modifier.fillMaxWidth().clip(RoundedRectangle(Radius.l)).background(Palette.surface)
        .padding(horizontal = Space.s14, vertical = Space.s12), horizontalArrangement = Arrangement.spacedBy(Space.s12)) {
        Symbol("shippingbox", Modifier.padding(top = Space.s2), size = 18.dp, tint = Palette.secondary)
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(Space.s10)) {
            Column(verticalArrangement = Arrangement.spacedBy(Space.s2)) {
                Text(tr("Node.js isn't on {name}").replace("{name}", state.hostName), style = Type.subheadline.semibold, color = Palette.text)
                Text(tr("Some agents need it to run. Codync can add a copy just for them."), style = Type.caption, color = Palette.secondary)
            }
            Text(tr("Add Node.js"), Modifier.clip(Capsule()).background(Palette.accentFill).plainButton(action = add).padding(horizontal = Space.s14, vertical = Space.s8),
                style = Type.subheadline.semibold, color = Palette.onAccent)
        }
    }
}
