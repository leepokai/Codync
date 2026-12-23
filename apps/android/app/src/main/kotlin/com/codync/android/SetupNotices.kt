package com.codync.android

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.key
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.unit.dp
import com.codync.android.core.AgentBackend
import com.codync.android.core.AgentSetup
import com.codync.android.core.NotificationDot
import com.codync.android.design.*
import com.kyant.shapes.Capsule
import com.kyant.shapes.RoundedRectangle

/**
 * Above the agents (iOS `SetupNotices`): an install that ended or asks something while its sheet was closed, until the
 * user opens it or puts it away. Failing and asking bring the user back; a finished one just says so, and a failed one
 * carries the coral notification dot. [open] opens the
 * install: an agent's sheet on its progress, or Node.js's sheet (null).
 */
@Composable internal fun SetupNotices(state: AppState, store: AppStore, open: (AgentBackend?) -> Unit) {
    val backends = agentBackends(state)
    val shown = state.setupNotices.mapNotNull { notice ->
        val backend = backends.firstOrNull { it.id == notice.backend }
        if (notice.step == "install" && backend == null) null else notice to backend.takeIf { notice.step != "node" }
    }
    if (shown.isEmpty()) return
    Column(verticalArrangement = Arrangement.spacedBy(Space.s8)) {
        for ((notice, backend) in shown) key(notice.term) {
            SetupNoticeRow(notice, backend, state.hostName, {
                store.dismissSetupNotice(notice.term)
                open(backend)
            }) { store.dismissSetupNotice(notice.term) }
        }
    }
}

@Composable private fun SetupNoticeRow(notice: AgentSetup, backend: AgentBackend?, computer: String, open: () -> Unit, dismiss: () -> Unit) {
    val title = when (notice.state) {
        AgentSetup.State.Done -> "{name} is installed"
        AgentSetup.State.Failed -> "Couldn't install {name}"
        else -> "{name} needs your input"
    }
    val detail = when (notice.state) {
        AgentSetup.State.Done -> "Ready on {computer}."
        AgentSetup.State.Failed -> "Open it to see the log and try again."
        else -> "The installer on {computer} is asking something."
    }
    val failed = notice.state == AgentSetup.State.Failed
    Row(Modifier.fillMaxWidth().clip(RoundedRectangle(Radius.l)).background(Palette.surface)
        .padding(start = Space.s12, end = Space.s6, top = Space.s10, bottom = Space.s10), verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Space.s12)) {
        Box(Modifier.size(32.dp).clip(RoundedRectangle(Radius.tile(32.dp))).background(Palette.bubbleAgent).clearAndSetSemantics {}, contentAlignment = Alignment.Center) {
            if (backend != null) AgentIcon(backend.registry ?: backend.id, 18.dp) else Symbol("shippingbox", size = 18.dp, tint = Palette.secondary)
        }
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(Space.s2)) {
            Text(tr(title).replace("{name}", backend?.name ?: "Node.js"), style = Type.subheadline.semibold, color = Palette.text)
            Text(tr(detail).replace("{computer}", computer), style = Type.caption, color = Palette.secondary)
        }
        // A failed install is news until it's opened or put away: the coral dot, as on the desktop.
        if (failed) NotificationDotView(NotificationDot.Failed)
        if (notice.state != AgentSetup.State.Done) {
            Text(tr(if (failed) "Details" else "Answer"), Modifier.clip(Capsule()).background(if (failed) Palette.bubbleAgent else Palette.accentFill)
                .plainButton(action = open).padding(horizontal = Space.s14, vertical = Space.s8),
                style = Type.subheadline.semibold, color = if (failed) Palette.text else Palette.onAccent)
        }
        IconButton("Dismiss", "xmark", action = dismiss)
    }
}
