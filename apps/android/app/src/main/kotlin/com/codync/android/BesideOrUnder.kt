package com.codync.android

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.codync.android.design.Space

/**
 * [end] at the right of [start] where the line leaves [start] its whole width (or [least] of it, when given); else under it,
 * where both have the whole width, [pad] above and below them: nothing is cut off on a narrow screen or at larger text sizes.
 */
@Composable internal fun BesideOrUnder(modifier: Modifier = Modifier, least: Dp? = null, pad: Dp = 0.dp, start: @Composable () -> Unit,
    end: @Composable () -> Unit) {
    Layout({ Box { start() }; Box { end() } }, modifier.fillMaxWidth()) { (starts, ends), constraints ->
        val width = constraints.maxWidth
        val endWidth = ends.maxIntrinsicWidth(constraints.maxHeight)
        val gap = if (endWidth > 0) Space.s8.roundToPx() else 0
        val kept = least?.roundToPx() ?: starts.maxIntrinsicWidth(constraints.maxHeight)
        if (endWidth == 0 || endWidth + gap + kept <= width) {
            val shownEnd = ends.measure(Constraints(maxWidth = endWidth))
            val shown = starts.measure(Constraints(maxWidth = (width - endWidth - gap).coerceAtLeast(0)))
            val height = maxOf(shown.height, shownEnd.height, constraints.minHeight)
            layout(width, height) {
                shown.place(0, (height - shown.height) / 2)
                shownEnd.place(width - shownEnd.width, (height - shownEnd.height) / 2)
            }
        } else {
            val shown = starts.measure(Constraints(maxWidth = width))
            val shownEnd = ends.measure(Constraints(maxWidth = width))
            val top = pad.roundToPx()
            val under = top + shown.height + 6.dp.roundToPx()
            layout(width, under + shownEnd.height + top) {
                shown.place(0, top)
                shownEnd.place(0, under)
            }
        }
    }
}
