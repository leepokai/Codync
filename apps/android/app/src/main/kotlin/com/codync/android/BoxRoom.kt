package com.codync.android

import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.IntrinsicMeasurable
import androidx.compose.ui.layout.IntrinsicMeasureScope
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.layout.LayoutModifier
import androidx.compose.ui.layout.Measurable
import androidx.compose.ui.layout.MeasurePolicy
import androidx.compose.ui.layout.MeasureResult
import androidx.compose.ui.layout.MeasureScope
import androidx.compose.ui.layout.Placeable
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.codync.android.design.Space
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.delay

// The room a message box has over the keyboard of a small phone (docs/guides/composer.md#on-a-small-phone).

/**
 * The end of a page, with its message box: it stops at [header], the lower end of the page's header. Only what can't do with the room
 * under that ([canDoWith], [RowsToScroll]) goes on over it.
 */
internal fun Modifier.staysUnder(header: Dp): Modifier = this then StaysUnder(header)

/** Equal for the same [header]: a `layout {}` never is, and would lay the whole box out again with every letter typed. */
private data class StaysUnder(val header: Dp) : LayoutModifier {
    override fun MeasureScope.measure(measurable: Measurable, constraints: Constraints): MeasureResult {
        val most = maxOf(constraints.maxHeight - header.roundToPx(), measurable.minIntrinsicHeight(constraints.maxWidth))
        val placed = measurable.measure(constraints.copy(minHeight = 0, maxHeight = most.coerceIn(0, constraints.maxHeight)))
        return layout(placed.width, placed.height) { placed.place(0, 0) }
    }
}

/** This scrolls, so where room is short it can do with [least]. */
internal fun Modifier.canDoWith(least: Dp): Modifier = this then CanDoWith(least)

private data class CanDoWith(val least: Dp) : LayoutModifier {
    override fun MeasureScope.measure(measurable: Measurable, constraints: Constraints): MeasureResult =
        measurable.measure(constraints).let { layout(it.width, it.height) { it.place(0, 0) } }

    override fun IntrinsicMeasureScope.minIntrinsicHeight(measurable: IntrinsicMeasurable, width: Int): Int = least.roundToPx()
}

/**
 * [onCut] hears of this having less height than it can do with ([canDoWith]), once it has been so for a second: some of it is cut, which
 * what gives way before it ([BoxUnderLists]) is there to prevent.
 */
@Composable internal fun Modifier.tellsWhenCut(onCut: () -> Unit): Modifier {
    var cut by remember { mutableStateOf(false) }
    val tell by rememberUpdatedState(onCut)
    LaunchedEffect(cut) {
        if (!cut) return@LaunchedEffect
        // Not what the keyboard or the page cuts for a moment, on its way.
        delay(1.seconds)
        tell()
    }
    return then(remember { TellsWhenCut { cut = it } })
}

private class TellsWhenCut(private val cut: (Boolean) -> Unit) : LayoutModifier {
    override fun MeasureScope.measure(measurable: Measurable, constraints: Constraints): MeasureResult {
        // With no end to the height it is only being asked how high it must be. A dp is rounding.
        if (constraints.hasBoundedHeight) cut(measurable.minIntrinsicHeight(constraints.maxWidth) - constraints.maxHeight > 1.dp.roundToPx())
        return measurable.measure(constraints).let { layout(it.width, it.height) { it.place(0, 0) } }
    }
}

/** The [rows] of a list that scrolls, under each other: where room is short it can do with the first [least] of them. */
@Composable internal fun RowsToScroll(least: Int, modifier: Modifier = Modifier, rows: @Composable () -> Unit) =
    Layout(rows, modifier, FirstRows(least))

private data class FirstRows(val least: Int) : MeasurePolicy {
    override fun MeasureScope.measure(measurables: List<Measurable>, constraints: Constraints): MeasureResult =
        stacked(measurables.map { it.measure(constraints.copy(minWidth = 0, minHeight = 0)) }, constraints.maxWidth)

    override fun IntrinsicMeasureScope.minIntrinsicHeight(measurables: List<IntrinsicMeasurable>, width: Int): Int =
        measurables.take(least).sumOf { it.minIntrinsicHeight(width) }
}

/**
 * A message box, the last of [content], under the lists that show over it (the messages that wait, what a `/` or an `@` offers). Short of
 * room the box's words scroll first, down to the line being typed, then the lists: of several the one at the box keeps its rows longest,
 * since that one is in use, and another with no room for a row goes. Only what is left then goes on over the page's header ([staysUnder]).
 */
@Composable internal fun BoxUnderLists(modifier: Modifier = Modifier, content: @Composable () -> Unit) = Layout(content, modifier, ListsOverBox)

private object ListsOverBox : MeasurePolicy {
    override fun MeasureScope.measure(measurables: List<Measurable>, constraints: Constraints): MeasureResult {
        val gap = Space.s6.roundToPx()
        val least = measurables.map { it.minIntrinsicHeight(constraints.maxWidth) }
        fun Measurable.within(height: Int) =
            measure(if (constraints.hasBoundedHeight) constraints.copy(minHeight = 0, maxHeight = height.coerceAtLeast(0)) else constraints)
        // What the box leaves the lists together.
        var left = constraints.maxHeight - gap * (measurables.size - 1) - least.last()
        val lists = (measurables.size - 2 downTo 0).map { at ->
            // It leaves the others what they can do with, unless that would cut its own first rows.
            val most = (left - least.take(at).sum()).takeIf { it >= least[at] } ?: left
            measurables[at].within(if (at < measurables.size - 2 && most < least[at]) 0 else most).also { left -= it.height }
        }
        return stacked(lists.reversed() + measurables.last().within(left + least.last()), constraints.maxWidth, gap)
    }

    /** All that may go on over the header: the box and the list at it. Another goes before that. */
    override fun IntrinsicMeasureScope.minIntrinsicHeight(measurables: List<IntrinsicMeasurable>, width: Int): Int =
        measurables.takeLast(2).sumOf { it.minIntrinsicHeight(width) } + Space.s6.roundToPx() * (measurables.size - 1)
}

/** [parts] under each other, [gap] apart, on the whole [width]. */
private fun MeasureScope.stacked(parts: List<Placeable>, width: Int, gap: Int = 0): MeasureResult =
    layout(width, parts.sumOf { it.height } + gap * (parts.size - 1)) {
        var top = 0
        for (part in parts) { part.placeRelative(0, top); top += part.height + gap }
    }
