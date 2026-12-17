package com.codync.android

import android.util.AtomicFile
import com.codync.android.core.MAX_FILE_BYTES
import com.codync.android.core.OutgoingFile
import com.codync.android.core.WireJson
import java.io.File
import java.util.UUID
import kotlinx.serialization.Serializable
import kotlinx.serialization.Transient
import kotlinx.serialization.encodeToString
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.decodeFromJsonElement
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject

@Serializable
data class ThreadEditFailure(val entryId: String, val revision: Long)

@Serializable
data class ComposerDraft(val botId: String, val text: String = "",
    val files: List<OutgoingFile> = emptyList(), val nonce: String = UUID.randomUUID().toString(),
    /** What of [text] was pasted (a recalled message's), sent marked so memory never takes it as the user's words. */
    val pasted: List<String> = emptyList(), val threadRecalls: List<ThreadDraftRecall> = emptyList(),
    val threadSendAt: Long? = null,
    // Superseded nonce -> Host entry ID, which can still be queued or delivered in a restored backup.
    val priorThreadSends: Map<String, String> = emptyMap(),
    val threadEditFailure: ThreadEditFailure? = null,
    val priorThreadRemovals: Set<String> = emptySet(),
    val repairedThreadEdit: Boolean = false,
    @Transient internal val threadSendOn: ThreadRetrySync? = null)

/** One bounded draft book per account/computer; a draft's nonce also identifies its durable send. */
class DraftBook(private val directory: File, computerId: String) {
    private val file = bookFile(directory, computerId)
    internal class RecallSlot(val composerKey: String?)
    // The store owns these on Main; disk snapshots contain only real records.
    private val recallSlots = mutableSetOf<RecallSlot>()

    internal fun reserveRecall(drafts: Collection<ComposerDraft>, composerKey: String? = null): RecallSlot =
        RecallSlot(composerKey).also { slot ->
            validateCapacity(drafts, recallSlots + slot)
            recallSlots.add(slot)
        }

    internal fun releaseRecall(slot: RecallSlot) { recallSlots.remove(slot) }

    internal fun validateUpdate(drafts: Collection<ComposerDraft>, using: RecallSlot? = null) {
        check(using == null || using in recallSlots)
        validateCapacity(drafts, if (using == null) recallSlots else recallSlots - using)
        validateRecords(drafts, checkPaths = false)
    }

    @Synchronized fun read(): List<ComposerDraft> = decode().also { validate(it) }

    /** A book [LocalStore.adopt] copied from account folder [from]: its attachments name this folder's copies. */
    @Synchronized fun relocate(from: File) =
        save(decode().map { draft -> draft.copy(files = draft.files.map { AttachmentFiles.moved(it, from, directory) }) })

    private fun decode(): List<ComposerDraft> {
        if (!file.baseFile.exists()) return emptyList()
        require(file.baseFile.length() <= MAX_BYTES) { "The saved drafts are too large." }
        // A book saved before 2.20.1 may hold thread drafts (a `threadId`): only each chat's own stays.
        return WireJson.parseToJsonElement(file.readFully().toString(Charsets.UTF_8)).jsonArray
            .filter { (it.jsonObject["threadId"] ?: JsonNull) == JsonNull }
            .map { WireJson.decodeFromJsonElement<ComposerDraft>(it) }
    }

    /** A crash between pending-send commit and draft removal cannot offer the same draft twice: [queued] are the nonces already sent or queued. */
    @Synchronized fun recover(queued: Set<String>): List<ComposerDraft> {
        val saved = read()
        val attempts = saved.threadAttempts()
        val drafts = saved.unshadowedBy(attempts).mapNotNull { draft ->
            if (draft.threadSendAt != null) return@mapNotNull draft
            if (draft.threadRecalls.isEmpty() && draft.nonce in queued) return@mapNotNull null
            if (attempts[draft.nonce]?.threadSendTarget?.draftKey != draft.botId) draft
            else draft.copy(nonce = UUID.randomUUID().toString())
        }
        save(drafts)
        return drafts
    }

    /**
     * [drafts] without the files whose copies are gone (a draft left with nothing goes too), saved so; and how many
     * files were left out.
     */
    @Synchronized fun withoutMissingFiles(drafts: List<ComposerDraft>): Pair<List<ComposerDraft>, Int> {
        // A file on the computer (`upload`) has no copy here to lose.
        val kept = drafts.map { draft ->
            if (draft.threadSendAt != null || draft.repairedThreadEdit) draft
            else draft.copy(files = draft.files.filter { it.upload != null || File(it.path).isFile })
        }.filter { it.text.isNotEmpty() || it.files.isNotEmpty() || it.threadSendAt != null || it.repairedThreadEdit }
        val lost = drafts.sumOf { it.files.size } - kept.sumOf { it.files.size }
        if (lost > 0) save(kept)
        return kept to lost
    }

    @Synchronized fun save(drafts: Collection<ComposerDraft>) {
        validate(drafts)
        if (drafts.isEmpty()) { file.delete(); return }
        val bytes = WireJson.encodeToString(drafts.unshadowedBy(drafts.threadAttempts())).toByteArray()
        require(bytes.size <= MAX_BYTES) { "The saved drafts are too large." }
        val output = file.startWrite()
        try { output.write(bytes); file.finishWrite(output) }
        catch (error: Throwable) { file.failWrite(output); throw error }
    }

    fun validate(drafts: Collection<ComposerDraft>, checkPaths: Boolean = true) {
        validateCapacity(drafts, emptySet())
        validateRecords(drafts, checkPaths)
    }

    private fun validateCapacity(drafts: Collection<ComposerDraft>, slots: Collection<RecallSlot>) {
        val keys = drafts.unshadowedBy(drafts.threadAttempts()).mapTo(mutableSetOf()) { it.botId }
        keys.addAll(slots.mapNotNull { it.composerKey })
        require(keys.size + slots.count { it.composerKey == null } <= 64) { "Too many drafts. Send or clear an older draft first." }
    }

    private fun validateRecords(drafts: Collection<ComposerDraft>, checkPaths: Boolean) {
        require(drafts.map { it.botId }.distinct().size == drafts.size) { "The saved drafts contain duplicate conversations." }
        for (draft in drafts) {
            require(draft.botId.isNotBlank() && draft.botId.length <= 128)
            require(UUID.fromString(draft.nonce).toString() == draft.nonce) { "A saved draft has an invalid message ID." }
            require(draft.priorThreadSends.all { (nonce, entry) ->
                (draft.threadSendAt != null || draft.repairedThreadEdit) &&
                    nonce != draft.nonce && UUID.fromString(nonce).toString() == nonce && entry.isNotBlank()
            })
            require(draft.priorThreadSends.keys.containsAll(draft.priorThreadRemovals))
            if (draft.repairedThreadEdit) {
                val target = requireNotNull(draft.threadRecalls.firstOrNull()).target
                require(draft.priorThreadSends.isNotEmpty() && draft.threadRecalls.all { it.target == target })
                require(draft.threadSendAt != null || draft.botId == target.draftKey)
            }
            require(draft.threadEditFailure?.let { draft.threadSendAt != null && it.entryId.isNotBlank() && it.revision > 0 } != false)
            if (draft.threadSendAt != null) {
                require(draft.botId == threadAttemptKey(draft.nonce) && draft.threadSendTarget != null)
            }
            require(draft.text.toByteArray().size <= TEXT_BYTES) { "Draft messages must be 64 KiB or smaller." }
            require(draft.files.size <= 20) { "Choose at most 20 files for one message." }
            for (attachment in draft.files) {
                require(attachment.size in 0..MAX_FILE_BYTES && attachment.name.isNotBlank())
                if (checkPaths && attachment.upload == null) {
                    require(AttachmentFiles.inOutgoing(directory, attachment.path)) { "A draft attachment belongs to another account." }
                }
            }
        }
    }

    companion object {
        private const val MAX_BYTES = 8 * 1024 * 1024
        /** The most UTF-8 a draft's message holds. */
        const val TEXT_BYTES = 64 * 1024
        private fun bookFile(directory: File, computerId: String): AtomicFile {
            require(computerId.matches(Regex("[A-Za-z0-9_-]{22}")))
            return AtomicFile(File(directory, "drafts-$computerId.json"))
        }
        /** Deletes a computer's drafts. */
        fun delete(directory: File, computerId: String) { bookFile(directory, computerId).delete() }
    }
}

private fun Collection<ComposerDraft>.threadAttempts() = filter { it.threadSendTarget != null }.associateBy { it.nonce }

// The composer stays in memory until the guarded write starts; only the identical copy is shadowed on disk.
private fun Collection<ComposerDraft>.unshadowedBy(attempts: Map<String, ComposerDraft>) = filterNot { draft ->
    val attempt = attempts[draft.nonce]
    val at = attempt?.threadSendAt
    draft.threadSendAt == null && attempt?.threadSendTarget?.draftKey == draft.botId && at != null &&
        attempt.copy(threadSendOn = null) == draft.asThreadAttempt(at)
}
