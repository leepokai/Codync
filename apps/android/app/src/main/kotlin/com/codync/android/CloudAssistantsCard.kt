package com.codync.android

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.size
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.testTagsAsResourceId
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.codync.android.core.CloudAssistant
import com.codync.android.core.fill
import com.codync.android.design.*

/** The longest name an address holds, as the cloud keeps it. */
private const val ASSISTANT_NAME_LIMIT = 40

/**
 * The account's cloud assistant apps (ChatGPT, Claude, …), each with its name, address and domain, the same on every
 * computer, and how many letters wait for it on this computer (iOS `CloudAssistantsCard`). Renamed (a new address; what it may do doesn't change) or forgotten from its `⋯`
 * menu: an account name, not access, so a phone may change it too.
 */
@Composable internal fun CloudAssistantsCard(assistants: List<CloudAssistant>, store: AppStore) {
    var naming by remember { mutableStateOf<Naming?>(null) }
    var forgetting by remember { mutableStateOf<CloudAssistant?>(null) }
    CardSection("Cloud assistants", "Assistant apps you connected to your Codync account, each with its own address on every computer.") {
        for (assistant in assistants) row {
            AssistantRow(assistant) {
                listOf(
                    MenuItem("Rename…", icon = "pencil") {
                        naming = Naming("Rename assistant", assistant.address, "Its new address is used on every computer. What it may do doesn't change.") {
                            store.renameAssistant(assistant.clientId, it)
                        }
                    },
                    MenuItem("Forget", icon = "trash", destructive = true) { forgetting = assistant },
                )
            }
        }
    }
    NameDialog(naming, "Name", { naming = null }, { it.take(ASSISTANT_NAME_LIMIT) })
    val target = lastOf(forgetting)
    ConfirmationDialog(fill(tr("Forget {name}?"), "name" to target?.label.orEmpty()), forgetting != null, { forgetting = null },
        "It leaves your account on every computer, and its address is never used again. If it calls Codync again, it comes back with a new address.") {
        listOf(DialogAction("Forget", destructive = true) { target?.let { store.forgetAssistant(it.clientId) } })
    }
}

/** Its name, then its address and domain; `⋯` for what can be done with it. */
@Composable private fun AssistantRow(assistant: CloudAssistant, menu: () -> List<MenuItem>) {
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s10)) {
        Symbol("cloud", size = 18.dp, tint = Palette.secondary)
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(Space.s2)) {
            Text(assistant.label, style = Type.body, color = Palette.text, maxLines = 1, overflow = TextOverflow.Ellipsis)
            val waiting = if (assistant.unread > 0) " · " + fill(tr(if (assistant.unread == 1) "{count} letter waiting" else "{count} letters waiting"), "count" to assistant.unread.toString()) else ""
            // Wraps, so a long address or domain never hides the count at its end.
            Text(assistant.detail + waiting, style = Type.footnote, color = Palette.secondary)
        }
        Box(Modifier.size(36.dp), contentAlignment = Alignment.Center) {
            DropdownMenu(menu, Modifier.size(36.dp).semantics { testTagsAsResourceId = true }.testTag("network.assistant.${assistant.address}"),
                label = tr("More")) { Symbol("ellipsis", size = 18.dp, tint = Palette.secondary) }
        }
    }
}
