package com.codync.android

import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.layout.Placeable
import androidx.compose.ui.layout.layoutId
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Dp

/** What a part of a [FairRow] gets of its line. */
internal enum class RowShare {
    /** As much as each other part of this kind, and what a short one leaves. */
    Even,
    /** What all others leave. */
    Rest
}

internal fun Modifier.share(of: RowShare) = layoutId(of)

/** One line of names and what stands between them: a part without a [share] is never cut, the names get the same room, and
 *  what a short one leaves goes to the others. */
@Composable internal fun FairRow(gap: Dp, modifier: Modifier = Modifier, parts: @Composable () -> Unit) {
    Layout(parts, modifier) { measurables, constraints ->
        val space = gap.roundToPx()
        val placed = arrayOfNulls<Placeable>(measurables.size)
        fun of(kind: RowShare?) = measurables.indices.filter { measurables[it].layoutId == kind }
        for (index in of(null)) placed[index] = measurables[index].measure(Constraints())
        val gaps = space * (measurables.size - of(RowShare.Rest).size - 1).coerceAtLeast(0)
        val room = if (constraints.hasBoundedWidth) (constraints.maxWidth - gaps - placed.sumOf { it?.width ?: 0 }).coerceAtLeast(0) else Constraints.Infinity
        val even = of(RowShare.Even)
        val widths = evenly(room, even.map { measurables[it].maxIntrinsicWidth(Constraints.Infinity) })
        even.forEachIndexed { at, index -> placed[index] = measurables[index].measure(Constraints(maxWidth = widths[at])) }
        for (index in of(RowShare.Rest)) {
            val left = if (room == Constraints.Infinity) room else (room - even.sumOf { placed[it]?.width ?: 0 } - space).coerceAtLeast(0)
            placed[index] = measurables[index].measure(Constraints(maxWidth = left))
        }
        // One that went for want of room leaves no gap either.
        val shown = placed.filterNotNull().filter { it.width > 0 }
        val height = shown.maxOfOrNull { it.height } ?: 0
        layout(shown.sumOf { it.width } + space * (shown.size - 1).coerceAtLeast(0), height) {
            var x = 0
            for (part in shown) {
                part.placeRelative(x, (height - part.height) / 2)
                x += part.width + space
            }
        }
    }
}

/** How much of [room] each of those that [want] so much gets: the same, and what one doesn't need goes to the others. */
internal fun evenly(room: Int, want: List<Int>): List<Int> {
    val given = IntArray(want.size)
    var left = room
    want.indices.sortedBy { want[it] }.forEachIndexed { at, index ->
        given[index] = want[index].coerceAtMost(left / (want.size - at))
        left -= given[index]
    }
    return given.toList()
}
