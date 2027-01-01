package com.codync.android.design

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.currentCompositionLocalContext
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.pointer.pointerInput

/**
 * Sheets, menus and dialogs draw in the app's own window, above everything, so their glass can
 * refract what's under them (a system popup window can't see the app's layers).
 */
class OverlayHost internal constructor() {
    internal val entries = mutableStateListOf<Entry>()

    internal class Entry(val content: @Composable () -> Unit)
}

private val LocalOverlayHost = staticCompositionLocalOf<OverlayHost?> { null }

/**
 * The app root: content, then every open overlay in the order it opened. Wherever something is typed, a drag down or a tap on
 * empty ground puts the keyboard away ([putsKeyboardAway]); [onKeyboardStayed] hears of one that didn't go.
 */
@Composable fun OverlayRoot(onKeyboardStayed: (KeyboardGesture) -> Unit = {}, content: @Composable () -> Unit) {
    val host = remember { OverlayHost() }
    val keyboard = remember { KeyboardKeeper() }
    CompositionLocalProvider(LocalOverlayHost provides host, LocalKeyboardKeeper provides keyboard) {
        Box(Modifier.fillMaxSize().putsKeyboardAway(keyboard, onKeyboardStayed)) {
            content()
            for (entry in host.entries) key(entry) { entry.content() }
        }
    }
}

/** Draws `content` on top of the app while this stays composed, keeping the caller's locals. */
@Composable fun Overlay(content: @Composable () -> Unit) {
    val host = requireNotNull(LocalOverlayHost.current) { "Overlay needs an OverlayRoot" }
    val locals by rememberUpdatedState(currentCompositionLocalContext)
    val latest by rememberUpdatedState(content)
    val entry = remember { OverlayHost.Entry { CompositionLocalProvider(locals) { latest() } } }
    DisposableEffect(entry) {
        host.entries.add(entry)
        onDispose { host.entries.remove(entry) }
    }
}

/** What an [Overlay] shows closes on Back, and as the tab it is in hides: a link that opens another tab isn't left behind it. */
@Composable internal fun OverlayCloses(open: Boolean, close: () -> Unit) {
    val onScreen = LocalTabShown.current
    val latest by rememberUpdatedState(close)
    BackHandler(open, close)
    LaunchedEffect(onScreen, open) { if (!onScreen && open) latest() }
}

/**
 * The dimmed app behind a sheet, dialog or panel: a tap on it [dismiss]es, like the system's. Draw it beside the card,
 * never around it: a clickable parent would merge the card's words into one element for TalkBack.
 */
@Composable fun ModalDim(color: Color, dismiss: () -> Unit) {
    val keyboard = LocalKeyboardKeeper.current
    // A click is also a finger that moved and lifts on the same thing, which a drag down on all this always does.
    val tapped = { if (!keyboard.dragged) dismiss() }
    Box(Modifier.fillMaxSize().background(color).clickable(remember { MutableInteractionSource() }, null, onClick = tapped))
}

/**
 * Taps on what lies over something else stop here instead of falling through to it: from a modal's card to the [ModalDim]
 * behind, from a bar or a card over the chat to the link in the message there. Not a click: a clickable would merge
 * everything in the card into one element for TalkBack and the tests. The buttons in it, or around it, still get theirs.
 */
fun Modifier.keepsTaps(): Modifier = pointerInput(Unit) {}
