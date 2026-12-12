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
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.testTagsAsResourceId
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.codync.android.core.MEMORY_NOTE_CAP
import com.codync.android.core.MemoryConflict
import com.codync.android.core.MemoryVersion
import com.codync.android.core.memoryTokens
import com.codync.android.design.*
import kotlinx.coroutines.launch

// The user's own edits on the memory screen (iOS `MemoryNoteEditor`): a new note, or a file as it is (`MEMORY.md`
// included), and a note's history. Each saves through `MemoryModel`.

/** What the memory screen's edit sheet shows. */
internal sealed interface MemoryEdit {
    /** A new note ([name] null), or the file [name] as it is. */
    data class File(val shared: Boolean, val name: String?) : MemoryEdit
    data object Import : MemoryEdit
}

@Composable internal fun MemoryEditSheet(edit: MemoryEdit, memory: MemoryModel, rememberPerson: Boolean?) {
    when (edit) {
        is MemoryEdit.File -> FileEditor(memory, edit)
        MemoryEdit.Import -> MemoryImportSheet(memory, rememberPerson)
    }
}

/** A new note's name, description and body, or a file as it is; a file changed meanwhile keeps the draft beside what
 *  it is now. */
@Composable private fun FileEditor(memory: MemoryModel, edit: MemoryEdit.File) {
    val dismiss = LocalDismissModal.current
    val scope = rememberCoroutineScope()
    val existing = edit.name
    var name by remember(edit) { mutableStateOf("") }
    var description by remember(edit) { mutableStateOf("") }
    var text by remember(edit) { mutableStateOf("") }
    var base by remember(edit) { mutableStateOf<String?>(null) }
    var loaded by remember(edit) { mutableStateOf(existing == null) }
    var failure by remember(edit) { mutableStateOf<String?>(null) }
    var conflict by remember(edit) { mutableStateOf<MemoryConflict?>(null) }
    var busy by remember { mutableStateOf(false) }
    val read: suspend () -> Unit = {
        existing?.let { memory.file(it, edit.shared) }?.let { detail ->
            text = detail.content.orEmpty()
            base = detail.hash
            loaded = true
            conflict = null
        }
    }
    LaunchedEffect(edit) { read() }
    val save = { over: String? ->
        scope.launch {
            busy = true
            val outcome = if (existing == null) memory.create(edit.shared, name.trim(), over, description.trim(), text)
                else memory.save(edit.shared, existing, over, text)
            when (outcome) {
                MemoryEditOutcome.Saved -> dismiss()
                is MemoryEditOutcome.Changed -> { conflict = outcome.conflict; failure = null }
                is MemoryEditOutcome.Failed -> failure = outcome.message
            }
            busy = false
        }
        Unit
    }
    val ready = loaded && !busy && (existing != null || (name.isNotBlank() && description.isNotBlank()))
    Column {
        ModalHeader(existing ?: "New note") {
            IconButton("Save", "checkmark", enabled = ready && conflict == null) { save(base) }
        }
        CardForm {
            conflict?.let { now -> ChangedMeanwhile(now, { scope.launch { read() } }) { save(now.hash) } }
            if (existing == null) {
                CardSection {
                    row { PlainTextField(name, { name = it.lowercase(); failure = null }, Modifier.fillMaxWidth(), "topic/name.md", singleLine = true) }
                }
                CardSection {
                    row { PlainTextField(description, { description = it; failure = null }, Modifier.fillMaxWidth(), "Description", maxLines = 3) }
                }
            }
            Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                CardSection {
                    row {
                        if (loaded) PlainTextField(text, { text = it; failure = null },
                            Modifier.fillMaxWidth().semantics { testTagsAsResourceId = true }.testTag("memory-editor-text"),
                            if (existing == null) "Body" else "", style = Type.footnote.copy(fontFamily = FontFamily.Monospace), minLines = 8)
                        else Text(tr("Loading…"), color = Palette.secondary)
                    }
                }
                if (existing == MEMORY_MAIN) {
                    Text(tr("Lines you delete are forgotten: neither the bot nor dreaming writes them back."), style = Type.footnote, color = Palette.secondary)
                } else {
                    // Past the cap it still saves, with a warning: the count turns amber.
                    val tokens = memoryTokens(description) + memoryTokens(text)
                    Text(tr("{count} / 2,000 tokens").replace("{count}", "$tokens"), style = Type.footnote,
                        color = if (tokens > MEMORY_NOTE_CAP) Palette.attention else Palette.secondary)
                }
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

/** A note's recent versions, who wrote each and when; picking one brings it back. */
@Composable internal fun NoteHistory(memory: MemoryModel, shared: Boolean, name: String, names: (String?) -> String?) {
    val dismiss = LocalDismissModal.current
    val scope = rememberCoroutineScope()
    var versions by remember(name) { mutableStateOf<List<MemoryVersion>?>(null) }
    var failure by remember(name) { mutableStateOf<String?>(null) }
    LaunchedEffect(name) { versions = memory.file(name, shared)?.versions.orEmpty().filter { it.content != null } }
    Column {
        ModalHeader("History")
        CardForm {
            CardSection(footer = name) {
                val shown = versions
                when {
                    shown == null -> row { Text(tr("Loading…"), color = Palette.secondary) }
                    shown.isEmpty() -> row { Text(tr("No earlier versions."), color = Palette.secondary) }
                    else -> for (version in shown) row(onClick = {
                        scope.launch {
                            when (val outcome = memory.restore(shared, name, version.id)) {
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

/** Who wrote a version, as the memory screen says it. */
@Composable private fun memoryAuthor(author: String, authorBot: String?, names: (String?) -> String?): String = when (author) {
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
