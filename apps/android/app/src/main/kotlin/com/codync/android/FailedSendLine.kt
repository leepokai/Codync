package com.codync.android

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import com.codync.android.design.*

/**
 * Under a message that didn't go: an error mark, why ([reason], a refusal's own sentence, wrapping), and Try again as a
 * text link (the maintainer's call: words, not an icon, here; docs/design/ui-conventions.md), as iOS `FailedSendLine`.
 * Delete is in the message's long-press menu.
 */
@Composable internal fun FailedSendLine(reason: String, retry: () -> Unit) {
    val (source, pressed) = rememberPress()
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s4)) {
        Symbol("exclamationmark.circle", size = 13.dp, tint = Palette.danger)
        Text(tr(reason), Modifier.weight(1f, fill = false), style = Type.caption, color = Palette.secondary, textAlign = TextAlign.End)
        Text("·", style = Type.caption, color = Palette.secondary)
        Text(tr("Try again"), Modifier.pressScale(pressed).clickable(source, null, role = Role.Button, onClick = retry).padding(vertical = Space.s4),
            style = Type.caption.copy(fontWeight = FontWeight.SemiBold), color = Palette.accent)
    }
}
