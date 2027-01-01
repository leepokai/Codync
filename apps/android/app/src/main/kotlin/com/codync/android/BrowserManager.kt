package com.codync.android

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.codync.android.core.*
import com.codync.android.design.*
import kotlinx.coroutines.CancellationException
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.*

@Serializable private data class BrowserDetails(val open: Boolean, val instance: String? = null, val inactiveSeconds: Long? = null,
    val tabs: List<Tab> = emptyList()) {
    @Serializable data class Tab(val id: String, val site: String? = null)
}

private fun AppState.titleForBrowser(id: String): String? {
    for (bot in bots) {
        if (bot.id == id) return bot.name
        val task = bot.work.firstOrNull { it.thread == id } ?: continue
        return if (bot.plain) task.title else "${bot.name} · ${task.title}"
    }
    return null
}

private suspend fun AppStore.inspectBrowser(id: String): BrowserDetails =
    WireJson.decodeFromJsonElement(callHost("browserSession", buildJsonObject { put("botId", id) }))

private data class BrowserPlace(val computer: String, val conversation: String)

/**
 * Every computer's open browsers, a page of the More tab (iOS `BrowserManager`): a card for each computer, and over
 * them one browser's own page. [leave] goes back to the tab's cards.
 */
@Composable internal fun BrowserManager(states: List<AppState>, accounts: AccountStore, bottomInset: Dp, leave: () -> Unit) {
    var place by remember { mutableStateOf<BrowserPlace?>(null) }
    val back = { place = null }
    NavStack(listOfNotNull<Any>("list", place), key = { it.toString() }, pop = back) { page ->
        if (page is BrowserPlace) BrowserPage(page, states, accounts, bottomInset, back)
        else HeaderStage(bottomInset, {
            val summary = connectionSummary(states)
            ListHeader({ GlassBackButton(leave) }, tr("Browser"), TitleLine.Words(summary.filled(tr(summary.template))))
        }) { room ->
            if (states.isEmpty()) EmptyState("globe", "No computer yet", Modifier.fillMaxSize())
            else CardForm(padding = room) {
                for (state in states) BrowsersCard(state, { accounts.store(state.computer.id)?.installBrowser() }) { place = BrowserPlace(state.computer.id, it) }
            }
        }
    }
}

/** One computer's open browsers, and under them what its browser is ready for; [open] gets the conversation whose browser it is. */
@Composable private fun BrowsersCard(state: AppState, install: () -> Unit, open: (String) -> Unit) {
    val reached = state.connection is LinkState.Ready
    val browser = browserState(state.hello)?.takeIf { reached && it.supported && state.hello?.get("browser")?.jsonObject?.containsKey("open") == true }
    val failure = browser?.failure
    val percent = browser?.downloading
    val ready = when {
        browser == null || failure != null -> null
        percent != null -> fill(tr("Downloading the browser: {percent}%"), "percent" to "$percent")
        browser.setup.state == "missing" -> "Not installed"
        else -> "Ready"
    }
    CardSection(state.hostName, footer = ready) {
        if (browser == null) row { Text(tr(if (reached) "Unavailable" else "Offline"), color = Palette.secondary) }
        if (failure != null) row {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(tr(failure), Modifier.weight(1f), color = Palette.danger)
                IconButton("Try again", "arrow.clockwise", action = install)
            }
        }
        if (browser?.open?.isEmpty() == true) row { Text(tr("No open browsers"), color = Palette.secondary) }
        for (item in browser?.open.orEmpty()) row({ open(item.botId) }) { BrowserRow(state.titleForBrowser(item.botId) ?: tr("Thread"), item) }
    }
}

/** An open browser in its computer's card: whose it is, over the site it is on and who has it. */
@Composable private fun BrowserRow(title: String, browser: BrowserState.Open) {
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s12)) {
        Box(Modifier.width(26.dp), contentAlignment = Alignment.Center) { Symbol("globe", size = 20.dp, tint = Palette.text) }
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(Space.s2)) {
            Text(title, color = Palette.text)
            Text(browser.label(translator()), style = Type.footnote, color = if (browser.needsYou) Palette.attention else Palette.secondary)
        }
        Symbol("chevron.right", size = 13.dp, tint = Palette.tertiary)
    }
}

/** One open browser, and back to the list once it is closed or its computer can't be reached. */
@Composable private fun BrowserPage(place: BrowserPlace, states: List<AppState>, accounts: AccountStore, bottomInset: Dp, back: () -> Unit) {
    val open = states.firstOrNull { it.computer.id == place.computer && it.connection is LinkState.Ready }
        ?.let { host -> host.openBrowser(place.conversation)?.let { host to it } }
    LaunchedEffect(open == null) { if (open == null) back() }
    val store = accounts.store(place.computer)
    // While it slides away it still says what it was about.
    val (host, row) = lastOf(open) ?: return
    if (store != null) key(row.instance) { BrowserInspector(host, store, row, bottomInset, back) }
}

@Composable internal fun BrowserStop(id: String, store: AppStore) {
    val host by store.state.collectAsState()
    var targets by remember(id) { mutableStateOf<List<BrowserState.Open>>(emptyList()) }
    IconButton("Close the browser", "power", enabled = host.actualConnection is LinkState.Ready) {
        val current = host.openBrowser(id) ?: return@IconButton
        targets = if (current.ownerId == null) listOf(current) else browserState(host.hello)?.open.orEmpty().filter { it.ownerId == current.ownerId }
    }
    val snapshot = targets
    val fallback = tr("Thread")
    ConfirmationDialog("Close all tabs?", snapshot.isNotEmpty(), { targets = emptyList() },
        snapshot.joinToString(" · ") { host.titleForBrowser(it.botId) ?: fallback }) {
        listOf(DialogAction("Close all tabs", destructive = true) { store.stopBrowser(id, snapshot) })
    }
}

@Composable private fun BrowserInspector(host: AppState, store: AppStore, row: BrowserState.Open, bottomInset: Dp, back: () -> Unit) {
    var revision by remember { mutableIntStateOf(0) }
    var watching by remember { mutableStateOf(false) }
    var details by remember { mutableStateOf<BrowserDetails?>(null) }
    var failed by remember { mutableStateOf(false) }
    val title = host.titleForBrowser(row.botId) ?: tr("Thread")
    LaunchedEffect(store, row, revision) {
        failed = false
        try {
            details = store.inspectBrowser(row.botId)
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (_: Exception) {
            failed = true
        }
    }
    Column(Modifier.fillMaxSize().background(Palette.background).statusBarsPadding()) {
        ScreenHeader({ BackButton(back) }, {
            Column(horizontalAlignment = Alignment.CenterHorizontally) {
                Text(title, style = Type.body.semibold, color = Palette.text, textAlign = TextAlign.Center, maxLines = 3)
                Text(host.hostName, style = Type.caption, color = Palette.secondary, maxLines = 1)
            }
        }) {
            BrowserStop(row.botId, store)
            IconButton("Refresh", "arrow.clockwise") { revision++ }
            IconButton("Watch", "eye") { watching = true }
        }
        Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(start = Space.s20, end = Space.s20, top = Space.s8, bottom = bottomInset),
            verticalArrangement = Arrangement.spacedBy(Space.s12)) { BrowserTabs(store, row, details, failed) { revision++ } }
    }
    CodyncSheet(watching, { watching = false; revision++ }) { BrowserView(row.botId, title, store, watching = true) }
}

/** Who has the browser and its tabs, one of them picked to close; [snapshot] is null until the computer answers. */
@Composable private fun BrowserTabs(store: AppStore, row: BrowserState.Open, snapshot: BrowserDetails?, failed: Boolean, refresh: () -> Unit) {
    Text(row.label(translator()), style = Type.body, color = Palette.secondary)
    if (row.control == "elsewhere") Text(tr("In another conversation"), style = Type.callout, color = Palette.secondary)
    when {
        failed -> Text(tr("Unavailable"), style = Type.body, color = Palette.secondary)
        snapshot == null -> Spinner()
        !snapshot.open -> Text(tr("The browser is closed."), style = Type.body, color = Palette.secondary)
        else -> {
            var selected by remember(snapshot.instance) { mutableStateOf(snapshot.tabs.firstOrNull()?.id) }
            snapshot.inactiveSeconds?.let { Text("${tr("Idle")} · ${it}s", style = Type.callout, color = Palette.secondary) }
            val target = snapshot.tabs.firstOrNull { it.id == selected } ?: snapshot.tabs.firstOrNull()
            if (target != null && snapshot.instance != null && snapshot.instance == row.instance) {
                IconButton("Close tab", "xmark", enabled = row.control == "bot") {
                    store.closeBrowserTab(row.botId, snapshot.instance, target.id) { selected = null; refresh() }
                }
            }
            Column {
                snapshot.tabs.forEachIndexed { index, tab ->
                    Row(Modifier.fillMaxWidth().plainButton { selected = tab.id }.padding(vertical = Space.s12)) {
                        Text("${index + 1} · ${tab.site ?: tr("Blank page")}", Modifier.weight(1f), style = Type.body, color = Palette.text)
                        if (index == 0) Text(tr("Current"), style = Type.callout, color = Palette.secondary)
                        if (target?.id == tab.id) Symbol("checkmark", size = Space.s16, tint = Palette.text)
                    }
                }
            }
        }
    }
}
