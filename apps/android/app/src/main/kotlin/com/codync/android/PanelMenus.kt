package com.codync.android

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Text
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import com.codync.android.design.*
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import com.codync.android.core.AgentModels
import com.codync.android.core.ContextUsage

/**
 * A model panel's bottom row (iOS `PanelMenus`, the desktop's footer): when the chat is summarized in the middle
 * ([CompactionPicker]) and the permissions at the right end ([ModeMenu], where [setMode] is given; a plan thread's
 * Read only, which is no choice: [readOnly]). Only the permissions' label gives way on a narrow screen. While a fallback
 * runs they are the bot's own settings, shown as they are ([locked]: where they change, under them; the mode named as
 * [ownModes] has it: the bot's own agent's list).
 */
@Composable internal fun PanelMenus(compaction: CompactionControl?, mode: String?, catalog: AgentModels?, setMode: ((String) -> Unit)?,
    readOnly: Boolean = false, locked: String? = null, ownModes: AgentModels? = null, context: ContextUsage? = null) {
    val contextPercent = context?.percent
    if (locked != null && (compaction != null || setMode != null || contextPercent != null)) {
        Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                Spacer(Modifier.weight(1f))
                if (compaction != null) {
                    CompactionValue(compaction)
                    Spacer(Modifier.weight(1f))
                }
                if (contextPercent != null) ContextChip(contextPercent)
                if (setMode != null) ModeValue(mode, ownModes)
            }
            Text(tr(locked), style = Type.caption, color = Palette.secondary)
        }
        return
    }
    if (compaction == null && setMode == null && !readOnly && contextPercent == null) return
    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
        Spacer(Modifier.weight(1f))
        if (compaction != null) {
            CompactionPicker(compaction)
            Spacer(Modifier.weight(1f))
        }
        if (contextPercent != null) ContextChip(contextPercent)
        if (readOnly) ReadOnlyPermissions()
        else if (setMode != null) ModeMenu(mode, catalog, setMode)
    }
}

/** A plan thread's permissions, where the mode menu stands: Read only, held by Codync, never a choice. */
@Composable private fun ReadOnlyPermissions() {
    val label = tr("Permissions")
    val value = tr("Read only")
    Row(Modifier.testTag("thread-permissions-read-only").heightIn(min = 32.dp).padding(horizontal = 8.dp).clearAndSetSemantics { contentDescription = "$label: $value" },
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(5.dp)) {
        Symbol("lock.fill", size = 13.dp, tint = Palette.secondary)
        Text(value, style = Type.subheadline, color = Palette.secondary, maxLines = 1)
    }
}


/** The main conversation's agent-reported context use: read-only, and absent whenever either side is unknown. */
@Composable private fun ContextChip(percent: Int) {
    val context = tr("Context")
    Row(Modifier.heightIn(min = 32.dp).padding(horizontal = 8.dp).clearAndSetSemantics { contentDescription = "$context: $percent%" },
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(5.dp)) {
        Symbol("chart.bar", size = 13.dp, tint = Palette.secondary)
        Text("$percent%", style = Type.subheadline, color = Palette.secondary, maxLines = 1)
    }
}
