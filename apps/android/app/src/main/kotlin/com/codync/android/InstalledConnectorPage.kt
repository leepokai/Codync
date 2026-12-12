package com.codync.android

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.codync.android.core.ConnectorDetails
import com.codync.android.core.InstalledConnector
import com.codync.android.core.fill
import com.codync.android.design.*
import java.io.IOException
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch

/**
 * An installed connector's page (iOS `InstalledConnectorPage`, desktop `InstalledConnectorPage`): whether it's connected
 * (Reconnect when its sign-in ended or its key was refused), how it was set up, the tools it lists, its last error, and
 * Remove. Opening it asks the computer for `connectorDetails`, which starts the connector to list its tools.
 */
@Composable internal fun InstalledConnectorPage(connector: InstalledConnector, state: AppState, store: AppStore) {
    val dismiss = LocalDismissModal.current
    val scope = rememberCoroutineScope()
    // The installed list's copy, so a sign-in or new keys show at once.
    val installed = state.plugins?.connectors?.firstOrNull { it.id == connector.id } ?: connector
    var details by remember(connector.id) { mutableStateOf<ConnectorDetails?>(null) }
    var loading by remember(connector.id) { mutableStateOf(true) }
    var load by remember(connector.id) { mutableIntStateOf(0) }
    var signingIn by remember { mutableStateOf(false) }
    var editingKeys by remember { mutableStateOf(false) }
    var removing by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    LaunchedEffect(connector.id, load) {
        loading = true
        try {
            val loaded = store.connectorDetails(connector.id)
            details = loaded
            // Its check may have just recorded a refused key: the library's row follows.
            if (loaded.needsReconnect != installed.needsReconnect) store.refreshPlugins()
        }
        catch (cancelled: CancellationException) { throw cancelled }
        catch (failure: Exception) { error = failure.message ?: "That didn't go through." }
        finally { loading = false }
    }
    fun reload() { error = null; store.refreshPlugins(); load++ }
    fun run(work: suspend () -> Unit) = scope.launch {
        error = null
        try { work() }
        catch (cancelled: CancellationException) { throw cancelled }
        catch (failure: Exception) { error = failure.message ?: "That didn't go through." }
    }
    val page = details ?: provisionalDetails(installed)
    val reconnect = Reconnect.of(page)
    fun runReconnect() {
        when (reconnect) {
            Reconnect.SignIn -> {
                signingIn = true
                run {
                    try { if (!store.signInConnector(connector.id)) throw IOException("Sign-in to ${installed.name} wasn't confirmed.") }
                    finally { signingIn = false }
                    reload()
                }
            }
            Reconnect.EnterKeys -> editingKeys = true
            Reconnect.CheckAgain -> reload()
        }
    }
    val health = ConnectionHealth.of(installed, details, loading)
    Column(Modifier.fillMaxSize().background(Palette.background)) {
        ModalHeader(installed.name)
        CardForm(Modifier.weight(1f)) {
            Hero(installed, page.description)
            ConnectionCard(health, if (health is ConnectionHealth.NeedsReconnect) reconnect else null, signingIn, error, ::runReconnect)
            CardSection("Setup") {
                for (line in setupLines(page)) row {
                    ValueRow(line.label, line.value, detail = line.detail)
                }
            }
            ToolsCard(details, loading)
            lastError(installed, details)?.let { text -> CardSection("Last error") { row { Text(text, style = Type.callout, color = Palette.secondary) } } }
            CardSection {
                row { RowLabel("Remove", "trash", Palette.danger, modifier = Modifier.plainButton { removing = true }) }
            }
        }
    }
    ConfirmationDialog(fill(tr("Remove {name}?"), "name" to installed.name), removing, { removing = false },
        "Bots lose this connector, and the keys saved for it are deleted.") {
        listOf(DialogAction("Remove", destructive = true) { run { store.removePlugin("removeConnector", connector.id); dismiss() } })
    }
    CodyncSheet(editingKeys, { editingKeys = false }) { ConnectorCredentialEditor(installed, store, saved = ::reload) }
}

/** The connector's logo and what it does, centered over the cards. */
@Composable private fun Hero(connector: InstalledConnector, description: String?) {
    Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp).padding(top = 4.dp), horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(8.dp)) {
        InstalledConnectorLogo(connector, 72.dp)
        description?.takeIf { it.isNotBlank() }?.let {
            Text(it, Modifier.widthIn(max = 400.dp), style = Type.body, color = Palette.secondary, textAlign = TextAlign.Center,
                maxLines = 4, overflow = TextOverflow.Ellipsis)
        }
    }
}

/** Whether bots can use it, in two lines, and Reconnect ([reconnect]: its kind, when it needs one). */
@Composable private fun ConnectionCard(health: ConnectionHealth, reconnect: Reconnect?, busy: Boolean, error: String?, action: () -> Unit) {
    val (head, detail) = health.lines
    CardSection("Connection") {
        row {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                    Text(tr(head), style = Type.body.medium, color = Palette.text)
                    detail?.let { Text(tr(it), style = Type.callout, color = Palette.secondary) }
                }
                when {
                    busy || health == ConnectionHealth.Checking -> Spinner()
                    reconnect != null -> PrimaryButton(reconnect.title, action = action)
                }
            }
        }
        error?.let { row { ErrorRow(it) } }
    }
}

/** The tools a fresh start of it listed: a spinner while it starts, then each with the start of its description. */
@Composable private fun ToolsCard(details: ConnectorDetails?, loading: Boolean) {
    val count = details?.toolCount?.takeUnless { loading }
    val title = count?.let { fill(tr("Tools ({count})"), "count" to "$it") } ?: "Tools"
    val tools = details?.tools.orEmpty()
    CardSection(title) {
        when {
            loading -> row {
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    Spinner()
                    Text(tr("Checking tools…"), style = Type.body, color = Palette.secondary)
                }
            }
            tools.isEmpty() -> row { Text(tr("No tools listed."), style = Type.body, color = Palette.secondary) }
            else -> for (tool in tools) row {
                Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
                    Text(tool.name, style = Type.body, color = Palette.text, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    if (tool.description.isNotBlank()) Text(tool.description, style = Type.caption, color = Palette.secondary, maxLines = 2,
                        overflow = TextOverflow.Ellipsis)
                }
            }
        }
    }
}
