package com.codync.android

import androidx.compose.foundation.layout.Box
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.unit.dp
import com.codync.android.core.NotificationDot
import com.codync.android.core.fill
import com.codync.android.design.*

/**
 * The computer a page shows, as its badge: the menu of every computer, for a page about one of them (iOS `ComputerPicker`).
 * One that [waits] for the user says so in the menu, and while one not shown does, the badge has the amber dot.
 */
@Composable internal fun ComputerPicker(states: List<AppState>, shown: AppState, modifier: Modifier = Modifier, waits: (AppState) -> Boolean = { false },
    pick: (String) -> Unit) {
    val day = appFormat()::day
    val translate = translator()
    val needsYou = tr(NotificationDot.NeedsYou.label)
    val other = states.firstOrNull { it.computer.id != shown.computer.id && waits(it) }
    DropdownMenu({
        states.map { state ->
            val notes = listOfNotNull(needsYou.takeIf { waits(state) }, state.outOfReach(day)?.let(translate))
            MenuItem(state.computer.name, selected = state.computer.id == shown.computer.id, verbatim = true,
                detail = notes.joinToString(" · ").ifEmpty { null }) { pick(state.computer.id) }
        }
    }, modifier, label = listOfNotNull(fill(tr("Computer: {name}"), "name" to shown.computer.name), other?.let { "${it.computer.name}: $needsYou" }).joinToString()) {
        Box {
            ComputerBadge(shown.hello?.text("device"), 28.dp, shown.computer.color)
            // The label says whose it is.
            if (other != null) NotificationDotView(NotificationDot.NeedsYou, Modifier.align(Alignment.TopEnd).clearAndSetSemantics {}, 8.dp)
        }
    }
}
