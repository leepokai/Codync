package com.codync.android.design

import androidx.compose.runtime.Composable
import androidx.compose.runtime.ReadOnlyComposable
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.dp
import com.kyant.shapes.RoundedRectangle
import com.kyant.shapes.UnevenRoundedRectangle

/**
 * iOS's own colors, for what Android draws after a control the iPhone takes from the system: its menus, sheets, dialogs
 * and the page a push covers. The system's values, not steps of the design's (docs/design/visual-language.md#what-is-checked).
 */
internal object SystemColors {
    val destructive: Color @Composable @ReadOnlyComposable get() = if (LocalDark.current) Color(0xFFFF453A) else Color(0xFFFF3B30)

    /** A dialog's card, and its capsules at rest and pressed. */
    val card: Color @Composable @ReadOnlyComposable get() = if (LocalDark.current) Color(0xFF262628) else Color(0xFFF6F6F6)
    val button: Color @Composable @ReadOnlyComposable get() = Palette.text.copy(alpha = if (LocalDark.current) 0.12f else 0.08f)
    val buttonPressed: Color @Composable @ReadOnlyComposable get() = Palette.text.copy(alpha = if (LocalDark.current) 0.2f else 0.14f)

    /** A sheet's grabber. */
    val grabber: Color @Composable @ReadOnlyComposable get() = if (LocalDark.current) Color(0xFF5A5A5A) else Color(0xFFC6C6C6)

    /** The dim behind a dialog, behind a sheet, over the app under a long-press menu, and over the page a push covers. */
    val dialogDim = Color.Black.copy(alpha = 0.2f)
    val sheetDim: Color @Composable @ReadOnlyComposable get() = Color.Black.copy(alpha = if (LocalDark.current) 0.48f else 0.2f)
    val menuDim: Color @Composable @ReadOnlyComposable get() = Color.Black.copy(alpha = if (LocalDark.current) 0.3f else 0.14f)
    val pushDim = Color.Black.copy(alpha = 0.12f)

    /** A menu's row that can't be chosen now. */
    val disabled: Color @Composable @ReadOnlyComposable get() = Palette.text.copy(alpha = 0.3f)
}

/** `.ultraThinMaterial` over a dark picture, for [frost]. */
val DarkMaterial = Color.Black.copy(alpha = 0.32f)

/** iOS's own corners for the same controls. */
internal object SystemShapes {
    val menu = RoundedRectangle(26.dp)
    val dialog = RoundedRectangle(34.dp)
    val sheet = UnevenRoundedRectangle(topStart = 40.dp, topEnd = 40.dp)
}
