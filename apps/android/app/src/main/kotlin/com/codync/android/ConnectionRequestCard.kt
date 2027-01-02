package com.codync.android

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.codync.android.core.AgentBackend
import com.codync.android.core.ComposioApp
import com.codync.android.core.ConnectionRequest
import com.codync.android.core.Entry
import com.codync.android.core.MarketConnector
import com.codync.android.core.WireJson
import com.codync.android.design.*
import com.kyant.shapes.RoundedRectangle
import java.io.IOException
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Job
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.launch
import kotlinx.serialization.json.decodeFromJsonElement

/**
 * A bot asking for a connection in the chat (iOS `ConnectionRequestCard`). Credentials go through
 * the setup API; only the request's state is a chat entry. Apps and registry connectors open their
 * sheets over the chat (`openApp` / `install`); an agent's sign-in opens its sheet here.
 */
@Composable internal fun ConnectionRequestCard(entry: Entry, state: AppState, store: AppStore,
    openApp: (String, ComposioApp) -> Unit, install: (String, MarketConnector) -> Unit) {
    val request = entry.data["connectionRequest"]?.let { runCatching { WireJson.decodeFromJsonElement<ConnectionRequest>(it) }.getOrNull() }
    if (request == null || request.botId != entry.botId && state.bots.none { it.id == request.botId }) {
        Text(tr("This connection request needs a newer app."), style = Type.body, color = Palette.secondary); return
    }
    val scope = rememberCoroutineScope()
    var value by remember(entry.id) { mutableStateOf("") }
    var username by remember(entry.id) { mutableStateOf("") }
    var busy by remember { mutableStateOf(false) }
    // Its sign-in waits for the browser: Connect opens the page again, for whoever came back without finishing.
    var signingIn by remember { mutableStateOf(false) }
    var running by remember { mutableStateOf<Job?>(null) }
    var error by remember { mutableStateOf<String?>(null) }
    var agent by remember { mutableStateOf<AgentBackend?>(null) }
    val pending = request.status == "pending"
    val folderTrust = request.kind == "folderTrust"
    fun connect() {
        val earlier = running
        running = scope.launch {
            earlier?.cancelAndJoin()
            busy = true; error = null
            try {
                when {
                    // The host completes the card and resends the messages once the sheet finds it signed in.
                    request.kind == "agent" -> agent = agentBackends(state).firstOrNull { it.id == request.backend }
                        ?: throw IOException("Open ${request.title} in Extensions to sign in.")
                    request.kind == "app" -> openApp(entry.id, ComposioApp(requireNotNull(request.toolkit), request.title))
                    request.kind == "login" -> { store.finishConnectionRequest(entry.id, value = value, username = username); value = "" }
                    request.kind == "secret" -> { store.finishConnectionRequest(entry.id, value = value); value = "" }
                    request.connectorId != null -> {
                        val id = requireNotNull(request.connectorId)
                        // The store finishes the request itself once a sign-in comes back.
                        if (store.installedConnectors().firstOrNull { it.id == id }?.connectSignsIn == true) {
                            signingIn = true
                            if (!store.signInConnector(id, entry.id)) throw IOException("Sign-in wasn't confirmed. Connect again to retry.")
                        } else store.finishConnectionRequest(entry.id, connectorId = id)
                    }
                    request.registryName != null -> install(entry.id, store.connectorInfo(requireNotNull(request.registryName)))
                }
            } catch (cancelled: CancellationException) { throw cancelled }
            catch (failure: Exception) { error = failure.message ?: "Connection wasn't confirmed. Check its setup and try again." }
            finally { busy = false; signingIn = false }
        }
    }
    fun answerTrust(trust: Boolean) {
        busy = true; error = null
        scope.launch {
            try { store.answerFolderTrust(entry.id, trust) }
            catch (cancelled: CancellationException) { throw cancelled }
            catch (failure: Exception) { error = failure.message ?: "The answer didn't reach the computer. Try again." }
            finally { busy = false }
        }
    }
    // A card, not a banner: full width on a phone, capped on wider screens; no fill, so each field gets one.
    Column(Modifier.testTag("connection:${entry.id}").widthIn(max = 400.dp).fillMaxWidth().border(1.dp, Palette.border, RoundedRectangle(Radius.xl))
        .padding(horizontal = Space.s16, vertical = Space.s14), verticalArrangement = Arrangement.spacedBy(Space.s12)) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s14)) {
            RequestLogo(request, state)
            WordsRow(Modifier.weight(1f), gap = Space.s14, words = {
                Text(request.title, style = Type.body.semibold, color = Palette.text, maxLines = 1, overflow = TextOverflow.Ellipsis)
                // An agent's sign-in and a folder's trust are the computer's own cards; on another the bot says why it
                // asks. A folder trust card's text names the folder and what trusting it loads: never cut.
                if (entry.text.isNotBlank()) Text(if (folderTrust || request.kind == "agent") tr(entry.text) else entry.text, style = Type.subheadline, color = Palette.secondary,
                    maxLines = if (folderTrust) Int.MAX_VALUE else 2, overflow = TextOverflow.Ellipsis)
            }) {
                // A pending folder trust card answers in its own row below.
                if (pending && !folderTrust) Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s6)) {
                    if (busy) Spinner()
                    PrimaryButton(tr(when (request.kind) { "agent" -> "Sign in"; "login" -> "Save"; else -> "Connect" }),
                        enabled = (!busy || signingIn) && request.canConnect && state.actualConnection is com.codync.android.core.LinkState.Ready &&
                            (request.kind !in listOf("secret", "login") || value.isNotEmpty()), action = ::connect)
                } else if (!pending) Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s6)) {
                    if (request.status == "ready") Symbol("checkmark", size = 14.dp, tint = Palette.secondary)
                    Text(tr(if (folderTrust) folderTrustStatus(request.status) else if (request.status == "expired") "Expired"
                        else if (request.status != "ready") "Cancelled" else when (request.kind) { "agent" -> "Signed in"; "login" -> "Saved"; else -> "Connected" }),
                        style = Type.subheadline, color = Palette.secondary)
                }
            }
        }
        WorkThreadLine(entry)
        if (pending && folderTrust) FolderTrustButtons(busy,
            enabled = !busy && request.canConnect && state.actualConnection is com.codync.android.core.LinkState.Ready, answer = ::answerTrust)
        if (pending && request.kind == "login") {
            Box(Modifier.pill(Palette.bubbleAgent)) { PlainInput(username, { username = it }, "Username or email") }
            Box(Modifier.pill(Palette.bubbleAgent)) { PlainInput(value, { value = it }, "Password or op:// reference", secret = true) }
            Text(tr("Saved securely on this computer. The bot types it into the sign-in page but never sees it."), style = Type.caption, color = Palette.secondary)
        } else if (pending && request.kind == "secret") {
            Text("${request.field ?: tr("Credential")} · ${request.location.orEmpty()}", style = Type.caption, color = Palette.secondary)
            Box(Modifier.pill(Palette.bubbleAgent)) { PlainInput(value, { value = it }, "Credential or op:// reference", secret = true) }
            Text(tr("Saved securely on this computer. Never added to the conversation."), style = Type.caption, color = Palette.secondary)
        }
        error?.let { Text(tr(it), style = Type.footnote, color = Palette.danger) }
    }
    CodyncSheet(agent, { agent = null }) { AgentSheet(it, state, store, recheck = request.loginProfile == null, openLoginProfile = request.loginProfile) }
}

/** The agent, website or service the request is for. */
@Composable private fun RequestLogo(request: ConnectionRequest, state: AppState) {
    when (request.kind) {
        "agent", "folderTrust" -> Box(Modifier.size(46.dp).clip(RoundedRectangle(Radius.tile(46.dp))).background(Palette.bubbleAgent), contentAlignment = Alignment.Center) {
            AgentIcon(request.backend?.let { agentRegistry(state, it) }, 26.dp)
        }
        "app" -> AppLogo(request.logo, request.title)
        // A login's site is a domain, or an app's name (no logo to find for that).
        "login" -> ServiceLogo(null, request.title, site = request.site?.takeIf { '.' in it })
        else -> ServiceLogo(null, request.title, request.registryName)
    }
}
