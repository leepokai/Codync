package com.codync.android

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.semantics.testTagsAsResourceId
import androidx.compose.ui.unit.dp
import com.codync.android.core.AgentModels
import com.codync.android.core.ModeChoice
import com.codync.android.design.*
import com.kyant.shapes.Capsule
import com.kyant.shapes.RoundedRectangle

/**
 * The bot's permissions, at the bottom right of the model panel's settings (iOS `ModeMenu`, the desktop's `ModelPicker`
 * `approval`): the [mode] it works in, from its agent's [catalog] ([ModeChoice]; null while the list loads), each with what
 * it does (its description, in the menu). Picking one sends it to [setMode]; an unlisted one (what the bot runs in, which
 * the list lacks, or what a running turn works in while another pick waits, both by the agent's [name] of it) changes
 * nothing, but picking the running one back cancels the wait. [outlined]: in a settings row, the outlined value of a card's menus.
 */
@Composable internal fun ModeMenu(mode: String?, catalog: AgentModels?, outlined: Boolean = false, name: String? = null, setMode: (String) -> Unit) {
    val (choices, selected) = ModeChoice.choices(mode, catalog, name)
    val label = selected.shownLabel()
    DropdownMenu({
        choices.map { choice ->
            MenuItem(choice.label, icon = choice.icon, selected = choice.id == selected.id, verbatim = !choice.codync,
                detail = choice.note) { if (choice.listed && (choice.id != mode || name != null)) setMode(choice.id) }
        }
    }, Modifier.semantics { testTagsAsResourceId = true }.testTag("permissions-menu").clip(if (outlined) RoundedRectangle(Radius.s) else Capsule()).semantics { stateDescription = label },
        label = tr("Permissions")) {
        if (outlined) ChoicePill(label, icon = selected.icon) else PanelChip(selected.icon, label)
    }
}

/** The bot's [mode] shown, not chosen (a fallback runs), named as its own agent's [catalog] lists it, else by [name]. */
@Composable internal fun ModeValue(mode: String?, catalog: AgentModels?, name: String? = null) {
    val selected = ModeChoice.choices(mode, catalog, name).second
    val label = selected.shownLabel()
    val title = tr("Permissions")
    Box(Modifier.semantics { testTagsAsResourceId = true }.testTag("locked-permissions").clearAndSetSemantics { contentDescription = "$title: $label" }) { PanelChip(selected.icon, label, chevron = false) }
}

/** A menu's button at the bottom of a model panel (iOS `PanelChipLabel`): an icon, the value and a chevron for the menu
 *  opening upward ([chevron] false: a value shown, not chosen). */
@Composable internal fun PanelChip(icon: String, value: String, chevron: Boolean = true) {
    Row(Modifier.heightIn(min = 32.dp).padding(horizontal = Space.s8), verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Space.s6)) {
        Symbol(icon, size = 13.dp, tint = Palette.secondary)
        Text(value, Modifier.weight(1f, fill = false), style = Type.subheadline, color = Palette.secondary)
        if (chevron) Symbol("chevron.up", size = 9.dp, tint = Palette.tertiary)
    }
}

/** The mode's name as the control shows it: Codync's own translated, the agent's as it says it. */
@Composable internal fun ModeChoice.shownLabel(): String = if (codync) tr(label) else label
