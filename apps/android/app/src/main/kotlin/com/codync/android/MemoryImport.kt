package com.codync.android

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.selection.toggleable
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
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.codync.android.core.MemoryImportNote
import com.codync.android.core.MemoryImportResult
import com.codync.android.core.MemoryImportSources
import com.codync.android.core.memoryImportGroups
import com.codync.android.core.memoryImportSkipText
import com.codync.android.design.*
import kotlinx.coroutines.launch

/** Claude Code's notes for the bot's folders, picked to bring into its memory (iOS `MemoryImportSheet`). */
@Composable internal fun MemoryImportSheet(memory: MemoryModel, rememberPerson: Boolean?) {
    val scope = rememberCoroutineScope()
    var sources by remember { mutableStateOf<MemoryImportSources?>(null) }
    // Picked notes, as `folder` to `file`.
    var picked by remember { mutableStateOf(emptySet<Pair<String, String>>()) }
    var result by remember { mutableStateOf<MemoryImportResult?>(null) }
    var failure by remember { mutableStateOf<String?>(null) }
    var busy by remember { mutableStateOf(false) }
    LaunchedEffect(Unit) {
        memory.importSources().onSuccess { found ->
            sources = found
            picked = found.sources.flatMap { source -> source.notes.filter { it.pickedByDefault(rememberPerson) }.map { source.folder to it.file } }.toSet()
        }.onFailure { failure = it.message ?: "Couldn't complete the action." }
    }
    Column {
        ModalHeader("Import from Claude Code")
        CardForm {
            val done = result
            val found = sources
            when {
                done != null -> ImportResult(done)
                found == null -> if (failure == null) CardSection { row { Text(tr("Loading…"), color = Palette.secondary) } }
                found.sources.isEmpty() -> CardSection { row { Text(tr("Claude Code has no memory for this bot's folders."), color = Palette.secondary) } }
                else -> {
                    for (source in found.sources) CardSection(source.title) {
                        for ((group, notes) in memoryImportGroups(source.notes)) {
                            row { Text(tr(group), style = Type.footnote.semibold, color = Palette.secondary) }
                            for (note in notes) row {
                                val key = source.folder to note.file
                                ImportRow(note, key in picked) { picked = if (it) picked + key else picked - key }
                            }
                        }
                    }
                    PrimaryButton(tr("Import {count}").replace("{count}", "${picked.size}"), Modifier.fillMaxWidth(), enabled = picked.isNotEmpty() && !busy) {
                        scope.launch {
                            busy = true
                            memory.import(picked.toList()).onSuccess { result = it }.onFailure { failure = it.message ?: "Couldn't complete the action." }
                            busy = false
                        }
                    }
                }
            }
            Failure(failure)
        }
    }
}

/** A checkable note: its description, its file and where it goes, its size. */
@Composable private fun ImportRow(note: MemoryImportNote, on: Boolean, change: (Boolean) -> Unit) {
    Row(Modifier.fillMaxWidth().toggleable(on, interactionSource = null, indication = null, role = Role.Checkbox, onValueChange = change),
        horizontalArrangement = Arrangement.spacedBy(Space.s12)) {
        Symbol(if (on) "checkmark.circle.fill" else "circle", Modifier.padding(top = Space.s2), size = 20.dp, tint = if (on) Palette.accent else Palette.tertiary)
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(Space.s2)) {
            Text(note.description, style = Type.body, color = Palette.text, maxLines = 3, overflow = TextOverflow.Ellipsis)
            Text("${note.file} → ${note.destination}", style = Type.caption, color = Palette.secondary, maxLines = 2, overflow = TextOverflow.Ellipsis)
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s6)) {
                Text(tr("{tokens} tokens").replace("{tokens}", "${note.tokens}"), style = Type.caption, color = Palette.tertiary)
                if (note.imported) Text(tr("Imported"), style = Type.caption.semibold, color = Palette.tertiary)
            }
        }
    }
}

/** What came in and what didn't, with why. */
@Composable private fun ImportResult(result: MemoryImportResult) {
    CardSection {
        row {
            Text(tr("Imported {count}, skipped {skipped}").replace("{count}", "${result.imported.size}").replace("{skipped}", "${result.skipped.size}"),
                style = Type.body, color = Palette.text)
        }
        for (skip in result.skipped) row {
            Column(verticalArrangement = Arrangement.spacedBy(Space.s2)) {
                Text(skip.file, style = Type.body, color = Palette.text)
                Text(tr(memoryImportSkipText(skip.reason)), style = Type.caption, color = Palette.secondary)
            }
        }
    }
}
