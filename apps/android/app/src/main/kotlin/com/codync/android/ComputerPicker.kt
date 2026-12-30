package com.codync.android

import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import com.codync.android.core.fill
import com.codync.android.design.*

/** The computer a page shows, as its badge: the menu of every computer, for a page about one of them (iOS `ComputerPicker`). */
@Composable internal fun ComputerPicker(states: List<AppState>, shown: AppState, modifier: Modifier = Modifier, pick: (String) -> Unit) {
    val day = appFormat()::day
    DropdownMenu({
        states.map { state ->
            MenuItem(state.computer.name, selected = state.computer.id == shown.computer.id, verbatim = true, detail = state.outOfReach(day)) { pick(state.computer.id) }
        }
    }, modifier, label = fill(tr("Computer: {name}"), "name" to shown.computer.name)) { ComputerBadge(shown.hello?.text("device"), 28.dp, shown.computer.color) }
}
