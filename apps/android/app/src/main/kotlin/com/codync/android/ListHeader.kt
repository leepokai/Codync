package com.codync.android

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.codync.android.design.*
import com.kyant.shapes.Capsule

// The pieces a screen's header shares (the chat, and the Bots, Threads and Workflows tabs).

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
 * A list tab's header (Bots, Threads, Workflows): the account, the [title] over a quiet [line] about it (iOS `listTitle`),
 * then the tab's [actions]; while [searching], the search field and Cancel, which [close]s it.
 */
@Composable internal fun ListHeader(app: AccountContext, account: () -> Unit, title: String, line: TitleLine, searching: Boolean, query: String,
    setQuery: (String) -> Unit, close: () -> Unit, modifier: Modifier = Modifier, prompt: String = "Search", actions: @Composable RowScope.() -> Unit) {
    Row(modifier.fillMaxWidth().padding(top = Space.s6).padding(horizontal = Space.s16).height(HEADER_BUTTON), verticalAlignment = Alignment.CenterVertically) {
        if (searching) ListSearchField(query, setQuery, prompt, close)
        else {
            AccountSwitcherButton(app, account)
            ListTitle(title, line)
            Row(horizontalArrangement = Arrangement.spacedBy(Space.s8), content = actions)
        }
    }
}

@Composable private fun RowScope.ListTitle(title: String, line: TitleLine) {
    Column(Modifier.weight(1f), horizontalAlignment = Alignment.CenterHorizontally) {
        // The header is as tall as its buttons.
        FixedTextSize {
            Text(tr(title), Modifier.semantics { heading() }, style = Type.body.semibold, color = Palette.text, maxLines = 1)
            Text(line.text, Modifier.goneWithoutRoom(whole = line is TitleLine.Words), style = Type.caption, color = Palette.secondary, maxLines = 1)
        }
    }
}

/** A pushed page's glass Back, as the chat's header has it. */
@Composable internal fun GlassBackButton(action: () -> Unit) = HeaderButton("chevron.left", "Back", symbolSize = 32.dp, action = action)

/** A glass button in a header. */
@Composable internal fun HeaderButton(symbol: String, title: String, modifier: Modifier = Modifier, symbolModifier: Modifier = Modifier,
    symbolSize: Dp = 22.dp, action: () -> Unit) {
    val (source, pressed) = rememberPress()
    val label = tr(title)
    Box(modifier.size(HEADER_BUTTON).glass(Capsule(), pressed = pressed)
        .clickable(source, null, role = Role.Button, onClick = action).semantics { contentDescription = label },
        contentAlignment = Alignment.Center) {
        Symbol(symbol, symbolModifier, size = symbolSize, tint = Palette.text)
    }
}

/** A list header's open search: the field, then Cancel, which [close]s it. */
@Composable private fun RowScope.ListSearchField(query: String, change: (String) -> Unit, prompt: String, close: () -> Unit) {
    SearchField(query, change, Modifier.weight(1f), prompt = prompt, autoFocus = true)
    Text(tr("Cancel"), Modifier.padding(start = Space.s12).plainButton(action = close), style = Type.body, color = Palette.text)
}
