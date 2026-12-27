package com.codync.android

import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.codync.android.design.Radius
import com.codync.android.design.Space
import com.codync.android.design.Symbol

/** The capsule's shape, the desktop's `.command-capsule` (docs/design/visual-language.md, "Slash commands"). */
internal object CapsuleShape {
    val radius = Radius.xs
    val padding = Space.s6
    val icon = 14.dp
    /** Between the symbol and the name. */
    val gap = Space.s4
    /** What stands in for a capsule's `/`: the left padding, the symbol and the gap. */
    val slot = padding + icon + gap
}

/** A command's icon in the `/` list and its capsules: its source's symbol, or the agent's logo for the agent's own (iOS `CommandIcon`). */
@Composable internal fun CommandIcon(command: SlashCommand, agentRegistry: (String) -> String, size: Dp, tint: Color) {
    val agent = command.logo
    if (agent != null) AgentIcon(agentRegistry(agent), size) else Symbol(command.icon, size = size, tint = tint)
}
