package com.codync.android

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.key
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.layout
import androidx.compose.ui.text.style.TextOverflow
import com.codync.android.core.*
import com.codync.android.design.*

/** Who is answering in the group or on the page [chat] (iOS `AnsweringRows`): a row each with what it does, whose steps a
 *  tap unfolds with thinking [details] on, and whoever goes last and sums up, from the start. */
@Composable internal fun AnsweringRows(chat: Bot, entries: List<Entry>, details: Boolean, state: AppState) {
    Column(Modifier.fillMaxWidth().padding(top = Space.s12), verticalArrangement = Arrangement.spacedBy(Space.s8)) {
        for (one in chat.answering) key(one.id) { AnsweringRow(one, if (details) stepsOf(one, entries) else emptyList(), details, state) }
    }
}

@Composable private fun AnsweringRow(one: Answering, steps: List<Entry>, details: Boolean, state: AppState) {
    val bot = state.bots.firstOrNull { it.id == one.bot }
    // On the name's line, whatever its steps take below.
    Row(horizontalArrangement = Arrangement.spacedBy(Space.s8)) {
        Row(Modifier.alignByBaseline().atMost(NAME_SHARE), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s8)) {
            if (bot != null) BotAvatar(bot, state.bots, AUTHOR_FACE, animated = false)
            Text(one.name, Modifier.weight(1f, fill = false), style = Type.subheadline.medium, color = bot.nameColor(), maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
        if (one.working) WorkingPill(one.activity.orEmpty(), one.startedAt, one.needsYou, steps, details, Modifier.weight(1f, fill = false).alignByBaseline())
        else Text(tr(if (one.sumsUp) "Sums up at the end" else "Waiting"), Modifier.weight(1f, fill = false).alignByBaseline().padding(vertical = Space.s12),
            style = Type.footnote, color = Palette.tertiary)
    }
}

/** What a name may take of its line, so what its bot does keeps the rest. */
private const val NAME_SHARE = 0.45f

private fun Modifier.atMost(share: Float) = layout { measurable, constraints ->
    measurable.measure(constraints.copy(minWidth = 0, maxWidth = (constraints.maxWidth * share).toInt())).let { layout(it.width, it.height) { it.placeRelative(0, 0) } }
}
