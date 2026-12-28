package com.codync.android.design

import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp

/**
 * The steps of the design's spacing scale, named by their value. Every padding, margin and gap is one; which does what
 * is in docs/design/visual-language.md#spacing.
 */
object Space {
    val s2 = 2.dp
    val s4 = 4.dp
    val s6 = 6.dp
    val s8 = 8.dp
    val s10 = 10.dp
    val s12 = 12.dp
    val s14 = 14.dp
    val s16 = 16.dp
    val s20 = 20.dp
    val s24 = 24.dp
    val s32 = 32.dp
    val s40 = 40.dp
}

/** The design's corners, one scale on every client (docs/design/visual-language.md#shape). */
object Radius {
    val xs = 6.dp
    val s = 10.dp
    val m = 12.dp
    val l = 16.dp
    /** A chat bubble's own corner. */
    val bubble = 18.dp
    val xl = 22.dp
    /** An icon's or a logo's tile, rounded as an app icon is. */
    fun tile(size: Dp) = size * 0.28f
}

/**
 * Text in a room that doesn't grow (a header, a tab's title): the reader's text size counts only up to [most] times the
 * default one (iOS `fixedTextSize()`).
 */
@Composable fun FixedTextSize(most: Float = 1f, content: @Composable () -> Unit) {
    val own = LocalDensity.current
    CompositionLocalProvider(LocalDensity provides if (own.fontScale <= most) own else Density(own.density, most), content = content)
}
