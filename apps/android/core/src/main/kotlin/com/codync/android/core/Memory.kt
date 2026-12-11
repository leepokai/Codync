package com.codync.android.core

import kotlinx.serialization.Serializable

// A bot's memory as its screen shows it (iOS `Memory.swift`, `MemoryFiles.swift`): the user edits it there, or tells the bot.

/** How big a layer's `MEMORY.md` is against its cap; the file itself comes from `memoryFile`. */
@Serializable data class MemoryLayer(val used: Int = 0, val cap: Int = 0)

/** One dreaming run: what it added and archived (`undone` when an older app undid it). */
@Serializable data class DreamRun(val id: Long, val at: Long, val undone: Boolean = false, val added: List<Change> = emptyList(),
    val archived: List<Change> = emptyList(), val files: List<FileNote>? = null) {
    @Serializable data class Change(val id: Long, val text: String)
    /** A long-form note the run added a line to. */
    @Serializable data class FileNote(val name: String, val shared: Boolean = false, val version: Long = 0)
}

/** Dreaming's last failure, until a run goes through: when, why, and how many runs in a row failed. */
@Serializable data class DreamFailure(val at: Long, val error: String = "", val failures: Int = 0)

/** A long-form memory note: a Markdown file on one topic, as the host last recorded it. */
@Serializable data class MemoryFile(val bot: String? = null, val name: String, val description: String? = null, val tokens: Int = 0,
    val deleted: Boolean = false, val updatedAt: Long = 0, val hash: String? = null)

/** One layer's folder of notes, and where it is on the computer. */
@Serializable data class MemoryFolder(val files: List<MemoryFile> = emptyList(), val folder: String = "")

/** Both layers' notes, with the cap the host marks: tokens per note. */
@Serializable data class MemoryFiles(val yours: MemoryFolder = MemoryFolder(), val bot: MemoryFolder = MemoryFolder(), val cap: Int = 0)

/** A file (`MEMORY.md` or a note) as it is on disk now ([content] null when there's none), with its recent versions. */
@Serializable data class MemoryFileDetail(val file: String, val shared: Boolean = false, val content: String? = null,
    val hash: String? = null, val versions: List<MemoryVersion> = emptyList())

/** A bot's memory (`memory`): what all bots share about the user, what this one learned, its dreams and its harness's own notes. */
@Serializable data class BotMemory(
    /** Whether this bot uses what all bots share. */
    val shared: Boolean,
    val yours: MemoryLayer,
    val bot: MemoryLayer,
    val dreams: List<DreamRun>,
    /** Set while dreaming keeps failing; an older host never sends it. */
    val dreamFailure: DreamFailure? = null,
    /** Claude Code's own notes for the bot's project folder, read-only here. */
    val projectMemory: Project? = null,
    val files: MemoryFiles? = null,
) {
    @Serializable data class Project(val path: String, val text: String = "")
}

/** A row of a layer's notes shown as folders. */
sealed interface MemoryTreeRow {
    val depth: Int
    /** [path] ends in `/`; [count] is every note inside it. */
    data class Folder(val path: String, val name: String, val count: Int, override val depth: Int) : MemoryTreeRow
    data class Note(val file: MemoryFile, val name: String, override val depth: Int) : MemoryTreeRow
}

/** The notes as a tree (iOS `memoryTree`): folders first, then notes, each by name; a folder's own rows show once its path is in [open]. */
fun memoryTree(files: List<MemoryFile>, open: Set<String>): List<MemoryTreeRow> {
    fun rows(prefix: String, depth: Int): List<MemoryTreeRow> {
        val inside = files.filter { it.name.startsWith(prefix) }.map { it to it.name.removePrefix(prefix) }
        val folders = inside.filter { '/' in it.second }.groupBy { it.second.substringBefore('/') }.toSortedMap()
        return folders.flatMap { (name, held) ->
            val path = "$prefix$name/"
            listOf(MemoryTreeRow.Folder(path, name, held.size, depth)) + if (path in open) rows(path, depth + 1) else emptyList()
        } + inside.filter { '/' !in it.second }.sortedBy { it.second }.map { MemoryTreeRow.Note(it.first, it.second, depth) }
    }
    return rows("", 0)
}

/** The note a `MEMORY.md` line points to: the path ending it, after ` → `. */
fun memoryPointer(line: String): String? =
    line.trim().substringAfterLast(" → ", "").takeIf { it.endsWith(".md") && ' ' !in it }
