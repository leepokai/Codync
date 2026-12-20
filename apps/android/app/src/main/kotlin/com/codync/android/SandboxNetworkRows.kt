package com.codync.android

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.codync.android.core.Bot
import com.codync.android.core.BotSandbox
import com.codync.android.core.BotSandbox.Network
import com.codync.android.design.*

/** What the text prompt adds. */
private enum class Adding(val title: String, val hint: String, val example: String, val keyboard: KeyboardType) {
    Domain("Add domain", "A domain such as example.com. *.example.com covers its subdomains.", "registry.npmjs.org", KeyboardType.Uri),
    Port("Add port", "A port on this computer the bot may connect to: 11434 for Ollama, 1234 for LM Studio, or your own server's.", "11434",
        KeyboardType.Number),
}

/** Where [bot] may connect to in Codync's sandbox, and what it may reach besides its model where that is limited. */
@Composable internal fun SandboxNetworkRows(store: AppStore, bot: Bot, sandbox: BotSandbox, enabled: Boolean) {
    var adding by remember { mutableStateOf<Adding?>(null) }
    var typed by remember { mutableStateOf("") }
    val network = sandbox.network ?: Network.Open
    val ask = { what: Adding -> typed = ""; adding = what }
    Column(verticalArrangement = Arrangement.spacedBy(14.dp)) {
        GroupHeading("Network")
        if (sandbox.networkPicks) SegmentedChoice(network, Network.entries.map { it to it.label }, { if (enabled && it != network) store.setBotSandbox(bot, network = it) })
        Text(shown(sandbox.networkCaption), style = Type.caption, color = Palette.secondary)
        if (network == Network.Allowlist) {
            ValueRow("Domains") { IconButton("Add domain", "plus", enabled = enabled) { ask(Adding.Domain) } }
            for (domain in sandbox.domains) ItemRow(domain, "globe", "Remove domain", enabled) { store.setBotSandbox(bot, domains = sandbox.domains - domain) }
        }
        if (network != Network.Open) {
            ValueRow("Local ports") { IconButton("Add port", "plus", enabled = enabled) { ask(Adding.Port) } }
            for (port in sandbox.localPorts) ItemRow("$port", "network", "Remove port", enabled) {
                store.setBotSandbox(bot, localPorts = sandbox.localPorts - port)
            }
        }
    }
    // What it last asked for stays while the dialog closes.
    var last by remember { mutableStateOf(Adding.Domain) }
    adding?.let { last = it }
    val domain = typed.trim().takeIf { it.isNotEmpty() && it !in sandbox.domains }
    val port = BotSandbox.typedPort(typed)?.takeIf { it !in sandbox.localPorts }
    TextPrompt(last.title, adding != null, { adding = null }, message = last.hint, field = {
        PlainTextField(typed, { typed = it }, Modifier.fillMaxWidth().pill(), last.example, singleLine = true,
            keyboard = KeyboardOptions(keyboardType = last.keyboard, autoCorrectEnabled = false, imeAction = ImeAction.Done))
    }) {
        listOf(DialogAction("Add", enabled = if (last == Adding.Domain) domain != null else port != null) {
            // One the host refuses comes back to be corrected, under the reason.
            val again = { adding = last }
            if (last == Adding.Domain) domain?.let { store.setBotSandbox(bot, domains = sandbox.domains + it, onRefused = again) }
            else port?.let { store.setBotSandbox(bot, localPorts = sandbox.localPorts + it, onRefused = again) }
        })
    }
}

@Composable private fun ItemRow(name: String, icon: String, removeLabel: String, enabled: Boolean, remove: () -> Unit) {
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
        Symbol(icon, size = 16.dp, tint = Palette.secondary)
        Text(name, Modifier.weight(1f), style = Type.body, color = Palette.text, maxLines = 1, overflow = TextOverflow.Ellipsis)
        IconButton(removeLabel, "minus.circle", enabled = enabled, action = remove)
    }
}
