package com.codync.android

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import com.codync.android.design.*
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.dp
import com.codync.android.core.AgentModels

/**
 * A model panel's bottom row (iOS `PanelMenus`, the desktop's footer): when the chat is summarized in the middle
 * ([CompactionPicker]) and the permissions at the right end ([ModeMenu], where [setMode] is given; a plan thread's
 * Read only, which is no choice: [readOnly]). While a fallback runs they are the bot's own settings, shown as they are
 * ([locked]: where they change). The running agent names its mode; [modeName] is its word for one its list may lack.
 */
@Composable internal fun PanelMenus(compaction: CompactionControl?, mode: String?, catalog: AgentModels?, setMode: ((String) -> Unit)?,
    readOnly: Boolean = false, locked: String? = null, modeName: String? = null) {
    if (compaction == null && setMode == null && !readOnly) return
    Column(verticalArrangement = Arrangement.spacedBy(Space.s4)) {
        MiddleAndEnd({
            if (compaction != null) if (locked == null) CompactionPicker(compaction) else CompactionValue(compaction)
        }) {
            if (readOnly) ReadOnlyPermissions()
            else if (setMode != null) if (locked == null) ModeMenu(mode, catalog, name = modeName, setMode = setMode) else ModeValue(mode, catalog, modeName)
        }
        if (locked != null) Text(tr(locked), style = Type.caption, color = Palette.secondary)
    }
}

/** [end] at the row's end and [middle] in the middle of what it leaves; where they don't both fit, one over the other. */
@Composable private fun MiddleAndEnd(middle: @Composable () -> Unit, end: @Composable () -> Unit) =
    Layout({ Box { middle() }; Box { end() } }, Modifier.fillMaxWidth()) { boxes, constraints ->
        val width = constraints.maxWidth
        val (first, last) = boxes.map { it.measure(Constraints(maxWidth = width)) }
        val left = width - last.width
        val tall = maxOf(first.height, last.height)
        if (first.width + Space.s8.roundToPx() <= left) layout(width, tall) {
            first.placeRelative((left - first.width) / 2, (tall - first.height) / 2)
            last.placeRelative(left, (tall - last.height) / 2)
        } else layout(width, first.height + last.height) {
            first.placeRelative(width - first.width, 0)
            last.placeRelative(left, first.height)
        }
    }

/** A plan thread's permissions, where the mode menu stands: Read only, held by Codync, never a choice. */
@Composable private fun ReadOnlyPermissions() {
    val label = tr("Permissions")
    val value = tr("Read only")
    Row(Modifier.testTag("thread-permissions-read-only").heightIn(min = 32.dp).padding(horizontal = Space.s8).clearAndSetSemantics { contentDescription = "$label: $value" },
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s6)) {
        Symbol("lock.fill", size = 13.dp, tint = Palette.secondary)
        Text(value, style = Type.subheadline, color = Palette.secondary)
    }
}
