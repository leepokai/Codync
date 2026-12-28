package com.codync.android

import androidx.compose.animation.core.Animatable
import androidx.compose.foundation.layout.Box
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.TransformOrigin
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.unit.dp
import com.codync.android.core.isToldToThread
import com.codync.android.design.Motion
import com.codync.android.design.reduceMotion

/** A conversation row as [Arrivals] sees it: its id, and whether it is the reader's own message. */
internal data class ArrivingRow(val id: String, val mine: Boolean)

/** The reader's own message: a brief the computer told a thread is not (iOS `ThreadChatView`). */
internal val ChatItem.mine: Boolean
    get() = this is ChatItem.Pending || (this is ChatItem.Message && entry.kind == "user" && !entry.isToldToThread)

/** The rows of a conversation [ConversationList] shows, for [Arrivals]. */
internal fun List<ChatItem>.arriving(): List<ArrivingRow> = map { ArrivingRow(it.id, it.mine) }

/**
 * Rows that pop in (iOS `ConversationLayout`, desktop `.row-in`): those going in at the end after the list first
 * showed, while it follows the newest, and the reader's own message sent as the newest row from anywhere in it (sending
 * brings the chat back down to it). Rows there before the list [opened] on the newest, earlier ones loading above,
 * and rows that came in while reading history stay still.
 */
internal class Arrivals {
    private val seen = HashSet<String>()
    private val fresh = HashSet<String>()

    /**
     * The reader just sent (iOS `ConversationUpdate.sent`): the newest row is their own message and wasn't there before,
     * which brings the list back down. Read before [update] takes the rows in.
     */
    fun sent(rows: List<ArrivingRow>, opened: Boolean) = opened && rows.lastOrNull()?.let { it.mine && it.id !in seen } == true

    fun update(rows: List<ArrivingRow>, following: Boolean, opened: Boolean) {
        if (!opened) {
            rows.mapTo(seen) { it.id }
            return
        }
        val sent = sent(rows, opened)
        val end = rows.indexOfLast { it.id in seen }
        rows.forEachIndexed { i, row ->
            if (seen.add(row.id) && i > end && (following || (sent && i == rows.lastIndex))) fresh += row.id
        }
    }

    fun isFresh(id: String) = id in fresh

    /** Its pop played: brought back into view later, the row stays still. */
    fun played(id: String) {
        fresh -= id
    }
}

/** A row that pops in once when [arrivals] says it just went in, from 12 dp lower at 94 % scale, from its side: 0.24 s, the reader's own 0.4 s. */
@Composable internal fun RowIn(arrivals: Arrivals, id: String, mine: Boolean, content: @Composable () -> Unit) {
    val still = reduceMotion()
    val progress = remember(id) { Animatable(if (arrivals.isFresh(id)) 0f else 1f) }
    LaunchedEffect(id) {
        if (progress.value < 1f) progress.animateTo(1f, if (still) Motion.fade() else if (mine) Motion.send() else Motion.arrival())
        arrivals.played(id)
    }
    Box(Modifier.graphicsLayer {
        val p = progress.value
        alpha = p
        if (!still) {
            translationY = 12.dp.toPx() * (1 - p)
            scaleX = 0.94f + 0.06f * p
            scaleY = scaleX
            transformOrigin = TransformOrigin(if (mine) 1f else 0f, 1f)
        }
    }) { content() }
}
