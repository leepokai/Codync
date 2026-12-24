package com.codync.android

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.size
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.codync.android.core.AgentBackend
import com.codync.android.core.LoginProfileKind
import com.codync.android.design.*
import com.kyant.shapes.Capsule

/** What the MCP card shows while its read is on the way or has failed; a read that landed is the [McpStatus] itself. */
internal sealed interface McpLoad {
    data object Loading : McpLoad
    data object Failed : McpLoad
    data class Loaded(val status: McpStatus, val refreshing: Boolean = false, val refreshFailed: Boolean = false) : McpLoad
}

/** [picked], unless that login profile was removed from this agent. */
internal fun AgentBackend.effectiveLoginProfile(picked: String): String =
    if (picked.isEmpty() || loginProfiles.orEmpty().any { it.id == picked }) picked else ""

/** The login the MCP card is read for: "" is the default login, else a login profile's id. */
@Composable internal fun AgentBackend.loginTitle(profile: String): String {
    if (profile.isEmpty()) return defaultLoginProfile?.name ?: tr("Default login")
    val found = loginProfiles.orEmpty().firstOrNull { it.id == profile } ?: return tr("New login profile")
    val name = found.name ?: found.label ?: found.email ?: tr("New login profile")
    return if (found.kind == LoginProfileKind.ApiKey) "$name · ${tr("Shared setup only")}" else name
}

/** Whether the agent is signed in on that login, so its account connectors can be read (an API key profile is never asked). */
internal fun AgentBackend.signedInOn(profile: String): Boolean =
    if (profile.isEmpty()) signedIn != false else loginProfiles.orEmpty().firstOrNull { it.id == profile }?.let { it.signedIn || it.kind == LoginProfileKind.ApiKey } ?: true

private const val ACCOUNT_ROWS = 3

/**
 * A read-only card of the MCP servers one login brings (iOS `AgentMcpCard`): the login's account connectors, then the
 * computer's shared setup. State is text only, no dot: tertiary when fine, amber when it needs auth, red when it failed.
 */
@Composable internal fun AgentMcpCard(backend: AgentBackend, profile: String, pick: (String) -> Unit, load: McpLoad, signedIn: Boolean, refresh: () -> Unit) {
    var all by remember(backend.id, profile) { mutableStateOf(false) }
    var revealed by remember(backend.id, profile) { mutableStateOf<String?>(null) }
    val toggle: (String) -> Unit = { key -> revealed = if (revealed == key) null else key }
    val choices = listOf("" to backend.loginTitle("")) + backend.loginProfiles.orEmpty().map { it.id to backend.loginTitle(it.id) }
    CardSection("MCP servers", accessory = { ChoicePicker(profile, choices, pick, label = "Login profile") }) {
        when (load) {
            McpLoad.Loading -> row { McpSkeleton() }
            McpLoad.Failed -> row {
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s8)) {
                    Text(tr("Couldn't load this login's connectors."), Modifier.weight(1f), style = Type.footnote, color = Palette.danger)
                    LinkButton("Refresh", style = Type.footnote, action = refresh)
                }
            }
            is McpLoad.Loaded -> {
                accountRows(backend, load.status.account, signedIn, all, { all = !all }, revealed, toggle)
                sharedRows(load.status.shared, revealed, toggle)
                footerRow(load, refresh)
            }
        }
    }
}

private fun CardRows.accountRows(backend: AgentBackend, account: List<McpServer>, signedIn: Boolean, all: Boolean, toggleAll: () -> Unit,
    revealed: String?, toggle: (String) -> Unit) {
    val title = if (backend.id == "codex") "This login's account · ChatGPT apps" else "This login's account"
    row { Text(tr(title), style = Type.caption.semibold, color = Palette.secondary) }
    when {
        !signedIn -> row { Text(tr("Sign in to see this login's connectors"), style = Type.footnote, color = Palette.tertiary) }
        account.isEmpty() -> row { Text(tr("No account connectors on this login"), style = Type.footnote, color = Palette.tertiary) }
        else -> {
            for (server in if (all) account else account.take(ACCOUNT_ROWS)) serverRow(server, "account/${server.name}", revealed, toggle)
            if (account.size > ACCOUNT_ROWS) row(onClick = toggleAll) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    val label = if (all) tr("Show less") else tr("+ {count} more").replace("{count}", "${account.size - ACCOUNT_ROWS}")
                    Text(label, Modifier.weight(1f), style = Type.footnote, color = Palette.secondary)
                    Symbol("chevron.right", Modifier.rotate(if (all) 90f else 0f), size = 11.dp, tint = Palette.tertiary)
                }
            }
        }
    }
}

private fun CardRows.sharedRows(shared: List<McpServer>, revealed: String?, toggle: (String) -> Unit) {
    if (shared.isEmpty()) return
    row { Text(tr("From shared setup"), style = Type.caption.semibold, color = Palette.secondary) }
    for (server in shared) serverRow(server, "shared/${server.name}", revealed, toggle)
}

private fun CardRows.footerRow(load: McpLoad.Loaded, refresh: () -> Unit) {
    row {
        Column(verticalArrangement = Arrangement.spacedBy(Space.s4)) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s6)) {
                if (load.status.checkedAt > 0) {
                    Text(tr("Checked {time}").replace("{time}", relativeDate(load.status.checkedAt)) + " ·", style = Type.caption, color = Palette.tertiary)
                }
                if (load.refreshing) Spinner(12.dp) else LinkButton("Refresh", style = Type.caption, color = Palette.secondary, action = refresh)
            }
            if (load.refreshFailed) Text(tr("Couldn't load this login's connectors."), style = Type.caption, color = Palette.danger)
        }
    }
}

private fun CardRows.serverRow(server: McpServer, key: String, revealed: String?, toggle: (String) -> Unit) {
    val hasReason = server.reason.isNotBlank()
    row(onClick = if (hasReason) ({ toggle(key) }) else null) {
        Column(verticalArrangement = Arrangement.spacedBy(Space.s2)) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s10)) {
                Text(server.name, Modifier.weight(1f), style = Type.subheadline.semibold, color = Palette.text, maxLines = 1, overflow = TextOverflow.Ellipsis)
                val (label, color) = stateText(server.state)
                Text(tr(label), style = Type.footnote, color = color, maxLines = 1)
            }
            if (server.detail.isNotBlank()) Text(server.detail, style = Type.caption, color = Palette.secondary, maxLines = 1, overflow = TextOverflow.Ellipsis)
            if (hasReason && revealed == key) Text(tr(server.reason), style = Type.caption, color = Palette.secondary)
        }
    }
}

@Composable private fun stateText(state: McpState): Pair<String, Color> = when (state) {
    McpState.Connected -> "Connected" to Palette.tertiary
    McpState.NeedsAuth -> "Needs auth" to Palette.attention
    McpState.Failed -> "Failed" to Palette.danger
    McpState.Unchecked -> "Not checked" to Palette.tertiary
    McpState.Disabled -> "Disabled" to Palette.tertiary
}

@Composable private fun McpSkeleton() {
    Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(Space.s14)) {
        repeat(3) { Box(Modifier.size(if (it == 1) 140.dp else 190.dp, 12.dp).clip(Capsule()).background(Palette.bubbleAgent)) }
    }
}

/**
 * Reads [backend]'s MCP servers for the login picked and draws the card. A newer pick or refresh cancels the read
 * before it, so a slow answer never lands over a later pick.
 */
@Composable internal fun AgentMcp(backend: AgentBackend, start: String, store: AppStore, online: Boolean) {
    val state by store.state.collectAsState()
    var picked by remember(backend.id) { mutableStateOf(start) }
    val profile = backend.effectiveLoginProfile(picked)
    var failed by remember(backend.id, profile) { mutableStateOf(false) }
    var refreshing by remember(backend.id, profile) { mutableStateOf(false) }
    var round by remember(backend.id, profile) { mutableStateOf(0) }
    val cached = state.mcpStatus[modelListKey(backend.id, profile.ifEmpty { null })]
    LaunchedEffect(backend.id, profile, round, online) {
        if (!online) {
            failed = false
            refreshing = false
            return@LaunchedEffect
        }
        val isRefresh = round > 0
        refreshing = isRefresh
        try {
            store.agentMcp(backend.id, profile.ifEmpty { null }, refresh = isRefresh)
            failed = false
        } catch (failure: Exception) {
            if (failure is kotlinx.coroutines.CancellationException) throw failure
            failed = true
        } finally {
            refreshing = false
        }
    }
    // A failed read keeps what was shown; the failure line stands when there is nothing.
    val load = when {
        cached != null -> McpLoad.Loaded(cached, refreshing = refreshing, refreshFailed = failed)
        failed -> McpLoad.Failed
        else -> McpLoad.Loading
    }
    AgentMcpCard(backend, profile, { picked = it }, load, backend.signedInOn(profile)) { failed = false; round += 1 }
}
