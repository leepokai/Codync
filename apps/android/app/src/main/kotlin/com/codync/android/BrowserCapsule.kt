package com.codync.android

import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.codync.android.core.BrowserState
import com.codync.android.design.*

/**
 * The bot's browser while chat [id] has it open, directly above the composer (iOS `BrowserCapsule`): the site it is on, and
 * whether the user has it or is asked for. It opens the live view. A thread's is one of its [ThreadPills].
 */
@Composable internal fun BrowserCapsule(id: String, name: String, state: AppState, store: AppStore) {
    var viewing by remember(id) { mutableStateOf(false) }
    ComposerCapsule(state.openBrowser(id), row = Modifier.plainButton { viewing = true }.testTag("browser-capsule")) { BrowserLine(it) }
    BrowserSheet(id, name, viewing, store) { viewing = false }
}

@Composable private fun RowScope.BrowserLine(open: BrowserState.Open) {
    Symbol("globe", size = 14.dp, tint = Palette.secondary)
    Row(Modifier.weight(1f), verticalAlignment = Alignment.CenterVertically) {
        Text("${tr("Browser")} · ", style = Type.subheadline, color = Palette.text, maxLines = 1)
        Text(open.label(translator()), Modifier.weight(1f, fill = false), style = Type.subheadline,
            color = if (open.needsYou) Palette.attention else Palette.secondary, maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
}
