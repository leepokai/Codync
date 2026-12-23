package com.codync.android

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.dp
import com.codync.android.core.*
import com.codync.android.design.*

/** Both sides of a conversation on one line, each under its bot's avatar (iOS `ConversationTitle`). They get the same
 *  room, and what a short name leaves goes to the other. */
@Composable internal fun ConversationTitle(sides: Pair<ConversationSide, ConversationSide>, state: AppState, modifier: Modifier = Modifier) {
    val (left, right) = sides
    Layout(modifier = modifier, content = {
        Side(left.name, left.bot, state)
        Text("⇄", style = Type.footnote, color = Palette.tertiary)
        // Both of one bot: its avatar is there already.
        Side(right.name, right.bot.takeIf { it != left.bot }, state)
    }) { parts, constraints ->
        val gap = Space.s6.roundToPx()
        val arrow = parts[1].measure(Constraints())
        val room = (constraints.maxWidth - arrow.width - 2 * gap).coerceAtLeast(0)
        val wide = parts[0].maxIntrinsicWidth(Constraints.Infinity)
        val other = parts[2].maxIntrinsicWidth(Constraints.Infinity)
        val first = parts[0].measure(Constraints(maxWidth = wide.coerceAtMost(maxOf(room / 2, room - other))))
        val second = parts[2].measure(Constraints(maxWidth = (room - first.width).coerceAtLeast(0)))
        val height = maxOf(first.height, arrow.height, second.height)
        layout(first.width + arrow.width + second.width + 2 * gap, height) {
            var x = 0
            for (part in listOf(first, arrow, second)) {
                part.placeRelative(x, (height - part.height) / 2)
                x += part.width + gap
            }
        }
    }
}

@Composable private fun Side(name: String, botId: String?, state: AppState) {
    val bot = state.bots.firstOrNull { it.id == botId }
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s6)) {
        if (bot != null) BotAvatar(bot, state.bots, 18.dp)
        Text(name, Modifier.weight(1f, fill = false), style = Type.footnote.semibold, color = Palette.text, maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
}
