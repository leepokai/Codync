package com.codync.android

import androidx.compose.foundation.ScrollState
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.absoluteOffset
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.text.InlineTextContent
import androidx.compose.foundation.text.appendInlineContent
import androidx.compose.foundation.text.input.OutputTransformation
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.AbsoluteAlignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.clipRect
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.text
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.Placeholder
import androidx.compose.ui.text.PlaceholderVerticalAlign
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.style.TextDirection
import androidx.compose.ui.text.style.TextGeometricTransform
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import com.codync.android.design.Palette
import com.codync.android.design.Text
import com.codync.android.design.Type
import com.codync.android.design.translator
import kotlin.math.roundToInt

/** A command word of a text: its `/<name>`'s range and the command it stands for ([SlashCommands.marks]). */
internal data class CommandMark(val range: IntRange, val command: SlashCommand)

/**
 * The commands in a composer's text drawn as capsules (desktop `capsule-editor.ts`, iOS `CommandCapsules`): each `/<name>` word where
 * its command acts on the capsule's fill, with the command's symbol where the `/` is. Only drawn ([look] makes the `/` clear and wide),
 * so the text, the caret, input methods, dictation, spell check and paste stay the field's own and the draft stays as typed. Give the
 * field [look], [scroll] and [layout] (its `onTextLayout`), and its decorator's box [drawn] and [Icons]; the box holds only the field
 * at its top left.
 */
@Stable internal class CommandCapsules(private val text: TextFieldState) {
    /** The field's text layout, once laid out. */
    var layout: (() -> TextLayoutResult?)? = null
    val scroll = ScrollState(0)

    /** The field's text with each capsule's `/` clear and as wide as the capsule's padding, symbol and gap. */
    @Composable fun look(marks: (String) -> List<CommandMark>): OutputTransformation {
        // Stretched, not letter-spaced: Android trims letter spacing at a line's start. The advance grows with the scale
        // but not all of it (the style's tracking stays), so the scale comes from two measures.
        val measurer = rememberTextMeasurer()
        fun slashWidth(scale: Float) = measurer.measure("/", Type.body.copy(textGeometricTransform = TextGeometricTransform(scale))).size.width
        val once = slashWidth(1f)
        val perScale = (slashWidth(5f) - once) / 4f
        val slot = with(LocalDensity.current) { CapsuleShape.slot.toPx() }
        val stretch = TextGeometricTransform(scaleX = 1f + (slot - once) / perScale)
        val padding = with(LocalDensity.current) { CapsuleShape.padding.toSp() }
        val found by rememberUpdatedState(marks)
        // One instance while the box lives: a new one at each keystroke restarts the keyboard's input, which drops letters.
        return remember(stretch, padding) {
            OutputTransformation {
                val typed = asCharSequence().toString()
                found(typed).forEach { (range) ->
                    addStyle(SpanStyle(color = Color.Transparent, textGeometricTransform = stretch), range.first, range.first + 1)
                    // The space after it makes room for the right padding.
                    if (range.last + 1 < typed.length && typed[range.last + 1] == ' ') {
                        addStyle(SpanStyle(letterSpacing = padding), range.last + 1, range.last + 2)
                    }
                }
            }
        }
    }

    /** Draws [marks]' fills in [fill] behind the field. */
    fun drawn(marks: (String) -> List<CommandMark>, fill: Color): Modifier = Modifier.drawBehind {
        val result = layout?.invoke() ?: return@drawBehind
        val found = marks(text.text.toString()).filter { it.range.last < result.layoutInput.text.length }
        // The field scrolls its text past 8 lines; only what shows gets a capsule.
        clipRect(0f, 0f, size.width + CapsuleShape.padding.toPx(), size.height) {
            found.forEach { capsuleFill(result, it.range, scroll.value, fill) }
        }
    }

    /** Each capsule's symbol, over its clear `/`. Placed from the left like the text layout, so right-to-left screens don't mirror it away. */
    @Composable fun BoxScope.Icons(marks: (String) -> List<CommandMark>, agentRegistry: (String) -> String) = Box(
        Modifier.matchParentSize().clipToBounds(), contentAlignment = AbsoluteAlignment.TopLeft,
    ) {
        marks(text.text.toString()).forEach { (range, command) ->
            Box(Modifier.absoluteOffset {
                // Off the box until the text with this word is laid out.
                val result = layout?.invoke()?.takeIf { range.last < it.layoutInput.text.length }
                    ?: return@absoluteOffset IntOffset(0, -CapsuleShape.slot.roundToPx())
                val slash = result.getBoundingBox(range.first)
                IntOffset((slash.left + CapsuleShape.padding.toPx()).roundToInt(),
                    (slash.center.y - CapsuleShape.icon.toPx() / 2).roundToInt() - scroll.value)
            }.size(CapsuleShape.icon)) { CommandIcon(command, agentRegistry, CapsuleShape.icon, Palette.secondary) }
        }
    }
}

/** Each paragraph reads the way its first letter does: Arabic and Hebrew from the right. */
internal val TextStyle.readsItsOwnWay: TextStyle get() = copy(textDirection = TextDirection.Content)

/** A capsule's fill behind [range] of [result], scrolled up by [scrolled]: from its `/`'s slot to the padding past the name's other end
 *  (its left one in a line read from the right), one on each line a word longer than a line takes. */
private fun DrawScope.capsuleFill(result: TextLayoutResult, range: IntRange, scrolled: Int, fill: Color) {
    val first = result.getLineForOffset(range.first)
    val last = result.getLineForOffset(range.last)
    // design-value-ok: keeps the fills of two lines apart, inside the line's own height
    val inset = 1.dp.toPx()
    for (line in first..last) {
        // Every letter's place: in a line read from the right, the word's first isn't its leftmost.
        val boxes = (maxOf(range.first, result.getLineStart(line))..minOf(range.last, result.getLineEnd(line) - 1)).map(result::getBoundingBox)
        if (boxes.isEmpty()) continue
        val padding = CapsuleShape.padding.toPx()
        val left = boxes.minOf { it.left } - if (boxes.first().left > boxes.last().left) padding else 0f
        val width = boxes.maxOf { it.right } - boxes.minOf { it.left } + padding
        val top = result.getLineTop(line) + inset - scrolled
        val height = result.getLineBottom(line) - result.getLineTop(line) - 2 * inset
        drawRoundRect(fill, Offset(left, top), Size(width, height), CornerRadius(CapsuleShape.radius.toPx()))
    }
}

/**
 * A sent message's words, each command it names ([marks]) drawn inline as its capsule: its symbol in place of the `/`, then its title
 * leading the text or its name later on, on the fill (iOS `CapsuleWords`). One run, so the text wraps around it and its lines go back
 * to the bubble's edge, under a leading one too; it reads as typed.
 */
@Composable internal fun CapsuleWords(text: String, marks: List<CommandMark>, agentRegistry: (String) -> String, modifier: Modifier = Modifier) {
    var layout by remember { mutableStateOf<TextLayoutResult?>(null) }
    val slot = with(LocalDensity.current) { CapsuleShape.slot.toSp() }
    val icon = with(LocalDensity.current) { CapsuleShape.icon.toSp() }
    val padding = with(LocalDensity.current) { CapsuleShape.padding.toSp() }
    val translate = translator()
    // Where each capsule stands in the drawn text.
    val drawn = mutableListOf<IntRange>()
    val styled = buildAnnotatedString {
        var afterCapsule = false
        SlashCommands.sentPieces(text, marks, translate).forEach { piece ->
            when (piece) {
                is SentPiece.Words -> {
                    // The space after a capsule makes room for its right padding.
                    if (afterCapsule && piece.text.startsWith(' ')) {
                        withStyle(SpanStyle(letterSpacing = padding)) { append(' ') }
                        append(piece.text.substring(1))
                    } else append(piece.text)
                }
                is SentPiece.Capsule -> {
                    val start = length
                    // The word joiner keeps the symbol and the label on one line.
                    appendInlineContent(piece.command.name, "/\u2060")
                    withStyle(SpanStyle(fontWeight = FontWeight.Medium)) { append(piece.label) }
                    drawn += start until length
                }
            }
            afterCapsule = piece is SentPiece.Capsule
        }
    }
    val inline = marks.associate { (_, command) ->
        command.name to InlineTextContent(Placeholder(slot, icon, PlaceholderVerticalAlign.TextCenter)) {
            Box(Modifier.offset { IntOffset(CapsuleShape.padding.roundToPx(), 0) }.size(CapsuleShape.icon)) {
                CommandIcon(command, agentRegistry, CapsuleShape.icon, Palette.secondary)
            }
        }
    }
    val fill = Palette.field
    val read = if (marks.isEmpty()) Modifier else Modifier.clearAndSetSemantics { this.text = AnnotatedString(text) }
    Text(styled, modifier.then(read).drawBehind {
        val result = layout ?: return@drawBehind
        drawn.filter { it.last < result.layoutInput.text.length }.forEach { capsuleFill(result, it, 0, fill) }
    }, style = Type.body.readsItsOwnWay, color = Palette.text, inlineContent = inline, onTextLayout = { layout = it })
}
