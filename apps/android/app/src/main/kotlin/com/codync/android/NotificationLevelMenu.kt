package com.codync.android

import androidx.compose.runtime.Composable
import com.codync.android.core.NotificationLevel
import com.codync.android.design.*

/** The levels as a pill menu showing [selected]'s; [follow] adds a first row, picked as null, for following each device. */
@Composable internal fun NotificationLevelMenu(selected: String?, levels: List<NotificationLevel>, label: String, follow: Boolean = false,
    pick: (NotificationLevel?) -> Unit) {
    val translate = translator()
    val current = levels.firstOrNull { it.wire == selected }
    DropdownMenu({
        val rows = levels.map { MenuItem(it.title, selected = it == current, detail = it.detail) { pick(it) } }
        if (!follow) rows
        else listOf(MenuItem("Follow device", selected = current == null, detail = "Each device's own setting") { pick(null) }) + rows
    }, label = translate(label)) { ChoicePill(tr(current?.title ?: "Follow device")) }
}
