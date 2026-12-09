package com.codync.android

import android.text.format.DateUtils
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
    data class Loaded(val status: McpStatus) : McpLoad
}

/** The login the MCP card is read for: "" is the default login, else a login profile's id. */
@Composable internal fun AgentBackend.loginTitle(profile: String): String {
    if (profile.isEmpty()) return tr("Default login")
    val found = loginProfiles.orEmpty().firstOrNull { it.id == profile } ?: return profile
    val name = found.name ?: found.label ?: found.email ?: found.id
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
    val choices = listOf("" to backend.loginTitle("")) + backend.loginProfiles.orEmpty().map { it.id to backend.loginTitle(it.id) }
    CardSection("MCP servers", accessory = { ChoicePicker(profile, choices, pick, label = "Login") }) {
        when (load) {
            McpLoad.Loading -> row { McpSkeleton() }
            McpLoad.Failed -> row {
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text(tr("Couldn't load this login's connectors."), Modifier.weight(1f), style = Type.footnote, color = Palette.danger)
                    LinkButton("Refresh", style = Type.footnote, action = refresh)
                }
            }
            is McpLoad.Loaded -> {
                val status = load.status
                val title = if (backend.id == "codex") "This login's account · ChatGPT apps" else "This login's account"
                row { Text(tr(title), style = Type.caption.semibold, color = Palette.secondary) }
                val account = status.account
                when {
                    !signedIn -> row { Text(tr("Sign in to see this login's connectors"), style = Type.footnote, color = Palette.tertiary) }
                    account.isEmpty() -> row { Text(tr("No account connectors on this login"), style = Type.footnote, color = Palette.tertiary) }
                    else -> {
                        for (server in if (all) account else account.take(ACCOUNT_ROWS)) serverRow(server, revealed) { revealed = if (revealed == server.name) null else server.name }
                        if (!all && account.size > ACCOUNT_ROWS) row(onClick = { all = true }) {
                            Row(verticalAlignment = Alignment.CenterVertically) {
                                Text(tr("+ {count} more").replace("{count}", "${account.size - ACCOUNT_ROWS}"), Modifier.weight(1f), style = Type.footnote, color = Palette.secondary)
                                Symbol("chevron.right", size = 11.dp, tint = Palette.tertiary)
                            }
                        }
                    }
                }
                if (status.shared.isNotEmpty()) {
                    row { Text(tr("From shared setup"), style = Type.caption.semibold, color = Palette.secondary) }
                    for (server in status.shared) serverRow(server, revealed) { revealed = if (revealed == server.name) null else server.name }
                }
                row {
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        Text(tr("Checked {time}").replace("{time}", checkedAgo(status.checkedAt)) + " ·", style = Type.caption, color = Palette.tertiary)
                        LinkButton("Refresh", style = Type.caption, color = Palette.secondary, action = refresh)
                    }
                }
            }
        }
    }
}

private fun checkedAgo(at: Long): String =
    DateUtils.getRelativeTimeSpanString(at, System.currentTimeMillis(), DateUtils.MINUTE_IN_MILLIS).toString()

private fun com.codync.android.design.CardRows.serverRow(server: McpServer, revealed: String?, toggle: () -> Unit) {
    val failed = server.state == McpState.Failed && server.reason.isNotBlank()
    row(onClick = if (failed) toggle else null) {
        Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                Text(server.name, Modifier.weight(1f), style = Type.subheadline.semibold, color = Palette.text, maxLines = 1, overflow = TextOverflow.Ellipsis)
                val (label, color) = stateText(server.state)
                Text(tr(label), style = Type.footnote, color = color, maxLines = 1)
            }
            if (server.detail.isNotBlank()) Text(server.detail, style = Type.caption, color = Palette.secondary, maxLines = 1, overflow = TextOverflow.Ellipsis)
            if (failed && revealed == server.name) Text(server.reason, style = Type.caption, color = Palette.danger)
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
    Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(14.dp)) {
        repeat(3) { Box(Modifier.size(if (it == 1) 140.dp else 190.dp, 12.dp).clip(Capsule()).background(Palette.bubbleAgent)) }
    }
}

/**
 * Reads [backend]'s MCP servers for the login picked and draws the card, once the computer says it reads them ([supported]
 * gets that). A newer pick or refresh cancels the read before it, so a slow answer never lands over a later pick.
 */
@Composable internal fun AgentMcp(backend: AgentBackend, start: String, store: AppStore, online: Boolean, supported: (Boolean) -> Unit) {
    val state by store.state.collectAsState()
    var profile by remember(backend.id) { mutableStateOf(start) }
    var failed by remember(backend.id, profile) { mutableStateOf(false) }
    var round by remember(backend.id, profile) { mutableStateOf(0) }
    val cached = state.mcpStatus[modelListKey(backend.id, profile.ifEmpty { null })]
    LaunchedEffect(backend.id, profile, round, online) {
        if (!online) return@LaunchedEffect
        try {
            supported(store.agentMcp(backend.id, profile.ifEmpty { null }, refresh = round > 0).supported)
            failed = false
        } catch (failure: Exception) {
            if (failure is kotlinx.coroutines.CancellationException) throw failure
            failed = true
        }
    }
    if (cached?.supported == false) return
    // A failed read keeps what was shown; the failure line stands when there is nothing.
    val load = when {
        cached != null -> McpLoad.Loaded(cached)
        failed -> McpLoad.Failed
        else -> McpLoad.Loading
    }
    AgentMcpCard(backend, profile, { profile = it }, load, backend.signedInOn(profile)) { failed = false; round += 1 }
}
