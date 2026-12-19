package com.codync.android

import com.codync.android.core.Entry
import com.codync.android.core.HostClient
import com.codync.android.core.HostError
import com.codync.android.core.LinkState
import com.codync.android.core.PendingSend
import com.codync.android.core.ReplyQuote
import com.codync.android.core.SendStatus
import com.codync.android.core.ThreadSendOutcome
import com.codync.android.core.WorkTask
import com.codync.android.core.isToldToThread
import com.codync.android.core.threadDraftKey
import java.io.IOException
import java.util.UUID
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.flow.updateAndGet
import kotlinx.coroutines.sync.withLock
import kotlinx.serialization.Serializable
import kotlinx.serialization.Transient
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.put

@Serializable
data class ThreadDraftTarget(val computerId: String, val hostId: String, val botId: String, val taskId: String, val threadId: String)

// The recalled entry survives a relaunch, but its stream confirmation does not.
@Serializable
data class ThreadDraftRecall(val target: ThreadDraftTarget, val entryId: String, val seq: Long,
    @Transient internal val recalledOn: ThreadRetrySync? = null, @Transient internal val checkedOn: ThreadRetrySync? = null,
    val replyTo: ReplyQuote? = null)

data class ThreadDraftNotice(val key: String, val message: String)

internal const val THREAD_DRAFT_UNCONFIRMED = "Couldn't confirm the original message. Your draft was kept."
internal const val THREAD_DRAFT_ALREADY_SENT = "The original message was already sent. Your draft was kept."
internal const val THREAD_DRAFT_READY = "Draft kept. Tap Send again."
internal const val THREAD_EDIT_UPDATE_REQUIRED = "Update Codync on that computer."
private const val THREAD_DRAFT_RETRY_READY = "Message kept. Tap Resend again."
internal const val THREAD_DRAFT_MISSING_FILES = "Some draft files are missing. Attach them again before sending."

internal fun AppState.threadDraftTarget(botId: String, taskId: String, threadId: String): ThreadDraftTarget? {
    val host = historyHostId?.takeIf { it.isNotBlank() } ?: return null
    val task = threadDraftTask(botId, taskId)
    return ThreadDraftTarget(computer.id, host, botId, taskId, threadId).takeIf { task?.talk == true && task.thread == threadId }
}

internal fun AppState.threadDraftTask(botId: String, taskId: String): WorkTask? {
    val bot = bots.firstOrNull { it.id == botId && !it.deleted } ?: return null
    return bot.work.firstOrNull { it.id == taskId }
        ?: olderThreads?.takeUnless { it.stale }?.of(botId)?.firstOrNull { it.id == taskId }
}

internal class ThreadDraftLink(
    val sync: ThreadRetrySync,
    val isCurrent: () -> Boolean,
    val write: suspend (String, Long, () -> JsonElement) -> JsonElement,
)

internal fun AppStore.acceptedThreadDraftLink(): ThreadDraftLink? {
    val active = channel ?: return null
    val link = active.state.value as? LinkState.Ready ?: return null
    val sync = state.value.threadRetrySync()?.takeIf { link === historyLink } ?: return null
    return ThreadDraftLink(sync, { channel === active && historyLink === link && active.state.value === link }) { method, timeout, body ->
        active.callOnLink(method, link, timeout, body)
    }
}

internal fun threadDraftSendKey(key: String) = "thread-draft-send:$key"

internal fun AppStore.sendRecalledThreadDraft(
    botId: String, taskId: String, threadId: String, key: String, text: String,
    acceptedLink: () -> ThreadDraftLink?, onQueued: () -> Unit,
) = action(threadDraftSendKey(key)) {
    editDraft(key, text)
    val draft = state.value.drafts[key] ?: return@action
    if (draft.text != text || draft.threadRecalls.isEmpty()) return@action
    withThreadDraftCheck(botId, taskId, threadId, key, draft.threadRecalls, acceptedLink,
        stillCurrent = { it.drafts[key] == draft }) { check ->
        val repaired = draft.repairedThreadEdit
        if (repaired && (draft.missingThreadEditFiles.isNotEmpty() || draft.readableThreadEditFiles(local.directory) != draft.files)) {
            throw ThreadDraftBlocked(THREAD_DRAFT_MISSING_FILES)
        }
        if (repaired) check.readClearPriorReceipts(draft)
        val recalls = draft.threadRecalls.map { check.confirm(it) }
        if (recalls != draft.threadRecalls) {
            updateDraft(draft.copy(threadRecalls = recalls))
            showThreadDraftNotice(key, THREAD_DRAFT_READY)
            return@withThreadDraftCheck
        }
        if (savedDrafts[key] != draft) {
            persistDrafts()
            requireSavedDraft(draft)
        }
        val send = PendingSend(draft.nonce, botId, draft.text.trim(), System.currentTimeMillis(),
            files = draft.files, pasted = draft.pasted, expectedThreadId = threadId)
        val attempt = draft.asThreadAttempt(send.createdAt).copy(threadSendOn = check.sync)
        var dispatched = false
        var receipts: ThreadRepairReceipts? = null
        val outcome = try {
            writeCheckedThreadDraft(send, taskId, check, prepareSend = {
                check.requireCurrent()
                if (repaired) receipts = check.readClearPriorReceipts(draft)
                check(state.value.threadAttempt(send.nonce) == null)
                updateDraft(attempt)
                requireSavedDraft(attempt)
            }) {
                receipts?.let { check.requireClearPriorReceipts(draft, it) }
                lastSentNonce = send.nonce
                mutableState.update { it.copy(drafts = it.drafts - key).holdingThreadSend(taskId, send) }
                dispatched = true
                persistDrafts()
                onQueued()
                send
            }
        } finally {
            if (!dispatched && state.value.threadAttempt(send.nonce) == attempt) {
                mutableState.update { it.copy(drafts = it.drafts - attempt.botId) }
                persistDrafts()
            }
        }
        if (dispatched) finishThreadDelivery(taskId, outcome, send.nonce, check.sync.epoch)
        else showThreadDraftNotice(key, (outcome as? ThreadSendOutcome.Failed)?.send?.error ?: THREAD_DRAFT_UNCONFIRMED)
    }
}

internal fun AppStore.retryRecalledThreadDraft(
    taskId: String, send: PendingSend, saved: ComposerDraft, acceptedLink: () -> ThreadDraftLink?,
) {
    val thread = send.expectedThreadId ?: return
    val key = threadDraftKey(send.botId, taskId)
    action(threadDraftSendKey(key)) {
        if (send.status != SendStatus.Failed) return@action
        var attempt = send
        fun held(now: AppState) = attempt in now.threadSends[taskId].orEmpty() &&
            now.threadAttempt(attempt.nonce) != null && now.threadEdits[attempt.nonce]?.action !in now.busy
        withThreadDraftCheck(send.botId, taskId, thread, key, saved.threadRecalls, acceptedLink, ::held) { check ->
            if (check.recoverIncompleteEdit(taskId, send, saved)) return@withThreadDraftCheck
            check.requireCurrent()
            val repaired = saved.repairedThreadEdit
            if (saved.priorThreadSends.isNotEmpty() && check.readCheckedRetryReceipts(saved) == null) return@withThreadDraftCheck
            val recalls = saved.threadRecalls.map { check.confirm(it) }
            if (recalls != saved.threadRecalls) {
                updateDraft(requireNotNull(state.value.threadAttempt(send.nonce)).copy(threadRecalls = recalls))
                showThreadDraftNotice(key, THREAD_DRAFT_RETRY_READY)
                return@withThreadDraftCheck
            }
            val fresh = UUID.randomUUID().toString()
            var removal: ThreadSendEvidence.Removed? = null
            var previous = saved
            var failed: Entry? = null
            var receipts: ThreadRepairReceipts? = null
            var dispatched = false
            val outcome = try {
                writeCheckedThreadDraft(send, taskId, check, prepareSend = {
                    check.requireCurrent()
                    val checked = check.readCheckedRetryReceipts(requireNotNull(state.value.threadAttempt(send.nonce)))
                        ?: throw ThreadDraftBlocked(THREAD_DRAFT_UNCONFIRMED)
                    receipts = checked
                    val prepared = mutableState.updateAndGet { current ->
                        removal = current.threadSendEvidence[send.nonce] as? ThreadSendEvidence.Removed
                        previous = requireNotNull(current.threadAttempt(send.nonce))
                        failed = checked.rows.firstOrNull { current.canRetryFailedEdit(previous, it, checked.rows) }
                        if (repaired) {
                            check.requireClearRetryReceipt(previous, removal, failed, checked, current)
                        }
                        current.retryingThreadSend(taskId, send.nonce)
                            .preparingThreadRetry(taskId, send.nonce, check.sync, fresh, failed)
                    }
                    attempt = prepared.threadSends[taskId].orEmpty().first { it.nonce == fresh || it.nonce == send.nonce }
                    persistDrafts()
                    requireSavedDraft(requireNotNull(prepared.threadAttempt(attempt.nonce)))
                }) {
                    if (repaired) {
                        val checked = requireNotNull(receipts)
                        check.requireClearPriorReceipts(previous, checked)
                        if (attempt.nonce == fresh) check.requireClearRetryReceipt(previous, removal, failed, checked)
                    }
                    if (attempt.nonce == fresh && removal == null &&
                        failed?.let { state.value.canRetryFailedEdit(previous, it) } != true) {
                        throw ThreadDraftBlocked(THREAD_DRAFT_UNCONFIRMED)
                    }
                    mutableState.update { now ->
                        val record = requireNotNull(now.threadAttempt(attempt.nonce))
                        now.copy(drafts = now.drafts + (record.botId to record.copy(threadSendOn = check.sync)))
                    }
                    dispatched = true
                    if (attempt.nonce == fresh) {
                        lastSentNonce = fresh
                        Analytics.capture(if (removal != null) AnalyticsEvent.ThreadResendAfterRemoval else AnalyticsEvent.ThreadEditResendAfterFailure)
                    }
                    attempt
                }
            } finally {
                if (!dispatched && attempt.nonce == fresh) {
                    mutableState.update { it.restoringUnsentThreadRetry(taskId, attempt, send, previous, check.sync, removal) }
                    persistDrafts()
                    attempt = send
                }
            }
            if (state.value.threadAttempt(attempt.nonce) == null) return@withThreadDraftCheck
            if (!dispatched && outcome is ThreadSendOutcome.Failed && check.recoverIncompleteEdit(taskId, send, saved)) return@withThreadDraftCheck
            val settled = if (outcome is ThreadSendOutcome.Failed) {
                ThreadSendOutcome.Failed(attempt.copy(status = SendStatus.Failed, error = outcome.send.error))
            } else outcome
            if (attempt.status == SendStatus.Sending) finishThreadDelivery(taskId, settled, attempt.nonce, check.sync.epoch)
            else showThreadDraftNotice(key, (outcome as? ThreadSendOutcome.Failed)?.send?.error ?: THREAD_DRAFT_UNCONFIRMED)
        }
    }
}

private suspend fun AppStore.requireSavedDraft(draft: ComposerDraft) {
    draftWriter?.join()
    if (savedDrafts[draft.botId] != draft) throw ThreadDraftBlocked("Couldn't save this draft. Retry to send it.")
}

private fun AppStore.showThreadDraftNotice(key: String, message: String?) {
    mutableState.update {
        val notice = message?.let { ThreadDraftNotice(key, it) } ?: it.threadDraftNotice?.takeUnless { it.key == key }
        it.copy(threadDraftNotice = notice)
    }
}

private suspend fun AppStore.withThreadDraftCheck(
    botId: String, taskId: String, threadId: String, key: String, originals: List<ThreadDraftRecall>,
    acceptedLink: () -> ThreadDraftLink?, stillCurrent: (AppState) -> Boolean,
    ready: suspend (ThreadDraftCheck) -> Unit,
) {
    showThreadDraftNotice(key, null)
    try {
        val target = state.value.threadDraftTarget(botId, taskId, threadId) ?: throw ThreadDraftBlocked(THREAD_DRAFT_UNCONFIRMED)
        val link = acceptedLink() ?: throw ThreadDraftBlocked(THREAD_DRAFT_UNCONFIRMED)
        if (key != target.draftKey || originals.any { it.target != target }) throw ThreadDraftBlocked(THREAD_DRAFT_UNCONFIRMED)
        val check = ThreadDraftCheck(this, target, link, stillCurrent)
        check.requireCurrent()
        ready(check)
    } catch (cancelled: CancellationException) {
        throw cancelled
    } catch (blocked: ThreadDraftBlocked) {
        showThreadDraftNotice(key, blocked.message)
        Analytics.capture(AnalyticsEvent.RestoredThreadDraftDeliveryBlocked)
    } catch (_: Exception) {
        showThreadDraftNotice(key, THREAD_DRAFT_UNCONFIRMED)
    }
}

private suspend fun AppStore.writeCheckedThreadDraft(send: PendingSend, taskId: String, check: ThreadDraftCheck,
    prepareSend: suspend () -> Unit, beforeSend: () -> PendingSend,
): ThreadSendOutcome {
    var attempt = send
    return try {
        val entry = HostClient.writeThreadMessage(send, taskId, guarded = true, attachments::cache, check::write, prepareSend) {
            beforeSend().also { attempt = it }
        }
        check.requireScope()
        ThreadSendOutcome.Sent(entry)
    } catch (cancelled: CancellationException) {
        throw cancelled
    } catch (error: Exception) {
        val message = if (error is HostError && error.status == 404 && error.message == "unknown method")
            THREAD_EDIT_UPDATE_REQUIRED else error.message ?: "Couldn't send."
        ThreadSendOutcome.Failed(attempt.copy(status = SendStatus.Failed, error = message))
    }
}

private class ThreadDraftBlocked(message: String) : IOException(message)

private class ThreadDraftCheck(private val store: AppStore, private val target: ThreadDraftTarget,
    private val link: ThreadDraftLink, private val stillCurrent: (AppState) -> Boolean) {
    val sync get() = link.sync

    fun requireScope() {
        val state = store.state.value
        if (!link.isCurrent() || state.threadRetrySync() != sync ||
            state.threadDraftTarget(target.botId, target.taskId, target.threadId) != target) {
            throw ThreadDraftBlocked(THREAD_DRAFT_UNCONFIRMED)
        }
    }

    fun requireCurrent() {
        requireScope()
        if (!stillCurrent(store.state.value)) throw ThreadDraftBlocked(THREAD_DRAFT_UNCONFIRMED)
    }

    suspend fun write(method: String, timeout: Long, body: () -> JsonElement) =
        link.write(method, timeout) { requireCurrent(); body() }

    suspend fun recoverIncompleteEdit(taskId: String, send: PendingSend, saved: ComposerDraft): Boolean {
        if (saved.readableThreadEditFiles(store.local.directory) == saved.files) return false
        if (store.state.value.threadAttempt(send.nonce) == null) return true
        val receipts = readRepairReceipts(saved.retryIdentities())
        if (!acceptRetryReceipts(saved.nonce, receipts.rows)) return true
        val readable = saved.readableThreadEditFiles(store.local.directory)
        store.historyChanges.withLock {
            currentCoroutineContext().ensureActive()
            if (store.state.value.threadAttempt(send.nonce) == null) return true
            requireCurrent()
            val after = store.updateThreadReceipts { it.recoveringIncompleteThreadEdit(taskId, send, saved, sync, receipts, readable) }
            if (after.threadAttempt(send.nonce) != null && after.drafts[target.draftKey] == null) {
                throw ThreadDraftBlocked(THREAD_DRAFT_UNCONFIRMED)
            }
            Analytics.capture(AnalyticsEvent.DraftFilesRestoreFailed(saved.files.size - readable.size))
            store.showThreadDraftNotice(target.draftKey, THREAD_DRAFT_MISSING_FILES)
        }
        return true
    }

    suspend fun readClearPriorReceipts(draft: ComposerDraft): ThreadRepairReceipts =
        readRepairReceipts(draft.priorThreadSends).also { requireClearPriorReceipts(draft, it) }

    fun requireClearPriorReceipts(draft: ComposerDraft, receipts: ThreadRepairReceipts) {
        requireCurrent()
        val state = store.state.value
        if (target.threadId !in state.threadEntries || !state.hasClearPriorThreadReceipts(draft, target, receipts)) {
            val sent = receipts.rows.any { row ->
                val nonce = row.clientNonce
                nonce != null && draft.priorThreadSends[nonce] == row.id && !row.isQueued && row.confirmsThreadSend(target.threadId, nonce)
            }
            throw ThreadDraftBlocked(if (sent) THREAD_DRAFT_ALREADY_SENT else THREAD_DRAFT_UNCONFIRMED)
        }
    }

    fun requireClearRetryReceipt(attempt: ComposerDraft, removal: ThreadSendEvidence.Removed?, failed: Entry?,
        receipts: ThreadRepairReceipts, state: AppState = store.state.value) {
        val entryId = removal?.entryId ?: failed?.id ?: return
        if (!state.hasClearThreadReceipt(target, attempt.nonce, entryId, removal != null, receipts)) {
            throw ThreadDraftBlocked(THREAD_DRAFT_UNCONFIRMED)
        }
    }

    suspend fun readCheckedRetryReceipts(attempt: ComposerDraft): ThreadRepairReceipts? {
        if (!attempt.repairedThreadEdit) return readRetryReceipts(attempt)?.let { ThreadRepairReceipts(it) }
        val receipts = readRepairReceipts(attempt.retryIdentities())
        if (!acceptRetryReceipts(attempt.nonce, receipts.rows)) return null
        requireClearPriorReceipts(attempt, receipts)
        return receipts
    }

    private fun ComposerDraft.retryIdentities(): Map<String, String?> {
        val removed = store.state.value.threadSendEvidence[nonce] as? ThreadSendEvidence.Removed
        return priorThreadSends + (nonce to (removed?.entryId ?: threadEditFailure?.entryId))
    }

    private suspend fun readRepairReceipts(identities: Map<String, String?>): ThreadRepairReceipts {
        val noncesById = identities.entries.mapNotNull { (nonce, id) -> id?.let { it to nonce } }.toMap()
        fun relevant(row: Entry) = row.id in noncesById || row.clientNonce?.let { it in identities } == true
        suspend fun read(method: String, request: JsonObject): List<Entry> {
            val response = write(method, 20_000) { request }.jsonObject
            currentCoroutineContext().ensureActive()
            requireCurrent()
            response["thread"]?.let { require(it.jsonObject["id"] == JsonPrimitive(target.threadId)) }
            val entries = response.getValue("entries").jsonArray.map { Entry.decode(it.jsonObject) }
            require(entries.all { it.botId == target.threadId && it.isPersistedThreadRow() })
            require(entries.map { it.id }.distinct().size == entries.size)
            for (row in entries) {
                val nonce = row.clientNonce
                val expectedNonce = noncesById[row.id]
                require(expectedNonce == null || expectedNonce == nonce)
                if (relevant(row)) {
                    require(row.kind == "user" && !row.isToldToThread &&
                        row.data["clientNonce"] == JsonPrimitive(nonce) &&
                        listOf("removed", "steering", "planFeedbackSending").all {
                            row.data[it] in listOf(null, JsonNull, JsonPrimitive(false), JsonPrimitive(true))
                        })
                }
            }
            return entries
        }
        var page = read("threadEntries", body("botId" to target.botId, "threadId" to target.threadId))
        val limit = 500
        require(page.size <= limit)
        val rows = page.filterTo(mutableListOf(), ::relevant)
        val unresolvedNonces = identities.filterValues { it == null }.keys
        while (page.size == limit && unresolvedNonces.any { nonce -> rows.none { it.clientNonce == nonce } }) {
            val before = page.minOf { it.seq }
            page = read("history", buildJsonObject { put("botId", target.threadId); put("beforeSeq", before); put("limit", limit) })
            require(page.size <= limit && page.all { it.seq < before })
            page.filterTo(rows, ::relevant)
        }
        val absent = mutableSetOf<String>()
        for (entryId in noncesById.keys) {
            if (rows.any { it.id == entryId }) continue
            val exact = read("history", body("botId" to target.threadId, "entryId" to entryId))
            require(exact.isEmpty() || exact.single().id == entryId)
            if (exact.isEmpty()) absent += entryId else rows += exact
        }
        return ThreadRepairReceipts(rows, absent)
    }

    private suspend fun acceptRetryReceipts(nonce: String, rows: List<Entry>) = store.historyChanges.withLock {
        currentCoroutineContext().ensureActive()
        requireCurrent()
        val state = store.updateThreadReceipts(streamReceipt = true) {
            it.receivingThreadRetryHistory(target.threadId, nonce, rows)
        }
        state.threadAttempt(nonce) != null
    }

    private suspend fun readRetryReceipts(attempt: ComposerDraft): List<Entry>? {
        val rows = entriesOf(write("threadEntries", 20_000) { body("botId" to target.botId, "threadId" to target.threadId) }).toMutableList()
        if (!acceptRetryReceipts(attempt.nonce, rows)) return null
        val currentRemoval = store.state.value.threadSendEvidence[attempt.nonce] as? ThreadSendEvidence.Removed
        val known = listOfNotNull(currentRemoval?.entryId, attempt.threadEditFailure?.entryId)
        for (entryId in (attempt.priorThreadSends.values + known).distinct()) {
            if (rows.any { it.id == entryId && it.botId == target.threadId }) continue
            val earlier = entriesOf(write("history", 20_000) { body("botId" to target.threadId, "entryId" to entryId) })
            val matches = earlier.filter { it.id == entryId }
            if (matches.isNotEmpty()) {
                rows += matches
                if (!acceptRetryReceipts(attempt.nonce, rows)) return null
            }
        }
        requireCurrent()
        return rows
    }

    suspend fun confirm(original: ThreadDraftRecall): ThreadDraftRecall {
        if (original.recalledOn == sync || original.checkedOn == sync) return original
        require(original.seq in 1 until Long.MAX_VALUE && original.entryId.isNotBlank())
        val rows = write("history", 20_000) {
            buildJsonObject { put("botId", target.threadId); put("beforeSeq", original.seq + 1); put("limit", 1) }
        }.jsonObject.getValue("entries") as JsonArray
        requireCurrent()
        val row = rows.singleOrNull()?.let { Entry.decode(it.jsonObject) }
        require(rows.size <= 1 && (row == null || row.botId == target.threadId && row.seq <= original.seq))
        if (row != null && row.id == original.entryId) {
            require(row.seq == original.seq && row.kind == "user")
            val removed = row.data["removed"]
            require(removed == null || removed == JsonPrimitive(true) || removed == JsonPrimitive(false))
            val newer = store.state.value.threadEntries[target.threadId].orEmpty().any {
                it.seq == row.seq && it.rev >= row.rev && (it.id != row.id || it.status != row.status || it.isRemoved != row.isRemoved)
            }
            require(!newer)
            if (!row.isRemoved) when (row.status) {
                "queued" -> recapture(original)
                null, "sent", "completed" -> throw ThreadDraftBlocked(THREAD_DRAFT_ALREADY_SENT)
                else -> throw ThreadDraftBlocked(THREAD_DRAFT_UNCONFIRMED)
            }
        }
        return original.copy(recalledOn = null, checkedOn = sync)
    }

    private suspend fun recapture(original: ThreadDraftRecall) {
        val answer = try {
            write("recallQueuedForEdit", 240_000) {
                queuedEditRequest(target.botId, original.entryId, merged = true, taskId = target.taskId, expectedThreadId = target.threadId)
            }.jsonObject
        } catch (error: HostError) {
            if (error.status == 404 && error.message == "unknown method") throw ThreadDraftBlocked(THREAD_EDIT_UPDATE_REQUIRED)
            throw error
        }
        requireCurrent()
        if (answer.text("refused") == "sent") throw ThreadDraftBlocked(THREAD_DRAFT_ALREADY_SENT)
        require(answer.confirmedQueueRecall())
    }
}
