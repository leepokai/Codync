package com.codync.android

import android.content.res.Configuration
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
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
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.codync.android.core.AppVersion
import com.codync.android.core.Bot
import com.codync.android.core.BotMemory
import com.codync.android.core.DreamFailure
import com.codync.android.core.DreamRun
import com.codync.android.core.MemoryEntry
import com.codync.android.core.MemoryFile
import com.codync.android.core.MemoryFileDetail
import com.codync.android.core.MemoryFiles
import com.codync.android.design.*
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonPrimitive

private enum class MemorySection { Yours, Bot, Dreams, Harness }

/** What an info button explains. */
private enum class MemoryInfo { Harness, Dreams }

/** A note the sheet opens: its name and whose folder holds it. */
private data class MemoryNote(val name: String, val shared: Boolean)

/** What the memory screen asks before it changes: forgetting a line, deleting or renaming a note. */
private sealed interface MemoryAsk {
    data class Forget(val shared: Boolean, val fact: String) : MemoryAsk
    data class Delete(val shared: Boolean, val file: MemoryFile) : MemoryAsk
    data class Rename(val shared: Boolean, val file: MemoryFile) : MemoryAsk
    /** Turning on one memory beside the other: both memories then, so it asks first. */
    data class BothOn(val turnOn: Memory) : MemoryAsk

    /** Which memory [BothOn] turns on: the harness's own, or Codync's (iOS `BothOn`). */
    enum class Memory { Harness, Codync }
}

/** What a layer's rows can open: an editor, a question, a note to read. */
private class MemoryActions(val edit: (MemoryEdit) -> Unit, val ask: (MemoryAsk) -> Unit, val open: (MemoryNote) -> Unit)

/**
 * A bot's memory (iOS `MemoryCard`): what all your bots know about you, what this one knows, its dreams, and its
 * harness's own notes when the user kept them on. The user edits a layer's lines and notes here, or tells the bot.
 */
@Composable internal fun MemoryCard(botId: String, state: AppState, store: AppStore) {
    val bot = state.bots.firstOrNull { it.id == botId }
    val memory = remember(botId) { MemoryModel(botId, store) }
    val scope = rememberCoroutineScope()
    var section by remember(botId) { mutableStateOf(MemorySection.Bot) }
    var info by remember { mutableStateOf<MemoryInfo?>(null) }
    var note by remember { mutableStateOf<MemoryNote?>(null) }
    var edit by remember { mutableStateOf<MemoryEdit?>(null) }
    var ask by remember { mutableStateOf<MemoryAsk?>(null) }
    val actions = remember { MemoryActions({ edit = it }, { ask = it }, { note = it }) }
    // Entries and dreams showing all their lines.
    var unfolded by remember(botId) { mutableStateOf(emptySet<String>()) }
    AnalyticsOnAppear(AnalyticsEvent.ScreenViewed(AnalyticsScreen.Memory))
    // Memory changes anywhere move the bot's `memoryRev`: fetch again.
    LaunchedEffect(botId, bot?.memoryRev, bot?.sharedMemory, bot?.harnessMemory) { memory.load() }
    val view = memory.memory
    // The harness's tab goes when its memory is turned off (on another device too).
    LaunchedEffect(view?.projectMemory == null) { if (view != null && view.projectMemory == null && section == MemorySection.Harness) section = MemorySection.Bot }
    // A long memory stops at a few lines, fewer when the screen is short (landscape); tapping it shows the rest.
    val short = LocalConfiguration.current.orientation == Configuration.ORIENTATION_LANDSCAPE
    val lines = { key: String -> if (key in unfolded) Int.MAX_VALUE else if (short) 2 else 5 }
    val unfold = { key: String -> unfolded = if (key in unfolded) unfolded - key else unfolded + key }
    val harness = backendName(state, bot?.backend ?: "claude")
    Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(10.dp)) {
        TabChoice(section, listOfNotNull(MemorySection.Yours to "About you", MemorySection.Bot to "This bot", MemorySection.Dreams to "Dreams",
            (MemorySection.Harness to harness).takeIf { view?.projectMemory != null }), { picked ->
            section = picked
            memory.notice = null
            // Claude Code writes its notes outside Codync, so nothing moves `memoryRev`: read them again on the way in.
            if (picked == MemorySection.Harness) scope.launch { memory.load() }
        })
        val notice = lastOf(memory.notice)
        AnimatedVisibility(memory.notice != null, enter = expandVertically(Motion.layout()) + fadeIn(Motion.fade()),
            exit = shrinkVertically(Motion.layout()) + fadeOut(Motion.fade())) {
            Row(Modifier.fillMaxWidth().padding(horizontal = 2.dp), verticalAlignment = Alignment.CenterVertically) {
                Text(tr(notice.orEmpty()), Modifier.weight(1f), style = Type.footnote, color = Palette.attention)
                IconButton("Close", "xmark") { memory.notice = null }
            }
        }
        CardSection {
            memory.error?.let { error -> row { SelectionContainer { Text(tr(error), color = Palette.danger) } } }
            when {
                view == null -> if (memory.error == null) row { Text(tr("Loading memory…"), color = Palette.secondary) }
                section == MemorySection.Yours || section == MemorySection.Bot ->
                    layerRows(view, bot, section == MemorySection.Yours, state, store, harness, lines, unfold, actions) { info = MemoryInfo.Harness }
                section == MemorySection.Dreams -> dreamRows(view.dreams, view.dreamFailure, lines, unfold,
                    bot?.let { b -> { dreamSettings(b, state, store) } }) { info = MemoryInfo.Dreams }
                else -> harnessRows(view.projectMemory)
            }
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
    CodyncSheet(note, { note = null }) { MemoryNoteView(memory, it) }
    CodyncSheet(edit, { edit = null }) { shown ->
        MemoryEditSheet(shown, memory, bot?.remembersPerson) { id -> state.bots.firstOrNull { it.id == id }?.name }
    }
    MemoryDialogs(ask, { ask = null }, memory)
    if (bot != null) BothOnDialog(ask, { ask = null }, bot, harness, store)
}

/** Asks before a bot keeps both memories, its harness's own and Codync's: what that may bring (iOS `bothOn`). */
@Composable private fun BothOnDialog(ask: MemoryAsk?, dismiss: () -> Unit, bot: Bot, harness: String, store: AppStore) {
    val shown = lastOf(ask as? MemoryAsk.BothOn)
    val title = when (shown?.turnOn) {
        MemoryAsk.Memory.Codync -> tr("Turn on Codync's memory?")
        else -> tr("Turn on {name}'s own memory?").replace("{name}", harness)
    }
    val message = tr("The bot may remember things twice, the two memories can disagree, and both take up room in its context.") + " " +
        tr("Editing or forgetting something in Codync doesn't reach {name}'s own memory.").replace("{name}", harness)
    ConfirmationDialog(title, ask is MemoryAsk.BothOn, dismiss, message,
        onCancel = { Analytics.capture(AnalyticsEvent.MemoryBothOnAnswered(confirmed = false)) }) {
        listOf(DialogAction("Turn on") {
            Analytics.capture(AnalyticsEvent.MemoryBothOnAnswered(confirmed = true))
            when (shown?.turnOn) {
                MemoryAsk.Memory.Codync -> store.setMemorySetting(bot, "codyncMemory", JsonPrimitive(true))
                MemoryAsk.Memory.Harness -> store.setHarnessMemory(bot, true)
                null -> {}
            }
        })
    }
}

/** Forget a line, delete a note (each confirmed), or rename one. */
@Composable private fun MemoryDialogs(ask: MemoryAsk?, dismiss: () -> Unit, memory: MemoryModel) {
    val scope = rememberCoroutineScope()
    val shown = lastOf(ask)
    ConfirmationDialog("Forget this?", ask is MemoryAsk.Forget, dismiss, "No bot or dreaming will write it back.") {
        listOf(DialogAction("Forget", destructive = true) { (shown as? MemoryAsk.Forget)?.let { scope.launch { memory.line(it.shared, it.fact, null) } } })
    }
    ConfirmationDialog("Delete this note?", ask is MemoryAsk.Delete, dismiss, "No bot or dreaming will write it back.") {
        listOf(DialogAction("Delete", destructive = true) {
            (shown as? MemoryAsk.Delete)?.let { scope.launch { memory.delete(it.shared, it.file.name, it.file.hash) } }
        })
    }
    val renaming = (ask as? MemoryAsk.Rename)?.let { target ->
        remember(target) { Naming("Rename", target.file.name) { to -> scope.launch { memory.rename(target.shared, target.file.name, target.file.hash, to) } } }
    }
    NameDialog(renaming, "topic/name.md", dismiss, clean = { it.trim().lowercase().ifEmpty { null } })
}

/** The first host that takes memory edits (`editMemoryLine`, `saveMemoryFile`, …): an older one answers `unknown method`. */
private const val MEMORY_EDIT_HOST = "2.58.3"

/** Whether the computer's host takes memory edits, so the edit menus show; false before its `hello`. */
internal val AppState.editsMemory: Boolean
    get() = mismatch == null && hello?.text("version")?.let { !AppVersion.isBelow(it, MEMORY_EDIT_HOST) } == true

/** A row's tap, with its actions on a long press where the host takes edits. */
@Composable private fun Modifier.memoryActions(edits: Boolean, onClick: () -> Unit, items: () -> List<MenuItem>) =
    if (edits) contextActions(onClick = onClick, items = items) else clickable(onClick = onClick)

/** A row's `⋯`: its menu, labelled More. */
@Composable private fun MoreMenu(items: () -> List<MenuItem>) =
    DropdownMenu(items, Modifier.size(36.dp), label = tr("More")) { Symbol("ellipsis", size = 18.dp, tint = Palette.secondary) }

/** One layer: its switches, what it holds against its cap, its entries and its notes. */
private fun CardRows.layerRows(view: BotMemory, bot: Bot?, shared: Boolean, state: AppState, store: AppStore, harness: String,
    lines: (String) -> Int, unfold: (String) -> Unit, actions: MemoryActions, aboutHarness: () -> Unit) {
    val layer = if (shared) view.yours else view.bot
    val notes = view.files?.let { (if (shared) it.yours else it.bot).files.filter { file -> !file.deleted } }.orEmpty()
    if (shared && bot != null) {
        memoryPersonSwitch(bot, store)
        row {
            CodyncSwitch(bot.sharedMemory ?: view.shared, { store.setSharedMemory(bot, it) }, Modifier.fillMaxWidth()) {
                Text(tr("Use what your bots share"), style = Type.body, color = Palette.text)
            }
        }
    }
    // The harness's own memory: a switch where Codync can turn it off, "Shared" where every bot on it shares it.
    if (!shared && bot != null && (bot.harnessMemory != null || bot.harnessMemoryShared == true)) row {
        HarnessMemoryRow(bot, harness, store, aboutHarness) { actions.ask(MemoryAsk.BothOn(MemoryAsk.Memory.Harness)) }
    }
    if (!shared && bot != null) codyncMemorySwitch(bot, harness, store) { actions.ask(MemoryAsk.BothOn(MemoryAsk.Memory.Codync)) }
    row {
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Text(tr(if (shared) "Your name, time zone, people and lasting preferences, shared by your bots. {used} of {cap} in use. Edit it here or tell the bot."
                else "What this bot learned about the work. {used} of {cap} in use. Edit it here or tell the bot.")
                .replace("{used}", "${layer.used}").replace("{cap}", "${layer.cap}"), Modifier.weight(1f), style = Type.footnote, color = Palette.secondary)
            if (state.editsMemory) MoreMenu {
                listOfNotNull(
                    MenuItem("Add a line", icon = "plus") { actions.edit(MemoryEdit.Line(shared, null)) },
                    MenuItem("New note", icon = "doc.badge.plus") { actions.edit(MemoryEdit.Note(shared, null)) },
                    MenuItem("Edit MEMORY.md", icon = "square.and.pencil") { actions.edit(MemoryEdit.Note(shared, null, whole = true)) },
                    if (shared) null else MenuItem("Import from Claude Code", icon = "square.and.arrow.down") { actions.edit(MemoryEdit.Import) },
                )
            }
        }
    }
    if (layer.entries.isEmpty()) row { EmptyMemory("brain", if (shared) "Nothing shared yet." else "Nothing yet. What this bot learns about the work shows up here.") }
    for (entry in layer.entries) row {
        val menu = {
            listOfNotNull(
                MenuItem("Edit", icon = "pencil") { actions.edit(MemoryEdit.Line(shared, entry.text)) },
                entry.source?.let { source -> MenuItem("Source message", icon = "text.bubble") { actions.edit(MemoryEdit.Source(source)) } },
                MenuItem("Move to a note", icon = "doc.text") { actions.edit(MemoryEdit.Move(shared, entry.text, notes)) },
                MenuItem("Forget", icon = "trash", destructive = true) { actions.ask(MemoryAsk.Forget(shared, entry.text)) },
            )
        }
        EntryRow(entry, state, lines("entry:${entry.id}"), { unfold("entry:${entry.id}") }, menu)
    }
    view.files?.let { files -> noteRows(files, notes, shared, actions, state.editsMemory) }
}

@Composable private fun HarnessMemoryRow(bot: Bot, harness: String, store: AppStore, about: () -> Unit, turnOn: () -> Unit) {
    val own = tr("{name}'s own memory").replace("{name}", harness)
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(4.dp)) {
        Text(own, style = Type.body, color = Palette.text, maxLines = 1, overflow = TextOverflow.Ellipsis)
        IconButton(tr("About {name}'s own memory").replace("{name}", harness), "info.circle", action = about)
        Spacer(Modifier.weight(1f))
        val on = bot.harnessMemory
        // Codync's memory is on whenever the harness's is off, so turning this on always leaves both on: ask first.
        if (on != null) CodyncSwitch(on, { if (it) turnOn() else store.setHarnessMemory(bot, false) }, Modifier.width(34.dp)) {}
        else Text(tr("Shared"), style = Type.body, color = Palette.secondary, maxLines = 1)
    }
}

/** A fact: tap shows all its lines, long press or `⋯` its actions. */
@Composable private fun EntryRow(entry: MemoryEntry, state: AppState, lines: Int, unfold: () -> Unit, menu: () -> List<MenuItem>) {
    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
    val edits = state.editsMemory
    Column(Modifier.weight(1f).memoryActions(edits, onClick = unfold, items = menu), verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            if (entry.pinned) Symbol("pin.fill", size = 12.dp, tint = Palette.secondary)
            Text(entry.text, style = Type.body, color = if (entry.archived) Palette.tertiary else Palette.text, maxLines = lines, overflow = TextOverflow.Ellipsis)
        }
        val author = memoryAuthor(entry.author, entry.authorBot) { id -> state.bots.firstOrNull { it.id == id }?.name }
        Text("$author · ${relativeDate(entry.updatedAt)}${if (entry.archived) tr(" · archived") else ""}", style = Type.caption, color = Palette.secondary)
    }
    if (edits) MoreMenu(menu)
    }
}

/** One layer's long-form notes under its entries: name, description, size and date, marked past a cap; each opens to
 *  read, and its `⋯` (or a long press) edits, renames, deletes it or brings back a version. */
private fun CardRows.noteRows(files: MemoryFiles, live: List<MemoryFile>, shared: Boolean, actions: MemoryActions, edits: Boolean) {
    row { Text(tr("Notes"), style = Type.footnote.semibold, color = Palette.secondary) }
    if (live.isEmpty()) row { Text(tr("Longer notes, one topic each. The bot reads one when its topic comes up."), style = Type.footnote, color = Palette.tertiary) }
    for (file in live) row {
        val menu = {
            listOf(
                MenuItem("Edit", icon = "pencil") { actions.edit(MemoryEdit.Note(shared, file.name)) },
                MenuItem("Rename", icon = "character.cursor.ibeam") { actions.ask(MemoryAsk.Rename(shared, file)) },
                MenuItem("History", icon = "clock.arrow.circlepath") { actions.edit(MemoryEdit.History(shared, file.name)) },
                MenuItem("Delete", icon = "trash", destructive = true) { actions.ask(MemoryAsk.Delete(shared, file)) },
            )
        }
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        Column(Modifier.weight(1f).memoryActions(edits, onClick = { actions.open(MemoryNote(file.name, shared)) }, items = menu),
            verticalArrangement = Arrangement.spacedBy(4.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Symbol("doc.text", size = 18.dp, tint = Palette.text)
                Text(file.name, style = Type.body, color = Palette.text, maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
            file.description?.let { Text(it, style = Type.footnote, color = Palette.secondary, maxLines = 2, overflow = TextOverflow.Ellipsis) }
            val over = file.tokens > files.cap
            Text(tr(if (over) "{tokens} tokens, over the {cap} cap" else "{tokens} tokens").replace("{tokens}", "${file.tokens}")
                .replace("{cap}", "${files.cap}") + " · " + relativeDate(file.updatedAt), style = Type.caption, color = if (over) Palette.attention else Palette.secondary)
        }
        if (edits) MoreMenu(menu)
        }
    }
}

/** What dreaming did. */
private fun CardRows.dreamRows(runs: List<DreamRun>, failure: DreamFailure?, lines: (String) -> Int, unfold: (String) -> Unit,
    settings: (CardRows.() -> Unit)?, about: () -> Unit) {
    row {
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Text(tr("Between chats the bot tidies its memory from your own words."), Modifier.weight(1f), style = Type.footnote, color = Palette.secondary)
            IconButton("About dreaming", "info.circle", action = about)
        }
    }
    settings?.invoke(this)
    if (failure != null) row { DreamFailureRow(failure) }
    if (runs.isEmpty()) row { EmptyMemory("moon", "No dreams yet.") }
    for (run in runs) row {
        val limit = lines("dream:${run.id}")
        Column(Modifier.fillMaxWidth().plainButton { unfold("dream:${run.id}") }, verticalArrangement = Arrangement.spacedBy(4.dp)) {
            Text(relativeDate(run.at) + if (run.undone) tr(" · undone") else "", style = Type.body.semibold, color = Palette.text)
            for (change in run.added) Text("+ ${change.text}", style = Type.body, color = Palette.added, maxLines = limit, overflow = TextOverflow.Ellipsis)
            for (change in run.archived) Text("− ${change.text}", style = Type.body, color = Palette.removed, maxLines = limit, overflow = TextOverflow.Ellipsis)
            for (file in run.files.orEmpty()) Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                Symbol("doc.text", size = 16.dp, tint = Palette.secondary)
                Text(tr("Added to {name}").replace("{name}", file.name), style = Type.body, color = Palette.secondary)
            }
        }
    }
}

/** Dreaming keeps failing: since when, how often, and the error, until a run goes through. */
@Composable private fun DreamFailureRow(failure: DreamFailure) {
    Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            Symbol("exclamationmark.triangle", size = 16.dp, tint = Palette.attention)
            Text(tr("Dreaming failed") + " · " + relativeDate(failure.at), style = Type.body.semibold, color = Palette.attention)
        }
        Text(tr("Tried {count} times in a row. It tries again later; until then nothing new is remembered.")
            .replace("{count}", "${failure.failures}"), style = Type.footnote, color = Palette.secondary)
        SelectionContainer { Text(failure.error, style = Type.caption, color = Palette.tertiary) }
    }
}

/** Claude Code's own notes, read-only here. */
private fun CardRows.harnessRows(project: BotMemory.Project?) {
    project ?: return
    row {
        Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
            Text(tr("Claude Code's own notes, read-only here."), style = Type.footnote, color = Palette.secondary)
            SelectionContainer { Text(project.path, style = Type.caption, color = Palette.tertiary) }
        }
    }
    if (project.text.isEmpty()) row { EmptyMemory("brain", "Nothing yet. Claude Code's notes show up here once it saves some.") }
    else row { SelectionContainer { Text(project.text, style = Type.body, color = Palette.text) } }
}

@Composable private fun EmptyMemory(icon: String, text: String) {
    Column(Modifier.fillMaxWidth().padding(vertical = 18.dp), horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Symbol(icon, size = 24.dp, tint = Palette.tertiary)
        Text(tr(text), style = Type.body, color = Palette.secondary, textAlign = TextAlign.Center)
    }
}

/** One note, to read (iOS `MemoryFileView`). */
@Composable private fun MemoryNoteView(memory: MemoryModel, note: MemoryNote) {
    var detail by remember(note) { mutableStateOf<MemoryFileDetail?>(null) }
    LaunchedEffect(note) { detail = memory.file(note.name, note.shared) }
    Column {
        ModalHeader(note.name)
        CardForm {
            memory.error?.let { error -> CardSection { row { SelectionContainer { Text(tr(error), color = Palette.danger) } } } }
            val shown = detail
            if (shown != null) CardSection(footer = shown.path) {
                row { SelectionContainer { Text(shown.content ?: tr("Deleted."), style = Type.footnote.copy(fontFamily = FontFamily.Monospace), color = Palette.text) } }
            } else CardSection { row { Text(tr("Loading…"), color = Palette.secondary) } }
        }
    }
}
