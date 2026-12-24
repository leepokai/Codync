package com.codync.android

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Intent
import androidx.activity.compose.BackHandler
import androidx.activity.compose.LocalActivity
import androidx.compose.foundation.background
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.codync.android.core.AgentAuthMethod
import com.codync.android.core.AgentBackend
import com.codync.android.core.fill
import com.codync.android.design.*
import com.kyant.shapes.Capsule
import com.kyant.shapes.RoundedRectangle
import java.util.UUID
import kotlinx.coroutines.delay

/**
 * Signing in to an agent, live (iOS `SetupTerminalView`): the command runs in a terminal on the computer and this screen
 * is that terminal (links open here). Installs have their own sheet (InstallSheet.kt), since they run on without it.
 * `loginProfile` is the login profile a sign-in is for; none signs in the computer's own login.
 */
@Composable internal fun SetupTerminal(backend: AgentBackend, method: AgentAuthMethod?, state: AppState, store: AppStore,
    loginProfile: String? = null, back: () -> Unit) {
    val owner = rememberSaveable { UUID.randomUUID().toString() }
    val session = remember(owner) { store.setupTerminal(owner, backend.id, "login", method?.id, loginProfile) }
    val status by session.state.collectAsState()
    var renderer by remember { mutableStateOf<TerminalRenderer?>(null) }
    var renderError by remember { mutableStateOf(false) }
    var copied by remember { mutableStateOf(false) }
    LaunchedEffect(copied) { if (copied) { delay(2_000); copied = false } }
    LaunchedEffect(status.failure) { status.failure?.let { Analytics.capture(AnalyticsEvent.SetupTerminalFailed(it)) } }
    val activity = LocalActivity.current
    val context = LocalContext.current
    val clipboard = remember(context) { context.getSystemService(ClipboardManager::class.java) }
    // Leaving the screen ends whatever is still running; rotation keeps it.
    val leave = { store.closeSetupTerminal(owner); back() }
    DisposableEffect(session) {
        onDispose {
            renderer?.let(session::detach)
            if (activity?.isChangingConfigurations != true) store.closeSetupTerminal(owner)
        }
    }
    BackHandler(onBack = leave)
    val title = method?.name ?: fill(tr("Sign in to {name}"), "name" to backend.name)
    val live = status.connected && status.exitCode == null && status.error == null
    Column(Modifier.fillMaxSize().background(Palette.background).imePadding()) {
        ScreenHeader({ BackButton(leave) }, { Text(title, style = Type.body.semibold, color = Palette.text, maxLines = 1, overflow = TextOverflow.Ellipsis) }) {
            IconButton("Copy selection", "doc.on.doc", enabled = renderer != null) { renderer?.copySelection() }
        }
        Box(Modifier.weight(1f).fillMaxWidth().padding(start = Space.s10, end = Space.s10, top = Space.s6).clip(RoundedRectangle(Radius.m))) {
            if (!renderError) TerminalSurface(Modifier.fillMaxSize(), { target -> renderer = target; session.attach(target) }, session::type, session::resized,
                { renderError = true; store.closeSetupTerminal(owner); renderer = null },
                openLink = { uri -> val _ = runCatching { context.startActivity(Intent(Intent.ACTION_VIEW, uri)) } },
                copy = { clipboard.setSensitiveText("Agent setup terminal", it) }, created = { renderer = it })
        }
        // The keys a phone keyboard lacks. A sign-in prints a long link and then asks for the code its page shows: one
        // tap copies the one, one pastes the other.
        Row(Modifier.horizontalScroll(rememberScrollState()).padding(horizontal = Space.s10, vertical = Space.s8), horizontalArrangement = Arrangement.spacedBy(Space.s6)) {
            Key(if (copied) "Copied" else "Copy link", status.link != null) {
                val link = status.link ?: return@Key
                clipboard.setPrimaryClip(ClipData.newPlainText("Sign-in link", link))
                Analytics.capture(AnalyticsEvent.SetupTerminalUsed("copy_link"))
                copied = true
            }
            Key("Paste", live) {
                val text = clipboard.primaryClip?.takeIf { it.itemCount > 0 }?.getItemAt(0)?.coerceToText(context)?.toString().orEmpty()
                if (text.isNotEmpty()) { session.paste(text); Analytics.capture(AnalyticsEvent.SetupTerminalUsed("paste")) }
            }
            // interface-text-ok: the keys' own names
            for ((label, bytes) in listOf("Ctrl+C" to byteArrayOf(3), "Tab" to byteArrayOf(9), "Esc" to byteArrayOf(27))) {
                Key(label, live) { session.type(bytes) }
            }
            Key("Keyboard", renderer != null) { renderer?.focus(showKeyboard = true) }
        }
        Row(Modifier.fillMaxWidth().padding(horizontal = Space.s16, vertical = Space.s10), verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(Space.s8)) {
            val code = status.exitCode
            val error = status.error
            when {
                renderError -> Text(tr("The terminal couldn't load. Update Android System WebView, then try again."), Modifier.weight(1f),
                    style = Type.footnote, color = Palette.danger, maxLines = 2, overflow = TextOverflow.Ellipsis)
                error != null -> Text(tr(error), Modifier.weight(1f), style = Type.footnote, color = Palette.danger, maxLines = 2, overflow = TextOverflow.Ellipsis)
                // A clean finish needs no word: Done says it. Only a failed one keeps its line.
                code == 0 -> Spacer(Modifier.weight(1f))
                code != null -> {
                    Symbol("exclamationmark.circle.fill", size = 16.dp, tint = Palette.warning)
                    Text(fill(tr("Ended with an error ({code})."), "code" to "$code"), Modifier.weight(1f), style = Type.footnote, color = Palette.secondary)
                }
                else -> {
                    ThinkingOrb(size = 14.dp, color = Palette.secondary)
                    Text(fill(tr(if (status.starting) "Starting setup on {name}…" else if (!status.connected) "Reconnecting to the setup terminal…"
                        else "Running on {name}. Links open on this device."), "name" to state.hostName), Modifier.weight(1f), style = Type.footnote, color = Palette.secondary, maxLines = 2, overflow = TextOverflow.Ellipsis)
                }
            }
            if (code != null) PrimaryButton("Done", action = leave)
        }
    }
}

@Composable private fun Key(label: String, enabled: Boolean, action: () -> Unit) {
    Text(tr(label), Modifier.clip(Capsule()).background(Palette.bubbleAgent).plainButton(enabled = enabled, action = action)
        .padding(horizontal = Space.s12, vertical = Space.s6), style = Type.footnote.medium, color = if (enabled) Palette.text else Palette.tertiary)
}
