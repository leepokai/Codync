package com.codync.android

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import com.codync.android.core.Bot
import com.codync.android.core.BotSandbox
import com.codync.android.core.LinkState
import com.codync.android.core.fill
import com.codync.android.core.folderName
import com.codync.android.design.*
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.jsonPrimitive

/**
 * Bot settings' Sandbox, under Workspace: what holds the bot and the folders it may change, and whether outside apps'
 * threads on it stay isolated. Each change is saved at once, not with the form.
 */
@Composable internal fun BotSandboxCard(state: AppState, store: AppStore, bot: Bot, sandbox: BotSandbox) {
    var picking by remember { mutableStateOf(false) }
    var confirming by remember { mutableStateOf(false) }
    val online = state.actualConnection is LinkState.Ready
    val enabled = sandboxKey(bot) !in state.busy
    // The agent's own settings change without the host: read again as it opens, and for a new mode or agent.
    LaunchedEffect(bot.id, bot.backend, bot.mode, bot.loginProfile, online) { if (online) store.refreshBotSandbox(bot) }
    CardSection("Sandbox", fold = "bot.sandbox", accessory = { BetaTag() }) {
        row {
            Column(verticalArrangement = Arrangement.spacedBy(Space.s14)) {
                GroupHeading("This bot")
                Column(Modifier.selectableGroup(), verticalArrangement = Arrangement.spacedBy(Space.s14)) {
                    for (choice in sandbox.choices(backendName(state, bot.backend))) ChoiceRow(choice, choice.id == sandbox.inEffect, enabled) {
                        store.setBotSandbox(bot, hold = choice.id)
                    }
                }
            }
        }
        if (sandbox.inEffect == BotSandbox.Holder.Codync) row {
            Column(verticalArrangement = Arrangement.spacedBy(Space.s14)) {
                ValueRow("Folders it can change") { IconButton("Add folder", "plus", enabled = enabled) { picking = true } }
                for (folder in sandbox.folders) FolderRow(folder, enabled) { store.setBotSandbox(bot, writable = sandbox.added - folder.path) }
                Gaps(sandboxGaps(state))
            }
        }
        if (sandbox.inEffect == BotSandbox.Holder.Codync && sandbox.network != null) row { SandboxNetworkRows(store, bot, sandbox, enabled) }
        row {
            Column(verticalArrangement = Arrangement.spacedBy(Space.s14)) {
                GroupHeading("Threads outside apps start here")
                // On stays one tap; off names the risk and asks once more.
                CodyncSwitch(sandbox.appsIsolated, { on -> if (on) store.setBotSandbox(bot, isolateApps = true) else confirming = true },
                    Modifier.fillMaxWidth(), enabled = enabled && !sandbox.appsLocked) {
                    Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(Space.s2)) {
                        AppsTitle(sandbox.appsIsolated)
                        Text(shown(sandbox.appsCaption), style = Type.caption, color = Palette.secondary)
                    }
                }
            }
        }
    }
    CodyncSheet(picking, { picking = false }) {
        FolderPicker(bot.projects.firstOrNull() ?: state.hello?.get("home")?.jsonPrimitive?.contentOrNull, online, state.hostName,
            store::listDirs, store::selectWorkspace) { path ->
            if (sandbox.folders.none { it.path == path }) store.setBotSandbox(bot, writable = sandbox.added + path)
            picking = false
        }
    }
    ConfirmationDialog("Run outside apps' threads without a sandbox?", confirming, { confirming = false }, listOf(
        tr("Levels below Allow then act on your computer directly too. For example:"),
        "• " + tr("A thread Cursor started reads a harmful web page, and follows it to your SSH keys."),
        "• " + tr("It can also read Codync's sign-in files, and could use them to change your bots."),
        tr("Turn this off only if you trust every app you connect."),
    ).joinToString("\n")) {
        listOf(DialogAction("Don't isolate", destructive = true) { store.setBotSandbox(bot, isolateApps = false) })
    }
}

/** Filled in first: the computer's reason in it is looked up with its sentence. */
@Composable internal fun shown(phrase: BotSandbox.Phrase) = tr(fill(phrase.text, phrase.values))

@Composable internal fun GroupHeading(title: String) = Text(tr(title), style = Type.footnote.semibold, color = Palette.secondary)

/** One way to hold the bot, with a checkmark on the one in use; one that can't be picked says why. */
@Composable private fun ChoiceRow(choice: BotSandbox.Choice, selected: Boolean, enabled: Boolean, pick: () -> Unit) {
    Row(Modifier.fillMaxWidth().selectable(selected, enabled = enabled && !choice.disabled, role = Role.RadioButton, onClick = { if (!selected) pick() }),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s10)) {
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(Space.s2)) {
            Text(shown(choice.label), Modifier.alpha(if (choice.disabled) 0.4f else 1f), style = Type.body, color = Palette.text)
            Text(shown(choice.caption), style = Type.subheadline, color = Palette.secondary)
        }
        Symbol("checkmark", Modifier.alpha(if (selected) 1f else 0f), size = 14.dp, tint = Palette.text)
    }
}

@Composable private fun FolderRow(folder: BotSandbox.Folder, enabled: Boolean, remove: () -> Unit) {
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s10)) {
        Symbol("folder", size = 16.dp, tint = Palette.secondary)
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(Space.s2)) {
            Text(if (folder.kind == "own") tr("Bot's folder") else folderName(folder.path), style = Type.body, color = Palette.text, maxLines = 1,
                overflow = TextOverflow.Ellipsis)
            Text(folder.path, style = Type.caption, color = Palette.secondary, maxLines = 1, overflow = TextOverflow.Ellipsis)
            folder.refused?.let { Text(tr(it), style = Type.caption, color = Palette.attention) }
        }
        if (folder.kind == "added") IconButton("Remove folder", "minus.circle", enabled = enabled, action = remove)
        else Text(tr(if (folder.kind == "own") "Always included" else "Project"), style = Type.caption, color = Palette.secondary)
    }
}

/** What the sandbox doesn't hold on this computer ([gaps]). */
@Composable private fun Gaps(gaps: List<String>) {
    if (gaps.isEmpty()) return
    val attention = Palette.attention
    val partly = tr("Partly supported")
    val list = gaps.map { tr(it) }.joinToString("; ")
    Text(buildAnnotatedString { withStyle(SpanStyle(color = attention)) { append(partly) }; append(": $list") }, style = Type.caption,
        color = Palette.secondary)
}

@Composable private fun AppsTitle(isolated: Boolean) {
    val attention = Palette.attention
    val title = tr("Run in a sandbox")
    val mark = tr("Not isolated")
    Text(buildAnnotatedString { append(title); if (!isolated) withStyle(SpanStyle(color = attention)) { append(" · $mark") } }, style = Type.body,
        color = Palette.text)
}

/** What this computer's sandbox can't enforce (`hello.sandbox.gaps`). */
private fun sandboxGaps(state: AppState): List<String> =
    ((state.hello?.get("sandbox") as? JsonObject)?.get("gaps") as? JsonArray).orEmpty().mapNotNull { (it as? JsonPrimitive)?.contentOrNull }
