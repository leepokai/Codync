package com.codync.android.design

import androidx.compose.foundation.text.InlineTextContent
import androidx.compose.material3.LocalTextStyle
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.layout
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.material3.Text as MaterialText

/** The room, in ems, under which a name beside an icon says nothing any more. */
private const val LEAST_NAME = 3

/** How a text without room ends. One that doesn't wrap scrolls sideways, and to put its "…" Compose would drop all but its first line. */
private fun ending(wraps: Boolean) = if (wraps) TextOverflow.Ellipsis else TextOverflow.Clip

/**
 * Material's text, but one that has no room for all of its words ends in "…", where Material's stops in the middle of a
 * letter (docs/design/visual-language/text-that-fits.md). The only text a view writes: `tools/phone-text-fit.mjs`.
 */
@Composable fun Text(text: String, modifier: Modifier = Modifier, color: Color = Color.Unspecified, fontFamily: FontFamily? = null,
    textAlign: TextAlign? = null, softWrap: Boolean = true, overflow: TextOverflow = ending(softWrap), maxLines: Int = Int.MAX_VALUE,
    onTextLayout: ((TextLayoutResult) -> Unit)? = null, style: TextStyle = LocalTextStyle.current) =
    MaterialText(text, modifier, color, fontFamily = fontFamily, textAlign = textAlign, overflow = overflow, softWrap = softWrap,
        maxLines = maxLines, onTextLayout = onTextLayout, style = style)

@Composable fun Text(text: AnnotatedString, modifier: Modifier = Modifier, color: Color = Color.Unspecified, textAlign: TextAlign? = null,
    softWrap: Boolean = true, overflow: TextOverflow = ending(softWrap), maxLines: Int = Int.MAX_VALUE,
    inlineContent: Map<String, InlineTextContent> = emptyMap(), onTextLayout: (TextLayoutResult) -> Unit = {},
    style: TextStyle = LocalTextStyle.current) =
    MaterialText(text, modifier, color, textAlign = textAlign, overflow = overflow, softWrap = softWrap, maxLines = maxLines,
        inlineContent = inlineContent, onTextLayout = onTextLayout, style = style)

/**
 * [count] ems of this text: the most room a name gets in a chip, growing with the text size. The size first, then times
 * [count]: the system hardly makes a text as large as a width any larger.
 */
@Composable fun TextStyle.ems(count: Int): Dp = with(LocalDensity.current) { fontSize.toDp() * count }

/** The height of a line of this text, which keeps step with its letters as they grow (the system would grow the larger number less). */
@Composable fun TextStyle.line(): Dp = with(LocalDensity.current) { fontSize.toDp() * (lineHeight.value / fontSize.value) }

/**
 * For words beside the icon that says the same: where not even a short one has room they go whole, not down to an "…".
 * The app's own words ([whole]) never end in "…", so they go as soon as they don't fit.
 */
fun Modifier.goneWithoutRoom(whole: Boolean = false) = layout { measurable, constraints ->
    val room = constraints.maxWidth
    val tight = whole || room < Type.body.fontSize.toPx() * LEAST_NAME
    if (tight && measurable.maxIntrinsicWidth(constraints.maxHeight) > room) layout(0, 0) {}
    else measurable.measure(constraints).let { layout(it.width, it.height) { it.placeRelative(0, 0) } }
}
