package com.codync.android

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.codync.android.core.ThreadAsk
import com.codync.android.design.*

/** The compact line a thread's question leaves in the bot's chat (iOS `ThreadAskRow`): who asked, never what. A tap opens
 *  the thread. Where it doesn't fit, what follows the title goes under it, whole. */
@Composable internal fun ThreadAskRow(ask: ThreadAsk, open: () -> Unit) {
    val lead = tr("Message from")
    val details = ask.details(translator())
    val quiet = if (ask.failed) Palette.danger else Palette.secondary
    // One label for the whole line, as in `ConversationLinkRow`.
    val label = (listOf(lead, ask.title) + details).joinToString(" ")
    FlowRow(Modifier.fillMaxWidth().padding(top = 2.dp).plainButton {
        Analytics.capture(AnalyticsEvent.OutsideThreadOpened(OutsideThreadKind.Question))
        open()
    }.clearAndSetSemantics { contentDescription = label }.padding(vertical = 10.dp),
        horizontalArrangement = Arrangement.spacedBy(6.dp, Alignment.CenterHorizontally)) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            if (ask.failed) Symbol("exclamationmark.triangle.fill", size = 13.dp, tint = Palette.danger)
            Text(lead, style = Type.footnote, color = quiet, maxLines = 1)
            Symbol("arrow.turn.down.right", size = 11.dp, tint = quiet)
            Text(ask.title, Modifier.weight(1f, fill = false), style = Type.footnote.semibold,
                color = if (ask.failed) Palette.danger else Palette.text, maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            if (details.isNotEmpty()) Text(details.joinToString(" ") { "· $it" }, style = Type.footnote, color = Palette.secondary)
            Symbol("chevron.right", size = 10.dp, tint = Palette.tertiary)
        }
    }
}
