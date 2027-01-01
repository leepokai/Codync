package com.codync.android

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBars
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.semantics.testTagsAsResourceId
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.codync.android.core.NotificationDot
import com.codync.android.design.*
import com.kyant.shapes.Capsule

// The pieces a screen's header shares (the chat, the drawer, and the tabs with their pages).

/** A glass button in a header. */
internal val HEADER_BUTTON = 44.dp

/** From the status bar to the bottom of a header's glass buttons, which float over the page. */
internal val GLASS_HEADER_HEIGHT = Space.s6 + HEADER_BUTTON

/** What stands under a list's title (iOS `TitleLine`). */
internal sealed interface TitleLine {
    val text: String
    /** The app's own words: whole or not at all. */
    class Words(override val text: String) : TitleLine
    /** A name, which ends in "…" where it has to. */
    class Name(override val text: String) : TitleLine
}

/**
 * A tab's header, that of a page in one and the drawer's: the [leading] button (the account, or Back), if any, the [title] as given
 * over a quiet [line] about it (iOS `listTitle`), then the [actions], [between] them and [end] after them; while [searching], the
 * search field and Cancel, which [close]s it.
 */
@Composable internal fun ListHeader(leading: (@Composable () -> Unit)?, title: String, line: TitleLine?, searching: Boolean = false, query: String = "",
    setQuery: (String) -> Unit = {}, close: () -> Unit = {}, modifier: Modifier = Modifier, prompt: String = "Search", between: Dp = Space.s8, end: Dp = Space.s16,
    actions: (@Composable RowScope.() -> Unit)? = null) {
    Row(modifier.fillMaxWidth().padding(top = Space.s6).padding(start = Space.s16, end = if (searching) Space.s16 else end).height(HEADER_BUTTON),
        verticalAlignment = Alignment.CenterVertically) {
        if (searching) ListSearchField(query, setQuery, prompt, close)
        else {
            HeaderStart(leading)
            ListTitle(title, line, alone = actions == null)
            if (actions != null) Row(horizontalArrangement = Arrangement.spacedBy(between), content = actions)
        }
    }
}

/** The button at the start of a header; without one (the list stands beside the page) its place, so the title keeps the page's middle. */
@Composable internal fun HeaderStart(leading: (@Composable () -> Unit)?) = if (leading != null) leading() else Spacer(Modifier.size(HEADER_BUTTON))

/** In the middle of what the buttons leave; [alone] with the leading one, of the whole header as far as the words fit there. */
@Composable private fun RowScope.ListTitle(title: String, line: TitleLine?, alone: Boolean) {
    val button = with(LocalDensity.current) { HEADER_BUTTON.roundToPx() }
    val middle = if (alone) Alignment.Horizontal { size, space, _ -> ((space - size - button) / 2).coerceAtLeast(0) } else Alignment.CenterHorizontally
    Column(Modifier.weight(1f), horizontalAlignment = middle) {
        // The header is as tall as its buttons.
        FixedTextSize {
            Text(title, Modifier.semantics { heading() }, style = Type.body.semibold, color = Palette.text, maxLines = 1)
            line?.let { Text(it.text, Modifier.goneWithoutRoom(whole = it is TitleLine.Words), style = Type.caption, color = Palette.secondary, maxLines = 1) }
        }
    }
}

/**
 * A page with its glass [header] over it, and a call's bar under that: [content] scrolls under both, softly blurred at the top, inside the
 * room given to it.
 * A [search] box stands over the row of tabs, and over a keyboard; the page then ends in the row's ground behind it.
 */
@Composable internal fun HeaderStage(bottomInset: Dp, header: @Composable () -> Unit, search: (@Composable () -> Unit)? = null,
    content: @Composable (PaddingValues) -> Unit) {
    val top = WindowInsets.statusBars.asPaddingValues().calculateTopPadding()
    val gap = tabRowGap()
    val room = gap + TAB_ROW_HEIGHT
    val page = Modifier.fillMaxSize().background(Palette.background)
    val density = LocalDensity.current
    var callHeight by remember { mutableStateOf(0.dp) }
    GlassStage(if (search == null) page else page.overKeyboard(room), chrome = {
        ScrollEdge(Edge.Top, top + 64.dp)
        Box(Modifier.statusBarsPadding()) { header() }
        Box(Modifier.padding(top = top + GLASS_HEADER_HEIGHT + Space.s4).onSizeChanged { callHeight = with(density) { it.height.toDp() } }) {
            CallBarSlot(Modifier.padding(bottom = Space.s4))
        }
        if (search != null) {
            TabRowGround(gap, Modifier.align(Alignment.BottomCenter))
            Box(Modifier.align(Alignment.BottomCenter).padding(bottom = room)) { search() }
        }
    }) {
        // [bottomInset] already keeps the fade over the row of tabs free, in which the box stands.
        val clear = if (search == null) Space.s8 else SEARCH_ROOM - Space.s32 + Space.s16
        content(PaddingValues(start = Space.s20, end = Space.s20, top = top + GLASS_HEADER_HEIGHT + Space.s14 + callHeight, bottom = bottomInset + clear))
    }
}

/** A pushed page's glass Back, as the chat's header has it. */
@Composable internal fun GlassBackButton(action: () -> Unit) = HeaderButton("chevron.left", "Back", symbolSize = 32.dp, action = action)

/** A glass button in a header, dimmed while it is not [enabled]. */
@Composable internal fun HeaderButton(symbol: String, title: String, modifier: Modifier = Modifier, symbolModifier: Modifier = Modifier,
    symbolSize: Dp = 22.dp, enabled: Boolean = true, action: () -> Unit) {
    val (source, pressed) = rememberPress()
    val label = tr(title)
    Box(modifier.size(HEADER_BUTTON).glass(Capsule(), pressed = pressed)
        .clickable(source, null, enabled = enabled, role = Role.Button, onClick = action).semantics { contentDescription = label },
        contentAlignment = Alignment.Center) {
        Symbol(symbol, symbolModifier.alpha(if (enabled) 1f else 0.35f), size = symbolSize, tint = Palette.text)
    }
}

/** A header's glass button that opens a menu, where a [HeaderButton] acts at once. */
@Composable internal fun HeaderMenu(symbol: String, title: String, items: () -> List<MenuItem>, modifier: Modifier = Modifier,
    symbolSize: Dp = 22.dp, enabled: Boolean = true) =
    DropdownMenu(items, modifier.size(HEADER_BUTTON).glass(Capsule()), enabled = enabled, label = title) {
        Symbol(symbol, Modifier.alpha(if (enabled) 1f else 0.35f), size = symbolSize, tint = Palette.text)
    }

/** Opens the drawer, at the start of a tab's first page (iOS `DrawerButton`). [dot]: the highest of what the drawer lists beside what the
 *  tab shows. */
@Composable internal fun DrawerButton(title: String, dot: NotificationDot?, open: () -> Unit) {
    val said = dot?.let { tr(it.label) }
    val shown = lastOf(dot)
    Box(contentAlignment = Alignment.Center) {
        HeaderButton("drawer", title, Modifier.semantics { testTagsAsResourceId = true; if (said != null) stateDescription = said }.testTag("open-drawer"), action = open)
        Box(Modifier.size(22.dp)) {
            AnimatedVisibility(dot != null, Modifier.align(Alignment.TopEnd).offset(x = Space.s2), fadeIn(Motion.fade()), fadeOut(Motion.fade())) {
                // The button says what it means.
                if (shown != null) NotificationDotView(shown, Modifier.clearAndSetSemantics {}, 9.dp)
            }
        }
    }
}

/** A list header's open search: the field, then Cancel, which [close]s it. */
@Composable private fun RowScope.ListSearchField(query: String, change: (String) -> Unit, prompt: String, close: () -> Unit) {
    SearchField(query, change, Modifier.weight(1f), prompt = prompt, autoFocus = true)
    Text(tr("Cancel"), Modifier.padding(start = Space.s12).plainButton(action = close), style = Type.body, color = Palette.text)
}
