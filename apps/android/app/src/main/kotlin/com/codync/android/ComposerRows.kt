package com.codync.android

import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.calculateEndPadding
import androidx.compose.foundation.layout.calculateStartPadding
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.isImeVisible
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.layout.layout
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.unit.dp
import androidx.compose.ui.util.lerp
import com.codync.android.design.*
import kotlin.math.max
import kotlin.math.roundToInt

/** Where a message box's words stand (iOS `ComposerShape`). */
internal enum class ComposerShape {
    /** In the row of buttons, between them: the box at rest, as low as it gets. */
    Beside,
    /** Over the row, with the box's whole width: tapped, or with words in it. */
    Over,
    /** Nowhere: the row alone, while it dictates with nothing written yet. */
    Unseen;

    companion object {
        /** Of the box [text] is written in, while it has the keyboard ([focused]), is [dictating], or was opened to write in ([opened]). */
        fun of(text: TextFieldState, focused: Boolean, dictating: Boolean = false, opened: Boolean = false) = when {
            dictating && text.text.isEmpty() -> Unseen
            focused || opened || text.text.isNotEmpty() -> Over
            else -> Beside
        }
    }
}

/** The measures of a message box's row. */
internal object ComposerRow {
    /** The box at rest: one row. */
    val height = 48.dp
    val button = 34.dp
    /** How wide the call button is; the others are circles. */
    val call = 46.dp
    /** The room over and under the words, which makes one line as high as a button. */
    val over = Space.s6
}

/**
 * A message box's [words] and its row of [buttons] (iOS `ComposerRows`), the same ones from one [shape] to the next, so the
 * field keeps the keyboard. The box grows from its end (`animateContentSize` around it), and the words go along: [over] is how
 * far they are over the row. [beside]: what the buttons at each end take of the one row. [write] takes the keyboard: the box
 * is its field's, also beside the words.
 */
@Composable internal fun ComposerRows(shape: ComposerShape, over: () -> Float, beside: PaddingValues, write: () -> Unit,
    words: @Composable () -> Unit, buttons: @Composable () -> Unit) {
    val unseen = shape == ComposerShape.Unseen
    val tapped by rememberUpdatedState { if (!unseen) write() }
    Layout({
        // Unseen it still takes what a keyboard types, and keeps the focus.
        Box(if (unseen) Modifier.height(0.dp).alpha(0f).clearAndSetSemantics { } else Modifier.heightIn(min = ComposerRow.button),
            contentAlignment = Alignment.CenterStart) { words() }
        Box { buttons() }
    }, Modifier.pointerInput(Unit) { detectTapGestures { tapped() } }.padding((ComposerRow.height - ComposerRow.button) / 2)) { (text, row), constraints ->
        val start = beside.calculateStartPadding(layoutDirection).roundToPx()
        val ends = start + beside.calculateEndPadding(layoutDirection).roundToPx()
        val gap = Space.s2.roundToPx()
        val width = constraints.maxWidth
        val shared = shape == ComposerShape.Beside
        val written = text.measure(constraints.copy(minWidth = 0, maxWidth = if (shared) max(0, width - ends) else width, minHeight = 0))
        val under = row.measure(constraints.copy(minWidth = width, minHeight = 0))
        // Beside large text the buttons stand at the middle of its last line.
        val line = Type.body.lineHeight.roundToPx() + (ComposerRow.over * 2).roundToPx()
        val rise = if (shared) max(0, (line - under.height) / 2) else 0
        val height = when (shape) {
            ComposerShape.Beside -> max(written.height, under.height)
            ComposerShape.Over -> written.height + under.height + gap * 2
            ComposerShape.Unseen -> under.height
        }
        layout(width, height) {
            val part = over()
            written.placeRelative(lerp(start, 0, part), height - lerp(0, under.height + gap, part) - written.height)
            under.placeRelative(0, height - under.height - rise)
        }
    }
}

/**
 * What of the row waits for the box to be written in: [shown] is 0 until then, where it takes no room. It stays composed, as a
 * sheet or a menu it opened stays open when the keyboard goes, but lies past the screen: Compose takes a tap near a small
 * button for one on it, however small it is.
 */
internal fun Modifier.waits(shown: () -> Float): Modifier = clipToBounds().layout { measurable, constraints ->
    val whole = measurable.measure(constraints)
    val part = shown()
    layout((whole.width * part).roundToInt(), whole.height) {
        if (part > 0f) whole.placeRelativeWithLayer(0, 0) { alpha = part } else whole.place(OUT_OF_REACH, 0)
    }
}

/** Pixels, past any screen's end. */
private const val OUT_OF_REACH = 100_000

/** Back puts the keyboard away and leaves the field the focus; a message box at rest has neither. */
@OptIn(ExperimentalLayoutApi::class)
@Composable internal fun LeavesWithKeyboard(focused: Boolean) {
    val focus = LocalFocusManager.current
    val shown = WindowInsets.isImeVisible
    var typing by remember { mutableStateOf(false) }
    LaunchedEffect(focused, shown) {
        if (focused && typing && !shown) focus.clearFocus()
        typing = focused && shown
    }
}
