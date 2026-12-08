package com.codync.android.core

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable

// The user's own edits on the memory screen (host `chat/memory/edit_api.rs`, `claude_import.rs`): what an edit answers,
// the size a note's editor shows, and the Claude Code import sheet's notes.

/** What an edit answers: saved (with `warnings`), or the file as it is now when it changed since the app read it. */
@Serializable data class MemoryEditResult(val saved: Boolean = false, val file: String? = null, val hash: String? = null,
    val warnings: List<String> = emptyList(), val conflict: MemoryConflict? = null)

/** The file as it is now; [content] and [hash] null when it was deleted meanwhile. */
@Serializable data class MemoryConflict(val file: String, val content: String? = null, val hash: String? = null)

/** One earlier version of a note, to bring back; [content] null where it was deleted. */
@Serializable data class MemoryVersion(val id: Long, val content: String? = null, val author: String = "app", val authorBot: String? = null,
    val cause: String = "edit", val at: Long = 0)

/** The message a fact was learned from, while the chat still has it. */
@Serializable data class MemorySource(val text: String = "", val at: Long = 0, val botId: String? = null, val entryId: String? = null)

/** What a saved edit tells the user: the first warning the host gave, in English (translated where shown). */
fun memoryWarningNotice(warnings: List<String>): String? = warnings.firstNotNullOfOrNull {
    when (it) {
        "full" -> "Saved. MEMORY.md is over its size; dreaming will move detail into notes."
        "too_long" -> "Saved. This line is long for MEMORY.md."
        "file_too_long" -> "Saved. This note is over 2,000 tokens."
        else -> null
    }
}

/** The host's token estimate (`codync_mem::tokens::estimate`): one per CJK character, one per four others. */
fun memoryTokens(text: String): Int {
    var cjk = 0
    var other = 0
    text.codePoints().forEach { if (isCjk(it)) cjk++ else other++ }
    return cjk + (other + 3) / 4
}

private fun isCjk(c: Int): Boolean = c in 0x1100..0x11FF || c in 0x2E80..0x2FDF || c in 0x3000..0x31FF || c in 0x3400..0x4DBF ||
    c in 0x4E00..0x9FFF || c in 0xAC00..0xD7AF || c in 0xF900..0xFAFF || c in 0xFF00..0xFFEF || c in 0x20000..0x3FFFF

/** The cap a note's editor counts against. */
const val MEMORY_NOTE_CAP = 2000

/** `memoryImportSources`: the bot's folders that Claude Code keeps notes for. */
@Serializable data class MemoryImportSources(val sources: List<MemoryImportSource> = emptyList())

@Serializable data class MemoryImportSource(val folder: String, val topic: String? = null, val memory: String = "",
    val notes: List<MemoryImportNote> = emptyList()) {
    /** The folder's own name, as its heading. */
    val title: String get() = folder.trimEnd('/', '\\').substringAfterLast('/').substringAfterLast('\\').ifEmpty { folder }
}

/** One of Claude Code's notes: its type, where it would go (`as`) and whether it came in before. */
@Serializable data class MemoryImportNote(val file: String, val type: String = "project", val description: String = "", val tokens: Int = 0,
    @SerialName("as") val destination: String = "", val shared: Boolean = false, val imported: Boolean = false) {
    /** Checked to start with: not what came in before, nor what is about the user when the bot doesn't remember that. */
    fun pickedByDefault(rememberPerson: Boolean?): Boolean = !imported && !(type == "user" && rememberPerson == false)
}

/** The sheet's groups, in order: Feedback, Project, Reference, About you (type `user`); empty groups left out. */
fun memoryImportGroups(notes: List<MemoryImportNote>): List<Pair<String, List<MemoryImportNote>>> =
    listOf("feedback" to "Feedback", "project" to "Project", "reference" to "Reference", "user" to "About you")
        .mapNotNull { (type, title) -> notes.filter { it.type == type }.takeIf { it.isNotEmpty() }?.let { title to it } }

/** `importMemory`'s answer. */
@Serializable data class MemoryImportResult(val imported: List<Brought> = emptyList(), val skipped: List<Skipped> = emptyList()) {
    @Serializable data class Brought(val file: String, @SerialName("as") val destination: String = "", val shared: Boolean = false)
    @Serializable data class Skipped(val file: String, val reason: String = "")
}

/** Why a note didn't come in, in English (translated where shown). */
fun memoryImportSkipText(reason: String): String = when (reason) {
    "secret", "instruction", "hidden", "prompt_link" -> "Refused by the safety check"
    "exists" -> "A note with that name exists"
    "about_you" -> "This bot doesn't use what your bots share"
    else -> "Couldn't import"
}
