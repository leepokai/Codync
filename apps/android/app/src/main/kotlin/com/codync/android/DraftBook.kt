package com.codync.android

import android.util.AtomicFile
import com.codync.android.core.MAX_FILE_BYTES
import com.codync.android.core.OutgoingFile
import com.codync.android.core.WireJson
import java.io.File
import java.io.IOException
import java.io.OutputStream
import java.security.MessageDigest
import java.util.UUID
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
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
    val recallFileDigests: Map<String, String> = emptyMap(),
    val missingThreadEditFiles: List<String?> = emptyList(),
    @Transient internal val threadSendOn: ThreadRetrySync? = null)

// A repaired edit keeps its earlier send identities even while waiting for replacement content.
internal val ComposerDraft.shouldKeepRecord: Boolean
    get() = text.isNotEmpty() || files.isNotEmpty() || threadSendAt != null || repairedThreadEdit

/** One bounded draft book per account/computer; a draft's nonce also identifies its durable send. */
class DraftBook(private val directory: File, private val computerId: String) {
    private val file = bookFile(directory, computerId)
    private val recallFiles = recallFolder(file)
    private val snapshotWrites = Mutex()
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
            .map { record ->
                val draft = WireJson.decodeFromJsonElement<ComposerDraft>(record)
                // Older repaired composers lost the missing files' names, not the need to acknowledge their loss.
                if (draft.repairedThreadEdit && draft.threadSendAt == null && "missingThreadEditFiles" !in record.jsonObject)
                    draft.copy(missingThreadEditFiles = listOf(null))
                else draft
            }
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
        val kept = drafts.flatMap { draft -> draft.files.mapNotNull { file ->
            recallSnapshotDigest(draft, file)?.let { recallSnapshotFile(draft, file)?.name }
        } }.toSet()
        pruneRecallFiles { it in kept }
        return drafts
    }

    /**
     * [drafts] with unavailable local copies removed, noting them in repaired composers, and how many were lost.
     */
    @Synchronized fun withoutMissingFiles(drafts: List<ComposerDraft>): Pair<List<ComposerDraft>, Int> {
        // Keep the original upload descriptor even if its local snapshot is gone.
        val kept = drafts.map { draft ->
            when {
                draft.threadSendAt != null -> draft
                draft.repairedThreadEdit -> {
                    val (available, missing) = draft.files.partition { it.isReadableThreadEditFile(directory) }
                    draft.copy(files = available, missingThreadEditFiles = draft.missingThreadEditFiles + missing.map { it.name })
                }
                else -> draft.copy(files = draft.files.filter { it.upload != null || File(it.path).isFile })
            }
        }.filter { it.shouldKeepRecord }
        val lost = drafts.sumOf { it.files.size } - kept.sumOf { it.files.size }
        if (lost > 0) save(kept)
        return kept to lost
    }

    @Synchronized fun save(drafts: Collection<ComposerDraft>) {
        validate(drafts)
        if (drafts.isEmpty()) file.delete()
        else {
            val bytes = WireJson.encodeToString(drafts.unshadowedBy(drafts.threadAttempts())).toByteArray()
            require(bytes.size <= MAX_BYTES) { "The saved drafts are too large." }
            val output = file.startWrite()
            try { output.write(bytes); file.finishWrite(output) }
            catch (error: Throwable) { file.failWrite(output); throw error }
        }
        // Keep in-flight files for parked drafts until their digests are committed.
        val kept = drafts.filter { it.parkedThreadRecall?.target?.computerId == computerId }.mapTo(mutableSetOf()) { it.nonce }
        pruneRecallFiles { it.substringBefore('.') in kept }
    }

    private fun pruneRecallFiles(keep: (String) -> Boolean) {
        if (recallFiles.isInside(directory)) {
            recallFiles.listFiles().orEmpty().filterNot { keep(it.name) }.forEach { it.delete() }
        }
    }

    internal fun recallSnapshotFile(draft: ComposerDraft, file: OutgoingFile): File? {
        val original = draft.parkedThreadRecall ?: return null
        val target = original.target
        val upload = file.upload ?: return null
        if (target.computerId != computerId || !upload.matches(UPLOAD_ID) || !draft.nonce.matches(UPLOAD_ID) ||
            draft.files.filter { it.upload == upload }.distinct().singleOrNull() != file) return null
        val identity = WireJson.encodeToString(listOf(target.hostId, target.botId, target.taskId, target.threadId,
            original.entryId, original.seq.toString(), upload, file.name, file.size.toString()))
        val key = MessageDigest.getInstance("SHA-256").digest(identity.toByteArray()).hex()
        return File(recallFiles, "${draft.nonce}.$key").takeIf { recallFiles.isInside(directory) && it.isInside(recallFiles) }
    }

    internal suspend fun saveRecallSnapshot(draft: ComposerDraft, file: OutgoingFile, download: suspend (File) -> Unit): String? =
        snapshotWrites.withLock {
            var source: File? = null
            var saved = false
            try {
                withContext(Dispatchers.IO) {
                    val destination = recallSnapshotFile(draft, file) ?: return@withContext null
                    if (recallFiles.listFiles().orEmpty().sumOf { it.length() } + file.size > MAX_RECALL_BYTES) return@withContext null
                    check(recallFiles.mkdirs() || recallFiles.isDirectory)
                    source = destination
                    download(destination)
                    recallDigest(destination, file.size)
                }.also { saved = it != null }
            } finally {
                if (!saved) withContext(NonCancellable + Dispatchers.IO) { source?.delete() }
            }
        }

    internal suspend fun copyRecallSnapshot(draft: ComposerDraft, file: OutgoingFile, destination: File): Boolean {
        val expected = recallSnapshotDigest(draft, file) ?: return false
        return try {
            val source = recallSnapshotFile(draft, file) ?: return false
            val digest = destination.outputStream().use { recallDigest(source, file.size, it) }
            if (digest == expected && destination.length() == file.size) true else { destination.delete(); false }
        } catch (_: IOException) {
            destination.delete()
            false
        }
    }

    internal suspend fun matchesRecallSnapshot(draft: ComposerDraft, file: OutgoingFile, source: File): Boolean {
        val expected = recallSnapshotDigest(draft, file) ?: return true
        return recallDigest(source, file.size) == expected
    }

    private fun recallSnapshotDigest(draft: ComposerDraft, file: OutgoingFile) =
        file.upload?.let(draft.recallFileDigests::get)?.takeIf { it.matches(SHA256) }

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
            require(draft.missingThreadEditFiles.isEmpty() || draft.repairedThreadEdit && draft.threadSendAt == null)
            val namedMissing = draft.missingThreadEditFiles.filterNotNull()
            require(draft.files.size + namedMissing.size <= 20) { "Choose at most 20 files for one message." }
            require(namedMissing.none(String::isBlank) && draft.missingThreadEditFiles.size - namedMissing.size <= 1)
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
        private const val MAX_RECALL_BYTES = 512L * 1024 * 1024
        private val UPLOAD_ID = Regex("[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}")
        private val SHA256 = Regex("[0-9a-f]{64}")
        /** The most UTF-8 a draft's message holds. */
        const val TEXT_BYTES = 64 * 1024
        private fun bookFile(directory: File, computerId: String): AtomicFile {
            require(computerId.matches(Regex("[A-Za-z0-9_-]{22}")))
            return AtomicFile(File(directory, "drafts-$computerId.json"))
        }
        // LocalStore.adopt copies this alongside the book by its filename prefix.
        private fun recallFolder(book: AtomicFile) = File(book.baseFile.path + "-files")
        /** Deletes a computer's drafts. */
        fun delete(directory: File, computerId: String) {
            val book = bookFile(directory, computerId)
            book.delete()
            val folder = recallFolder(book)
            if (folder.isInside(directory)) {
                folder.listFiles().orEmpty().forEach { it.delete() }
                folder.delete()
            }
        }
    }
}

private fun ByteArray.hex() = joinToString("") { "%02x".format(it) }

private fun File.isInside(folder: File) = canonicalFile == File(folder.canonicalFile, name)

private suspend fun recallDigest(source: File, size: Long, copy: OutputStream? = null): String? {
    if (size !in 0..MAX_FILE_BYTES || !source.isFile || source.length() != size) return null
    val digest = MessageDigest.getInstance("SHA-256")
    var total = 0L
    source.inputStream().use { input ->
        val buffer = ByteArray(64 * 1024)
        while (true) {
            currentCoroutineContext().ensureActive()
            val count = input.read(buffer)
            if (count < 0) break
            total += count
            if (total > size) return null
            copy?.write(buffer, 0, count)
            digest.update(buffer, 0, count)
        }
    }
    return digest.digest().hex().takeIf { total == size }
}

private fun Collection<ComposerDraft>.threadAttempts() = filter { it.threadSendTarget != null }.associateBy { it.nonce }

// The composer stays in memory until the guarded write starts; only the identical copy is shadowed on disk.
private fun Collection<ComposerDraft>.unshadowedBy(attempts: Map<String, ComposerDraft>) = filterNot { draft ->
    val attempt = attempts[draft.nonce]
    val at = attempt?.threadSendAt
    draft.threadSendAt == null && attempt?.threadSendTarget?.draftKey == draft.botId && at != null &&
        attempt.copy(threadSendOn = null) == draft.asThreadAttempt(at)
}
