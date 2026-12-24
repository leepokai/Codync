package com.codync.android

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.selection.selectable
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
import com.codync.android.core.TimeZones
import com.codync.android.core.fill
import com.codync.android.design.*

/** Every IANA zone with its offset, searched as you type; the chosen one is checked. */
@Composable internal fun ZonePicker(selection: String, pick: (String) -> Unit) {
    var query by remember { mutableStateOf("") }
    val zones = remember(query) { TimeZones.search(query) }
    Column(Modifier.fillMaxSize().background(Palette.background)) {
        ModalHeader("Time zone")
        SearchField(query, { query = it }, Modifier.padding(horizontal = Space.s20), "Search time zones")
        if (zones.isEmpty()) Text(fill(tr("No time zone matches “{query}”."), "query" to query.trim()), Modifier.padding(Space.s24), style = Type.body, color = Palette.secondary)
        LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(start = Space.s24, end = Space.s24, top = Space.s12, bottom = Space.s40)) {
            items(zones, key = { it }) { zone ->
                Row(Modifier.fillMaxWidth().selectable(zone == selection, role = Role.RadioButton) { pick(zone) }.padding(vertical = Space.s12),
                    verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s10)) {
                    Text(zone, Modifier.weight(1f), style = Type.body, color = Palette.text)
                    Text(TimeZones.offset(zone), style = Type.subheadline, color = Palette.secondary)
                    Symbol("checkmark", size = 15.dp, tint = Palette.text, modifier = Modifier.graphicsLayer { alpha = if (zone == selection) 1f else 0f })
                }
            }
        }
    }
}
