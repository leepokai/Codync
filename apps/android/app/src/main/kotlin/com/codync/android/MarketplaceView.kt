package com.codync.android

import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInHorizontally
import androidx.compose.animation.slideOutHorizontally
import androidx.compose.animation.togetherWith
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
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.material3.Text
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
import androidx.compose.ui.unit.dp
import androidx.compose.ui.text.style.TextOverflow
import com.codync.android.core.AgentBackend
import com.codync.android.core.MarketConnector
import com.codync.android.core.MarketSkill
import com.codync.android.core.latest
import com.codync.android.core.visibleMarketplaceAgents
import com.codync.android.design.*
import com.kyant.shapes.Capsule
import com.kyant.shapes.RoundedRectangle
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch

/**
 * Extensions (iOS `MarketplaceView`): Agents, Login profiles, Connectors and Skills, one at a time, each a lazy list; the connectors
 * load more from the registry as their end comes into view. Installing happens on the computer; each bot turns
 * connectors and skills on in its settings.
 */
@Composable internal fun MarketplaceView(state: AppState, store: AppStore) {
    var showInstalled by remember { mutableStateOf(false) }
    // Out here, as on iOS: the page leaves composition while Installed shows, and comes back on the same section and search.
    val search = remember { mutableStateOf("") }
    val section = remember { mutableStateOf(ExtensionSection.Agents) }
    AnimatedContent(showInstalled, transitionSpec = {
        (slideInHorizontally(Motion.layoutOffset) { if (targetState) it else -it } + fadeIn(Motion.fade())) togetherWith
            (slideOutHorizontally(Motion.layoutOffset) { if (targetState) -it else it } + fadeOut(Motion.fade()))
    }, label = "Extensions") { installed ->
        if (installed) InstalledView(state, store) { showInstalled = false } else MarketplacePage(state, store, search, section) { showInstalled = true }
    }
}

@Composable private fun MarketplacePage(state: AppState, store: AppStore, searchState: MutableState<String>, sectionState: MutableState<ExtensionSection>,
    showInstalled: () -> Unit) {
    val dismiss = LocalDismissModal.current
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
    /// Disabled and not installed agents stay hidden until the explicit switch reveals them, including during search.
    var showDisabled by remember { mutableStateOf(false) }
    val context = androidx.compose.ui.platform.LocalContext.current
    var pinnedIds by remember(state.computer.id) { mutableStateOf(AgentPins.load(context, state.computer.id)) }
    fun togglePin(backend: AgentBackend) { pinnedIds = AgentPins.toggle(context, state.computer.id, backend.id) }
    var section by sectionState
    val query = search.trim()
    fun submit() { scope.launch { connectors.load(query) } }
    LaunchedEffect(Unit) { store.refreshPlugins(); store.refreshBackends() }
    LaunchedEffect(Unit) { connectors.load(query) }
    LaunchedEffect(Unit) {
        try { skills = store.marketSkills() }
        catch (cancelled: CancellationException) { throw cancelled }
        catch (failure: Exception) { error = failure.message ?: "Couldn't load skills." }
        finally { loadingSkills = false }
    }
    val backends = agentBackends(state)
    val allAgents = backends.filter { it.available || it.installed || it.curated }
    val disabledCount = allAgents.count { !(it.installed && it.isEnabled) }
    val agents = visibleMarketplaceAgents(allAgents, query, showDisabled)
    val shownSkills = if (query.isEmpty()) skills else skills.filter { it.name.contains(query, true) || it.description.contains(query, true) }
    val needsNode = backends.any { it.needsNode }
    val pinned = section == ExtensionSection.Connectors || section == ExtensionSection.Skills ||
        (section == ExtensionSection.Agents && (needsNode || disabledCount > 0 || state.setupNotices.isNotEmpty()))
    // Each section opens at its top.
    val listState = remember(section) { LazyListState() }
    @Composable fun Pins() {
        if (section == ExtensionSection.Agents) SetupNotices(state, store) { b ->
            if (b != null) { agent = AgentTarget(b, opensInstall = true) } else { addingNode = true }
        }
        if (section == ExtensionSection.Agents && needsNode) NodeNotice(state) { addingNode = true }
        if (section == ExtensionSection.Agents && disabledCount > 0) {
            SwitchRow("Show disabled and not installed agents", null, showDisabled, { showDisabled = it })
        }
        if (section == ExtensionSection.Connectors) MarketRow("Custom connector", "Any MCP server: a command or a URL", added = false, addLabel = "New",
            icon = { TileIcon("point.3.connected.trianglepath.dotted") }) { addingConnector = true }
        if (section == ExtensionSection.Skills) MarketRow("Your own skill", "Write instructions a bot can follow", added = false, addLabel = "New",
            icon = { TileIcon("square.and.pencil") }) { writingSkill = true }
    }
    @Composable fun AgentRow(row: List<AgentBackend>) {
        Row(Modifier.padding(bottom = Space.s6), horizontalArrangement = Arrangement.spacedBy(Space.s10)) {
            for (backend in row) AgentCard(backend, state.agentSetups.latest("install", backend.id), Modifier.weight(1f),
                pinned = backend.id in pinnedIds, onPin = { togglePin(backend) }) { agent = AgentTarget(backend) }
            if (row.size == 1) Spacer(Modifier.weight(1f))
        }
    }

    /** The open section's list as lazy items, two agent tiles to a row, so a long list composes only the rows near view. */
    fun LazyListScope.lists() {
        when (section) {
            ExtensionSection.Agents -> if (agents.isEmpty()) item {
                Text(if (query.isEmpty()) tr("No agents yet.") else tr("No agents match “{query}”.").replace("{query}", query), style = Type.body, color = Palette.secondary)
            } else {
                val pinnedAgents = pinnedIds.mapNotNull { id -> agents.firstOrNull { it.id == id } }
                if (pinnedAgents.isNotEmpty()) item {
                    Column(verticalArrangement = Arrangement.spacedBy(Space.s6)) {
                        Text(tr("Pinned"), style = Type.subheadline.semibold, color = Palette.text)
                        for (row in pinnedAgents.chunked(2)) AgentRow(row)
                    }
                }
                items(agents.filter { it.id !in pinnedIds }.chunked(2)) { row -> AgentRow(row) }
            }
            // One item: each agent's card keeps its state (a browser sign-in under way) while the list scrolls.
            ExtensionSection.Logins -> item {
                val shown = allAgents.filter { it.loginProfiles != null }
                if (shown.isEmpty()) Text(if (query.isEmpty()) tr("No agent here takes login profiles yet.") else tr("No agents match “{query}”.").replace("{query}", query),
                    style = Type.body, color = Palette.secondary)
                else Column(verticalArrangement = Arrangement.spacedBy(Space.s24)) {
                    Text(tr("A bot picks its login profile under Agent in its settings. Bots that pick none use the default one."), style = Type.footnote, color = Palette.secondary)
                    for (backend in shown) key(backend.id) { AgentLogins(backend, state, store, openSetup = { agent = AgentTarget(backend) }) }
                }
            }
            ExtensionSection.Connectors -> when {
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
            ExtensionSection.Skills -> if (loadingSkills) item { SkeletonRows() }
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
    Box(Modifier.fillMaxSize().background(Palette.background)) {
        BoxWithConstraints(Modifier.fillMaxSize()) {
            val wide = maxWidth >= 760.dp
            val side = if (wide) Space.s32 else Space.s20
            Column(Modifier.fillMaxSize().padding(vertical = Space.s20), verticalArrangement = Arrangement.spacedBy(Space.s20)) {
                Header(state, Modifier.padding(horizontal = side), showInstalled) { showCredentials = true }
                SearchBox(search, { search = it }, Modifier.padding(horizontal = side), ::submit) { search = ""; submit() }
                if (wide) Row(Modifier.weight(1f).padding(horizontal = side), horizontalArrangement = Arrangement.spacedBy(Space.s20)) {
                    ExtensionRail(section) { section = it }
                    Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(Space.s12)) {
                        SourceLine()
                        Pins()
                        ScrollEdges(listState, Modifier.weight(1f)) {
                            LazyColumn(Modifier.fillMaxSize(), listState, verticalArrangement = Arrangement.spacedBy(Space.s4)) { lists() }
                        }
                        Foot()
                    }
                } else ScrollEdges(listState, Modifier.weight(1f)) { LazyColumn(Modifier.fillMaxSize(), listState, contentPadding = PaddingValues(horizontal = side), verticalArrangement = Arrangement.spacedBy(Space.s4)) {
                    item {
                        Column(Modifier.padding(bottom = Space.s12), verticalArrangement = Arrangement.spacedBy(Space.s8)) {
                            TabChoice(section, ExtensionSection.entries.map { it to it.title }, { section = it })
                            SourceLine()
                        }
                    }
                    if (pinned) item { Column(Modifier.padding(bottom = Space.s12), verticalArrangement = Arrangement.spacedBy(Space.s12)) { Pins() } }
                    lists()
                    item { Foot() }
                } }
            }
        }
        // The sheet's own close, over the page.
        Box(Modifier.align(Alignment.TopEnd).padding(Space.s8)) { IconButton("Close", "xmark", action = dismiss) }
    }
    CodyncSheet(viewingConnector, { viewingConnector = null }) { ConnectorDetailSheet(it, state, store, ConnectorFrom.Extensions) { submit() } }
    CodyncSheet(showCredentials, { showCredentials = false }) { CredentialsView(state, store) }
    CodyncSheet(addingConnector, { addingConnector = false }) { CustomConnectorSheet(state, store) }
    CodyncSheet(viewingSkill, { viewingSkill = null }) { SkillSheet(it, state, store) }
    CodyncSheet(writingSkill, { writingSkill = false }) { NewSkillSheet(store) }
    CodyncSheet(agent, { agent = null; pinnedIds = AgentPins.load(context, state.computer.id) }) { AgentSheet(it.backend, state, store, opensInstall = it.opensInstall) }
    CodyncSheet(addingNode, { addingNode = false }) { InstallSheet(null, "node", state, store) { addingNode = false } }
}

/** The agent sheet Extensions shows; [opensInstall]: on its install's progress (a notice). */
private data class AgentTarget(val backend: AgentBackend, val opensInstall: Boolean = false)

/** The computer it all lives on, credentials beside the title, and the way to what's installed. */
@Composable private fun Header(state: AppState, modifier: Modifier, showInstalled: () -> Unit, showCredentials: () -> Unit) {
    val connectors = state.plugins?.connectors.orEmpty()
    val skills = state.plugins?.skills.orEmpty()
    val count = connectors.size + skills.size
    Column(modifier.padding(top = Space.s32), verticalArrangement = Arrangement.spacedBy(Space.s16)) {
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s10)) {
            ComputerBadge(state.hello?.text("device"), 32.dp, state.computer.color)
            Column(Modifier.weight(1f)) {
                Text(tr("Extensions"), style = Type.title2.semibold, color = Palette.text, maxLines = 1, overflow = TextOverflow.Ellipsis)
                Text(state.hostName, style = Type.subheadline, color = Palette.secondary, maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
            // Beside the title, in the room left of Close, so the list can fill the screen.
            SecondaryButton(showCredentials) {
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s8)) {
                    Symbol("lock.shield", size = 18.dp, tint = Palette.text)
                    Text(tr("Credentials"), maxLines = 1, overflow = TextOverflow.Ellipsis)
                }
            }
        }
        if (count > 0) Row(Modifier.plainButton(action = showInstalled), verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(Space.s8)) {
            Row(horizontalArrangement = Arrangement.spacedBy(-Space.s8)) {
                for (c in connectors.take(3)) ServiceLogo(null, c.name, c.registryName, 26.dp)
                repeat(minOf(skills.size, maxOf(0, 3 - connectors.size))) {
                    Box(Modifier.size(26.dp)) { SkillGlyph() }
                }
            }
            Column(verticalArrangement = Arrangement.spacedBy(Space.s2)) {
                Text(tr("{count} installed").replace("{count}", "$count"), style = Type.body, color = Palette.secondary)
                Text(tr("Connectors & skills"), style = Type.caption, color = Palette.secondary)
            }
            Symbol("chevron.right", size = 13.dp, tint = Palette.tertiary)
        }
    }
}

@Composable private fun SearchBox(text: String, onChange: (String) -> Unit, modifier: Modifier, submit: () -> Unit, clear: () -> Unit) {
    val clearSearch = tr("Clear search")
    // Search closes the keyboard, as Return does on iOS, so the results aren't left under it.
    val keyboard = LocalSoftwareKeyboardController.current
    Row(modifier.fillMaxWidth().height(38.dp).clip(Capsule()).background(Palette.bubbleAgent).padding(horizontal = Space.s14),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s10)) {
        Symbol("magnifyingglass", size = 18.dp, tint = Palette.secondary)
        PlainTextField(text, onChange, Modifier.weight(1f), "Search agents, connectors and skills", singleLine = true,
            imeAction = ImeAction.Search, actions = KeyboardActions(onSearch = { keyboard?.hide(); submit() }))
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
