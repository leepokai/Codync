package com.codync.android

import androidx.compose.animation.animateContentSize
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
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
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.codync.android.core.MemoryFile
import com.codync.android.core.MemoryFileDetail
import com.codync.android.core.MemoryFiles
import com.codync.android.core.MemoryTreeRow
import com.codync.android.core.memoryTree
import com.codync.android.design.*
import kotlinx.coroutines.launch

// A layer's notes (iOS `MemoryFilesView`): the folder tree, one note's page, and what a note's menu does.

/** A note the sheet opens: its name and whose folder holds it. */
internal data class MemoryNote(val name: String, val shared: Boolean)

/** What the user asked of a note from its menu. */
private data class NoteAction(val kind: Kind, val file: MemoryFile) {
    enum class Kind { Rename, History, Delete }
}

private fun noteMenu(file: MemoryFile, ask: (NoteAction) -> Unit) = listOf(
    MenuItem("Rename", icon = "character.cursor.ibeam") { ask(NoteAction(NoteAction.Kind.Rename, file)) },
    MenuItem("History", icon = "clock.arrow.circlepath") { ask(NoteAction(NoteAction.Kind.History, file)) },
    MenuItem("Delete", icon = "trash", destructive = true) { ask(NoteAction(NoteAction.Kind.Delete, file)) },
)

/** The notes as folders, closed until tapped. A note opens to read; a long press renames or deletes it, or brings back a version. */
@Composable internal fun MemoryNotes(memory: MemoryModel, files: MemoryFiles, shared: Boolean, state: AppState, add: () -> Unit,
    open: (String) -> Unit) {
    val live = (if (shared) files.yours else files.bot).files.filter { !it.deleted }
    var expanded by remember(shared) { mutableStateOf(emptySet<String>()) }
    var action by remember { mutableStateOf<NoteAction?>(null) }
    val edits = state.editsMemory
    CardSection("Notes", modifier = Modifier.animateContentSize(Motion.layout()), accessory = {
        if (live.isNotEmpty()) Text("${live.size}", style = Type.caption, color = Palette.tertiary)
        if (edits) IconButton("New note", "plus", action = add)
    }) {
        if (live.isEmpty()) row { Text(tr("Longer notes, one topic each. The bot reads one when its topic comes up."), style = Type.footnote, color = Palette.tertiary) }
        for (item in memoryTree(live, expanded)) when (item) {
            is MemoryTreeRow.Folder -> row {
                FolderRow(item, item.path in expanded) { expanded = if (item.path in expanded) expanded - item.path else expanded + item.path }
            }
            is MemoryTreeRow.Note -> row {
                val tap = { open(item.file.name) }
                val gesture = if (edits) Modifier.contextActions(onClick = tap) { noteMenu(item.file) { action = it } } else Modifier.clickable(onClick = tap)
                NoteRow(item, files.cap, gesture)
            }
        }
    }
    NoteActions(action, { action = null }, memory, shared, state)
}

private val FOLDER_CHEVRON = 12.dp

/** One folder deeper: under its folder's name. */
private val FOLDER_INDENT = FOLDER_CHEVRON + Space.s6

@Composable private fun FolderRow(folder: MemoryTreeRow.Folder, open: Boolean, toggle: () -> Unit) {
    val turn by animateFloatAsState(if (open) 0f else -90f, Motion.layout(), label = "Folder")
    val status = tr(if (open) "Expanded" else "Collapsed")
    Row(Modifier.fillMaxWidth().plainButton(action = toggle).semantics { stateDescription = status }.padding(start = FOLDER_INDENT * folder.depth),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s6)) {
        Symbol("chevron.down", Modifier.rotate(turn), size = FOLDER_CHEVRON, tint = Palette.tertiary)
        Text("${folder.name}/", Modifier.weight(1f), style = Type.body.medium, color = Palette.text, maxLines = 1, overflow = TextOverflow.Ellipsis)
        Text("${folder.count}", style = Type.body, color = Palette.tertiary)
    }
}

@Composable private fun NoteRow(note: MemoryTreeRow.Note, cap: Int, modifier: Modifier) {
    Column(modifier.fillMaxWidth().padding(start = FOLDER_INDENT * (note.depth + 1)), verticalArrangement = Arrangement.spacedBy(Space.s2)) {
        Text(note.name, style = Type.body, color = Palette.text, maxLines = 1, overflow = TextOverflow.Ellipsis)
        note.file.description?.let { Text(it, style = Type.footnote, color = Palette.secondary, maxLines = 2, overflow = TextOverflow.Ellipsis) }
        if (note.file.tokens > cap) Text(tr("{tokens} tokens, over the recommended {cap}").replace("{tokens}", "${note.file.tokens}").replace("{cap}", "$cap"),
            style = Type.caption, color = Palette.attention)
    }
}

/** Rename and delete (confirmed), or a note's history. [gone] runs once the note was renamed or deleted. */
@Composable private fun NoteActions(action: NoteAction?, dismiss: () -> Unit, memory: MemoryModel, shared: Boolean, state: AppState,
    gone: () -> Unit = {}) {
    val scope = rememberCoroutineScope()
    val shown = lastOf(action)
    ConfirmationDialog("Delete this note?", action?.kind == NoteAction.Kind.Delete, dismiss, "No bot or dreaming will write it back.") {
        listOf(DialogAction("Delete", destructive = true) {
            shown?.file?.let { scope.launch { if (memory.delete(shared, it.name, it.hash) == MemoryEditOutcome.Saved) gone() } }
        })
    }
    val renaming = action?.takeIf { it.kind == NoteAction.Kind.Rename }?.file?.let { file ->
        remember(file) {
            Naming("Rename", file.name) { to -> scope.launch { if (memory.rename(shared, file.name, file.hash, to) == MemoryEditOutcome.Saved) gone() } }
        }
    }
    NameDialog(renaming, "topic/name.md", dismiss, clean = { it.trim().lowercase().ifEmpty { null } })
    CodyncSheet(action?.takeIf { it.kind == NoteAction.Kind.History }, dismiss) { picked ->
        NoteHistory(memory, shared, picked.file.name) { id -> state.bots.firstOrNull { it.id == id }?.name }
    }
}

/** One note, whole (iOS `MemoryFileView`): a tap edits it. */
@Composable internal fun MemoryNotePage(memory: MemoryModel, note: MemoryNote, state: AppState) {
    val dismiss = LocalDismissModal.current
    var detail by remember(note) { mutableStateOf<MemoryFileDetail?>(null) }
    var editing by remember(note) { mutableStateOf<MemoryEdit?>(null) }
    var action by remember(note) { mutableStateOf<NoteAction?>(null) }
    val file = memory.memory?.files?.let { (if (note.shared) it.yours else it.bot).files.firstOrNull { f -> f.name == note.name && !f.deleted } }
    // Read again when the note changes (an edit made here, or the bot's).
    LaunchedEffect(note, file?.hash) { detail = memory.file(note.name, note.shared) }
    val folder = note.name.substringBeforeLast('/', "").takeIf { it.isNotEmpty() }?.let { "$it/" }
    Column {
        ModalHeader(note.name.substringAfterLast('/')) {
            if (state.editsMemory && file != null) DropdownMenu({ noteMenu(file) { action = it } }, Modifier.size(36.dp), label = tr("More")) {
                Symbol("ellipsis", size = 18.dp, tint = Palette.secondary)
            }
        }
        CardForm {
            memory.error?.let { error -> CardSection { row { Text(tr(error), color = Palette.danger) } } }
            // A rename or delete from this page that was refused: the card's notice is under the sheet.
            memory.notice?.let { notice -> CardSection { row { Text(tr(notice), color = Palette.attention) } } }
            CardSection(folder) {
                row {
                    val shown = detail
                    val content = shown?.content
                    when {
                        shown == null -> Text(tr("Loading…"), color = Palette.secondary)
                        content == null -> Text(tr("Deleted."), color = Palette.secondary)
                        else -> MemoryText(content, edit = { editing = MemoryEdit.File(note.shared, note.name) }.takeIf { state.editsMemory })
                    }
                }
            }
        }
    }
    CodyncSheet(editing, { editing = null }) { MemoryEditSheet(it, memory, null) }
    NoteActions(action, { action = null }, memory, note.shared, state, dismiss)
}
