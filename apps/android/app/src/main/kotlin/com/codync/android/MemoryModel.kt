package com.codync.android

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import com.codync.android.core.BotMemory
import com.codync.android.core.MemoryConflict
import com.codync.android.core.MemoryEditResult
import com.codync.android.core.MemoryFileDetail
import com.codync.android.core.MemoryImportResult
import com.codync.android.core.MemoryImportSources
import com.codync.android.core.WireJson
import com.codync.android.core.memoryWarningNotice
import kotlinx.coroutines.CancellationException
import kotlinx.serialization.SerializationException
import kotlinx.serialization.json.JsonObjectBuilder
import kotlinx.serialization.json.addJsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.decodeFromJsonElement
import kotlinx.serialization.json.put
import kotlinx.serialization.json.putJsonArray

/** How an edit went: saved, the file changed meanwhile, or refused with the host's reason. */
internal sealed interface MemoryEditOutcome {
    data object Saved : MemoryEditOutcome
    data class Changed(val conflict: MemoryConflict) : MemoryEditOutcome
    data class Failed(val message: String) : MemoryEditOutcome
}

internal enum class MemorySection { Yours, Bot, Dreams, Harness }

internal const val MEMORY_MAIN = "MEMORY.md"

/** One bot's memory (iOS `MemoryStore`): what it holds, and the user's own edits to it. */
internal class MemoryModel(private val botId: String, private val store: AppStore) {
    var memory by mutableStateOf<BotMemory?>(null); private set
    /** Each layer's `MEMORY.md`, by `shared`; empty where there's no file yet. */
    var main by mutableStateOf(emptyMap<Boolean, String>()); private set
    /** The page's tab, kept here since the tabs are pinned above the page. */
    var section by mutableStateOf(MemorySection.Bot)
    var error by mutableStateOf<String?>(null)
    /** What the last edit says once done: a cap passed, or a file that changed meanwhile. */
    var notice by mutableStateOf<String?>(null)
    private var request = 0

    suspend fun load() {
        val asked = ++request
        try {
            val value = WireJson.decodeFromJsonElement<BotMemory>(store.hostCall("memory", buildJsonObject { put("botId", botId) }))
            val texts = listOf(true, false).associateWith { fetch(MEMORY_MAIN, it).content.orEmpty() }
            if (asked == request) { memory = value; main = texts; error = null }
        } catch (cancelled: CancellationException) { throw cancelled }
        catch (failure: Exception) {
            // A host before 2.18.0 answers with its old memory listing, which has no layers or dreams.
            if (asked == request) error = if (failure is SerializationException || failure is IllegalArgumentException)
                "Update Codync on your computer to see this bot's memory." else failure.message ?: "Couldn't load memory."
        }
    }

    /** A note (or `MEMORY.md`) as it is now, with its versions. */
    suspend fun file(name: String, shared: Boolean): MemoryFileDetail? = try {
        fetch(name, shared)
    } catch (cancelled: CancellationException) { throw cancelled }
    catch (failure: Exception) { error = failure.message ?: "Couldn't open the note."; null }

    private suspend fun fetch(name: String, shared: Boolean) =
        WireJson.decodeFromJsonElement<MemoryFileDetail>(store.hostCall("memoryFile", buildJsonObject {
            put("botId", botId); put("file", name); put("shared", shared)
        }))

    /** Saves a new note from its description and body. */
    suspend fun create(shared: Boolean, name: String, base: String?, description: String, body: String) =
        edit("saveMemoryFile", shared) { put("file", name); put("base", base); put("description", description); put("body", body) }

    /** Saves a file as it is; [base] is the hash it was read at (null: no file yet). */
    suspend fun save(shared: Boolean, name: String, base: String?, content: String) =
        edit("saveMemoryFile", shared) { put("file", name); put("base", base); put("content", content) }

    suspend fun rename(shared: Boolean, name: String, base: String?, to: String) = settle(
        edit("renameMemoryFile", shared) { put("file", name); put("to", to); put("base", base) })

    suspend fun delete(shared: Boolean, name: String, base: String?) = settle(
        edit("deleteMemoryFile", shared) { put("file", name); put("base", base) })

    suspend fun restore(shared: Boolean, name: String, version: Long) =
        edit("restoreMemoryFile", shared) { put("file", name); put("version", version) }

    /** Claude Code's notes for the bot's folders. */
    suspend fun importSources(): Result<MemoryImportSources> = try {
        Result.success(WireJson.decodeFromJsonElement<MemoryImportSources>(store.hostCall("memoryImportSources", buildJsonObject { put("botId", botId) })))
    } catch (cancelled: CancellationException) { throw cancelled }
    catch (failure: Exception) { Result.failure(failure) }

    /** Brings the picked notes (`folder` to `file`) in. */
    suspend fun import(picked: List<Pair<String, String>>): Result<MemoryImportResult> = try {
        val answer = store.hostCall("importMemory", buildJsonObject {
            put("botId", botId)
            putJsonArray("files") { for ((folder, file) in picked) addJsonObject { put("folder", folder); put("file", file) } }
        })
        load()
        Result.success(WireJson.decodeFromJsonElement<MemoryImportResult>(answer))
    } catch (cancelled: CancellationException) { throw cancelled }
    catch (failure: Exception) { Result.failure(failure) }

    /** A rename or delete has no editor: what changed meanwhile, or was refused, shows on the card. */
    private fun settle(outcome: MemoryEditOutcome): MemoryEditOutcome {
        when (outcome) {
            is MemoryEditOutcome.Changed -> notice = CHANGED_MEANWHILE
            is MemoryEditOutcome.Failed -> notice = outcome.message
            MemoryEditOutcome.Saved -> {}
        }
        return outcome
    }

    private suspend fun edit(method: String, shared: Boolean, args: JsonObjectBuilder.() -> Unit): MemoryEditOutcome = try {
        val result = WireJson.decodeFromJsonElement<MemoryEditResult>(store.hostCall(method, buildJsonObject {
            put("botId", botId); put("shared", shared); args()
        }, 30_000))
        load()
        val conflict = result.conflict
        if (conflict != null) MemoryEditOutcome.Changed(conflict)
        else { notice = memoryWarningNotice(result.warnings); MemoryEditOutcome.Saved }
    } catch (cancelled: CancellationException) { throw cancelled }
    catch (failure: Exception) { MemoryEditOutcome.Failed(failure.message ?: "Couldn't complete the action.") }

    private companion object {
        const val CHANGED_MEANWHILE = "This changed meanwhile, so nothing was saved. It shows as it is now."
    }
}
