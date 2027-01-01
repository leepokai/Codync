package com.codync.android.design

import androidx.activity.compose.PredictiveBackHandler
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.animateDpAsState
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.selection.selectable
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.layout.Placeable
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.testTagsAsResourceId
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import com.kyant.shapes.Capsule
import kotlinx.coroutines.CancellationException
import kotlin.math.roundToInt

// Codync's screen chrome, as CodyncUI `Chrome.swift` has it: headers, back buttons, the tab bar
// and the push navigation of a `NavigationStack`.

/** A header's title. Two lines of it fill the bar, and a third makes it taller, so the app's own words show whole; a longer name ends in "…". */
@Composable fun HeaderTitle(title: String, textAlign: TextAlign = TextAlign.Start) =
    Text(title, style = Type.body.semibold, color = Palette.text, textAlign = textAlign, maxLines = 3)

/** A modal's title row: title, optional trailing actions, and a close button. */
@Composable fun ModalHeader(title: String, trailing: @Composable RowScope.() -> Unit = {}) = ModalHeader({ HeaderTitle(tr(title)) }, trailing)

@Composable fun ModalHeader(title: @Composable RowScope.() -> Unit, trailing: @Composable RowScope.() -> Unit = {}) = FixedTextSize(BAR_TEXT) {
    val dismiss = LocalDismissModal.current
    Row(Modifier.fillMaxWidth().heightIn(min = 56.dp).padding(start = Space.s20, end = Space.s12),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s8)) {
        Row(Modifier.weight(1f).semantics(mergeDescendants = true) { heading() }, verticalAlignment = Alignment.CenterVertically) { title() }
        trailing()
        IconButton("Close", "xmark", action = dismiss)
    }
}

/** How tall a [ScreenHeader] is, but for a title of two lines in a large text. */
val SCREEN_HEADER_HEIGHT = 52.dp

/** How far the words of a header grow with the reader's text size: two lines of them fill its height then. */
private const val BAR_TEXT = 1.3f

/** A full screen's top bar with just words in the middle. */
@Composable fun ScreenHeader(title: String, leading: @Composable RowScope.() -> Unit, trailing: @Composable RowScope.() -> Unit = {}) =
    ScreenHeader(leading, { HeaderTitle(tr(title), TextAlign.Center) }, trailing)

/** A full screen's top bar: leading, centered title, trailing. */
@Composable fun ScreenHeader(leading: @Composable RowScope.() -> Unit = {}, title: @Composable () -> Unit = {},
    trailing: @Composable RowScope.() -> Unit = {}) = HeaderBar(Palette.background, leading, title, trailing)

/** A [ScreenHeader] with no fill, floating over content that scrolls under it (a `ScrollEdge` keeps it legible). */
@Composable fun FloatingScreenHeader(leading: @Composable RowScope.() -> Unit = {}, title: @Composable () -> Unit = {},
    trailing: @Composable RowScope.() -> Unit = {}) = HeaderBar(Color.Transparent, leading, title, trailing)

@Composable private fun HeaderBar(fill: Color, leading: @Composable RowScope.() -> Unit, title: @Composable () -> Unit,
    trailing: @Composable RowScope.() -> Unit) = FixedTextSize(BAR_TEXT) {
    val buttons = @Composable { shown: @Composable RowScope.() -> Unit ->
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s6), content = shown)
    }
    Layout({
        buttons(leading)
        buttons(trailing)
        Box(Modifier.semantics(mergeDescendants = true) { heading() }, contentAlignment = Alignment.Center) { title() }
    }, Modifier.fillMaxWidth().heightIn(min = SCREEN_HEADER_HEIGHT).background(fill).padding(horizontal = Space.s12)) { (leading, trailing, title), bar ->
        val free = bar.copy(minWidth = 0, minHeight = 0)
        val start = leading.measure(free)
        val end = trailing.measure(free.copy(maxWidth = bar.maxWidth - start.width))
        val gap = Space.s6.roundToPx()
        val left = if (start.width == 0) 0 else start.width + gap
        val right = bar.maxWidth - if (end.width == 0) 0 else end.width + gap
        // The title gets what the buttons leave, in the middle of the bar as long as it has room there.
        val words = title.measure(free.copy(maxWidth = (right - left).coerceAtLeast(0)))
        val tall = maxOf(bar.minHeight, words.height)
        layout(bar.maxWidth, tall) {
            fun Placeable.placeAt(x: Int) = placeRelative(x, (tall - height) / 2)
            start.placeAt(0)
            end.placeAt(bar.maxWidth - end.width)
            words.placeAt(((bar.maxWidth - words.width) / 2).coerceAtMost(right - words.width).coerceAtLeast(left))
        }
    }
}

/** A screen with nothing to show (iOS `EmptyState`): a large symbol, a title and, under it, an optional line. */
@Composable fun EmptyState(symbol: String, title: String, modifier: Modifier = Modifier, message: String? = null) {
    Column(modifier.padding(horizontal = Space.s24), horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(Space.s8, Alignment.CenterVertically)) {
        Symbol(symbol, size = 48.dp, tint = Palette.tertiary)
        Text(tr(title), style = Type.title3.semibold, color = Palette.text, textAlign = TextAlign.Center)
        message?.let { Text(tr(it), style = Type.subheadline, color = Palette.secondary, textAlign = TextAlign.Center) }
    }
}

/** The back button for a pushed screen. */
@Composable fun BackButton(action: () -> Unit) = IconButton("Back", "chevron.left", action = action)

/** A page's title row: the close button on a modal's first page, a back button once pushed in it. */
@Composable fun PageHeader(title: String, pop: (() -> Unit)? = null, icon: String? = null,
    trailing: @Composable RowScope.() -> Unit = {}) {
    val heading: @Composable () -> Unit = {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s8)) {
            if (icon != null) Symbol(icon, size = 24.dp, tint = Palette.text)
            HeaderTitle(tr(title), if (pop != null) TextAlign.Center else TextAlign.Start)
        }
    }
    if (pop != null) ScreenHeader({ BackButton(pop) }, heading, trailing)
    else ModalHeader({ heading() }, trailing)
}

/** A tab's dot at its icon's corner, no number (iOS: `tabDot`, the tab badge's `●` on a clear badge): its [color], what TalkBack says
 *  ([label], translated) and what UI tests find it by ([tag]). */
class TabDot(val color: Color, val label: String, val tag: String)

/** One tab of the system tab bar; [dot] shows at its icon's corner, none when all is seen. */
class TabItem<T>(val value: T, val title: String, val systemImage: String, val dot: TabDot? = null)

/** The iOS 26 tab bar: a floating glass capsule whose selection pill slides between tabs. */
@Composable fun <T> GlassTabBar(selection: T, tabs: List<TabItem<T>>, select: (T) -> Unit, modifier: Modifier = Modifier) {
    val index = tabs.indexOfFirst { it.value == selection }.coerceAtLeast(0)
    BoxWithConstraints(modifier.glass(Capsule()).padding(Space.s4)) {
        // A narrow window shares its width among the tabs.
        val width = minOf(TAB_WIDTH, maxWidth / tabs.size)
        val pill by animateDpAsState(width * index, Motion.layout(), label = "Tab selection")
        Box(Modifier.offset(x = pill).size(width, 54.dp).clip(Capsule()).background(Palette.field))
        Row {
            for (tab in tabs) {
                val on = tab.value == selection
                Column(Modifier.size(width, 54.dp).clip(Capsule()).selectable(on, role = Role.Tab) { select(tab.value) },
                    horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.Center) {
                    Box {
                        Symbol(tab.systemImage, size = 28.dp, tint = Palette.text)
                        tab.dot?.let { dot ->
                            Box(Modifier.align(Alignment.TopEnd).offset(x = 4.dp, y = 1.dp).size(TAB_DOT).clip(CircleShape).background(dot.color)
                                .semantics { contentDescription = dot.label; testTagsAsResourceId = true }.testTag(dot.tag))
                        }
                    }
                    FixedTextSize { Text(tr(tab.title), style = Type.mini.medium, color = Palette.text, maxLines = 1) }
                }
            }
        }
    }
}

private val TAB_WIDTH = 82.dp

/** A tab's dot: small, at its icon's corner without covering it (docs/design/notification-dots.md). */
private val TAB_DOT = 8.dp

/** Whether the tab a view is in shows. A hidden tab stays composed: its pages leave Back alone ([NavStack]), and what it
 *  has open over the app closes ([OverlayCloses]). */
val LocalTabShown = compositionLocalOf { true }

/** Runs [leave] on [what] as the tab a view is in hides, as the view goes, and as another [what] takes its place (iOS
 *  `onDisappear`): a hidden tab stays composed, so what a page turned on has to be let go of there too. */
@Composable fun <T> OnLeave(what: T, leave: (T) -> Unit) {
    val shown = LocalTabShown.current
    val latest by rememberUpdatedState(leave)
    DisposableEffect(what, shown) { onDispose { if (shown) latest(what) } }
}

/**
 * `NavigationStack`: the top screen slides in from the right over the one below, which drifts
 * left and dims; the system back gesture drags it away like the iOS edge swipe.
 */
@Composable fun <T : Any> NavStack(pages: List<T>, key: (T) -> Any, pop: () -> Unit, modifier: Modifier = Modifier,
    content: @Composable (T) -> Unit) {
    // Two pages under one key would take the same keyed slot and saved state, which Compose refuses.
    val stack = onePerKey(pages, key)
    val holder = rememberSaveableStateHolder()
    var shown by remember { mutableStateOf(stack) }
    val away = remember { Animatable(0f) }
    // A page that left the stack is gone, as on iOS: pushed again it starts anew, without the words last typed in it.
    fun show() {
        val kept = stack.map(key)
        shown.map(key).filter { it !in kept }.forEach(holder::removeState)
        shown = stack
    }
    LaunchedEffect(stack) {
        when {
            stack.size > shown.size -> { show(); away.snapTo(1f); away.animateTo(0f, Motion.present()) }
            stack.size < shown.size -> {
                if (away.value < 1f) away.animateTo(1f, Motion.present())
                show(); away.snapTo(0f)
            }
            else -> show()
        }
    }
    PredictiveBackHandler(enabled = LocalTabShown.current && stack.size > 1 && stack == shown) { events ->
        try {
            events.collect { away.snapTo(it.progress * 0.9f) }
            away.animateTo(1f, Motion.layout())
            pop()
        } catch (cancelled: CancellationException) {
            away.animateTo(0f, Motion.layout())
            throw cancelled
        }
    }
    BoxWithConstraints(modifier.fillMaxSize()) {
        val width = with(LocalDensity.current) { maxWidth.toPx() }
        val top = shown.lastOrNull() ?: return@BoxWithConstraints
        val below = shown.getOrNull(shown.size - 2)?.takeIf { away.value > 0f }
        // One keyed slot per page: once the top page has slid away, the page under it becomes the top in the same
        // composition, its state kept (in two separate slots it was composed anew before the old one saved its state,
        // and a list lost its open search on Back).
        for (page in listOfNotNull(below, top)) androidx.compose.runtime.key(key(page)) {
            val under = page != top
            Box(Modifier.fillMaxSize()
                .offset { IntOffset(if (under) (-0.3f * width * (1f - away.value)).roundToInt() else (width * away.value).roundToInt(), 0) }
                .graphicsLayer { shadowElevation = if (!under && away.value > 0f) 16f else 0f }) {
                holder.SaveableStateProvider(key(page)) { content(page) }
                if (under) Box(Modifier.fillMaxSize().graphicsLayer { alpha = 1f - away.value }.background(SystemColors.pushDim))
            }
        }
    }
}

/** [pages] with one page per key: a page whose key comes again goes back to that place, as Back would return there. */
internal fun <T> onePerKey(pages: List<T>, key: (T) -> Any): List<T> =
    pages.fold(emptyList()) { kept, page ->
        val at = kept.indexOfFirst { key(it) == key(page) }
        if (at >= 0) kept.take(at) + page else kept + page
    }

/** A tappable row that dims while pressed (`Button { } .buttonStyle(.plain)`). */
@Composable fun Modifier.plainButton(enabled: Boolean = true, role: Role = Role.Button, action: () -> Unit): Modifier {
    val (source, pressed) = rememberPress()
    return clickable(source, null, enabled = enabled, role = role, onClick = action).graphicsLayer { alpha = if (pressed) 0.6f else 1f }
}

/** A quiet "Beta" pill beside a feature still in beta (iOS `BetaTag`). */
@Composable fun BetaTag() = Text(tr("Beta"), style = Type.caption.semibold, color = Palette.secondary,
    modifier = Modifier.clip(Capsule()).background(Palette.bubbleAgent).padding(horizontal = Space.s6, vertical = Space.s2))
