package com.codync.android

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.material3.Text
import com.codync.android.design.Palette
import com.codync.android.design.Symbol
import com.codync.android.design.Type
import com.kyant.shapes.Capsule

/**
 * A picked skill as one token (iOS `SkillChip`, desktop `.skill-chip`): its symbol and name, on a fill step with no line, leading
 * a sent bubble. In the composer a skill is [SkillChips].
 */
@Composable internal fun SkillChip(command: SlashCommand, modifier: Modifier = Modifier) {
    Row(modifier.clip(Capsule()).background(Palette.field).padding(horizontal = 8.dp, vertical = 2.dp).semantics { contentDescription = "/${command.name}" },
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(4.dp)) {
        Symbol(command.icon, size = 13.dp, tint = Palette.text)
        Text(command.title, style = Type.body.copy(fontWeight = FontWeight.Medium), color = Palette.text, maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
}
