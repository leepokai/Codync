package com.codync.android

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.widthIn
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.codync.android.core.AskingThread
import com.codync.android.design.*

/** A thread as the author of a message, where a bot's name stands (iOS `ThreadName`): its title in its bot's color, then
 *  small the app that started it or [owner], its bot's name on a page with two bots'. A tap opens it ([open]: its bot,
 *  its task), unless its bot isn't on this computer. */
@Composable internal fun ThreadName(title: String, from: AskingThread, owner: String?, color: Color, state: AppState, open: ((String, String) -> Unit)?) {
    val small = from.app ?: owner
    val bot = state.bots.firstOrNull { it.id == from.botId }?.takeIf { open != null }
    val go = { if (bot != null) open?.invoke(bot.id, from.taskId) }
    val hint = tr("Open thread")
    Row((if (bot == null) Modifier else Modifier.plainButton { go() }).clearAndSetSemantics {
        contentDescription = listOfNotNull(title, small).joinToString(", ")
        if (bot != null) onClick(hint) { go(); true }
    }, verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s4)) {
        Text(title, Modifier.weight(1f, fill = false), style = Type.subheadline.medium, color = color, maxLines = 1, overflow = TextOverflow.Ellipsis)
        // What is small gives way too, before it leaves the title no room.
        if (small != null) Text(small, Modifier.widthIn(max = Type.caption.ems(10)), style = Type.caption, color = Palette.tertiary, maxLines = 1)
        if (bot != null) Symbol("chevron.right", size = 10.dp, tint = Palette.tertiary)
    }
}
