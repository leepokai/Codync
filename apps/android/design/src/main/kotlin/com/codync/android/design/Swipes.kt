package com.codync.android.design

import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.rememberScrollState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.unit.LayoutDirection

/**
 * How a view tells the page it is on that a swipe is its own ([keepsSwipes]), where that page moves with one (the drawer's). The page
 * hears the finger first, so the view says it as the finger comes down.
 */
class SwipeKeeper { var keeps = false }

/** Set by a page that moves; none anywhere else. */
val LocalSwipeKeeper = staticCompositionLocalOf<SwipeKeeper?> { null }

/** A swipe that starts here while [keeps] is this view's own, never the page's (iOS `keepsSwipes`). */
@Composable fun Modifier.keepsSwipes(keeps: () -> Boolean = { true }): Modifier {
    val keeper = LocalSwipeKeeper.current ?: return this
    return asFingerLands { if (keeps()) keeper.keeps = true }
}

/** Runs [say] as a finger comes down here: what listens above this view hears the finger first, and asks a moment later. */
@Composable internal fun Modifier.asFingerLands(say: () -> Unit): Modifier {
    val now by rememberUpdatedState(say)
    return pointerInput(Unit) {
        awaitEachGesture {
            awaitFirstDown(requireUnconsumed = false)
            now()
        }
    }
}

/** Words being edited keep the swipes on them. */
@Composable fun Modifier.keepsSwipesWhileTyping(): Modifier {
    var typing by remember { mutableStateOf(false) }
    return onFocusChanged { typing = it.isFocused }.keepsSwipes { typing }
}

/** Scrolls sideways, and keeps a swipe while that brings something back in from the left: at its start it is the page's. */
@Composable fun Modifier.scrollsAcross(): Modifier {
    val scroll = rememberScrollState()
    val fromRight = LocalLayoutDirection.current == LayoutDirection.Rtl
    return keepsSwipes { if (fromRight) scroll.value < scroll.maxValue else scroll.value > 0 }.horizontalScroll(scroll)
}
