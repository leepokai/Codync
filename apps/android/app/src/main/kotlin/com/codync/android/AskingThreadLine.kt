package com.codync.android

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.codync.android.core.AskingThread
import com.codync.android.design.*

/** After the author's name in a conversation between bots: the thread of theirs that asked (iOS `AskingThread`). A tap
 *  opens it ([open]: its bot, its task), unless the host hides which it is or its bot isn't on this computer. */
@Composable internal fun AskingThreadLine(from: AskingThread, state: AppState, open: ((String, String) -> Unit)?) {
    val source = from.source(translator())
    val bot = state.bots.firstOrNull { it.id == from.botId }?.takeIf { from.title != null && open != null }
    val press = if (bot == null) Modifier else Modifier.plainButton { open?.invoke(bot.id, from.taskId) }
    Row(press.clearAndSetSemantics { contentDescription = source }, verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Space.s4)) {
        Symbol("arrow.turn.down.right", size = 11.dp, tint = Palette.tertiary)
        Text(source, Modifier.weight(1f, fill = false), style = Type.footnote, color = Palette.tertiary, maxLines = 1, overflow = TextOverflow.Ellipsis)
        if (bot != null) Symbol("chevron.right", size = 10.dp, tint = Palette.tertiary)
    }
}
