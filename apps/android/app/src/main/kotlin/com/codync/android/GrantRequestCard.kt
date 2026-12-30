package com.codync.android

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
import com.codync.android.design.*
import com.kyant.shapes.RoundedRectangle
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject

/** The kind of Codync's own action an approval card asks about when another computer's bot asks to use this one. */
internal const val GRANT_REQUEST = "remoteGrant"

/** The kind that asks for a bot here to take part in another computer's group. */
internal const val GROUP_JOIN = "groupJoin"

/** An approval card asking for something that lasts between computers (its `actionKind`): another one's bot using this
 *  computer, or a bot here taking part in another one's group. */
internal val JsonObject.isGrantRequest: Boolean get() = text("actionKind").let { it == GRANT_REQUEST || it == GROUP_JOIN }

/**
 * The Allow card on this computer for another computer's bot asking to use it (iOS `GrantRequestCard`, a `remoteGrant`
 * action), or its group asking for a bot here ([GROUP_JOIN]): who asks for what ("lead on laptop asks to use this computer:
 * Files, Shell"), what each grant gives, then Allow and Decline. Allowing the first is confirmed ([ConfirmationDialog]),
 * since it lets that bot read files, run commands or use the screen here; the rest answers at once.
 */
@Composable internal fun GrantRequestCard(d: JsonObject, answering: Boolean, respond: (String?) -> Unit) {
    var confirming by remember { mutableStateOf(false) }
    var chosen by remember { mutableStateOf<String?>(null) }
    val options = (d["options"] as? JsonArray).orEmpty().mapNotNull { it as? JsonObject }
    val allow = options.firstOrNull { it.text("kind") == "allow_once" }?.text("optionId")
    val decline = options.firstOrNull { it.text("kind") == "reject_once" }?.text("optionId")
    fun answer(id: String) { chosen = id; respond(id) }
    Column(Modifier.askingCard().padding(vertical = Space.s16, horizontal = Space.s8), verticalArrangement = Arrangement.spacedBy(Space.s10)) {
        // The rows run 8dp wider than the words, so their numbers line up under them, as on the choice card.
        Column(Modifier.padding(horizontal = Space.s8), verticalArrangement = Arrangement.spacedBy(Space.s6)) {
            Text(tr(d.text("title").orEmpty()), style = Type.headline, color = Palette.text)
            d.text("detail")?.trim()?.takeIf(String::isNotEmpty)?.let { Text(tr(it), style = Type.subheadline, color = Palette.secondary) }
        }
        Column(verticalArrangement = Arrangement.spacedBy(Space.s2)) {
            if (allow != null) GrantOption(1, "Allow", allow, answering, chosen) { if (d.text("actionKind") == GROUP_JOIN) answer(allow) else confirming = true }
            if (decline != null) GrantOption(2, "Decline", decline, answering, chosen) { answer(decline) }
        }
    }
    ConfirmationDialog(tr("Let another computer's bot use this computer?"), confirming, { confirming = false }, message = d.text("title")) {
        listOfNotNull(allow?.let { id -> DialogAction("Allow") { answer(id) } })
    }
}

/** A numbered answer, as the choice card's rows; dimmed while another's answer is on its way. */
@Composable private fun GrantOption(number: Int, title: String, id: String, answering: Boolean, chosen: String?, action: () -> Unit) {
    val (source, pressed) = rememberPress()
    val waiting = answering && chosen != null
    Row(Modifier.fillMaxWidth().heightIn(min = 44.dp).clip(RoundedRectangle(Radius.m))
        .background(if (pressed) Palette.fieldStrong else Color.Transparent)
        .clickable(source, null, enabled = !answering, role = Role.Button, onClick = action)
        .graphicsLayer { alpha = if (!waiting || chosen == id) 1f else 0.4f }
        .padding(horizontal = Space.s8, vertical = Space.s4),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s10)) {
        RowNumber {
            if (answering && chosen == id) Spinner(12.dp)
            else Text("$number", style = Type.caption.semibold.copy(fontFeatureSettings = "tnum"), color = Palette.secondary)
        }
        Text(tr(title), Modifier.weight(1f), style = Type.body, color = Palette.text)
    }
}
