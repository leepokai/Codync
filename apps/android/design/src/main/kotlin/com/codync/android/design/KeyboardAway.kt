package com.codync.android.design

import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.isImeVisible
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.input.pointer.AwaitPointerEventScope
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.PointerInputChange
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import kotlin.math.abs
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/** What a finger does to have the keyboard go (iOS `KeyboardGesture`). */
enum class KeyboardGesture(val wire: String) { Tap("tap"), Drag("drag") }

/**
 * What has a say in a gesture made while the keyboard is up. The app's root hears every finger first ([putsKeyboardAway]), and
 * a view says its own as the finger comes down, before the root acts.
 */
internal class KeyboardKeeper {
    /** How many things that see to the keyboard themselves have it up ([KeepsKeyboard]). */
    var keeping = 0
    /** The finger came down on a text that scrolls in its own box ([keepsKeyboardWhileScrolled]). */
    var scrollsText = false
    /** This gesture is about the keyboard: the sheet under the finger stays where it is. */
    var holdsSheet = false
    /** The finger that is down dragged the keyboard away, so it taps nothing where it lifts ([ModalDim]). */
    var dragged = false
}

internal val LocalKeyboardKeeper = staticCompositionLocalOf { KeyboardKeeper() }

/**
 * A drag down, or a tap where there is nothing to press, puts the keyboard away: on every page and in every sheet and dialog, whatever
 * is typed there (iOS `putsKeyboardAway`). It only listens: what is under the finger scrolls or is pressed as ever, and a tap on
 * that is no tap on empty ground. [onStayed] hears of a keyboard that is still up a moment later, which is this not working.
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable internal fun Modifier.putsKeyboardAway(keeper: KeyboardKeeper, onStayed: (KeyboardGesture) -> Unit): Modifier {
    val focus = LocalFocusManager.current
    val keyboard = LocalSoftwareKeyboardController.current
    val scope = rememberCoroutineScope()
    val up by rememberUpdatedState(WindowInsets.isImeVisible)
    val stayed by rememberUpdatedState(onStayed)
    return pointerInput(keeper, focus, keyboard) {
        var check: Job? = null
        awaitEachGesture {
            val down = awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
            // Whatever is touched next may ask for the keyboard again.
            check?.cancel()
            keeper.scrollsText = false
            keeper.holdsSheet = up && keeper.keeping == 0
            if (!keeper.holdsSheet) return@awaitEachGesture
            val gesture = keyboardGesture(down) ?: return@awaitEachGesture
            if (gesture == KeyboardGesture.Drag && keeper.scrollsText) return@awaitEachGesture
            focus.clearFocus()
            // A web view (a sign-in's terminal) keeps the keyboard without the focus.
            keyboard?.hide()
            check = scope.launch {
                delay(1.seconds)
                if (up) stayed(gesture)
            }
            if (gesture == KeyboardGesture.Tap) return@awaitEachGesture
            keeper.dragged = true
            while (awaitPointerEvent(PointerEventPass.Final).changes.any { it.pressed }) continue
            keeper.dragged = false
        }
    }
}

/** What the finger that came [down] does: a drag down, a tap nothing on the page took, or (null) anything else. */
private suspend fun AwaitPointerEventScope.keyboardGesture(down: PointerInputChange): KeyboardGesture? {
    var taken = false
    while (true) {
        // What the finger is on has had this event by now, and a button or a text marks what it takes.
        taken = awaitPointerEvent(PointerEventPass.Final).changes.any { it.isConsumed } || taken
        val finger = awaitPointerEvent(PointerEventPass.Initial).changes.firstOrNull { it.id == down.id } ?: return null
        if (!finger.pressed) {
            val lifted = awaitPointerEvent(PointerEventPass.Final)
            System.setProperty("walk", System.getProperty("walk").orEmpty() + "\nWALKTAP at ${down.position} taken=$taken lifted=${lifted.changes.any { it.isConsumed }}")
            return KeyboardGesture.Tap.takeUnless { taken || lifted.changes.any { it.isConsumed } }
        }
        val moved = finger.position - down.position
        if (moved.getDistance() <= viewConfiguration.touchSlop) continue
        // Held first, it picks words or lifts a row.
        val held = finger.uptimeMillis - down.uptimeMillis >= viewConfiguration.longPressTimeoutMillis
        return KeyboardGesture.Drag.takeIf { moved.y > abs(moved.x) && !held }
    }
}

/**
 * While it [keeps] the keyboard, no tap or drag elsewhere puts that away: for what sees to it itself, as a chat's message does, or for
 * typing that goes to another computer's screen.
 */
@Composable fun KeepsKeyboard(keeps: Boolean) {
    val keeper = LocalKeyboardKeeper.current
    if (keeps) DisposableEffect(keeper) {
        keeper.keeping++
        onDispose { keeper.keeping-- }
    }
}

/** [KeepsKeyboard] while this is typed in. */
@Composable fun Modifier.keepsKeyboard(): Modifier {
    var typing by remember { mutableStateOf(false) }
    KeepsKeyboard(typing)
    return onFocusChanged { typing = it.isFocused }
}

/** A drag on a text that is longer than its box scrolls that, and leaves the keyboard up. */
@Composable internal fun Modifier.keepsKeyboardWhileScrolled(scrolls: () -> Boolean): Modifier {
    val keeper = LocalKeyboardKeeper.current
    val now by rememberUpdatedState(scrolls)
    return pointerInput(keeper) {
        awaitEachGesture {
            awaitFirstDown(requireUnconsumed = false)
            keeper.scrollsText = now()
        }
    }
}
