package com.codync.android

import androidx.compose.ui.graphics.Color
import androidx.glance.color.ColorProvider

/**
 * The palette on the Home Screen: Glance takes both values of a color and picks one itself, so it can't read
 * [com.codync.android.design.Palette]. `tools/phone-palette-test.mjs` checks that each holds the token it is named for.
 */
internal object WidgetPalette {
    val text = ColorProvider(day = Color(0xFF141414), night = Color(0xFFF2F2F2))
    val secondary = ColorProvider(day = Color(0xFF6B6B6B), night = Color(0xFF9A9A9A))
    val tertiary = ColorProvider(day = Color(0xFF767676), night = Color(0xFF929292))
    val attention = ColorProvider(day = Color(0xFF936000), night = Color(0xFFECAF52))
    val danger = ColorProvider(day = Color(0xFFC23A2B), night = Color(0xFFF0A7A7))
    val bubbleAgent = ColorProvider(day = Color(0xFFF0F0F0), night = Color(0xFF1C1C1C))
    val border = ColorProvider(day = Color(0xFFE6E6E6), night = Color(0xFF262626))

    /** A widget's own ground, a step off the wallpaper: the page's white, and in the dark the `surface`. */
    val ground = ColorProvider(day = Color(0xFFFFFFFF), night = Color(0xFF141414))
}
