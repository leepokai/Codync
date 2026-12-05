package com.codync.android

import androidx.compose.foundation.ScrollState
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.runtime.Stable
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.clipRect
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.unit.dp

/**
 * The commands in a composer's text drawn as capsules (desktop `capsule-editor.ts`, iOS `CommandCapsules`): each `/<name>` word where
 * its command acts on the capsule's fill, behind the text. Only drawn, so the text, the caret, input methods, dictation, spell check and paste stay the
 * field's own and the draft stays as typed. Give the field [scroll] and [layout] (its `onTextLayout`), and its decorator's box
 * [drawn], which holds only the field at its top left.
 */
@Stable internal class CommandCapsules(private val text: TextFieldState) {
    /** The field's text layout, once laid out. */
    var layout: (() -> TextLayoutResult?)? = null
    val scroll = ScrollState(0)

    /** Draws [capsules] (the ranges of the text that are command words) in [fill] behind the field. */
    fun drawn(capsules: (String) -> List<IntRange>, fill: Color): Modifier = Modifier.drawBehind {
        val result = layout?.invoke() ?: return@drawBehind
        val ranges = capsules(text.text.toString()).filter { it.last < result.layoutInput.text.length }
        if (ranges.isEmpty()) return@drawBehind
        val pad = 3.dp.toPx()
        val inset = 1.dp.toPx()
        // The field scrolls its text past 8 lines; only what shows gets a capsule.
        clipRect(-pad, 0f, size.width + pad, size.height) {
            for (range in ranges) {
                // A word longer than a line wraps: a capsule on each line it takes.
                val first = result.getLineForOffset(range.first)
                val last = result.getLineForOffset(range.last)
                for (line in first..last) {
                    val left = if (line == first) result.getBoundingBox(range.first).left else result.getLineLeft(line)
                    val right = if (line == last) result.getBoundingBox(range.last).right else result.getLineRight(line)
                    val top = result.getLineTop(line) + inset - scroll.value
                    val height = result.getLineBottom(line) - result.getLineTop(line) - 2 * inset
                    drawRoundRect(fill, Offset(left - pad, top), Size(right - left + 2 * pad, height), CornerRadius(height / 2))
                }
            }
        }
    }
}
