package com.codync.android

import androidx.compose.foundation.clickable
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
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.IntrinsicMeasurable
import androidx.compose.ui.layout.IntrinsicMeasureScope
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.layout.Measurable
import androidx.compose.ui.layout.MeasurePolicy
import androidx.compose.ui.layout.MeasureResult
import androidx.compose.ui.layout.MeasureScope
import androidx.compose.ui.layout.layout
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.dp
import androidx.compose.ui.util.lerp
import com.codync.android.design.*
import com.kyant.shapes.Capsule
import kotlin.math.max
import kotlin.math.roundToInt
import kotlin.time.Duration.Companion.milliseconds
import kotlinx.coroutines.delay

/** Where a message box's words stand (iOS `ComposerShape`). */
internal enum class ComposerShape {
    /** In the row of buttons, between them: the box at rest, as low as it gets. */
    Beside,
    /** Over the row, with the box's whole width: while it is written in. */
    Over,
    /** Nowhere: the row alone, while it dictates with nothing written yet. */
    Unseen;

    companion object {
        /** Of a box that is [written] in, or was opened to write in; [empty], it makes way while it is [dictating]. */
        fun of(written: Boolean, empty: Boolean = false, dictating: Boolean = false) = when {
            dictating && empty -> Unseen
            written || dictating -> Over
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
@Composable internal fun ComposerRows(shape: ComposerShape, over: () -> Float, beside: PaddingValues, write: () -> Unit, modifier: Modifier = Modifier,
    words: @Composable () -> Unit, buttons: @Composable () -> Unit) {
    val unseen = shape == ComposerShape.Unseen
    val tapped by rememberUpdatedState { if (!unseen) write() }
    Layout({
        // Unseen it still takes what a keyboard types, and keeps the focus.
        Box(if (unseen) Modifier.height(0.dp).alpha(0f).clearAndSetSemantics { } else Modifier.heightIn(min = ComposerRow.button),
            contentAlignment = Alignment.CenterStart) { words() }
        Box { buttons() }
    }, modifier.pointerInput(Unit) { detectTapGestures { tapped() } }.padding((ComposerRow.height - ComposerRow.button) / 2), WordsAndRow(shape, over, beside))
}

private class WordsAndRow(private val shape: ComposerShape, private val over: () -> Float, private val beside: PaddingValues) : MeasurePolicy {
    private val shared = shape == ComposerShape.Beside

    private fun IntrinsicMeasureScope.start() = beside.calculateStartPadding(layoutDirection).roundToPx()
    private fun IntrinsicMeasureScope.ends() = start() + beside.calculateEndPadding(layoutDirection).roundToPx()

    private fun IntrinsicMeasureScope.height(words: Int, row: Int) = when (shape) {
        ComposerShape.Beside -> max(words, row)
        ComposerShape.Over -> words + row + Space.s2.roundToPx() * 2
        ComposerShape.Unseen -> row
    }

    override fun MeasureScope.measure(measurables: List<Measurable>, constraints: Constraints): MeasureResult {
        val (text, row) = measurables
        val start = start()
        val gap = Space.s2.roundToPx()
        val width = constraints.maxWidth
        // The row first: where there is no room for all of the words, they scroll.
        val under = row.measure(constraints.copy(minWidth = width, minHeight = 0))
        val rest = if (!constraints.hasBoundedHeight || shape != ComposerShape.Over) constraints.maxHeight else max(0, constraints.maxHeight - under.height - gap * 2)
        val written = text.measure(Constraints(maxWidth = if (shared) max(0, width - ends()) else width, maxHeight = rest))
        // Beside large text the buttons stand at the middle of its last line.
        val line = Type.body.lineHeight.roundToPx() + (ComposerRow.over * 2).roundToPx()
        val rise = if (shared) max(0, (line - under.height) / 2) else 0
        val height = height(written.height, under.height)
        return layout(width, height) {
            val part = over()
            written.placeRelative(lerp(start, 0, part), height - lerp(0, under.height + gap, part) - written.height)
            under.placeRelative(0, height - under.height - rise)
        }
    }

    override fun IntrinsicMeasureScope.minIntrinsicHeight(measurables: List<IntrinsicMeasurable>, width: Int): Int =
        height(measurables[0].minIntrinsicHeight(if (shared) max(0, width - ends()) else width), measurables[1].minIntrinsicHeight(width))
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

/** Whether a message box is written in. What stands around it follows that, and what is opened from it holds it as it is (iOS `BoxOpening`). */
@Stable internal class BoxOpening {
    /** It has the keyboard, or had it when something was opened from it. */
    var isOpen by mutableStateOf(false)
    /** The model panel is asked for from the box at rest, where its button doesn't show. */
    var asksModel by mutableStateOf(false)
    private var holds by mutableIntStateOf(0)
    val isHeld get() = holds > 0

    fun askModel(by: MessageBoxModel) {
        Analytics.capture(AnalyticsEvent.MessageBoxModelOpened(by))
        asksModel = true
    }

    fun hold() { holds++ }
    fun release() { holds-- }
}

internal val LocalBoxOpening = compositionLocalOf<BoxOpening?> { null }

/** What a message box runs on, for TalkBack at rest; on a fallback, whether the login that stands in for is back ([recovered], else null). */
internal data class BoxModel(val name: String, val recovered: Boolean? = null)

/** A panel or a picker opened from a message box is [up]: the box under it stays as it is. */
@Composable internal fun HoldsBox(up: Boolean, opening: BoxOpening? = LocalBoxOpening.current) {
    if (up && opening != null) DisposableEffect(opening) {
        opening.hold()
        onDispose { opening.release() }
    }
}

/** A model panel, [up] or not, that the box at rest opens too. */
@Composable internal fun OpensForBox(up: Boolean, opening: BoxOpening? = LocalBoxOpening.current, open: () -> Unit) {
    HoldsBox(up, opening)
    val asked = opening?.asksModel == true
    LaunchedEffect(asked) {
        if (!asked) return@LaunchedEffect
        opening?.asksModel = false
        open()
    }
}

/** ↪ on a box at rest: its chat or thread runs on a fallback, with a dot once the login it stands in for is back ([recovered]). */
@Composable internal fun RestingFallback(recovered: Boolean, open: () -> Unit) =
    Box(Modifier.testTag("fallback-mark").size(ComposerRow.button).clip(Capsule()).clickable(role = Role.Button, onClick = open), contentAlignment = Alignment.Center) {
        FallbackMark(recovered)
    }

/**
 * [opening] follows the field: it is open while that is [focused], and stays so behind what was opened from it ([HoldsBox], or an app of
 * its own, as the photo picker), after which it is on with the writing. Back puts the keyboard away and leaves the field the focus;
 * a message box at rest has neither.
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable internal fun FollowsWriting(opening: BoxOpening, focused: Boolean, focus: FocusRequester) {
    val manager = LocalFocusManager.current
    val keyboard = LocalSoftwareKeyboardController.current
    val shown = WindowInsets.isImeVisible
    val inFront = LocalWindowInfo.current.isWindowFocused
    val onScreen = LocalTabShown.current
    var typing by remember { mutableStateOf(false) }
    var wasAway by remember { mutableStateOf(false) }
    LaunchedEffect(focused, shown, inFront) {
        if (!inFront) wasAway = true
        else if (!focused || shown) { typing = focused; wasAway = false }
        else if (typing) {
            if (wasAway) { keyboard?.show(); delay(COMES_BACK) }
            manager.clearFocus()
        }
    }
    // Opened from it while it was written in, until the writing had the time to go on.
    var returning by remember { mutableStateOf(false) }
    val writing by rememberUpdatedState(focused)
    LaunchedEffect(focused, opening.isHeld, returning) { if (!opening.isHeld && !returning) opening.isOpen = focused }
    LaunchedEffect(opening.isHeld) {
        if (opening.isHeld) returning = opening.isOpen
        else if (returning) {
            if (!writing && onScreen) focus.requestFocus()
            delay(COMES_BACK)
            Analytics.capture(AnalyticsEvent.MessageBoxReturned(writing))
            returning = false
        }
    }
}

/** How long the keyboard has to come back under what closes. */
private val COMES_BACK = 600.milliseconds
