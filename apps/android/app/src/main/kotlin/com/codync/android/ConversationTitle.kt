package com.codync.android

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.codync.android.core.*
import com.codync.android.design.*

/** Who talks in [conversation] on one line (iOS `ConversationTitle`): two sides each under its bot's avatar, with the same
 *  room; of more, their avatars and then their names as a list. */
@Composable internal fun ConversationTitle(conversation: Bot, state: AppState, modifier: Modifier = Modifier) {
    val sides = conversation.conversation?.sides.orEmpty()
    if (sides.size == 2) {
        val (left, right) = sides
        FairRow(Space.s6, modifier) {
            Side(left.name, left.bot, state)
            Text("\u21c4", style = Type.footnote, color = Palette.tertiary)
            // Both of one bot: its avatar is there already.
            Side(right.name, right.bot.takeIf { it != left.bot }, state)
        }
    } else Row(modifier, verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s6)) {
        Row(horizontalArrangement = Arrangement.spacedBy(-Space.s6)) {
            for (id in sides.mapNotNull { it.bot }.distinct()) state.bots.firstOrNull { it.id == id }?.let { BotAvatar(it, state.bots, 18.dp) }
        }
        Text(conversation.talkName, Modifier.weight(1f, fill = false).goneWithoutRoom(), style = Type.footnote.semibold, color = Palette.text,
            maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
}

@Composable private fun Side(name: String, botId: String?, state: AppState) {
    val bot = state.bots.firstOrNull { it.id == botId }
    Row(Modifier.share(RowShare.Even), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s6)) {
        if (bot != null) BotAvatar(bot, state.bots, 18.dp)
        Text(name, Modifier.weight(1f, fill = false).goneWithoutRoom(), style = Type.footnote.semibold, color = Palette.text, maxLines = 1)
    }
}
