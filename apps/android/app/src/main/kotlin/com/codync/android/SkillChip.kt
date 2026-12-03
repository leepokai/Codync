package com.codync.android

import androidx.compose.foundation.ScrollState
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Stable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.clipRect
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.material3.Text
import com.codync.android.design.Palette
import com.codync.android.design.Symbol
import com.codync.android.design.Type
import com.kyant.shapes.Capsule

/**
 * A picked skill as one token (iOS `SkillChip`, desktop `.skill-chip`): its symbol and name, on a fill step with no line, leading
 * a sent bubble. In the composer a skill is [SkillChips].
 */
@Composable internal fun SkillChip(command: SlashCommand, modifier: Modifier = Modifier) {
    Row(modifier.clip(Capsule()).background(Palette.field).padding(horizontal = 8.dp, vertical = 2.dp).semantics { contentDescription = "/${command.name}" },
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(4.dp)) {
        Symbol(command.icon, size = 13.dp, tint = Palette.text)
        Text(command.title, style = Type.body.copy(fontWeight = FontWeight.Medium), color = Palette.text, maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
}

/**
 * The skills in a composer's text drawn as chips (desktop `chip-editor.ts`, iOS `SkillCapsules`): each `/<id>` word on the chip's
 * fill, a capsule behind the text. Only drawn, so the text, the caret, input methods, dictation, spell check and paste stay the
 * field's own and the draft stays as typed. Give the field [scroll] and [layout] (its `onTextLayout`), and its decorator's box
 * [drawn], which holds only the field at its top left.
 */
@Stable internal class SkillChips(private val text: TextFieldState) {
    /** The field's text layout, once laid out. */
    var layout: (() -> TextLayoutResult?)? = null
    val scroll = ScrollState(0)

    /** Draws [chips] (the ranges of the text that are skills) in [fill] behind the field. */
    fun drawn(chips: (String) -> List<IntRange>, fill: Color): Modifier = Modifier.drawBehind {
        val result = layout?.invoke() ?: return@drawBehind
        val ranges = chips(text.text.toString()).filter { it.last < result.layoutInput.text.length }
        if (ranges.isEmpty()) return@drawBehind
        val pad = 3.dp.toPx()
        val inset = 1.dp.toPx()
        // The field scrolls its text past 8 lines; only what shows gets a chip.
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
