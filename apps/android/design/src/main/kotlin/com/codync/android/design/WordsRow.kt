package com.codync.android.design

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Dp

/** The width a row's words keep, in ems of its text: under it a sentence runs down a column of single words. */
private const val LEAST_WORDS = 8

/**
 * Words with a value or a control at the end of their row: [beside] stands next to them while they keep the room to be
 * read, else under them, on as many lines as it takes (docs/design/visual-language/text-that-fits.md). iOS `WordsRow`,
 * the desktop's `grow="words"`.
 */
@Composable fun WordsRow(modifier: Modifier = Modifier, gap: Dp = Space.s12, words: @Composable ColumnScope.() -> Unit,
    beside: @Composable RowScope.() -> Unit) {
    Layout({
        Column(verticalArrangement = Arrangement.spacedBy(Space.s2), content = words)
        SideBySide(gap = gap, content = beside)
    }, modifier.fillMaxWidth()) { (words, beside), constraints ->
        val width = constraints.maxWidth
        val end = beside.measure(Constraints(maxWidth = width))
        val left = if (end.width == 0) width else width - end.width - gap.roundToPx()
        val fits = left >= Type.body.fontSize.toPx() * LEAST_WORDS || words.maxIntrinsicWidth(Constraints.Infinity) <= left
        val said = words.measure(Constraints(maxWidth = if (fits) left else width))
        val height = if (fits) maxOf(said.height, end.height) else said.height + Space.s8.roundToPx() + end.height
        layout(width, height) {
            said.placeRelative(0, if (fits) (height - said.height) / 2 else 0)
            if (fits) end.placeRelative(width - end.width, (height - end.height) / 2) else end.placeRelative(0, height - end.height)
        }
    }
}

/**
 * Buttons, or a control and its words, side by side: what has no room beside the others goes to the next line, where a
 * `Row` would squeeze it to nothing.
 */
@Composable fun SideBySide(gap: Dp = Space.s8, alignment: Alignment.Horizontal = Alignment.Start, content: @Composable RowScope.() -> Unit) =
    FlowRow(horizontalArrangement = Arrangement.spacedBy(gap, alignment), verticalArrangement = Arrangement.spacedBy(Space.s8),
        itemVerticalAlignment = Alignment.CenterVertically) { content() }
