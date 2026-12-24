package com.codync.android

import android.content.res.Configuration
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.codync.android.core.AppVersion
import com.codync.android.core.Bot
import com.codync.android.core.BotMemory
import com.codync.android.core.DreamFailure
import com.codync.android.core.DreamRun
import com.codync.android.design.*
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonPrimitive

/** What an info button explains. */
private enum class MemoryInfo { Harness, Dreams }

/** Turning on one memory beside the other: both memories then, so it asks first (iOS `BothOn`). */
private enum class BothOn { Harness, Codync }

/** The memory page's own tabs, pinned under the details page's (iOS `MemoryTabs`). */
@Composable internal fun MemoryTabs(botId: String, memory: MemoryModel, state: AppState) {
    val scope = rememberCoroutineScope()
    val harness = backendName(state, state.bots.firstOrNull { it.id == botId }?.backend ?: "claude")
    TabChoice(memory.section, listOfNotNull(MemorySection.Yours to "About you", MemorySection.Bot to "This bot", MemorySection.Dreams to "Dreams",
        (MemorySection.Harness to harness).takeIf { memory.memory?.projectMemory != null }), { picked ->
        memory.section = picked
        memory.notice = null
        // Claude Code writes its notes outside Codync, so nothing moves `memoryRev`: read them again on the way in.
        if (picked == MemorySection.Harness) scope.launch { memory.load() }
    })
}

/**
 * A bot's memory (iOS `MemoryCard`): what all your bots know about you, what this one knows, its dreams, and its
 * harness's own notes when the user kept them on. The user edits a layer's files here, or tells the bot.
 */
@Composable internal fun MemoryCard(botId: String, memory: MemoryModel, state: AppState, store: AppStore) {
    val bot = state.bots.firstOrNull { it.id == botId }
    var info by remember { mutableStateOf<MemoryInfo?>(null) }
    var note by remember { mutableStateOf<MemoryNote?>(null) }
    var edit by remember { mutableStateOf<MemoryEdit?>(null) }
    var bothOn by remember { mutableStateOf<BothOn?>(null) }
    // Dreams showing all their lines.
    var unfolded by remember(botId) { mutableStateOf(emptySet<Long>()) }
    AnalyticsOnAppear(AnalyticsEvent.ScreenViewed(AnalyticsScreen.Memory))
    // Memory changes anywhere move the bot's `memoryRev`: fetch again.
    LaunchedEffect(botId, bot?.memoryRev, bot?.sharedMemory, bot?.harnessMemory) { memory.load() }
    val view = memory.memory
    val section = memory.section
    // The harness's tab goes when its memory is turned off (on another device too).
    LaunchedEffect(view?.projectMemory == null) {
        if (view != null && view.projectMemory == null && memory.section == MemorySection.Harness) memory.section = MemorySection.Bot
    }
    // A long dream stops at a few lines, fewer when the screen is short (landscape); tapping it shows the rest.
    val short = LocalConfiguration.current.orientation == Configuration.ORIENTATION_LANDSCAPE
    val lines = { id: Long -> if (id in unfolded) Int.MAX_VALUE else if (short) 2 else 5 }
    val unfold = { id: Long -> unfolded = if (id in unfolded) unfolded - id else unfolded + id }
    val harness = backendName(state, bot?.backend ?: "claude")
    Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(Space.s20)) {
        val notice = lastOf(memory.notice)
        AnimatedVisibility(memory.notice != null, enter = expandVertically(Motion.layout()) + fadeIn(Motion.fade()),
            exit = shrinkVertically(Motion.layout()) + fadeOut(Motion.fade())) {
            Row(Modifier.fillMaxWidth().padding(horizontal = Space.s2), verticalAlignment = Alignment.CenterVertically) {
                Text(tr(notice.orEmpty()), Modifier.weight(1f), style = Type.footnote, color = Palette.attention)
                IconButton("Close", "xmark") { memory.notice = null }
            }
        }
        memory.error?.let { error -> CardSection { row { SelectionContainer { Text(tr(error), color = Palette.danger) } } } }
        when {
            view == null -> if (memory.error == null) CardSection { row { Text(tr("Loading memory…"), color = Palette.secondary) } }
            section == MemorySection.Yours || section == MemorySection.Bot -> {
                val shared = section == MemorySection.Yours
                if (bot != null) CardSection {
                    if (shared) {
                        memoryPersonSwitch(bot, store)
                        row {
                            CodyncSwitch(bot.sharedMemory ?: view.shared, { store.setSharedMemory(bot, it) }, Modifier.fillMaxWidth()) {
                                Text(tr("Use what your bots share"), style = Type.body, color = Palette.text)
                            }
                        }
                    } else {
                        // The harness's own memory: a switch where Codync can turn it off, "Shared" where every bot on it shares it.
                        if (bot.harnessMemory != null || bot.harnessMemoryShared == true) row {
                            HarnessMemoryRow(bot, harness, store, { info = MemoryInfo.Harness }) { bothOn = BothOn.Harness }
                        }
                        codyncMemorySwitch(bot, harness, store) { bothOn = BothOn.Codync }
                    }
                }
                MainFile(memory, view, shared, state.editsMemory, { edit = it }) { note = MemoryNote(it, shared) }
                view.files?.let { MemoryNotes(memory, it, shared, state, { edit = MemoryEdit.File(shared, null) }) { name -> note = MemoryNote(name, shared) } }
            }
            section == MemorySection.Dreams -> CardSection {
                dreamRows(view.dreams, view.dreamFailure, lines, unfold, bot?.let { b -> { dreamSettings(b, state, store) } }) { info = MemoryInfo.Dreams }
            }
            else -> CardSection { harnessRows(view.projectMemory) }
        }
    }
    CodyncSheet(info, { info = null }) { shown ->
        when (shown) {
            MemoryInfo.Harness -> InfoSheet(harnessInfo(harness, when {
                bot?.harnessMemoryShared == true -> HarnessAccess.Shared
                bot?.backend == "claude" -> HarnessAccess.Readable
                else -> HarnessAccess.Hidden
            }))
            MemoryInfo.Dreams -> InfoSheet(DREAMS_INFO)
        }
    }
    CodyncSheet(note, { note = null }) { MemoryNotePage(memory, it, state) }
    CodyncSheet(edit, { edit = null }) { MemoryEditSheet(it, memory, bot?.remembersPerson) }
    if (bot != null) BothOnDialog(bothOn, { bothOn = null }, bot, harness, store)
}

/** A layer's whole `MEMORY.md` under its size, with Import (this bot's) and Edit. */
@Composable private fun MainFile(memory: MemoryModel, view: BotMemory, shared: Boolean, edits: Boolean,
    open: (MemoryEdit) -> Unit, openNote: (String) -> Unit) {
    val layer = if (shared) view.yours else view.bot
    val text = memory.main[shared].orEmpty()
    val edit = { open(MemoryEdit.File(shared, MEMORY_MAIN)) }
    val size = tr("{used} of {cap}").replace("{used}", "${layer.used}").replace("{cap}", "${layer.cap}")
    CardSection(MEMORY_MAIN, accessory = {
        Text(size, style = Type.caption, color = Palette.tertiary)
        if (edits) {
            if (!shared) IconButton("Import from Claude Code", "square.and.arrow.down") { open(MemoryEdit.Import) }
            IconButton("Edit MEMORY.md", "pencil", action = edit)
        }
    }) {
        row {
            if (text.isBlank()) {
                Text(tr(if (shared) "Nothing shared yet." else "Nothing yet. What this bot learns about the work shows up here."),
                    style = Type.body, color = Palette.secondary)
            } else {
                val notes = view.files?.let { (if (shared) it.yours else it.bot).files.filter { f -> !f.deleted }.map { f -> f.name } }.orEmpty()
                MemoryText(text, notes.toSet(), openNote, edit.takeIf { edits })
            }
        }
    }
}

/** Asks before a bot keeps both memories, its harness's own and Codync's: what that may bring (iOS `bothOn`). */
@Composable private fun BothOnDialog(ask: BothOn?, dismiss: () -> Unit, bot: Bot, harness: String, store: AppStore) {
    val shown = lastOf(ask)
    val title = when (shown) {
        BothOn.Codync -> tr("Turn on Codync's memory?")
        else -> tr("Turn on {name}'s own memory?").replace("{name}", harness)
    }
    val message = tr("The bot may remember things twice, the two memories can disagree, and both take up room in its context.") + " " +
        tr("Editing or forgetting something in Codync doesn't reach {name}'s own memory.").replace("{name}", harness)
    ConfirmationDialog(title, ask != null, dismiss, message,
        onCancel = { Analytics.capture(AnalyticsEvent.MemoryBothOnAnswered(confirmed = false)) }) {
        listOf(DialogAction("Turn on") {
            Analytics.capture(AnalyticsEvent.MemoryBothOnAnswered(confirmed = true))
            when (shown) {
                BothOn.Codync -> store.setMemorySetting(bot, "codyncMemory", JsonPrimitive(true))
                BothOn.Harness -> store.setHarnessMemory(bot, true)
                null -> {}
            }
        })
    }
}

/** The first host that takes memory edits (`saveMemoryFile`, …): an older one answers `unknown method`. */
private const val MEMORY_EDIT_HOST = "2.58.3"

/** Whether the computer's host takes memory edits, so the edit menus show; false before its `hello`. */
internal val AppState.editsMemory: Boolean
    get() = mismatch == null && hello?.text("version")?.let { !AppVersion.isBelow(it, MEMORY_EDIT_HOST) } == true

@Composable private fun HarnessMemoryRow(bot: Bot, harness: String, store: AppStore, about: () -> Unit, turnOn: () -> Unit) {
    val own = tr("{name}'s own memory").replace("{name}", harness)
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s4)) {
        Text(own, style = Type.body, color = Palette.text, maxLines = 1, overflow = TextOverflow.Ellipsis)
        IconButton(tr("About {name}'s own memory").replace("{name}", harness), "info.circle", action = about)
        Spacer(Modifier.weight(1f))
        val on = bot.harnessMemory
        // Codync's memory is on whenever the harness's is off, so turning this on always leaves both on: ask first.
        if (on != null) CodyncSwitch(on, { if (it) turnOn() else store.setHarnessMemory(bot, false) }, Modifier.width(34.dp)) {}
        else Text(tr("Shared"), style = Type.body, color = Palette.secondary, maxLines = 1)
    }
}

/** What dreaming did. */
private fun CardRows.dreamRows(runs: List<DreamRun>, failure: DreamFailure?, lines: (Long) -> Int, unfold: (Long) -> Unit,
    settings: (CardRows.() -> Unit)?, about: () -> Unit) {
    row {
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(Space.s8)) {
            Text(tr("Between chats the bot tidies its memory from your own words."), Modifier.weight(1f), style = Type.footnote, color = Palette.secondary)
            IconButton("About dreaming", "info.circle", action = about)
        }
    }
    settings?.invoke(this)
    if (failure != null) row { DreamFailureRow(failure) }
    if (runs.isEmpty()) row { EmptyMemory("moon", "No dreams yet.") }
    for (run in runs) row {
        val limit = lines(run.id)
        Column(Modifier.fillMaxWidth().plainButton { unfold(run.id) }, verticalArrangement = Arrangement.spacedBy(Space.s4)) {
            Text(relativeDate(run.at) + if (run.undone) tr(" · undone") else "", style = Type.body.semibold, color = Palette.text)
            for (change in run.added) Text("+ ${change.text}", style = Type.body, color = Palette.added, maxLines = limit, overflow = TextOverflow.Ellipsis)
            for (change in run.archived) Text("− ${change.text}", style = Type.body, color = Palette.removed, maxLines = limit, overflow = TextOverflow.Ellipsis)
            for (file in run.files.orEmpty()) Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s6)) {
                Symbol("doc.text", size = 16.dp, tint = Palette.secondary)
                Text(tr("Added to {name}").replace("{name}", file.name), style = Type.body, color = Palette.secondary)
            }
        }
    }
}

/** Dreaming keeps failing: since when, how often, and the error, until a run goes through. */
@Composable private fun DreamFailureRow(failure: DreamFailure) {
    Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(Space.s4)) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s6)) {
            Symbol("exclamationmark.triangle", size = 16.dp, tint = Palette.attention)
            Text(tr("Dreaming failed") + " · " + relativeDate(failure.at), style = Type.body.semibold, color = Palette.attention)
        }
        Text(tr("Tried {count} times in a row. It tries again later; until then nothing new is remembered.")
            .replace("{count}", "${failure.failures}"), style = Type.footnote, color = Palette.secondary)
        SelectionContainer { Text(tr(failure.error), style = Type.caption, color = Palette.tertiary) }
    }
}

/** Claude Code's own notes, read-only here. */
private fun CardRows.harnessRows(project: BotMemory.Project?) {
    project ?: return
    row {
        Column(verticalArrangement = Arrangement.spacedBy(Space.s4)) {
            Text(tr("Claude Code's own notes, read-only here."), style = Type.footnote, color = Palette.secondary)
            SelectionContainer { Text(project.path, style = Type.caption, color = Palette.tertiary) }
        }
    }
    if (project.text.isEmpty()) row { EmptyMemory("brain", "Nothing yet. Claude Code's notes show up here once it saves some.") }
    else row { SelectionContainer { Text(project.text, style = Type.body, color = Palette.text) } }
}

@Composable private fun EmptyMemory(icon: String, text: String) {
    Column(Modifier.fillMaxWidth().padding(vertical = Space.s20), horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(Space.s8)) {
        Symbol(icon, size = 24.dp, tint = Palette.tertiary)
        Text(tr(text), style = Type.body, color = Palette.secondary, textAlign = TextAlign.Center)
    }
}
