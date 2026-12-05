package com.codync.android

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import com.codync.android.core.AgentModels

/**
 * A model panel's bottom row (iOS `PanelMenus`, the desktop's footer): when the chat is summarized in the middle
 * ([CompactionPicker]) and the permissions at the right end ([ModeMenu], where [setMode] is given). Only the
 * permissions' label gives way on a narrow screen.
 */
@Composable internal fun PanelMenus(compaction: CompactionControl?, mode: String?, catalog: AgentModels?, setMode: ((String) -> Unit)?) {
    if (compaction == null && setMode == null) return
    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
        Spacer(Modifier.weight(1f))
        if (compaction != null) {
            CompactionPicker(compaction)
            Spacer(Modifier.weight(1f))
        }
        if (setMode != null) ModeMenu(mode, catalog, setMode)
    }
}
