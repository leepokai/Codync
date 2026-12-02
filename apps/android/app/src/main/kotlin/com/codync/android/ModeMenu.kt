package com.codync.android

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.codync.android.core.AgentModels
import com.codync.android.core.ModeChoice
import com.codync.android.design.*
import com.kyant.shapes.Capsule

/**
 * The bot's permissions, at the bottom right of the model panel's settings (iOS `ModeMenu`, the desktop's `ModelPicker`
 * `approval`): the [mode] it works in, from its agent's [catalog] ([ModeChoice]; null while the list loads), each with what
 * it does (its description, in the menu). Picking one sends it to [setMode]; an unlisted one (what the bot runs in, which
 * the list lacks) changes nothing.
 */
@Composable internal fun ModeMenu(mode: String?, catalog: AgentModels?, setMode: (String) -> Unit) {
    val (choices, selected) = ModeChoice.choices(mode, catalog)
    val label = selected.shownLabel()
    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
        DropdownMenu({
            choices.map { choice ->
                MenuItem(choice.label, icon = choice.icon, selected = choice.id == selected.id, verbatim = !choice.codync,
                    detail = choice.note) { if (choice.listed && choice.id != mode) setMode(choice.id) }
            }
        }, Modifier.clip(Capsule()).semantics { stateDescription = label }, label = tr("Permissions")) {
            Row(Modifier.heightIn(min = 32.dp).padding(horizontal = 8.dp), verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(5.dp)) {
                Symbol(selected.icon, size = 13.dp, tint = Palette.secondary)
                Text(label, style = Type.subheadline, color = Palette.secondary, maxLines = 1, overflow = TextOverflow.Ellipsis)
                // It opens upward, from the panel's foot.
                Symbol("chevron.up", size = 9.dp, tint = Palette.tertiary)
            }
        }
    }
}

/** The mode's name as the control shows it: Codync's own translated, the agent's as it says it. */
@Composable internal fun ModeChoice.shownLabel(): String = if (codync) tr(label) else label
