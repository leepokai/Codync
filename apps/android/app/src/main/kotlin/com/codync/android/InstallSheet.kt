package com.codync.android

import android.content.ClipboardManager
import android.content.Intent
import androidx.activity.compose.BackHandler
import androidx.activity.compose.LocalActivity
import androidx.compose.animation.core.animateDpAsState
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.requiredHeight
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.codync.android.core.AgentBackend
import com.codync.android.core.InstallPhase
import com.codync.android.core.latest
import com.codync.android.design.*
import com.kyant.shapes.RoundedRectangle
import java.util.UUID
import kotlinx.coroutines.delay

/**
 * Installing an agent, or Codync's Node.js (iOS `InstallSheet`): the install runs on the computer on its own, so this
 * sheet only watches it. Closing it (Continue in background) leaves it running; opening it again attaches to the same
 * run. The agent, where it installs and how it stands come first; the installer's own output is folded under Details.
 * `backend` is null only for the `node` step, which belongs to the computer.
 */
@Composable internal fun InstallSheet(backend: AgentBackend?, step: String, state: AppState, store: AppStore, back: () -> Unit) {
    val owner = rememberSaveable { UUID.randomUUID().toString() }
    // A new attempt is a new run on the computer (the one that failed makes way for it).
    var attempt by rememberSaveable { mutableIntStateOf(0) }
    val key = "$owner/$attempt"
    val session = remember(key) {
        // The run going on, or the one that failed so its log shows; Try again (or no such run) starts one.
        val existing = if (attempt == 0) state.agentSetups.latest(step, backend?.id.orEmpty())?.takeIf { it.opensSheet }?.term else null
        store.setupTerminal(key, backend?.id.orEmpty(), step, null, attach = existing)
    }
    val status by session.state.collectAsState()
    var renderer by remember(key) { mutableStateOf<TerminalRenderer?>(null) }
    var renderError by remember(key) { mutableStateOf(false) }
    var details by rememberSaveable { mutableStateOf(false) }
    var copied by remember { mutableStateOf(false) }
    LaunchedEffect(copied) { if (copied) { delay(2_000); copied = false } }
    LaunchedEffect(status.failure) { status.failure?.let { Analytics.capture(AnalyticsEvent.SetupTerminalFailed(it)) } }
    // Its end changed what is on the computer.
    LaunchedEffect(status.exitCode) { if (status.exitCode != null) store.refreshBackends() }
    val activity = LocalActivity.current
    val context = LocalContext.current
    val clipboard = remember(context) { context.getSystemService(ClipboardManager::class.java) }
    // Leaving the screen only stops watching: the install runs on. Rotation keeps watching.
    val leave = { store.leaveSetupTerminal(key); back() }
    DisposableEffect(session) {
        onDispose {
            renderer?.let(session::detach)
            if (activity?.isChangingConfigurations != true) store.leaveSetupTerminal(key)
        }
    }
    BackHandler(onBack = leave)
    val host = state.hostName
    val name = if (step == "node") "Node.js" else backend?.name ?: tr("the agent")
    val setup = status.term?.let { term -> state.agentSetups.firstOrNull { it.term == term } }
    // A few seconds in, it is installing whether or not it printed (npm prints nothing readable until it ends).
    var underway by remember(key) { mutableStateOf(false) }
    LaunchedEffect(status.term) { underway = false; if (status.term != null) { delay(3_000); underway = true } }
    val phase = InstallPhase.of(status.error, status.exitCode, setup?.state, status.latest.isNotEmpty() || underway)
    // Watching it is seeing how it went: no notice for it in Extensions.
    LaunchedEffect(status.term, state.setupNotices) {
        val term = status.term ?: return@LaunchedEffect
        if (state.setupNotices.any { it.term == term }) store.dismissSetupNotice(term)
    }
    // A question can only be answered in the terminal: show it and give it the keys.
    LaunchedEffect(phase) {
        if (phase == InstallPhase.NeedsInput) { details = true; renderer?.focus(showKeyboard = true) }
    }
    fun copyLog() {
        clipboard.setSensitiveText("Install log", session.plainLog())
        copied = true
    }
    Column(Modifier.fillMaxSize().background(Palette.background).imePadding()) {
        ScreenHeader({ BackButton(leave) }, {
            Text(tr(if (step == "node") "Add Node.js" else "Install"), style = Type.body.semibold, color = Palette.text, maxLines = 1, overflow = TextOverflow.Ellipsis)
        })
        Column(Modifier.weight(1f).verticalScroll(rememberScrollState()).padding(Space.s16), verticalArrangement = Arrangement.spacedBy(Space.s16)) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s12)) {
                Box(Modifier.size(48.dp).clip(RoundedRectangle(Radius.tile(48.dp))).background(Palette.bubbleAgent), contentAlignment = Alignment.Center) {
                    if (step == "node") Symbol("shippingbox", size = 24.dp, tint = Palette.text) else AgentIcon(backend?.registry ?: backend?.id, 28.dp)
                }
                Column(verticalArrangement = Arrangement.spacedBy(Space.s2)) {
                    Text(name, style = Type.headline, color = Palette.text, maxLines = 2, overflow = TextOverflow.Ellipsis)
                    Text(tr("On {name}").replace("{name}", host), style = Type.caption, color = Palette.tertiary, maxLines = 1, overflow = TextOverflow.Ellipsis)
                }
            }
            StatusCard(phase, status.error, status.exitCode, status.latest, name, host)
            setup?.command?.takeIf { it.isNotEmpty() }?.let { command ->
                SelectionContainer {
                    Text(command, Modifier.fillMaxWidth().clip(RoundedRectangle(Radius.s)).background(Palette.bubbleAgent).padding(horizontal = Space.s10, vertical = Space.s8),
                        style = Type.caption.monospaced, color = Palette.secondary)
                }
            }
            val turn by animateFloatAsState(if (details) 90f else 0f, Motion.layout(), label = "Chevron")
            Row(Modifier.fillMaxWidth().height(36.dp), verticalAlignment = Alignment.CenterVertically) {
                Row(Modifier.plainButton {
                    details = !details
                    if (details && phase.isLive) renderer?.focus()
                }, verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s4)) {
                    Text(tr("Details"), style = Type.caption.medium, color = Palette.secondary)
                    Symbol("chevron.right", Modifier.rotate(turn), size = 11.dp, tint = Palette.secondary)
                }
                Spacer(Modifier.weight(1f))
                if (details) IconButton(if (copied) "Copied" else "Copy log", if (copied) "checkmark" else "doc.on.doc") { copyLog() }
            }
            // Mounted while folded, so it keeps the whole log and opens on it at once.
            val height by animateDpAsState(if (details) 300.dp else 1.dp, Motion.layout(), label = "Details")
            Box(Modifier.fillMaxWidth().height(height).clip(RoundedRectangle(Radius.m)).background(Palette.bubbleAgent)
                .graphicsLayer { alpha = if (details) 1f else 0f }
                .then(if (details) Modifier else Modifier.clearAndSetSemantics {})
                .padding(horizontal = Space.s10, vertical = if (details) Space.s10 else 0.dp)) {
                if (renderError) Text(tr("The terminal couldn't load. Update Android System WebView, then try again."),
                    style = Type.footnote, color = Palette.danger)
                // A new view for each run (Try again), so it attaches to that run; full size even folded, since the
                // terminal is only ready (and reads output) once it fits its rows.
                else key(key) {
                    TerminalSurface(Modifier.fillMaxWidth().requiredHeight(280.dp), { target -> renderer = target; session.attach(target) }, session::type, session::resized,
                        { renderError = true; renderer = null },
                        openLink = { uri -> val _ = runCatching { context.startActivity(Intent(Intent.ACTION_VIEW, uri)) } },
                        copy = { clipboard.setSensitiveText("Install log", it) }, created = { renderer = it }, focusOnReady = false)
                }
            }
        }
        Row(Modifier.fillMaxWidth().padding(horizontal = Space.s16, vertical = Space.s12), verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(Space.s8)) {
            if (phase == InstallPhase.Failed) SecondaryButton(if (copied) "Copied" else "Copy log") { copyLog() }
            if (phase.isLive) SecondaryButton("Stop") {
                session.stop()
                leave()
            }
            Spacer(Modifier.weight(1f))
            when (phase) {
                InstallPhase.Done -> PrimaryButton("Done", action = leave)
                InstallPhase.Failed -> PrimaryButton("Try again") {
                    store.leaveSetupTerminal(key)
                    attempt += 1
                }
                // A computer before background installs ends an install when its terminal closes: there it is watched to the end.
                else -> if (state.runsSetups) PrimaryButton("Continue in background", action = leave)
            }
        }
    }
}

/** How it stands: a mark, what it's doing and the sentence under it, with the installer's latest line while it works. */
@Composable private fun StatusCard(phase: InstallPhase, error: String?, code: Int?, latest: String, name: String, host: String) {
    val (title, detailPhrase) = phase.texts(code)
    val detail = error?.let { tr(it) }
        ?: tr(detailPhrase).replace("{name}", name).replace("{computer}", host).replace("{code}", code?.toString().orEmpty())
    Row(Modifier.fillMaxWidth().clip(RoundedRectangle(Radius.l)).background(Palette.bubbleAgent).semantics(mergeDescendants = true) {}.padding(Space.s16),
        verticalAlignment = Alignment.Top, horizontalArrangement = Arrangement.spacedBy(Space.s12)) {
        Box(Modifier.size(22.dp), contentAlignment = Alignment.Center) { PhaseMark(phase) }
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(Space.s2)) {
            Text(tr(title), style = Type.body.medium, color = Palette.text)
            SelectionContainer { Text(detail, style = Type.subheadline, color = if (error == null) Palette.secondary else Palette.danger) }
            if ((phase == InstallPhase.Installing || phase == InstallPhase.NeedsInput) && latest.isNotEmpty())
                Text(latest, Modifier.padding(top = Space.s4), style = Type.caption.monospaced, color = Palette.tertiary, maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
    }
}

/** How it stands, at a glance: the orb while it works, a mark once it waits or ended. */
@Composable private fun PhaseMark(phase: InstallPhase) {
    when (phase) {
        InstallPhase.Done -> Symbol("checkmark.circle.fill", size = 22.dp, tint = Palette.text)
        InstallPhase.Failed -> Symbol("exclamationmark.circle.fill", size = 22.dp, tint = Palette.danger)
        InstallPhase.NeedsInput -> Symbol("exclamationmark.bubble.fill", size = 22.dp, tint = Palette.attention)
        else -> ThinkingOrb(size = 20.dp, color = Palette.secondary)
    }
}
