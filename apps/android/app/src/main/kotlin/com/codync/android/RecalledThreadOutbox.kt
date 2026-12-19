package com.codync.android

import com.codync.android.core.Attachment
import com.codync.android.core.Entry
import com.codync.android.core.HostFiles
import com.codync.android.core.OutgoingFile
import com.codync.android.core.PendingSend
import com.codync.android.core.SendStatus
import com.codync.android.core.threadDraftKey
import java.io.File
import java.io.IOException
import java.util.UUID
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.withContext

internal fun threadAttemptKey(nonce: String) = "/recalled-thread-send/$nonce"

private fun parkedRecallKey(nonce: String) = "/parked-thread-recall/$nonce"

internal val ComposerDraft.parkedThreadRecall: ThreadDraftRecall?
    get() = threadRecalls.singleOrNull()?.takeIf { botId == parkedRecallKey(nonce) && threadSendAt == null }

internal fun Recalled.asParkedThreadRecall(original: ThreadDraftRecall): ComposerDraft {
    val nonce = UUID.randomUUID().toString()
    return ComposerDraft(parkedRecallKey(nonce), text, files, nonce, pasted, listOf(original.copy(replyTo = reply)))
}

internal val ThreadDraftTarget.draftKey get() = threadDraftKey(botId, taskId)

internal val ComposerDraft.threadSendTarget: ThreadDraftTarget?
    get() = threadRecalls.firstOrNull()?.target?.takeIf { target ->
        threadSendAt != null && threadRecalls.all { it.target == target }
    }

internal fun ComposerDraft.asThreadAttempt(at: Long) = copy(botId = threadAttemptKey(nonce), threadSendAt = at)

internal fun AppState.threadAttempt(nonce: String): ComposerDraft? = drafts[threadAttemptKey(nonce)]

internal fun AppState.restoringThreadAttempts(): AppState = drafts.values.fold(this) { state, draft ->
    val target = draft.threadSendTarget?.takeIf { it.computerId == computer.id } ?: return@fold state
    state.holdingThreadSend(target.taskId, PendingSend(draft.nonce, target.botId, draft.text.trim(), requireNotNull(draft.threadSendAt),
        SendStatus.Failed, files = draft.files, pasted = draft.pasted, expectedThreadId = target.threadId))
}

internal fun AppState.matchesThreadSendTarget(target: ThreadDraftTarget): Boolean =
    threadRetrySync() != null && threadDraftTarget(target.botId, target.taskId, target.threadId) == target

private fun File.isFileOfSize(size: Long) = isFile && length() == size

internal fun OutgoingFile.isReadableThreadEditFile(directory: File): Boolean =
    upload != null || File(path).let { source ->
        source.isFileOfSize(size) && source.canRead() && AttachmentFiles.inOutgoing(directory, source.path)
    }

internal suspend fun ComposerDraft.readableThreadEditFiles(directory: File): List<OutgoingFile> = withContext(Dispatchers.IO) {
    files.filter { it.isReadableThreadEditFile(directory) }
}

internal fun AppState.recoveringIncompleteThreadEdit(taskId: String, send: PendingSend, saved: ComposerDraft,
    sync: ThreadRetrySync, receipts: ThreadRepairReceipts, readable: List<OutgoingFile>): AppState {
    val attempt = threadAttempt(send.nonce) ?: return this
    val target = attempt.threadSendTarget ?: return this
    if (attempt != saved.copy(threadEditFailure = attempt.threadEditFailure) || threadRetrySync() != sync ||
        taskId != target.taskId || send.botId != target.botId || send.expectedThreadId != target.threadId ||
        target.threadId !in threadEntries || send.status != SendStatus.Failed ||
        send !in threadSends[taskId].orEmpty() || send.nonce in threadEdits ||
        readable == attempt.files || !hasClearPriorThreadReceipts(attempt, target, receipts)) return this
    val failed = receipts.rows.singleOrNull { canRetryFailedEdit(attempt, it, receipts.rows) } ?: return this
    if (!hasClearThreadReceipt(target, send.nonce, failed.id, confirmedRemoval = false, receipts)) return this

    val composer = drafts[target.draftKey]
    if (composer != null && (composer.text.isNotEmpty() || composer.files.isNotEmpty() || composer.threadRecalls.isNotEmpty())) return this
    val recovered = ComposerDraft(target.draftKey, attempt.text, readable, pasted = attempt.pasted, threadRecalls = attempt.threadRecalls,
        priorThreadSends = attempt.priorThreadSends + (send.nonce to failed.id), priorThreadRemovals = attempt.priorThreadRemovals,
        repairedThreadEdit = true, missingThreadEditFiles = attempt.files.filterNot { it in readable }.map { it.name })
    return withoutThreadSend(taskId, send.nonce).let {
        it.copy(drafts = it.drafts + (recovered.botId to recovered), lastRecall = Recall(target.draftKey, null))
    }
}

internal fun AppState.restoringUnsentThreadRetry(taskId: String, fresh: PendingSend, original: PendingSend,
    saved: ComposerDraft, sync: ThreadRetrySync, removal: ThreadSendEvidence.Removed?): AppState {
    val sends = threadSends[taskId].orEmpty()
    if (fresh !in sends) return this
    val evidence = threadSendEvidence - fresh.nonce
    return copy(threadSends = threadSends + (taskId to sends.map { if (it == fresh) original else it }),
        drafts = drafts - threadAttemptKey(fresh.nonce) + (saved.botId to saved),
        threadSendEvidence = if (threadRetrySync() == sync && removal != null) evidence + (original.nonce to removal) else evidence)
}

private fun ComposerDraft.savedThreadEditTarget(computerId: String, botId: String): ThreadDraftTarget? =
    (threadSendTarget ?: parkedThreadRecall?.target)?.takeIf { it.computerId == computerId && it.botId == botId }

internal fun AppState.hasSavedThreadEdit(computerId: String, botId: String): Boolean =
    drafts.values.any { it.savedThreadEditTarget(computerId, botId) != null }

internal fun AppState.deletingBotThreadAttempts(computerId: String, hostId: String, botId: String): AppState =
    drafts.values.fold(this) { state, draft ->
        val target = draft.savedThreadEditTarget(computerId, botId)?.takeIf { it.hostId == hostId } ?: return@fold state
        val next = state.withoutThreadSend(target.taskId, draft.nonce)
        next.copy(drafts = next.drafts - draft.botId)
    }

internal fun AppState.visibleThreadSends(botId: String, taskId: String, threadId: String?): List<PendingSend> =
    threadSends[taskId].orEmpty().filter { send ->
        send.botId == botId && send.expectedThreadId == threadId &&
            threadAttempt(send.nonce)?.threadSendTarget?.let(::matchesThreadSendTarget) != false
    }

internal fun AppState.visibleThreadEntries(botId: String, taskId: String, threadId: String?): List<Entry> {
    val entries = threadEntries[threadId].orEmpty()
    val edits = visibleThreadSends(botId, taskId, threadId).mapNotNull { threadAttempt(it.nonce) }
    return if (edits.isEmpty()) entries else entries.filterNot { row ->
        row.botId == threadId && row.kind == "user" && row.status == "failed" && edits.any {
            val nonce = row.clientNonce
            nonce != null && (nonce == it.nonce || nonce in it.priorThreadSends)
        }
    }
}

internal data class MovedThreadEditScope(val replacement: ThreadDraftTarget, val sync: ThreadRetrySync)

internal fun AppState.movedThreadEditScope(botId: String, taskId: String, threadId: String): MovedThreadEditScope? {
    val sync = threadRetrySync() ?: return null
    val host = historyHostId?.takeIf { it.isNotBlank() } ?: return null
    if (threadId.isBlank() || threadDraftTask(botId, taskId)?.thread != threadId) return null
    return MovedThreadEditScope(ThreadDraftTarget(computer.id, host, botId, taskId, threadId), sync)
}

internal fun AppState.movedThreadEdits(scope: MovedThreadEditScope): List<ComposerDraft> {
    val replacement = scope.replacement
    if (movedThreadEditScope(replacement.botId, replacement.taskId, replacement.threadId) != scope) return emptyList()
    val failed = threadSends[replacement.taskId].orEmpty().mapNotNull { send ->
        if (send.status != SendStatus.Failed || send.botId != replacement.botId || threadEdits[send.nonce]?.action in busy) return@mapNotNull null
        val draft = threadAttempt(send.nonce) ?: return@mapNotNull null
        val original = draft.threadSendTarget ?: return@mapNotNull null
        draft.takeIf {
            original.threadId.isNotBlank() && original.threadId != replacement.threadId && original.threadId == send.expectedThreadId &&
                original == replacement.copy(threadId = original.threadId)
        }
    }
    val parked = drafts.values.filter { draft ->
        val original = draft.parkedThreadRecall?.target ?: return@filter false
        original.threadId.isNotBlank() && original == replacement.copy(threadId = original.threadId)
    }
    return failed + parked
}

internal fun AppState.discardingMovedThreadEdit(scope: MovedThreadEditScope, nonce: String): AppState {
    val draft = movedThreadEdits(scope).firstOrNull { it.nonce == nonce } ?: return this
    return if (draft.parkedThreadRecall != null) copy(drafts = drafts - draft.botId)
    else withoutThreadSend(scope.replacement.taskId, nonce)
}

internal fun AppStore.discardMovedThreadEdit(scope: MovedThreadEditScope, nonce: String) {
    val link = acceptedThreadDraftLink() ?: return
    if (link.sync == scope.sync && link.isCurrent()) updateThreadReceipts { it.discardingMovedThreadEdit(scope, nonce) }
}

private fun ThreadDraftLink.uploadReader(checkCurrent: () -> Unit) = HostFiles { method, body, timeout ->
    withContext(Dispatchers.Main.immediate) { write(method, timeout) { checkCurrent(); body } }
}

private fun OutgoingFile.uploadAttachment() = Attachment(requireNotNull(upload), name, size)

internal suspend fun AppStore.snapshotParkedRecall(book: DraftBook, draft: ComposerDraft, link: ThreadDraftLink) {
    val original = requireNotNull(draft.parkedThreadRecall).target
    fun isCurrent(): Boolean {
        val now = state.value
        return draftBook === book && now.drafts[draft.botId] == draft && now.threadRetrySync() == link.sync &&
            now.historyHostId == original.hostId && now.computer.id == original.computerId && link.isCurrent()
    }
    val reads = link.uploadReader { if (!isCurrent()) throw IOException("The original draft is no longer current.") }
    val digests = mutableMapOf<String, String>()
    var adopted = false
    try {
        for (file in draft.files.distinct()) {
            if (!isCurrent()) return
            val upload = file.upload ?: continue
            val digest = try {
                book.saveRecallSnapshot(draft, file) { destination ->
                    reads.download(original.threadId, file.uploadAttachment(), destination)
                }
            } catch (error: CancellationException) { throw error }
            catch (_: Exception) { null } // Share can still read the original upload.
            if (digest != null) digests[upload] = digest
        }
        if (digests.isEmpty() || !isCurrent()) return
        updateDraft(draft.copy(recallFileDigests = digests.toMap()))
        adopted = true
        draftWriter?.join()
    } finally {
        if (!adopted && digests.isNotEmpty()) withContext(NonCancellable + Dispatchers.IO) {
            draft.files.filter { it.upload in digests }.forEach { book.recallSnapshotFile(draft, it)?.delete() }
        }
    }
}

internal suspend fun AppStore.shareMovedThreadEditFile(
    scope: MovedThreadEditScope, nonce: String, fileKey: String,
    acceptedLink: () -> ThreadDraftLink? = { acceptedThreadDraftLink() },
    open: (File) -> Unit = { attachments.open(it, it.name) },
) {
    val link = acceptedLink()?.takeIf { it.sync == scope.sync } ?: throw CancellationException()
    val book = draftBook
    fun currentEdit() = state.value.movedThreadEdits(scope).firstOrNull { it.nonce == nonce }
    val draft = currentEdit() ?: throw CancellationException()
    val file = draft.files.filter { it.key == fileKey }.distinct().singleOrNull() ?: throw CancellationException()
    fun requireCurrent() {
        if (draftBook !== book || !link.isCurrent() || currentEdit() != draft) throw CancellationException()
    }
    requireCurrent()
    val folder = withContext(Dispatchers.IO) { attachments.shareFolder() }
    var shared = false
    try {
        val destination = withContext(Dispatchers.IO) {
            check(folder.mkdirs())
            File(folder, AttachmentFiles.cleanName(file.name))
        }
        if (file.upload == null) withContext(Dispatchers.IO) {
            val source = File(file.path).canonicalFile
            check(AttachmentFiles.inOutgoing(local.directory, source.path) && source.isFileOfSize(file.size))
            check(source.copyTo(destination).length() == file.size)
        } else if (!withContext(Dispatchers.IO) { book?.copyRecallSnapshot(draft, file, destination) == true }) {
            val original = requireNotNull(draft.threadSendTarget ?: draft.parkedThreadRecall?.target)
            link.uploadReader(::requireCurrent).download(original.threadId, file.uploadAttachment(), destination)
            if (book != null && !withContext(Dispatchers.IO) { book.matchesRecallSnapshot(draft, file, destination) }) {
                throw IOException("The original file no longer matches the copy kept with this draft.")
            }
        }
        currentCoroutineContext().ensureActive()
        requireCurrent()
        open(destination)
        shared = true
    } finally {
        if (!shared) withContext(NonCancellable + Dispatchers.IO) { folder.deleteRecursively() }
    }
}
