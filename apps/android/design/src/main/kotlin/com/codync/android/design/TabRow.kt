package com.codync.android.design

import android.view.accessibility.AccessibilityManager
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.animateDpAsState
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.testTagsAsResourceId
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import com.kyant.shapes.Capsule
import kotlin.math.roundToInt

/** A tab's dot at its icon's corner, no number (docs/design/notification-dots.md): its [color], what TalkBack says ([label],
 *  translated) and what UI tests find it by ([tag]). */
class TabDot(val color: Color, val label: String, val tag: String)

/** One tab of a [TabRow]: its [symbol], [chosen] while the tab is in front. Its [title] is read out, never drawn. */
class TabItem<T>(val value: T, val title: String, val symbol: String, val chosen: String = symbol, val dot: TabDot? = null)

/** How tall a [TabRow] is: taller than what it draws, so a thumb finds each tab. */
val TAB_ROW_HEIGHT = 52.dp
private val TAB_WIDTH = 86.dp
/** The box each icon is drawn in, which has them as large as the iPhone's. */
private val ICON = 26.dp

/**
 * The tabs as icons alone, on the page's own ground (iOS `TabRow`): a capsule slides under the chosen one, and goes
 * along with a finger that slides over them: the tab it lifts from is picked, none on the way. Nothing here grows with the reader's
 * text size, as in a system bar. [select] hears every tap, also one on the tab in front; [slid] each slide, with whether it picked another.
 */
@Composable fun <T> TabRow(selection: T, tabs: List<TabItem<T>>, select: (T) -> Unit, modifier: Modifier = Modifier, slid: (Boolean) -> Unit = {}) {
    val front = tabs.indexOfFirst { it.value == selection }.coerceAtLeast(0)
    // How far along the row a finger has the ground.
    var held by remember { mutableStateOf<Dp?>(null) }
    val under by animateDpAsState(held ?: (TAB_WIDTH * front), if (held == null) Motion.layout() else Motion.spring(0.12f), label = "Tab selection")
    val over = held?.let { (it / TAB_WIDTH).roundToInt() } ?: front
    val lifted by rememberUpdatedState { on: Int ->
        slid(on != front)
        if (on != front) select(tabs[on].value)
    }
    Box(modifier.keepsSwipes().slides(tabs.size, { held = it }) { lifted(it) }) {
        Box(Modifier.offset { IntOffset(under.roundToPx(), 0) }.size(TAB_WIDTH, TAB_ROW_HEIGHT), contentAlignment = Alignment.Center) {
            Box(Modifier.size(64.dp, 40.dp).clip(Capsule()).background(Palette.fieldStrong))
        }
        // A card and a page can have a tab's name, so flows find a tab by its id.
        Row(Modifier.selectableGroup().semantics { testTagsAsResourceId = true }) {
            tabs.forEachIndexed { at, tab -> TabPlace(tab, tab.value == selection, at == over) { select(tab.value) } }
        }
    }
}

/** Tells [hold] where a finger sliding over [count] tabs has the ground, null once it is off them, and [lift] the tab it lifts from. */
@Composable private fun Modifier.slides(count: Int, hold: (Dp?) -> Unit, lift: (Int) -> Unit): Modifier {
    val fromRight = LocalLayoutDirection.current == LayoutDirection.Rtl
    return pointerInput(count, fromRight) {
        var at = 0.dp
        fun follow(x: Float) {
            val along = (if (fromRight) size.width - x else x).toDp() - TAB_WIDTH / 2
            at = along.coerceIn(0.dp, TAB_WIDTH * (count - 1))
            hold(at)
        }
        detectHorizontalDragGestures(onDragStart = { follow(it.x) }, onDragCancel = { hold(null) }, onDragEnd = {
            lift((at / TAB_WIDTH).roundToInt())
            hold(null)
        }) { change, _ -> follow(change.position.x) }
    }
}

/** The name is the icon's and the dot says itself: TalkBack reads both as one tab. [lit]: the ground is under it. */
@Composable private fun TabPlace(tab: TabItem<*>, chosen: Boolean, lit: Boolean, select: () -> Unit) {
    val (source, pressed) = rememberPress()
    Box(Modifier.testTag("tab-${tab.value}".lowercase()).size(TAB_WIDTH, TAB_ROW_HEIGHT)
        .selectable(chosen, source, null, role = Role.Tab, onClick = select).pressScale(pressed), contentAlignment = Alignment.Center) {
        Box {
            Symbol(if (lit) tab.chosen else tab.symbol, size = ICON, tint = if (lit) Palette.text else Palette.secondary,
                contentDescription = tr(tab.title))
            TabDotMark(tab.dot, Modifier.align(Alignment.TopEnd).offset(Space.s6, -Space.s4))
        }
    }
}

/** The dot in a ring of the page's color, which sets it off from the icon. */
@Composable private fun TabDotMark(dot: TabDot?, modifier: Modifier) {
    val shown = lastOf(dot)
    AnimatedVisibility(dot != null, modifier, enter = fadeIn(Motion.fade()), exit = fadeOut(Motion.fade())) {
        if (shown != null) Box(Modifier.clip(CircleShape).background(Palette.background).padding(Space.s2).size(9.dp).clip(CircleShape).background(shown.color)
            .semantics { contentDescription = shown.label; testTagsAsResourceId = true }.testTag(shown.tag))
    }
}

/**
 * What a page ends in under a [TabRow] that stands [gap] over the window's end: its own color, which the page above fades
 * into, so nothing runs under an icon. A wash and no blur: it is drawn with every step of a scroll.
 */
@Composable fun TabRowGround(gap: Dp, modifier: Modifier = Modifier) {
    val ground = Palette.background
    Column(modifier.fillMaxWidth()) {
        Box(Modifier.fillMaxWidth().height(Space.s32).background(Brush.verticalGradient(listOf(ground.copy(alpha = 0f), ground))))
        Box(Modifier.fillMaxWidth().height(TAB_ROW_HEIGHT + gap).background(ground).keepsTaps())
    }
}

/** Whether a keyboard covers the end of the window: a [TabRow] gives way to it. */
@Composable fun keyboardUp(): Boolean {
    val keyboard = WindowInsets.ime
    val density = LocalDensity.current
    val up by remember(keyboard, density) { derivedStateOf { keyboard.getBottom(density) > 0 } }
    return up
}

/** Whether TalkBack reads out what the finger finds: a [TabRow] stays where it was heard then. */
@Composable fun screenReaderOn(): Boolean {
    val manager = LocalContext.current.getSystemService(AccessibilityManager::class.java)
    var on by remember(manager) { mutableStateOf(manager.isTouchExplorationEnabled) }
    DisposableEffect(manager) {
        val listener = AccessibilityManager.TouchExplorationStateChangeListener { on = it }
        manager.addTouchExplorationStateChangeListener(listener)
        onDispose { manager.removeTouchExplorationStateChangeListener(listener) }
    }
    return on
}
