package com.codync.android

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.material3.Text
import com.codync.android.design.Palette
import com.codync.android.design.Symbol
import com.codync.android.design.Type
import com.kyant.shapes.RoundedRectangle

/** The capsule's shape, the desktop's `.command-capsule` (docs/design/visual-language.md, "Slash commands"). */
internal object CapsuleShape {
    val radius = 7.5.dp
    val padding = 5.dp
    val icon = 14.dp
    /** Between the symbol and the name. */
    val gap = 3.dp
    /** What stands in for a capsule's `/`: the left padding, the symbol and the gap. */
    val slot = padding + icon + gap
}

/**
 * A command leading a sent message as one token (iOS `CommandCapsule`, desktop `.command-capsule`): the symbol of where it comes
 * from and its title, on a fill step with no line. In the composer a command is [CommandCapsules].
 */
@Composable internal fun CommandCapsule(command: SlashCommand, agentRegistry: (String) -> String, modifier: Modifier = Modifier) {
    Row(modifier.clip(RoundedRectangle(CapsuleShape.radius)).background(Palette.field).padding(horizontal = CapsuleShape.padding, vertical = 2.dp)
        .semantics { contentDescription = "/${command.name}" },
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(CapsuleShape.gap)) {
        CommandIcon(command, agentRegistry, CapsuleShape.icon, Palette.secondary)
        Text(command.title, style = Type.body.copy(fontWeight = FontWeight.Medium), color = Palette.text, maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
}

/** A command's icon in the `/` list and its capsules: its source's symbol, or the agent's logo for the agent's own (iOS `CommandIcon`). */
@Composable internal fun CommandIcon(command: SlashCommand, agentRegistry: (String) -> String, size: Dp, tint: Color) {
    val agent = command.logo
    if (agent != null) AgentIcon(agentRegistry(agent), size) else Symbol(command.icon, size = size, tint = tint)
}
