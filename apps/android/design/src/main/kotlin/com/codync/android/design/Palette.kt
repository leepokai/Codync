package com.codync.android.design

import androidx.compose.runtime.Composable
import androidx.compose.runtime.ReadOnlyComposable
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.Color

/** Whether the dark half of each color pair applies; `CodyncTheme` sets it from the system. */
val LocalDark = staticCompositionLocalOf { false }

private fun hex(value: Long) = Color(0xFF000000 or value)

@Composable @ReadOnlyComposable
private fun pair(light: Long, dark: Long) = hex(if (LocalDark.current) dark else light)

/**
 * Black and white: a pure black (or white) ground, grey bubbles, and color that comes only
 * from the bots; amber marks "needs you" and red marks errors. Mirrors CodyncKit `Palette`.
 */
object Palette {
    val background: Color @Composable @ReadOnlyComposable get() = pair(0xFFFFFF, 0x0A0A0A)
    val surface: Color @Composable @ReadOnlyComposable get() = pair(0xF4F4F4, 0x141414)
    val bubbleAgent: Color @Composable @ReadOnlyComposable get() = pair(0xF0F0F0, 0x1C1C1C)
    /** The app's own ground in the glass over a page that needn't follow its theme (an artifact's): in the dark a step above [background], so the glass floats on a dark page too. */
    val glass: Color @Composable @ReadOnlyComposable get() = pair(0xFFFFFF, 0x1C1C1C)
    /** Light glass's own ground: in the dark a step above the buttons that lie on it. */
    val lightGlass: Color @Composable @ReadOnlyComposable get() = pair(0xFFFFFF, 0x262626)
    val bubbleUser: Color @Composable @ReadOnlyComposable get() = pair(0xE2E2E2, 0x363636)
    val border: Color @Composable @ReadOnlyComposable get() = pair(0xE6E6E6, 0x262626)
    val text: Color @Composable @ReadOnlyComposable get() = pair(0x141414, 0xF2F2F2)
    val secondary: Color @Composable @ReadOnlyComposable get() = pair(0x6B6B6B, 0x9A9A9A)
    val tertiary: Color @Composable @ReadOnlyComposable get() = pair(0x767676, 0x929292)
    /** The `field` fill step (docs/design/visual-language.md): a tint of the ink for wells, badges and tracks, so it shows on a card and on the page alike. */
    val field: Color @Composable @ReadOnlyComposable get() = text.copy(alpha = .06f)
    /** The `field-strong` step: pressed, a chosen control, a field on a field. */
    val fieldStrong: Color @Composable @ReadOnlyComposable get() = text.copy(alpha = .12f)
    /** Ink used for fills (primary buttons, the send button, the unread dot). */
    val accentFill: Color @Composable @ReadOnlyComposable get() = pair(0x000000, 0xFFFFFF)
    /** Ink readable as text and tint on the background. */
    val accent: Color @Composable @ReadOnlyComposable get() = pair(0x000000, 0xFFFFFF)
    val onAccent: Color @Composable @ReadOnlyComposable get() = pair(0xFFFFFF, 0x000000)
    val accentDim: Color @Composable @ReadOnlyComposable get() = pair(0xD9D9D9, 0x333333)
    val danger: Color @Composable @ReadOnlyComposable get() = pair(0xC23A2B, 0xF0A7A7)
    /** The ground of a destructive button and of what ends something at once (a call, a turn): a red that keeps its white words readable in both themes. */
    val dangerFill: Color get() = hex(0xC23A2B)
    val onDanger: Color get() = hex(0xFFFFFF)
    /** Behind an error in the conversation. */
    val dangerTint: Color @Composable @ReadOnlyComposable get() = danger.copy(alpha = .12f)
    val warning: Color get() = hex(0xF0A030)
    val onWarning: Color get() = hex(0x000000)
    /** The failed dot and a thread's failed mark: a soft coral red that sits with the amber, not [danger]. */
    val dotFailed: Color @Composable @ReadOnlyComposable get() = pair(0xC4503E, 0xE07A66)
    /** A bot that needs you, in widgets and task cards: readable amber in both modes. */
    val attention: Color @Composable @ReadOnlyComposable get() = pair(0x936000, 0xECAF52)
    /** Behind the message a search opened. */
    val findMatch: Color @Composable @ReadOnlyComposable get() = attention.copy(alpha = .18f)
    val codeBackground: Color @Composable @ReadOnlyComposable get() = pair(0xF4F4F4, 0x111111)
    val added: Color @Composable @ReadOnlyComposable get() = pair(0x2E7D32, 0x8FD18B)
    val removed: Color @Composable @ReadOnlyComposable get() = pair(0xC62828, 0xF0A7A7)
    /** A pull request's state, on its symbol only (`PullGlyph`): GitHub's colors, so it reads at a glance. */
    val pullOpen: Color @Composable @ReadOnlyComposable get() = pair(0x1F883D, 0x3FB950)
    val pullMerged: Color @Composable @ReadOnlyComposable get() = pair(0x8250DF, 0xA371F7)
    val pullClosed: Color @Composable @ReadOnlyComposable get() = pair(0xCF222E, 0xF85149)
    /** What must not follow the theme: paper, a knob, a screen and what lies on a picture; in a mask, what shows. */
    val white: Color get() = hex(0xFFFFFF)
    val black: Color get() = hex(0x000000)
    /** The dark disc or tag on a picture, whose words are white. */
    val shade: Color get() = black.copy(alpha = .6f)
    /** The dim behind a dialog. */
    val scrim: Color get() = black.copy(alpha = .35f)
}
