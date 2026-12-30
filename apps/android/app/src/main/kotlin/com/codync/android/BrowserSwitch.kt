package com.codync.android

import androidx.compose.foundation.layout.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.dp
import com.codync.android.core.*
import com.codync.android.design.*

/**
 * Whether a bot has a browser of its own, and while it is on how the browser's download goes (iOS `BrowserSwitch`). With [bot]
 * (a saved one) it also offers to open it, to sign in before the bot needs it, and to delete what the bot keeps in it.
 */
@Composable internal fun BrowserSwitch(browser: BrowserState, bot: Bot?, store: AppStore, online: Boolean, on: Boolean, change: (Boolean) -> Unit) {
    var confirming by remember { mutableStateOf(false) }
    var opening by remember { mutableStateOf(false) }
    var viewing by remember { mutableStateOf(false) }
    Column(Modifier.fillMaxWidth()) {
        SwitchRow("Browser", browser.note(translator()), on, change, enabled = online && (on || browser.supported))
        Unfolding(on && (bot != null || browser.downloading != null || browser.failure != null)) {
            val percent = browser.downloading
            val failure = browser.failure
            when {
                percent != null -> StateLine(fill(tr("Downloading the browser: {percent}%"), "percent" to "$percent")) {
                    Box(Modifier.size(36.dp), Alignment.Center) { Spinner(12.dp) }
                }
                failure != null -> StateLine(tr(failure), Palette.danger) {
                    IconButton("Try again", "arrow.clockwise", enabled = online) { store.installBrowser() }
                }
                else -> StateLine(tr("Browser data")) {
                    if (opening) Box(Modifier.size(36.dp), Alignment.Center) { Spinner(12.dp) }
                    else IconButton("Open the browser", "globe", enabled = online && bot != null) {
                        opening = true
                        if (!store.startBrowser(bot?.id.orEmpty()) { opening = false; viewing = it }) opening = false
                    }
                    IconButton("Delete browser data", "trash", enabled = online) { confirming = true }
                }
            }
        }
        if (on && bot != null) browser.preferences?.let { prefs ->
            SwitchRow("Sign-in reminders", isOn = bot.id !in prefs.mutedBots,
                onChange = { store.setBrowserReminders(bot.id, it) }, enabled = online)
            SwitchRow("Keep idle tabs for 30 minutes", "Applies to all bots on this computer. When off, idle tabs close after 10 minutes.",
                prefs.idleMinutes == 30, { store.setBrowserIdle(if (it) 30 else 10) }, enabled = online)
        }
    }
    if (bot != null) BrowserSheet(bot.id, bot.name, viewing, store) { viewing = false }
    if (bot != null) ConfirmationDialog("Delete browser data?", confirming, { confirming = false },
        fill(tr("{name} is signed out of every site, and its cookies and downloads are deleted. This can't be undone."), "name" to bot.name)) {
        listOf(DialogAction("Delete", destructive = true) { store.deleteBrowserData(bot) })
    }
}

@Composable private fun StateLine(text: String, color: Color = Palette.secondary, beside: @Composable () -> Unit) =
    Row(Modifier.fillMaxWidth().padding(top = Space.s8), Arrangement.spacedBy(Space.s8), Alignment.CenterVertically) {
        Text(text, Modifier.weight(1f), style = Type.footnote, color = color)
        beside()
    }
