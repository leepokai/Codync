package com.codync.android

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.codync.android.core.NotificationDot
import com.codync.android.core.ComputerSelection
import com.codync.android.core.HostRoute
import com.codync.android.core.LinkState
import com.codync.android.core.fill
import com.codync.android.design.*
import com.kyant.shapes.Capsule

// The roster's computers (iOS `ComputerSection`, `ComputerFilterHeader`): a heading per computer once several show,
// and the header's filter. What's hidden or folded is kept on this device only (`RosterComputers`).

/** A list option the filter menu checks and keeps open for (desktop `keepsOpen`). */
internal fun layoutOption(title: String, on: Boolean, divider: Boolean = false, toggle: (Boolean) -> Unit) =
    MenuItem(title, selected = on, divider = divider, keepsOpen = true) { toggle(!on) }

/**
 * A computer's heading above its bots: badge, name and connection, and while [folded] the highest [dot] of its bots'
 * chats. Tap folds its bots away; touch and hold, then drag, moves the computer (on this device); [extensions] opens
 * its own Extensions while it's reachable.
 */
@Composable internal fun ComputerSection(state: AppState, empty: Boolean, folded: Boolean, stale: Boolean, toggle: () -> Unit,
    move: (Int) -> Unit, extensions: (() -> Unit)?, modifier: Modifier = Modifier, drag: ContextDrag? = null, dot: NotificationDot? = null,
    reconnect: (() -> Unit)? = null) {
    // Reconnect was pressed: a spinner stands in its place while that attempt runs, then the button again if it failed.
    var reconnecting by remember { mutableStateOf(false) }
    val connecting = state.connection == LinkState.Connecting
    LaunchedEffect(connecting) { if (!connecting) reconnecting = false }
    // Shown only while its bots, which show their own, are folded away, as a folded section's.
    val shownDot = dot.takeIf { folded }
    val translate = translator()
    val turn by animateFloatAsState(if (folded) -90f else 0f, Motion.layout(), label = "Chevron")
    val link = state.connection
    val status = if (stale) computerStatusText(state, true) else statusText(state)
    val offline = state.unreachable
    Column(modifier.fillMaxWidth().padding(top = Space.s24, bottom = Space.s2)) {
        Row(Modifier.fillMaxWidth().contextActions(onClick = toggle, reorder = drag) { emptyList() }
            .clearAndSetSemantics {
                heading()
                contentDescription = listOfNotNull(state.hostName, translate(status), shownDot?.let { translate(it.label) }).joinToString(", ")
                stateDescription = translate(if (folded) "Collapsed" else "Expanded")
                customActions = listOf(CustomAccessibilityAction(translate(if (folded) "Expand" else "Collapse")) { toggle(); true }) +
                    moveActions(translate, move) +
                    listOfNotNull(reconnect?.let { retry -> CustomAccessibilityAction(translate("Reconnect")) { reconnecting = true; retry(); true } },
                        extensions?.let { open -> CustomAccessibilityAction(translate("Extensions")) { open(); true } })
            }.padding(vertical = Space.s4), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s4)) {
            ComputerBadge(state.hello?.text("device"), 20.dp, state.computer.color)
            // The name and the connection share the row; the connection sits at the trailing edge, before the heading's buttons.
            Text(state.hostName, Modifier.weight(1f), style = Type.subheadline.semibold, color = Palette.secondary,
                maxLines = 1, overflow = TextOverflow.Ellipsis)
            Box(Modifier.weight(1f).padding(start = Space.s8), contentAlignment = Alignment.CenterEnd) {
                Text(tr(status), style = Type.subheadline, color = if (offline) Palette.warning else Palette.tertiary, maxLines = 1,
                    overflow = TextOverflow.Ellipsis)
            }
            if (link is LinkState.Ready) Symbol(if (link.route == HostRoute.Direct) "wifi" else "cloud", size = 15.dp, tint = Palette.tertiary)
            shownDot?.let { NotificationDotView(it, Modifier.padding(start = Space.s4)) }
            if (reconnecting && connecting) Box(Modifier.size(44.dp, 40.dp).semantics { contentDescription = translate("Reconnecting…") },
                contentAlignment = Alignment.Center) { Spinner() }
            else if (reconnect != null) Box(Modifier.size(44.dp, 40.dp).semantics { contentDescription = translate("Reconnect"); this.role = Role.Button }
                .plainButton(action = { reconnecting = true; reconnect() }), contentAlignment = Alignment.Center) {
                Symbol("arrow.clockwise", size = 16.dp, tint = Palette.secondary)
            }
            Box(Modifier.size(40.dp), contentAlignment = Alignment.Center) {
                Symbol("chevron.down", Modifier.rotate(turn), size = 14.dp, tint = Palette.tertiary)
            }
            // After the chevron, as on the iPhone and the desktop.
            if (extensions != null) Box(Modifier.size(44.dp, 40.dp).semantics { contentDescription = translate("Extensions"); this.role = Role.Button }
                .plainButton(action = extensions), contentAlignment = Alignment.Center) {
                Symbol("square.grid.2x2", size = 16.dp, tint = Palette.secondary)
            }
        }
        AnimatedVisibility(empty && !folded, enter = fadeIn(Motion.fade()), exit = fadeOut(Motion.fade())) {
            Text(tr("No bots yet"), Modifier.padding(bottom = Space.s4), style = Type.footnote, color = Palette.tertiary)
        }
    }
}

/** What the filter button needs to show and change the computers the lists follow (the Bots tab's). */
internal class ComputerFilter(val states: List<AppState>, val hidden: String, val setHidden: (String) -> Unit, val reconnect: () -> Unit, val manage: () -> Unit)

/**
 * A list's filter button (the desktop list header's): [options], how the list is laid out, then the computers to show, each
 * with its connection, Reconnect and Manage computers.
 */
@Composable internal fun ComputerFilterHeader(states: List<AppState>, hidden: String, setHidden: (String) -> Unit, reconnect: () -> Unit,
    manage: () -> Unit, options: List<MenuItem> = emptyList()) {
    val selection = ComputerSelection(states.map { it.computer.id }, hidden)
    val shown = states.filter { it.computer.id in selection.shown }
    val translate = translator()
    val summary = connectionSummary(shown).let { it.filled(translate(it.template)) }
    val filtered = selection.shown.size < states.size
    DropdownMenu({
        options + listOf(
            MenuItem("All computers", icon = "desktopcomputer", selected = selection.shown.size == states.size, divider = options.isNotEmpty(),
                keepsOpen = true) { setHidden("") },
            *states.map { state ->
                MenuItem(state.hostName, icon = computerSymbol(state.hello?.text("device")), selected = state.computer.id in selection.shown,
                    verbatim = true, detail = translate(connectionLabel(state)), keepsOpen = true) { setHidden(selection.toggling(state.computer.id)) }
            }.toTypedArray(),
            MenuItem("Reconnect", icon = "arrow.clockwise", divider = true, enabled = shown.isNotEmpty(), action = reconnect),
            MenuItem("Manage computers", icon = "desktopcomputer", action = manage),
        )
    }, Modifier.size(44.dp).glass(Capsule()), label = fill(translate("Computers, {filter}. Filter conversations"), "filter" to summary)) {
        // Filled while a computer is left out.
        Symbol(if (filtered) "line.3.horizontal.decrease.circle.fill" else "line.3.horizontal.decrease", size = 24.dp, tint = Palette.text)
    }
}
