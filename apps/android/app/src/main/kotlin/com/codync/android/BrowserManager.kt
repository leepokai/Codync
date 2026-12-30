package com.codync.android

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.Dp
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

@Composable internal fun BrowserManager(app: AccountContext, account: () -> Unit, states: List<AppState>, accounts: AccountStore, bottom: Dp) {
    var place by remember { mutableStateOf<BrowserPlace?>(null) }
    val chosen = place
    val host = states.firstOrNull { it.computer.id == chosen?.computer && it.actualConnection is LinkState.Ready }
    val store = host?.let { accounts.store(it.computer.id) }
    val row = chosen?.let { host?.openBrowser(it.conversation) }
    Column(Modifier.fillMaxSize().statusBarsPadding().padding(bottom = bottom)) {
        if (host != null && store != null && row != null) {
            BackHandler { place = null }
            Column(Modifier.padding(horizontal = Space.s16)) {
                key(chosen, row.instance) { BrowserInspector(host, store, row) { place = null } }
            }
        } else {
            val summary = connectionSummary(states)
            ListHeader(app, account, "Browser", TitleLine.Words(summary.filled(tr(summary.template))), searching = false,
                query = "", setQuery = {}, close = {}) {}
            Column(Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(Space.s16),
                verticalArrangement = Arrangement.spacedBy(Space.s12)) {
                if (states.isEmpty()) Text(tr("No computer yet"), style = Type.body, color = Palette.secondary)
                for (state in states) {
                    Text(state.hostName, style = Type.headline, color = Palette.text)
                    val browser = browserState(state.hello)
                    val note = when {
                        state.actualConnection !is LinkState.Ready -> "Offline"
                        browser?.supported != true || state.hello?.get("browser")?.jsonObject?.containsKey("open") != true -> "Unavailable"
                        browser.open.isEmpty() -> "No open browsers"
                        else -> null
                    }
                    if (state.actualConnection is LinkState.Ready && browser?.supported == true && note != "Unavailable") {
                        val failure = browser.failure
                        val percent = browser.downloading
                        Row(verticalAlignment = Alignment.CenterVertically) {
                            val status = when {
                                failure != null -> tr(failure)
                                percent != null -> fill(tr("Downloading the browser: {percent}%"), "percent" to "$percent")
                                else -> tr(if (browser.setup.state == "missing") "Not installed" else "Ready")
                            }
                            Text(status, Modifier.weight(1f), style = Type.footnote, color = if (failure == null) Palette.secondary else Palette.danger)
                            if (failure != null) IconButton("Try again", "arrow.clockwise") { accounts.store(state.computer.id)?.installBrowser() }
                        }
                    }
                    if (note != null) Text(tr(note), style = Type.body, color = Palette.secondary)
                    else for (item in browser?.open.orEmpty()) {
                        Column(Modifier.fillMaxWidth().plainButton { place = BrowserPlace(state.computer.id, item.botId) }.padding(vertical = Space.s8)) {
                            Text(state.titleForBrowser(item.botId) ?: tr("Thread"), style = Type.body, color = Palette.text)
                            Text(item.label(translator()), style = Type.subheadline, color = if (item.needsYou) Palette.attention else Palette.secondary)
                        }
                    }
                }
            }
        }
    }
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

@Composable private fun BrowserInspector(host: AppState, store: AppStore, row: BrowserState.Open, back: () -> Unit) {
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
    Row(verticalAlignment = Alignment.CenterVertically) {
        BackButton(back)
        Text(host.hostName, Modifier.weight(1f), style = Type.headline, color = Palette.text)
        BrowserStop(row.botId, store)
        IconButton("Refresh", "arrow.clockwise") { revision++ }
        IconButton("Watch", "eye") { watching = true }
    }
    Text(title, style = Type.headline, color = Palette.text)
    Text(row.label(translator()), style = Type.body, color = Palette.secondary)
    if (row.control == "elsewhere") Text(tr("In another conversation"), style = Type.callout, color = Palette.secondary)
    val snapshot = details
    when {
        failed -> Text(tr("Unavailable"), style = Type.body, color = Palette.secondary)
        snapshot == null -> Spinner()
        !snapshot.open -> Text(tr("The browser is closed."), style = Type.body, color = Palette.secondary)
        else -> {
            var selected by remember(snapshot.instance) { mutableStateOf(snapshot.tabs.firstOrNull()?.id) }
            Text("${tr("Idle")} · ${snapshot.inactiveSeconds}s", style = Type.callout, color = Palette.secondary)
            val target = snapshot.tabs.firstOrNull { it.id == selected } ?: snapshot.tabs.firstOrNull()
            if (target != null && snapshot.instance != null && snapshot.instance == row.instance) {
                IconButton("Close tab", "xmark", enabled = row.control == "bot") {
                    store.closeBrowserTab(row.botId, snapshot.instance, target.id) { selected = null; revision++ }
                }
            }
            Column(Modifier.verticalScroll(rememberScrollState())) {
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
    CodyncSheet(watching, { watching = false; revision++ }) { BrowserView(row.botId, title, store, watching = true) }
}
