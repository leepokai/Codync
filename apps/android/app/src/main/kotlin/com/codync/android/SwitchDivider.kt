package com.codync.android

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import com.codync.android.design.*
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.jsonPrimitive

/** A manual handoff or an automatic move, with each icon and name wrapping as one unit. */
@Composable internal fun SwitchDivider(change: JsonObject, state: AppState, note: String?) {
    val carried = change.text("carried")?.takeIf { it.isNotEmpty() }
    val switchState = change.text("state")
    val label = when {
        // Another login of the same agent reopened the session it was in.
        switchState != null && change["resumed"]?.jsonPrimitive?.booleanOrNull == true -> "Same session"
        switchState == "pending" -> "Context handoff pending"
        switchState == "handedOff" -> "Context handed off"
        switchState == "switched" -> "Switched"
        else -> null
    }
    var expanded by remember { mutableStateOf(false) }
    Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(Space.s8)) {
        Box(Modifier.fillMaxWidth(), contentAlignment = Alignment.Center) {
            Box(Modifier.fillMaxWidth().height(1.dp).background(Palette.border))
            val line = if (carried != null) Modifier.plainButton { expanded = !expanded } else Modifier
            FlowRow(
                line.background(Palette.background).padding(horizontal = Space.s8),
                horizontalArrangement = Arrangement.spacedBy(Space.s6, Alignment.CenterHorizontally),
                verticalArrangement = Arrangement.spacedBy(Space.s4),
            ) {
                if (label != null) Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s6)) {
                    Symbol("arrow.left.arrow.right", size = 12.dp, tint = Palette.secondary)
                    SwitchText(tr(label))
                }
                Side(change.text("from"), change.text("fromName"), state)
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s6)) {
                    Symbol("arrow.right", size = 10.dp, tint = Palette.secondary)
                    Side(change.text("to"), change.text("toName"), state)
                }
                if (note != null) SwitchText("($note)")
                if (carried != null) Symbol(if (expanded) "chevron.down" else "chevron.right", size = 10.dp, tint = Palette.secondary)
            }
        }
        AnimatedVisibility(expanded && carried != null, enter = fadeIn(), exit = fadeOut()) { CarriedText(carried.orEmpty()) }
    }
}

@Composable private fun Side(backend: String?, name: String?, state: AppState) {
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s4)) {
        AgentIcon(backend?.let { agentRegistry(state, it) }, 12.dp)
        SwitchText(name.orEmpty(), primary = true)
    }
}

@Composable private fun SwitchText(text: String, primary: Boolean = false) {
    var reported by remember { mutableStateOf(false) }
    Text(text, style = Type.caption, color = if (primary) Palette.text else Palette.secondary, onTextLayout = {
        if (it.hasVisualOverflow && !reported) {
            reported = true
            Analytics.capture(AnalyticsEvent.SwitchNoticeTruncated)
        }
    })
}
