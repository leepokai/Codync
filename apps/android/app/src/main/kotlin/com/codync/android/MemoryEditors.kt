package com.codync.android

import android.text.format.DateUtils
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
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
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.codync.android.core.MEMORY_NOTE_CAP
import com.codync.android.core.MemoryConflict
import com.codync.android.core.MemoryFile
import com.codync.android.core.MemorySource
import com.codync.android.core.MemoryVersion
import com.codync.android.core.memoryTokens
import com.codync.android.design.*
import kotlinx.coroutines.launch

// The user's own edits on the memory screen (iOS `MemoryEditors`): a line of MEMORY.md, a note or MEMORY.md whole,
// moving a line into a note, a fact's source message and a note's history. Each saves through `MemoryModel`.

/** What the memory screen's edit sheet shows. */
internal sealed interface MemoryEdit {
    /** Adds a line ([old] null) or changes one. */
    data class Line(val shared: Boolean, val old: String?) : MemoryEdit
    /** A note ([name] null: a new one), or `MEMORY.md` whole when [whole]. */
    data class Note(val shared: Boolean, val name: String?, val whole: Boolean = false) : MemoryEdit
    data class Move(val shared: Boolean, val fact: String, val notes: List<MemoryFile>) : MemoryEdit
    data class Source(val source: MemorySource) : MemoryEdit
    data class History(val shared: Boolean, val name: String) : MemoryEdit
    data object Import : MemoryEdit
}

private const val MAIN = "MEMORY.md"

@Composable internal fun MemoryEditSheet(edit: MemoryEdit, memory: MemoryModel, rememberPerson: Boolean?, names: (String?) -> String?) {
    when (edit) {
        is MemoryEdit.Line -> LineEditor(memory, edit)
        is MemoryEdit.Note -> NoteEditor(memory, edit)
        is MemoryEdit.Move -> MoveToNote(memory, edit)
        is MemoryEdit.Source -> SourceMessage(edit.source)
        is MemoryEdit.History -> NoteHistory(memory, edit, names)
        MemoryEdit.Import -> MemoryImportSheet(memory, rememberPerson)
    }
}

/** One line of MEMORY.md: one field, Save. */
@Composable private fun LineEditor(memory: MemoryModel, edit: MemoryEdit.Line) {
    val dismiss = LocalDismissModal.current
    val scope = rememberCoroutineScope()
    // Opens with the cursor at the end of the line, the keyboard up.
    var field by remember(edit) { mutableStateOf(TextFieldValue(edit.old.orEmpty(), TextRange(edit.old.orEmpty().length))) }
    val text = field.text
    var failure by remember(edit) { mutableStateOf<String?>(null) }
    var busy by remember { mutableStateOf(false) }
    val focus = remember { FocusRequester() }
    LaunchedEffect(edit) { focus.requestFocus() }
    val changed = text.isNotBlank() && text.trim() != edit.old
    Column {
        ModalHeader(if (edit.old == null) "Add a line" else "Edit line") {
            IconButton("Save", "checkmark", enabled = changed && !busy) {
                scope.launch {
                    busy = true
                    when (val outcome = memory.line(edit.shared, edit.old, text.trim())) {
                        is MemoryEditOutcome.Failed -> failure = outcome.message
                        else -> dismiss()
                    }
                    busy = false
                }
            }
        }
        CardForm {
            CardSection {
                row { PlainTextField(field, { field = it; failure = null }, Modifier.fillMaxWidth().focusRequester(focus), "One short fact") }
            }
            Failure(failure)
        }
    }
}

/** A note's name (new notes), description and body with its size, or MEMORY.md whole; a file changed meanwhile keeps
 *  the draft beside what it is now. */
@Composable private fun NoteEditor(memory: MemoryModel, edit: MemoryEdit.Note) {
    val dismiss = LocalDismissModal.current
    val scope = rememberCoroutineScope()
    val existing = if (edit.whole) MAIN else edit.name
    var name by remember(edit) { mutableStateOf("") }
    var description by remember(edit) { mutableStateOf("") }
    var body by remember(edit) { mutableStateOf("") }
    var base by remember(edit) { mutableStateOf<String?>(null) }
    var loaded by remember(edit) { mutableStateOf(existing == null) }
    var failure by remember(edit) { mutableStateOf<String?>(null) }
    var conflict by remember(edit) { mutableStateOf<MemoryConflict?>(null) }
    var busy by remember { mutableStateOf(false) }
    val read: suspend () -> Unit = {
        existing?.let { memory.file(it, edit.shared) }?.let { detail ->
            description = detail.description.orEmpty()
            body = (if (edit.whole) detail.content else detail.body).orEmpty()
            base = detail.hash
            loaded = true
            conflict = null
        }
    }
    LaunchedEffect(edit) { read() }
    val save = { over: String? ->
        scope.launch {
            busy = true
            val file = existing ?: name.trim()
            val outcome = if (edit.whole) memory.saveWhole(edit.shared, file, over, body)
                else memory.saveNote(edit.shared, file, over, description.trim(), body)
            when (outcome) {
                MemoryEditOutcome.Saved -> dismiss()
                is MemoryEditOutcome.Changed -> { conflict = outcome.conflict; failure = null }
                is MemoryEditOutcome.Failed -> failure = outcome.message
            }
            busy = false
        }
        Unit
    }
    val ready = loaded && !busy && (existing != null || name.isNotBlank()) && (edit.whole || description.isNotBlank())
    Column {
        ModalHeader(when { edit.whole -> "Edit MEMORY.md"; existing == null -> "New note"; else -> existing }) {
            IconButton("Save", "checkmark", enabled = ready && conflict == null) { save(base) }
        }
        CardForm {
            conflict?.let { now -> ChangedMeanwhile(now, { scope.launch { read() } }) { save(now.hash) } }
            if (existing == null) CardSection {
                row { PlainTextField(name, { name = it.lowercase(); failure = null }, Modifier.fillMaxWidth(), "topic/name.md", singleLine = true) }
            }
            if (!edit.whole) CardSection {
                row { PlainTextField(description, { description = it; failure = null }, Modifier.fillMaxWidth(), "Description", maxLines = 3) }
            }
            CardSection {
                row {
                    if (loaded) PlainTextField(body, { body = it; failure = null }, Modifier.fillMaxWidth(), if (edit.whole) "" else "Body",
                        style = Type.footnote.copy(fontFamily = FontFamily.Monospace), minLines = 8)
                    else Text(tr("Loading…"), color = Palette.secondary)
                }
            }
            if (!edit.whole) {
                // Past the cap it still saves, with a warning: the count turns amber.
                val tokens = memoryTokens(description) + memoryTokens(body)
                Text(tr("{count} / 2,000 tokens").replace("{count}", "$tokens"), style = Type.footnote,
                    color = if (tokens > MEMORY_NOTE_CAP) Palette.attention else Palette.secondary)
            }
            Failure(failure ?: memory.error.takeIf { !loaded })
        }
    }
}

/** The file as it is now beside the user's draft: take theirs, or save the draft over it. */
@Composable private fun ChangedMeanwhile(now: MemoryConflict, theirs: () -> Unit, mine: () -> Unit) {
    CardSection("Changed meanwhile") {
        row {
            SelectionContainer {
                Text(now.content ?: tr("Deleted."), style = Type.footnote.copy(fontFamily = FontFamily.Monospace), color = Palette.text)
            }
        }
        row {
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                SecondaryButton("Use theirs", Modifier.weight(1f), action = theirs)
                PrimaryButton("Save mine", Modifier.weight(1f), action = mine)
            }
        }
    }
}

/** Moves a fact word for word to the end of a note of its layer: one of them, or a new one by name. */
@Composable private fun MoveToNote(memory: MemoryModel, edit: MemoryEdit.Move) {
    val dismiss = LocalDismissModal.current
    val scope = rememberCoroutineScope()
    var name by remember(edit) { mutableStateOf("") }
    var failure by remember(edit) { mutableStateOf<String?>(null) }
    var busy by remember { mutableStateOf(false) }
    val move = { to: String ->
        scope.launch {
            busy = true
            when (val outcome = memory.line(edit.shared, edit.fact, null, to)) {
                is MemoryEditOutcome.Failed -> failure = outcome.message
                else -> dismiss()
            }
            busy = false
        }
        Unit
    }
    Column {
        ModalHeader("Move to a note")
        CardForm {
            CardSection { row { Text(edit.fact, style = Type.body, color = Palette.secondary) } }
            if (edit.notes.isNotEmpty()) CardSection("Notes") {
                for (note in edit.notes) row(onClick = { if (!busy) move(note.name) }) {
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        Symbol("doc.text", size = 18.dp, tint = Palette.text)
                        Text(note.name, style = Type.body, color = Palette.text, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    }
                }
            }
            CardSection("New note") {
                row {
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        PlainTextField(name, { name = it.lowercase(); failure = null }, Modifier.weight(1f), "topic/name.md", singleLine = true)
                        IconButton("Move", "arrow.right", enabled = name.isNotBlank() && !busy) { move(name.trim()) }
                    }
                }
            }
            Failure(failure)
        }
    }
}

/** The message a fact was learned from, and when. */
@Composable private fun SourceMessage(source: MemorySource) {
    val context = LocalContext.current
    val date = DateUtils.formatDateTime(context, source.at,
        DateUtils.FORMAT_SHOW_DATE or DateUtils.FORMAT_SHOW_YEAR or DateUtils.FORMAT_SHOW_TIME)
    Column {
        ModalHeader("Source message")
        CardForm {
            CardSection(footer = date) { row { SelectionContainer { Text(source.text, style = Type.body, color = Palette.text) } } }
        }
    }
}

/** A note's recent versions, who wrote each and when; picking one brings it back. */
@Composable private fun NoteHistory(memory: MemoryModel, edit: MemoryEdit.History, names: (String?) -> String?) {
    val dismiss = LocalDismissModal.current
    val scope = rememberCoroutineScope()
    var versions by remember(edit) { mutableStateOf<List<MemoryVersion>?>(null) }
    var failure by remember(edit) { mutableStateOf<String?>(null) }
    LaunchedEffect(edit) { versions = memory.file(edit.name, edit.shared)?.versions.orEmpty().filter { it.content != null } }
    Column {
        ModalHeader("History")
        CardForm {
            CardSection(footer = edit.name) {
                val shown = versions
                when {
                    shown == null -> row { Text(tr("Loading…"), color = Palette.secondary) }
                    shown.isEmpty() -> row { Text(tr("No earlier versions."), color = Palette.secondary) }
                    else -> for (version in shown) row(onClick = {
                        scope.launch {
                            when (val outcome = memory.restore(edit.shared, edit.name, version.id)) {
                                is MemoryEditOutcome.Failed -> failure = outcome.message
                                else -> dismiss()
                            }
                        }
                    }) {
                        Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                            Text("${memoryAuthor(version.author, version.authorBot, names)} · ${relativeDate(version.at)}", style = Type.body, color = Palette.text)
                            Text(version.content.orEmpty().trim(), style = Type.caption.copy(fontFamily = FontFamily.Monospace), color = Palette.secondary,
                                maxLines = 2, overflow = TextOverflow.Ellipsis)
                        }
                    }
                }
            }
            Failure(failure)
        }
    }
}

/** Who wrote a fact or a version, as the memory screen says it. */
@Composable internal fun memoryAuthor(author: String, authorBot: String?, names: (String?) -> String?): String = when (author) {
    "user", "app", "computer" -> tr("You wrote it")
    "bot" -> tr("{name} remembered it").replace("{name}", names(authorBot) ?: tr("A bot"))
    "dream" -> tr("Dreaming")
    else -> tr("Moved from the old memory")
}

/** What the host refused, in the editor. */
@Composable internal fun Failure(message: String?) {
    message?.let { SelectionContainer { Text(tr(it), style = Type.footnote, color = Palette.danger) } }
}

/** "5 minutes ago", "Yesterday": the system's relative date, as iOS's `.relative(presentation: .named)`. */
internal fun relativeDate(milliseconds: Long): String =
    DateUtils.getRelativeTimeSpanString(milliseconds, System.currentTimeMillis(), DateUtils.MINUTE_IN_MILLIS).toString()
