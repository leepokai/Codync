package com.codync.android

import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.IntrinsicMeasurable
import androidx.compose.ui.layout.IntrinsicMeasureScope
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.layout.LayoutModifier
import androidx.compose.ui.layout.Measurable
import androidx.compose.ui.layout.MeasurePolicy
import androidx.compose.ui.layout.MeasureResult
import androidx.compose.ui.layout.MeasureScope
import androidx.compose.ui.layout.layout
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Dp
import com.codync.android.design.Space

// The room a message box has over the keyboard of a small phone (docs/guides/composer.md#on-a-small-phone).

/**
 * The end of a page, with its message box: it stops at [header], the lower end of the page's header. Only what can't do with the room
 * under that ([canDoWith], [RowsToScroll]) goes on over it.
 */
internal fun Modifier.staysUnder(header: Dp): Modifier = layout { end, room ->
    val most = maxOf(room.maxHeight - header.roundToPx(), end.minIntrinsicHeight(room.maxWidth))
    val placed = end.measure(room.copy(minHeight = 0, maxHeight = most.coerceIn(0, room.maxHeight)))
    layout(placed.width, placed.height) { placed.place(0, 0) }
}

/** This scrolls, so where room is short it can do with [least]. */
internal fun Modifier.canDoWith(least: Dp): Modifier = this then CanDoWith(least)

private data class CanDoWith(val least: Dp) : LayoutModifier {
    override fun MeasureScope.measure(measurable: Measurable, constraints: Constraints): MeasureResult =
        measurable.measure(constraints).let { layout(it.width, it.height) { it.place(0, 0) } }

    override fun IntrinsicMeasureScope.minIntrinsicHeight(measurable: IntrinsicMeasurable, width: Int): Int = least.roundToPx()
}

/** The [rows] of a list that scrolls, under each other: where room is short it can do with the first [least] of them. */
@Composable internal fun RowsToScroll(least: Int, rows: @Composable () -> Unit) = Layout(rows, measurePolicy = remember(least) { FirstRows(least) })

private class FirstRows(private val least: Int) : MeasurePolicy {
    override fun MeasureScope.measure(measurables: List<Measurable>, constraints: Constraints): MeasureResult {
        val rows = measurables.map { it.measure(constraints.copy(minHeight = 0)) }
        return layout(constraints.maxWidth, rows.sumOf { it.height }) {
            var top = 0
            for (row in rows) { row.placeRelative(0, top); top += row.height }
        }
    }

    override fun IntrinsicMeasureScope.minIntrinsicHeight(measurables: List<IntrinsicMeasurable>, width: Int): Int =
        measurables.take(least).sumOf { it.minIntrinsicHeight(width) }
}

/**
 * A message box, the last of [content], under the lists that show over it (the messages that wait, what a `/` or an `@` offers). Short of
 * room the box's words scroll first, down to the line being typed, then the lists: of several the one at the box keeps its rows longest,
 * since that one is in use, and another with no room for a row goes.
 */
@Composable internal fun BoxUnderLists(modifier: Modifier = Modifier, content: @Composable () -> Unit) = Layout(content, modifier) { parts, room ->
    val gap = Space.s6.roundToPx()
    val least = parts.map { it.minIntrinsicHeight(room.maxWidth) }
    fun Measurable.within(height: Int) =
        measure(if (room.hasBoundedHeight) room.copy(minHeight = 0, maxHeight = height.coerceAtLeast(0)) else room)
    // What the box leaves the lists together.
    var left = room.maxHeight - gap * (parts.size - 1) - least.last()
    val lists = (parts.size - 2 downTo 0).map { at ->
        val most = maxOf(left - least.take(at).sum(), minOf(left, least[at]))
        parts[at].within(if (at < parts.size - 2 && most < least[at]) 0 else most).also { left -= it.height }
    }
    val stack = lists.reversed() + parts.last().within(left + least.last())
    layout(room.maxWidth, stack.sumOf { it.height } + gap * lists.size) {
        var top = 0
        for (part in stack) { part.placeRelative(0, top); top += part.height + gap }
    }
}
