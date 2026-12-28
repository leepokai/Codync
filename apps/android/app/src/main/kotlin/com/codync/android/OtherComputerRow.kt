package com.codync.android

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.codync.android.core.BotComputerChange
import com.codync.android.core.OtherComputer
import com.codync.android.core.RemoteGrant
import com.codync.android.core.RemoteJob
import com.codync.android.core.RemoteSandbox
import com.codync.android.core.RemoteStatus
import com.codync.android.core.SandboxSupport
import com.codync.android.core.fill
import com.codync.android.core.remoteFullPath
import com.codync.android.design.*
import kotlinx.coroutines.launch

/** The computer's badge, which everything under its name starts beside. */
private val ROW_BADGE = 20.dp

/** The folder prompt: to turn the computer on, or to add a folder. */
private enum class FolderAsk { SwitchOn, Add }

/**
 * One of the bot's other computers (iOS `BotComputerRow`): its badge, name and state beside a switch that turns it on for
 * the bot; once on, what the bot may do there (Files, Shell, Use the computer, each with what it gives), the folders it
 * works in and what it runs there now. Every change goes to the host ([change], its reason back when it refused), which
 * asks that computer: asking for more waits for Allow there ("Waiting for Allow on vps"), less applies at once. On a
 * cloud computer [cloudWarning] is shown before asking for more.
 */
@Composable internal fun OtherComputerRow(row: OtherComputer, cloudWarning: String?, change: suspend (BotComputerChange) -> String?, stop: suspend (RemoteJob) -> String?) {
    val scope = rememberCoroutineScope()
    var busy by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    var asking by remember { mutableStateOf<FolderAsk?>(null) }
    var typed by remember { mutableStateOf("") }
    // A change that waits for the warning about a cloud computer's provider.
    var warned by remember { mutableStateOf<BotComputerChange?>(null) }
    var stopping by remember { mutableStateOf(emptySet<String>()) }
    val editable = row.editable && !busy
    fun phrase(text: String) = fill(text, "computer" to row.computer)
    fun apply(next: BotComputerChange) {
        busy = true
        error = null
        scope.launch { try { error = change(next) } finally { busy = false } }
    }
    fun send(next: BotComputerChange) { if (cloudWarning != null && next.asksMore) warned = next else apply(next) }
    fun ask(kind: FolderAsk) { typed = ""; asking = kind }

    Column(verticalArrangement = Arrangement.spacedBy(Space.s10)) {
        // On first asks for a folder (the computer turns on with Files there); off gives up every grant there.
        CodyncSwitch(row.on, { on -> if (on) ask(FolderAsk.SwitchOn) else send(BotComputerChange(on = false)) }, Modifier.fillMaxWidth(), enabled = editable) {
            Row(Modifier.weight(1f), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s8)) {
                ComputerBadge(if (row.os == "linux") "linux" else null, ROW_BADGE)
                WordsRow(Modifier.weight(1f), gap = Space.s8, words = {
                    Text(row.computer, style = Type.body.semibold, color = Palette.text, maxLines = 1)
                }) {
                    if (busy) Spinner(12.dp)
                    Text(statusLine(row), style = Type.subheadline, color = if (row.status == RemoteStatus.TooOld) Palette.tertiary else Palette.secondary)
                }
            }
        }
        AnimatedVisibility(row.waitsForAllow, enter = fadeIn(Motion.fade()), exit = fadeOut(Motion.fade())) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s6)) {
                Symbol("clock", size = 12.dp, tint = Palette.secondary)
                Text(tr(phrase("Waiting for Allow on {computer}")), style = Type.caption, color = Palette.secondary)
            }
        }
        val shown = row.shown
        AnimatedVisibility(row.on && shown != null, enter = fadeIn(Motion.fade()) + expandVertically(Motion.layoutSize),
            exit = fadeOut(Motion.fade()) + shrinkVertically(Motion.layoutSize)) {
            if (shown != null) Column(Modifier.padding(start = ROW_BADGE + Space.s8), verticalArrangement = Arrangement.spacedBy(Space.s12)) {
                Grants(row, shown, editable) { send(it) }
                Folders(shown, editable, add = { ask(FolderAsk.Add) }) { send(BotComputerChange.removing(shown, it)) }
                if (row.running.isNotEmpty()) Jobs(row.running, stopping, row.editable) { job ->
                    stopping = stopping + job.id
                    scope.launch { try { error = stop(job) } finally { stopping = stopping - job.id } }
                }
            }
        }
        AnimatedVisibility(error != null, enter = fadeIn(Motion.fade()), exit = fadeOut(Motion.fade())) {
            Text(tr(error.orEmpty()), style = Type.caption, color = Palette.danger)
        }
    }
    val path = remoteFullPath(typed)
    TextPrompt(if (asking == FolderAsk.Add) "Add folder" else phrase("Turn on {computer}"), asking != null, { asking = null },
        message = listOfNotNull(tr(phrase("The full path of a folder on {computer} the bot may work in, such as /srv/app.")), cloudWarning).joinToString(" "), field = {
            PlainTextField(typed, { typed = it }, Modifier.fillMaxWidth().pill(), "/path/to/folder", singleLine = true,
                keyboard = KeyboardOptions(keyboardType = KeyboardType.Uri, autoCorrectEnabled = false, imeAction = ImeAction.Done))
        }) {
        val kind = asking
        listOf(DialogAction(if (kind == FolderAsk.Add) "Add" else "Turn on", enabled = path != null) {
            val folder = path ?: return@DialogAction
            apply(if (kind == FolderAsk.Add) BotComputerChange.adding(shown(row), folder) else BotComputerChange.turnOn(folder))
        })
    }
    ConfirmationDialog(phrase("Give a cloud computer access to {computer}?"), warned != null, { warned = null }, message = cloudWarning) {
        listOfNotNull(warned?.let { next -> DialogAction("Allow") { apply(next) } })
    }
}

/** What the folders were added to: what it shows now, nothing before it's on. */
private fun shown(row: OtherComputer): RemoteGrant = row.shown ?: RemoteGrant()

/** Files, Shell and Use the computer, each with what it gives there. A toggle on can always be lowered; Use the computer
 *  is raised only where that computer's screen can be used. */
@Composable private fun Grants(row: OtherComputer, shown: RemoteGrant, editable: Boolean, send: (BotComputerChange) -> Unit) {
    fun phrase(text: String) = fill(text, "computer" to row.computer)
    Column(verticalArrangement = Arrangement.spacedBy(Space.s10)) {
        // SwitchRow translates its words, the computer's name filled in.
        SwitchRow("Files", phrase("Reads and changes files in its folders on {computer}."), shown.files,
            { send(BotComputerChange(on = true, files = it)) }, enabled = editable)
        SwitchRow("Shell", phrase("Runs commands on {computer} as its user."), shown.shell,
            { send(BotComputerChange(on = true, shell = it)) }, enabled = editable)
        Sandbox(row, shown, editable, send)
        SwitchRow("Use the computer",
            phrase(if (row.computerUse || shown.screen) "Sees and controls {computer}'s screen, signed-in apps included." else "Set up Computer access on {computer} first."),
            shown.screen, { send(BotComputerChange(on = true, screen = it)) }, enabled = editable && row.screenToggleable)
    }
}

/** Under Shell: the Sandbox switch with what it keeps the commands to, or what turning it off gives up; or that the
 *  computer can't run one. Nothing from an older computer, which ignores the switch. */
@Composable private fun Sandbox(row: OtherComputer, shown: RemoteGrant, editable: Boolean, send: (BotComputerChange) -> Unit) {
    fun phrase(text: String) = fill(text, "computer" to row.computer)
    val on = shown.sandbox == RemoteSandbox.On
    AnimatedVisibility(row.hasSandboxSwitch, enter = fadeIn(Motion.fade()) + expandVertically(Motion.layoutSize),
        exit = fadeOut(Motion.fade()) + shrinkVertically(Motion.layoutSize)) {
        Column(verticalArrangement = Arrangement.spacedBy(Space.s6)) {
            SwitchRow("Sandbox", phrase(if (on) "Its commands can change only its folders on {computer}; your credentials and Codync's data stay hidden."
                else "Off: its commands reach everything {computer}'s user can, Codync's data included, so its folder limits no longer hold."),
                on, { send(BotComputerChange.sandbox(it)) }, enabled = editable)
            if (on && row.sandboxSupport == SandboxSupport.Partial && row.sandboxGaps.isNotEmpty()) {
                Text(tr(fill("Not held on {computer}: {reason}", "computer" to row.computer, "reason" to row.sandboxGaps)),
                    style = Type.caption, color = Palette.secondary)
            }
        }
    }
    AnimatedVisibility(row.runsUnsandboxed, enter = fadeIn(Motion.fade()), exit = fadeOut(Motion.fade())) {
        Text(tr(phrase("{computer} can't run the sandbox: its commands run as its user, without one.")), style = Type.caption, color = Palette.attention)
    }
}

/** The folders it works in there, each with remove, under their heading with Add folder. */
@Composable private fun Folders(shown: RemoteGrant, editable: Boolean, add: () -> Unit, remove: (String) -> Unit) {
    Column(verticalArrangement = Arrangement.spacedBy(Space.s6)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(tr("Folders"), Modifier.weight(1f), style = Type.subheadline.medium, color = Palette.text)
            IconButton("Add folder", "plus", enabled = editable, action = add)
        }
        for (folder in shown.folders) Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s8)) {
            Symbol("folder", size = 12.dp, tint = Palette.secondary)
            Text(folder, Modifier.weight(1f), style = Type.subheadline.monospaced, color = Palette.secondary, maxLines = 1, overflow = TextOverflow.MiddleEllipsis)
            IconButton("Remove folder", "minus.circle", enabled = editable) { remove(folder) }
        }
    }
}

/** Now: what the bot runs there, each with Stop. */
@Composable private fun Jobs(running: List<RemoteJob>, stopping: Set<String>, editable: Boolean, stop: (RemoteJob) -> Unit) {
    Column(verticalArrangement = Arrangement.spacedBy(Space.s6)) {
        Text(tr("Now"), style = Type.subheadline.medium, color = Palette.text)
        for (job in running) Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s8)) {
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(Space.s2)) {
                Text(job.command, style = Type.subheadline.monospaced, color = Palette.text, maxLines = 2, overflow = TextOverflow.Ellipsis)
                if (job.cwd.isNotEmpty()) Text(job.cwd, style = Type.caption, color = Palette.tertiary, maxLines = 1, overflow = TextOverflow.MiddleEllipsis)
            }
            if (job.id in stopping) Box(Modifier.size(36.dp), contentAlignment = Alignment.Center) { Spinner(12.dp) }
            else IconButton("Stop", "stop.fill", enabled = editable) { stop(job) }
        }
    }
}

/** Online, "Away since 09:12" (or Away when it never answered), or why it can't be used. */
@Composable private fun statusLine(row: OtherComputer): String = when (val status = row.status) {
    RemoteStatus.Online -> tr("Online")
    is RemoteStatus.Away -> status.since?.let { fill(tr("Away since {time}"), "time" to appFormat().clock(it)) } ?: tr("Away")
    RemoteStatus.TooOld -> tr(fill("Codync on {computer} is too old for this", "computer" to row.computer))
}
