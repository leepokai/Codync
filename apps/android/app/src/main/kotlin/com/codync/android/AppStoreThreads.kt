package com.codync.android

import com.codync.android.core.*
import java.io.IOException
import java.util.UUID
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.getAndUpdate
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.flow.updateAndGet
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.doubleOrNull
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.put

// A thread's own transcript, read and written to from its chat ([ThreadChat]). Its entries never enter a chat
// (`AppState.entries`) nor the mirror: they are held per thread id while the thread is open.

sealed interface ThreadSendEvidence {
    data object History : ThreadSendEvidence
    data class Live(val threadId: String, val entryId: String, val rev: Long) : ThreadSendEvidence
    data class Removed(val entryId: String) : ThreadSendEvidence
}

/**
 * A thread's transcript opened: as the computer has it (newest 500), kept current from `threadEntry` events until
 * [closeThread].
 */
internal suspend fun AppStore.loadThread(botId: String, threadId: String, onLoaded: () -> Unit = {},
    acceptedLink: suspend () -> ThreadDraftLink = { waitForReady { _, _ -> acceptedThreadDraftLink() } },
) {
    // Held before the computer answers, so entries arriving meanwhile are kept and merged.
    mutableState.update { it.copy(threadEntries = it.threadEntries + (threadId to it.threadEntries[threadId].orEmpty())) }
    val link = acceptedThreadDraftLink() ?: if (state.value.drafts.values.any { draft ->
            draft.threadSendTarget?.let { it.botId == botId && it.threadId == threadId } == true
        } || threadUnqueues.values.any { it.target.botId == botId && it.target.threadId == threadId }) acceptedLink() else null
    val epoch = link?.sync?.epoch ?: state.value.threadHistoryEpoch
    val request = body("botId" to botId, "threadId" to threadId)
    val entries = entriesOf(link?.write?.invoke("threadEntries", 20_000) { request } ?: hostCall("threadEntries", request, 20_000))
    receiveThreadHistory(threadId, epoch, entries, link)
    onLoaded()
    if (link != null) recoverThreadUnqueues(botId, threadId, link)
}

internal suspend fun AppStore.receiveThreadHistory(threadId: String, epoch: Int, entries: List<Entry>, link: ThreadDraftLink? = null) {
    historyChanges.withLock {
        currentCoroutineContext().ensureActive()
        if (link != null && (!link.isCurrent() || state.value.threadRetrySync() != link.sync)) {
            throw IOException("The thread history connection changed. Retry to load it.")
        }
        updateThreadReceipts(streamReceipt = link != null) { it.receivingThreadHistory(threadId, epoch, entries, accepted = link != null) }
    }
}

internal fun AppState.receivingThreadHistory(threadId: String, epoch: Int, entries: List<Entry>, accepted: Boolean = false): AppState {
    if (threadHistoryEpoch != epoch) throw CancellationException("Thread history was reset")
    val held = threadEntries[threadId] ?: return this
    val current = entries.filter { it.botId == threadId && !threadEntryWasRemoved(it) && !staleQueuedCopy(it) }
    return copy(threadEntries = threadEntries + (threadId to mergeThreadEntries(held, current)),
        threadHistoryRevision = maxOf(threadHistoryRevision, current.maxOfOrNull { it.rev } ?: 0))
        .observingThreadSends(threadId, current, live = false, acceptedHistory = accepted)
}

internal val AppState.threadRevisionForHello: Long
    get() = maxOf(threadHistoryRevision, threadEntries.values.asSequence().flatten().maxOfOrNull { it.rev } ?: 0L,
        threadSendRemovals.values.maxOfOrNull { it.values.maxOrNull() ?: 0L } ?: 0L)

/** A mirror reset also invalidates the end of each chat; a hello alone checks the separately loaded threads. */
internal fun AppState.resetConversationHistory(hostRev: Long? = null, knownThreadRevision: Long? = null): AppState {
    if (hostRev != null && hostRev >= (knownThreadRevision ?: threadRevisionForHello)) return this
    return copy(historyEnd = if (hostRev == null) emptyMap() else historyEnd,
        threadEntries = threadEntries.mapValues { emptyList() }, threadHistoryEpoch = threadHistoryEpoch + 1,
        threadHistoryRevision = 0, threadSendEvidence = emptyMap(), threadSendRemovals = emptyMap(),
        threadQueueAbsences = emptyMap())
}

internal fun AppStore.resetThreadHistoryIfNeeded(
    hostRev: Long? = null,
    knownThreadRevision: Long? = null,
    capture: (AnalyticsEvent) -> Unit = { Analytics.capture(it) },
) {
    val before = state.value
    val after = mutableState.updateAndGet { it.resetConversationHistory(hostRev, knownThreadRevision) }
    if (after.threadHistoryEpoch != before.threadHistoryEpoch) threadUnqueues.clear()
    if (after.threadHistoryEpoch != before.threadHistoryEpoch && ThreadSendEvidence.History in before.threadSendEvidence.values) {
        capture(AnalyticsEvent.ThreadSendHistoryObservationReset)
    } else if (hostRev != null && knownThreadRevision != null && hostRev >= knownThreadRevision && hostRev < before.threadRevisionForHello) {
        capture(AnalyticsEvent.ThreadHistoryAheadOfHello)
    }
}

/**
 * Plan thread [taskId]'s plan (`readPlan`): the latest, or [version], with every version listed. Throws what the computer
 * said ("no plan saved yet" before its first save, [isNoPlanYet]), and for an answer this app can't read.
 */
internal suspend fun AppStore.readPlan(botId: String, taskId: String, version: Int?): PlanText {
    val request = buildJsonObject {
        put("botId", botId)
        put("taskId", taskId)
        version?.let { put("version", it) }
    }
    return PlanText.decode(hostCall("readPlan", request, 20_000)) ?: throw IllegalStateException("Couldn't complete the action.")
}

/** Asks the computer to look a shown thread's pull request up again (it keeps to once a minute): it comes in the bot's
 *  `work[].pr` and in the answer, which an older thread (past `work`) shows. Null without an answer: offline, or a
 *  computer from before pull requests, which doesn't know the call. */
internal suspend fun AppStore.refreshThreadPr(botId: String, threadId: String): ShownPull? =
    try { shownPull(hostCall("refreshThreadPr", body("botId" to botId, "threadId" to threadId), 60_000)) }
    catch (cancelled: CancellationException) { throw cancelled }
    catch (_: Exception) { null }

/** One more thread chat holds [threadId]'s transcript (the same thread can show under its bot's details over it). */
internal fun AppStore.watchThread(threadId: String) = threadViews.open(threadId)

/** A thread chat of [threadId] closed: its transcript is let go once none holds it. */
internal fun AppStore.closeThread(threadId: String) {
    if (threadViews.close(threadId)) {
        mutableState.update { it.copy(threadEntries = it.threadEntries - threadId, threadQueueAbsences = it.threadQueueAbsences - threadId) }
        threadUnqueues.values.removeAll { it.entry.botId == threadId }
    }
}

/** A thread chat of [threadId] came on screen: it is read while it stays, as a chat is, and its white or red dot goes
 *  on every device. */
internal fun AppStore.showThread(threadId: String) {
    if (threadViews.show(threadId)) acknowledgeVisible(listOf(threadId))
}

/** A thread chat of [threadId] left the screen (its tab hid, or it closed): what comes now stays unread. */
internal fun AppStore.hideThread(threadId: String) = threadViews.hide(threadId)

internal fun AppStore.receiveThreads(events: List<MirrorEvent>) = updateThreadReceipts(streamReceipt = true) { it.receivingThreadEvents(events) }

internal fun AppState.receivingThreadEvents(events: List<MirrorEvent>): AppState {
    val threadEvents = events.filterIsInstance<MirrorEvent.ThreadEntryChanged>()
        .filter { it.entry.botId == it.thread && !threadEntryWasRemoved(it.entry) && !staleQueuedCopy(it.entry) }
    val received = threadEntries.receivingThreads(threadEvents)
    val updated = if (received === threadEntries) this else copy(threadEntries = received)
    if (threadSends.isEmpty()) return updated
    return threadEvents.groupBy({ it.thread }, { it.entry })
        .entries.fold(updated) { state, (thread, rows) ->
            state.observingThreadSends(thread, rows, live = true)
        }
}

/**
 * The user writes [text] to the thread of [botId]'s task [taskId], with the files of its box's draft [draftKey], which
 * leaves the draft. It shows at once (`AppState.threadSends`), and one the computer refuses (a task that takes no
 * message, one that ended too long ago) stays with why, to send again or drop.
 */
internal fun AppStore.sendToThread(
    botId: String, taskId: String, threadId: String, draftKey: String, text: String,
    acceptedLink: () -> ThreadDraftLink? = { acceptedThreadDraftLink() }, onQueued: () -> Unit = {},
) {
    val now = state.value
    if (now.loading || threadDraftSendKey(draftKey) in now.busy) return
    val draft = now.drafts[draftKey]
    val files = draft?.files.orEmpty()
    if (text.isBlank() && files.isEmpty() && draft?.missingThreadEditFiles.isNullOrEmpty()) return
    if (draft != null && draft.threadRecalls.isNotEmpty()) {
        sendRecalledThreadDraft(botId, taskId, threadId, draftKey, text, acceptedLink, onQueued)
        return
    }
    val send = PendingSend(UUID.randomUUID().toString(), botId, text.trim(), System.currentTimeMillis(), files = files,
        expectedThreadId = threadId)
    lastSentNonce = send.nonce
    val previous = mutableState.getAndUpdate {
        it.copy(drafts = it.drafts - draftKey, threadDraftNotice = it.threadDraftNotice?.takeUnless { notice -> notice.key == draftKey })
            .holdingThreadSend(taskId, send)
    }
    persistDrafts()
    onQueued()
    deliverToThread(taskId, send, ThreadDelivery.New, previous.threadHistoryEpoch)
}

internal fun AppStore.retryThreadSend(taskId: String, send: PendingSend, acceptedLink: () -> ThreadDraftLink? = { acceptedThreadDraftLink() }) {
    val attempt = state.value.threadAttempt(send.nonce)
    if (attempt != null) {
        retryRecalledThreadDraft(taskId, send, attempt, acceptedLink)
        return
    }
    val before = mutableState.getAndUpdate { it.retryingThreadSend(taskId, send.nonce) }
    val retry = before.threadRetryAttempt(taskId, send.nonce) ?: return
    if (before.threadSendEvidence[retry.nonce] is ThreadSendEvidence.Removed) {
        contextScope.launch { retryRemovedThreadSend(taskId, retry) }
    } else {
        deliverToThread(taskId, retry, ThreadDelivery.Retry, before.threadHistoryEpoch)
    }
}

private fun AppStore.deliverToThread(taskId: String, send: PendingSend, delivery: ThreadDelivery, epoch: Int) {
    contextScope.launch {
        finishThreadDelivery(taskId, deliverThreadMessage(send, taskId, delivery, ::ready, cache = attachments::cache), send.nonce, epoch)
    }
}

internal suspend fun AppStore.finishThreadDelivery(taskId: String, outcome: ThreadSendOutcome, nonce: String, epoch: Int) {
    historyChanges.withLock {
        val before = state.value
        val send = before.threadSends[taskId].orEmpty().firstOrNull { it.nonce == nonce } ?: return
        val after = updateThreadReceipts { it.finishingThreadSend(taskId, nonce, epoch, outcome) }
        if (outcome is ThreadSendOutcome.Sent && after != before && after.threadSends[taskId].orEmpty().any { it.nonce == nonce }) {
            if (before.threadHistoryEpoch != epoch) Analytics.capture(AnalyticsEvent.ThreadSendReplyDiscardedAfterReset)
            else if (before.supersededThreadReply(send, outcome.entry)) Analytics.capture(AnalyticsEvent.ThreadSendReplySupersededByRemoval)
        }
    }
}

private data class ThreadRetryLink(val channel: EncryptedChannel, val ready: LinkState.Ready, val sync: ThreadRetrySync)

private suspend fun AppStore.retryRemovedThreadSend(taskId: String, send: PendingSend) {
    var epoch = state.value.threadHistoryEpoch
    var attempt = send
    lateinit var link: ThreadRetryLink
    fun requireCurrent() {
        if (state.value.threadRetrySync() != link.sync) throw waitedTooLong(link.channel.state.value)
    }
    val outcome = deliverThreadMessage(send, taskId, ThreadDelivery.Retry, ready = {
        link = waitForReady { active, ready ->
            state.value.threadRetrySync()?.takeIf { ready === historyLink }?.let { ThreadRetryLink(active, ready, it) }
        }
        epoch = link.sync.epoch
        link.channel
    }, write = { method, timeout, body ->
        link.channel.callOnLink(method, link.ready, timeout) {
            requireCurrent()
            body()
        }
    }, beforeSend = {
        // Promote only at the pinned write, after uploads that might be interrupted.
        val fresh = UUID.randomUUID().toString()
        val prepared = mutableState.updateAndGet { it.preparingThreadRetry(taskId, send.nonce, link.sync, fresh) }
        attempt = prepared.threadAttempt(taskId, fresh) ?: prepared.threadAttempt(taskId, send.nonce) ?: throw IOException("Couldn't send.")
        if (attempt.nonce != send.nonce) {
            lastSentNonce = attempt.nonce
            Analytics.capture(AnalyticsEvent.ThreadResendAfterRemoval)
        }
        attempt
    }, cache = attachments::cache)
    val settled = if (outcome is ThreadSendOutcome.Failed) outcome.copy(send = attempt.copy(status = SendStatus.Failed, error = outcome.send.error))
        else outcome
    finishThreadDelivery(taskId, settled, attempt.nonce, epoch)
}

/** Commit a receipt before releasing its local files. */
internal fun AppStore.updateThreadReceipts(streamReceipt: Boolean = false, update: (AppState) -> AppState): AppState {
    val before = state.value
    val after = mutableState.updateAndGet(update)
    threadUnqueues.values.removeAll { it.queuedRow(after) == null && !it.awaitingReorder(after) }
    if (before.threadSendEvidence.any { (nonce, evidence) ->
            evidence is ThreadSendEvidence.Live && after.threadSendEvidence[nonce] !is ThreadSendEvidence.Live &&
                after.threadSends.values.any { sends -> sends.any { it.nonce == nonce } }
        }) {
        Analytics.capture(AnalyticsEvent.ThreadSendReceiptRevoked)
    }
    if (before.threadSends === after.threadSends && before.drafts === after.drafts) return after
    val confirmed = before.threadSends.flatMap { (taskId, sends) ->
        sends.filter { send -> after.threadSends[taskId].orEmpty().none { it.nonce == send.nonce } }
    }
    val settledAttempts = before.drafts.values.filter { it.threadSendTarget != null && it.botId !in after.drafts }
    if (before.drafts != after.drafts) persistDrafts()
    if (streamReceipt) for (attempt in settledAttempts) {
        if (attempt.threadSendOn != before.threadRetrySync()) Analytics.capture(AnalyticsEvent.ThreadEditSendRecoveredAfterReconnect)
    }
    val files = (confirmed.flatMap { it.files } + settledAttempts.flatMap { it.files }).distinctBy { it.key }
    if (files.isNotEmpty()) contextScope.launch { discardUnownedThreadFiles(files) }
    return after
}

/** A message to [taskId]'s thread that didn't go is dropped. */
internal fun AppStore.discardThreadSend(taskId: String, nonce: String) {
    if (state.value.threadEdits[nonce]?.action in state.value.busy) return
    updateThreadReceipts { it.withoutThreadSend(taskId, nonce) }
}

internal suspend fun AppStore.discardUnownedThreadFiles(files: List<OutgoingFile>) {
    draftWriter?.join()
    val owned = (pendingFiles() + savedDrafts.values.flatMap { it.files } + state.value.threadSends.values.flatten().flatMap { it.files })
        .mapTo(mutableSetOf()) { it.key }
    try { withContext(Dispatchers.IO) { files.filterNot { it.key in owned }.forEach(attachments::discard) } }
    catch (cancelled: CancellationException) { throw cancelled }
    catch (error: Exception) { showError(error) }
}

/** A message waiting in [taskId]'s thread goes now, as a chat's does ([steer]); the caller names the bot's task, never its thread. */
internal fun AppStore.steerThread(botId: String, taskId: String, entry: Entry) =
    command("steer", body("botId" to botId, "taskId" to taskId, "entryId" to entry.id), queuedKey(entry))

internal data class ThreadUnqueue(val target: ThreadDraftTarget, val sync: ThreadRetrySync, val entry: Entry) {
    fun matches(row: Entry): Boolean =
        row.id == entry.id && row.botId == entry.botId && row.seq == entry.seq && row.kind == entry.kind &&
            row.clientNonce == entry.clientNonce

    // A delayed page can still carry a newer queue position after an exact miss.
    fun awaitingReorder(state: AppState): Boolean =
        state.threadHistoryEpoch == sync.epoch && state.staleQueuedCopy(entry) && !state.threadEntryWasRemoved(entry) &&
            state.threadEntries[target.threadId]?.none { it.id == entry.id } == true

    fun queuedRow(state: AppState): Entry? = state.threadEntries[target.threadId].orEmpty().firstOrNull { it.id == entry.id }
        ?.takeIf {
            state.threadHistoryEpoch == sync.epoch && matches(it) && (it == entry || it.rev > entry.rev) &&
                it.isRemovableThreadQueueRow() && !state.threadEntryWasRemoved(it)
        }
}

private fun Entry.isRemovableThreadQueueRow(): Boolean =
    isQueued && !isRemoved && !isToldToThread && isPersistedThreadRow()

/** The row leaves on the Host's removal event, or when exact history confirms it is gone after reconnect. */
internal fun AppStore.unqueueThread(botId: String, taskId: String, entry: Entry,
    acceptedLink: () -> ThreadDraftLink? = { acceptedThreadDraftLink() },
) {
    val request = body("botId" to botId, "taskId" to taskId, "entryId" to entry.id)
    val now = state.value
    val link = acceptedLink()
    val target = now.threadUnqueueTarget(botId, taskId, entry.botId)
    if (link == null || target == null) {
        command("unqueue", request, queuedKey(entry))
        return
    }
    if (!entry.isRemovableThreadQueueRow()) return
    val check = ThreadUnqueue(target, link.sync, entry)
    action(queuedKey(entry)) {
        link.write("unqueue", 20_000) {
            val current = state.value
            if (!isCurrentThreadUnqueue(check, link, current) || check.queuedRow(current) != entry) {
                throw IOException("The thread changed. Retry the action.")
            }
            val prior = threadUnqueues[entry.id]
            if (prior == null || prior.target != target || prior.entry != entry) threadUnqueues[entry.id] = check
            request
        }
    }
}

private fun AppState.threadUnqueueTarget(botId: String, taskId: String, threadId: String): ThreadDraftTarget? {
    val host = historyHostId?.takeIf { it.isNotBlank() } ?: return null
    if (threadDraftTask(botId, taskId)?.thread != threadId) return null
    return ThreadDraftTarget(computer.id, host, botId, taskId, threadId)
}

private fun AppStore.isCurrentThreadUnqueue(check: ThreadUnqueue, link: ThreadDraftLink, now: AppState): Boolean =
    link.isCurrent() && now.threadRetrySync() == link.sync && check.target.computerId == id &&
        now.threadUnqueueTarget(check.target.botId, check.target.taskId, check.target.threadId) == check.target

private suspend fun AppStore.recoverThreadUnqueues(botId: String, threadId: String, link: ThreadDraftLink) {
    val checks = threadUnqueues.values.filter {
        it.target.botId == botId && it.target.threadId == threadId && it.sync != link.sync
    }
    for (check in checks) try {
        recoverThreadUnqueue(check, link)
    } catch (cancelled: CancellationException) {
        throw cancelled
    } catch (error: Exception) {
        android.util.Log.w("Codync", "Couldn't confirm the thread removal: ${error.javaClass.simpleName}")
    }
}

private suspend fun AppStore.recoverThreadUnqueue(check: ThreadUnqueue, link: ThreadDraftLink) {
    fun currentRow(now: AppState) = check.queuedRow(now)?.takeIf {
        threadUnqueues[it.id] === check && isCurrentThreadUnqueue(check, link, now)
    }
    val entry = currentRow(state.value) ?: return
    val reply = link.write("history", 20_000) {
        if (currentRow(state.value) != entry) throw IOException("The queued message changed.")
        buildJsonObject { put("botId", entry.botId); put("beforeSeq", entry.seq + 1); put("limit", 1) }
    }
    if (currentRow(state.value) != entry) return
    val rows = reply.jsonObject["entries"] as? JsonArray ?: throw IOException("Couldn't check the removed message.")
    if (rows.size > 1) return
    val row = rows.singleOrNull()?.jsonObject?.let {
        if (it["data"] !is JsonObject) throw IOException("Couldn't read the removed message.")
        Entry.decode(it)
    }
    if (row != null && (!row.isPersistedThreadRow() || row.botId != entry.botId || row.seq > entry.seq ||
            (row.seq == entry.seq) != (row.id == entry.id))) return
    val found = row?.takeIf { it.id == entry.id }
    if (found != null && (!check.matches(found) || found.isToldToThread || found.rev < entry.rev)) return
    historyChanges.withLock {
        currentCoroutineContext().ensureActive()
        // A queued hit is not final: the Host can answer Remove before the actor takes the row out.
        updateThreadReceipts(streamReceipt = true) { now ->
            when {
                currentRow(now) != entry -> now
                found == null -> now.withoutStaleQueuedCopy(entry)
                found.rev > entry.rev -> now.receivingThreadHistory(entry.botId, link.sync.epoch, listOf(found), accepted = true)
                else -> now
            }
        }
    }
}

private fun AppState.withoutStaleQueuedCopy(entry: Entry): AppState {
    val copies = threadQueueAbsences[entry.botId].orEmpty() + (entry.id to entry.rev)
    return copy(threadEntries = threadEntries + (entry.botId to (threadEntries.getValue(entry.botId) - entry)),
        threadQueueAbsences = threadQueueAbsences + (entry.botId to copies))
}

private fun AppState.staleQueuedCopy(entry: Entry): Boolean =
    entry.isRemovableThreadQueueRow() && threadQueueAbsences[entry.botId]?.get(entry.id)?.let { entry.rev <= it } == true

/** [send] among [taskId]'s messages on their way, in the place it had. */
internal fun AppState.holdingThreadSend(taskId: String, send: PendingSend): AppState {
    val held = threadSends[taskId].orEmpty()
    val next = if (held.any { it.nonce == send.nonce }) held.map { if (it.nonce == send.nonce) send else it } else held + send
    return copy(threadSends = threadSends + (taskId to next))
}

private fun AppState.threadRetryAttempt(taskId: String, nonce: String): PendingSend? =
    threadSends[taskId].orEmpty().firstOrNull { it.nonce == nonce && it.status == SendStatus.Failed && threadEdits[nonce]?.action !in busy }
        ?.copy(status = SendStatus.Sending, error = null)

internal fun AppState.retryingThreadSend(taskId: String, nonce: String): AppState =
    threadRetryAttempt(taskId, nonce)?.let { holdingThreadSend(taskId, it).copy(threadEdits = threadEdits - nonce) } ?: this

data class ThreadRetrySync(val stream: UUID, val epoch: Int)

internal fun AppState.threadRetrySync(): ThreadRetrySync? =
    historyStream?.takeIf { !loading && historySnapshotEpoch == threadHistoryEpoch }?.let { ThreadRetrySync(it, threadHistoryEpoch) }

private fun AppState.threadAttempt(taskId: String, nonce: String): PendingSend? =
    threadSends[taskId].orEmpty().firstOrNull { it.nonce == nonce && it.status == SendStatus.Sending }

internal fun AppState.preparingThreadRetry(taskId: String, nonce: String, sync: ThreadRetrySync, freshNonce: String,
    checkedFailure: Entry? = null): AppState {
    val held = threadAttempt(taskId, nonce) ?: return this
    if (threadRetrySync() != sync) return this
    val attempt = threadAttempt(nonce)
    if (attempt != null && attempt.threadSendTarget?.let {
            it.taskId == taskId && it.botId == held.botId && it.threadId == held.expectedThreadId && matchesThreadSendTarget(it)
        } != true) return this
    val failure = attempt?.let { checkedFailure?.takeIf { row -> canRetryFailedEdit(it, row) } }
    val removed = threadSendEvidence[nonce] as? ThreadSendEvidence.Removed
    val entryId = removed?.entryId ?: failure?.id ?: return this
    val sends = threadSends.getValue(taskId).map { if (it == held) held.copy(nonce = freshNonce) else it }
    val drafts = if (attempt == null) drafts else drafts - attempt.botId +
        (threadAttemptKey(freshNonce) to attempt.copy(botId = threadAttemptKey(freshNonce), nonce = freshNonce,
            priorThreadSends = attempt.priorThreadSends + (nonce to entryId), threadEditFailure = null,
            priorThreadRemovals = if (removed != null) attempt.priorThreadRemovals + nonce else attempt.priorThreadRemovals))
    return copy(threadSends = threadSends + (taskId to sends), threadSendEvidence = threadSendEvidence - nonce,
        drafts = drafts)
}

internal fun AppState.withoutThreadSend(taskId: String, nonce: String): AppState {
    val held = threadSends[taskId].orEmpty()
    val send = held.firstOrNull { it.nonce == nonce } ?: return this
    val thread = send.expectedThreadId
    val rest = held.filterNot { it.nonce == nonce }
    val pending = if (rest.isEmpty()) threadSends - taskId else threadSends + (taskId to rest)
    val removals = if (thread != null && pending.values.none { sends -> sends.any { it.expectedThreadId == thread } })
        threadSendRemovals - thread else threadSendRemovals
    return copy(threadSends = pending, threadSendEvidence = threadSendEvidence - nonce, threadSendRemovals = removals,
        threadEdits = threadEdits - nonce, drafts = drafts - threadAttemptKey(nonce))
}

// A tombstone does not say who recalled the row; only this Edit's reply may replace its local copy.
private fun AppState.settlingThreadSend(taskId: String, nonce: String): AppState =
    if (nonce in threadEdits) this else withoutThreadSend(taskId, nonce)

internal fun Entry.confirmsThreadSend(threadId: String?, nonce: String): Boolean =
    matchesThreadSend(threadId, nonce) && !isRemoved && !isToldToThread &&
        (status == null || status == "queued" || status == "sent" || status == "completed")

private fun Entry.matchesThreadSend(threadId: String?, nonce: String): Boolean =
    botId == threadId && kind == "user" && nonce.isNotEmpty() && clientNonce == nonce

internal fun Entry.isPersistedThreadRow(): Boolean =
    id.isNotBlank() && !id.startsWith("local-") && seq in 1 until Long.MAX_VALUE && rev > 0

private fun Entry.isTerminalEditFailure(threadId: String, nonce: String): Boolean =
    matchesThreadSend(threadId, nonce) && isPersistedThreadRow() &&
        status == "failed" && !isToldToThread && listOf("removed", "steering", "planFeedbackSending").all {
            data[it] == null || data[it] == JsonNull || data[it] == JsonPrimitive(false)
        }

private fun AppState.isCurrentEditRow(row: Entry, nonce: String, rows: List<Entry>): Boolean =
    (threadEntries[row.botId].orEmpty().asSequence() + rows.asSequence()).none {
        it.botId == row.botId && if (it.id == row.id) {
            it.rev > row.rev || it.rev == row.rev && (it.data != row.data || it.kind != row.kind || it.seq != row.seq)
        } else it.matchesThreadSend(row.botId, nonce) && it.seq >= row.seq
    }

private fun AppState.confirmsEditFailure(target: ThreadDraftTarget, nonce: String, row: Entry, rows: List<Entry>): Boolean =
    row.isTerminalEditFailure(target.threadId, nonce) && planFeedbackHasEnded(row, target) &&
        !threadEntryWasRemoved(row) && isCurrentEditRow(row, nonce, rows)

internal fun AppState.canRetryFailedEdit(attempt: ComposerDraft, row: Entry, rows: List<Entry> = emptyList()): Boolean {
    val target = attempt.threadSendTarget ?: return false
    return matchesThreadSendTarget(target) &&
        attempt.threadEditFailure?.let { it.entryId == row.id && it.revision <= row.rev } != false &&
        confirmsEditFailure(target, attempt.nonce, row, rows)
}

internal data class ThreadRepairReceipts(val rows: List<Entry>, val absentIds: Set<String> = emptySet())

internal fun AppState.hasClearPriorThreadReceipts(draft: ComposerDraft, target: ThreadDraftTarget, receipts: ThreadRepairReceipts): Boolean =
    matchesThreadSendTarget(target) && draft.threadRecalls.all { it.target == target } &&
        draft.priorThreadSends.all { (nonce, entryId) ->
            hasClearThreadReceipt(target, nonce, entryId, nonce in draft.priorThreadRemovals, receipts)
        }

internal fun AppState.hasClearThreadReceipt(target: ThreadDraftTarget, nonce: String, entryId: String,
    confirmedRemoval: Boolean, receipts: ThreadRepairReceipts): Boolean {
    if (threadSendEvidence[nonce] is ThreadSendEvidence.Live ||
        threadSends[target.taskId].orEmpty().any { it.nonce == nonce && it.status == SendStatus.Sending }) return false
    fun related(row: Entry) = row.id == entryId || row.clientNonce == nonce
    val matches = receipts.rows.filter(::related)
    val active = threadEntries[target.threadId].orEmpty().filter {
        related(it) && (it.id != entryId || !it.confirmsThreadRemoval(nonce))
    }
    if (matches.isNotEmpty()) {
        val row = matches.singleOrNull() ?: return false
        return row.id == entryId && active.none { it.id != entryId } && confirmsEditFailure(target, nonce, row, receipts.rows)
    }
    // History hides tombstones even by ID. Only an exact, successful miss can corroborate an already known removal.
    return confirmedRemoval && entryId in receipts.absentIds && active.isEmpty()
}

private fun AppState.planFeedbackHasEnded(row: Entry, target: ThreadDraftTarget): Boolean {
    val feedback = row.data["planFeedback"]?.takeUnless { it == JsonNull } ?: return true
    // A fallback can pick up failed plan feedback while its task is still active.
    val scope = feedback as? JsonObject ?: return false
    val task = threadDraftTask(target.botId, target.taskId) ?: return false
    return scope["botId"] == JsonPrimitive(target.botId) && scope["taskId"] == JsonPrimitive(target.taskId) && task.status.ended &&
        row.updatedAt > 0 && task.endedAt?.let { it >= row.updatedAt } == true
}

private fun AppState.rememberThreadEditFailure(attempt: ComposerDraft, row: Entry): AppState =
    copy(drafts = drafts + (attempt.botId to attempt.copy(threadEditFailure = ThreadEditFailure(row.id, row.rev))))

private fun Entry.confirmsThreadRemoval(nonce: String): Boolean =
    kind == "user" && isPersistedThreadRow() && data["removed"] == JsonPrimitive(true) &&
        data["clientNonce"] in listOf(null, JsonNull, JsonPrimitive(nonce))

private val Entry.isQueueRecall: Boolean
    get() = kind == "user" && isRemoved &&
        (data["recalled"] as? JsonPrimitive)?.let { !it.isString && it.doubleOrNull?.isFinite() == true } == true

internal fun AppState.receivingThreadRetryHistory(threadId: String, nonce: String, rows: List<Entry>): AppState =
    observingThreadSends(threadId, rows.filter { it.botId == threadId }, live = false, acceptedHistory = true, attemptNonce = nonce)

private fun AppState.observingThreadSends(threadId: String, rows: List<Entry>, live: Boolean, acceptedHistory: Boolean = false,
    attemptNonce: String? = null,
): AppState {
    val matching = threadSends.mapValues { (_, sends) -> sends.filter { send ->
        (attemptNonce == null || send.nonce == attemptNonce) && send.expectedThreadId == threadId &&
            threadAttempt(send.nonce)?.threadSendTarget?.let(::matchesThreadSendTarget) != false
    } }.filterValues { it.isNotEmpty() }
    if (matching.isEmpty()) return this
    val held = threadEntries[threadId].orEmpty().associateBy { it.id }
    val batch = mergeThreadEntries(emptyList(), rows)
    val latest = batch.associate { row -> row.id to (held[row.id]?.takeIf { it.rev >= row.rev } ?: row) }
    val removals = threadSendRemovals[threadId].orEmpty()
    val newer = rows.filter { it.isRemoved && it.rev > (removals[it.id] ?: -1) }
        .groupBy { it.id }.mapValues { (_, copies) -> copies.maxOf { it.rev } }
    val recorded = if (newer.isEmpty()) this else copy(threadSendRemovals = threadSendRemovals + (threadId to (removals + newer)))
    val retained = threadSendEvidence.toMutableMap()
    val witnessedIds = mutableSetOf<String>()
    for ((nonce, evidence) in threadSendEvidence) {
        if (evidence !is ThreadSendEvidence.Live || evidence.threadId != threadId) continue
        witnessedIds += evidence.entryId
        val row = latest[evidence.entryId] ?: continue
        if (row.rev > evidence.rev && !row.confirmsThreadSend(threadId, nonce)) {
            if (row.botId == threadId && row.confirmsThreadRemoval(nonce)) retained[nonce] = ThreadSendEvidence.Removed(row.id)
            else retained.remove(nonce)
        }
    }
    val state = if (retained == threadSendEvidence) recorded else recorded.copy(threadSendEvidence = retained)
    val receipts = batch.mapNotNull { row ->
        row.clientNonce?.takeIf { row.confirmsThreadSend(threadId, it) && latest.getValue(row.id).confirmsThreadSend(threadId, it) &&
            !state.threadEntryWasRemoved(row) }
            ?.let { it to row }
    }.toMap()
    // The same batch can carry the receipt's nonce and a later removal without one.
    val removedIds = if (!live) emptyMap() else rows.mapNotNull { row ->
        val removal = latest.getValue(row.id)
        row.clientNonce?.takeIf { row.matchesThreadSend(threadId, it) && removal.confirmsThreadRemoval(it) &&
            (row.isRemoved || removal.rev > row.rev) }
            ?.let { it to row.id }
    }.toMap()
    val recalls = if (!live) emptyMap() else batch.filter { it.isQueueRecall && it == latest[it.id] }.associateBy { it.id }
    if (receipts.isEmpty() && removedIds.isEmpty() && recalls.isEmpty() && !acceptedHistory && !live) return state
    return matching.entries.fold(state) { current, (taskId, sends) ->
        sends.fold(current) { updated, send ->
            val attempt = updated.threadAttempt(send.nonce)
            fun receipt(nonce: String): Entry? = receipts[nonce]?.let { row ->
                val currentRow = latest.getValue(row.id)
                if (attempt == null) row
                else currentRow.takeIf {
                    it.isPersistedThreadRow() && !updated.staleQueuedCopy(it) && updated.isCurrentEditRow(it, nonce, rows) &&
                        attempt.priorThreadSends[nonce]?.let { id -> id == it.id } != false
                }
            }
            val evidence = receipt(send.nonce)?.let {
                if (live || acceptedHistory && attempt != null) ThreadSendEvidence.Live(threadId, it.id, it.rev) else ThreadSendEvidence.History
            }
            val previous = updated.threadSendEvidence[send.nonce]
            val witnessed = threadSendEvidence[send.nonce] as? ThreadSendEvidence.Live
            val recall = if (witnessed != null) {
                recalls[witnessed.entryId]?.takeIf { witnessed.threadId == threadId && it.rev > witnessed.rev }
            } else if (evidence == null) {
                removedIds[send.nonce]?.takeUnless { it in witnessedIds }?.let { recalls[it] }
            } else null
            when {
                attempt != null && (live || acceptedHistory) && send.nonce !in updated.threadEdits &&
                    attempt.priorThreadSends.keys.any { receipt(it) != null } -> updated.withoutThreadSend(taskId, send.nonce)
                recall != null && recall.confirmsThreadRemoval(send.nonce) -> {
                    val removed = updated.copy(threadSendEvidence = updated.threadSendEvidence + (send.nonce to ThreadSendEvidence.Removed(recall.id)))
                    if (attempt == null) removed.settlingThreadSend(taskId, send.nonce)
                    else if (send.nonce in updated.threadEdits) removed else removed.holdingThreadSend(taskId, send.copy(status = SendStatus.Failed))
                }
                evidence is ThreadSendEvidence.Live && previous is ThreadSendEvidence.Live && evidence.rev < previous.rev -> updated
                evidence is ThreadSendEvidence.Live && send.status == SendStatus.Failed && send.nonce !in updated.threadEdits ->
                    updated.withoutThreadSend(taskId, send.nonce)
                evidence != null && (evidence != ThreadSendEvidence.History || previous == null) ->
                    updated.copy(threadSendEvidence = updated.threadSendEvidence + (send.nonce to evidence))
                send.nonce in removedIds && previous !is ThreadSendEvidence.Live ->
                    updated.copy(threadSendEvidence = updated.threadSendEvidence + (send.nonce to ThreadSendEvidence.Removed(removedIds.getValue(send.nonce))))
                attempt != null && (live || acceptedHistory) ->
                    batch.firstOrNull { updated.canRetryFailedEdit(attempt, it, rows) }
                        ?.let { updated.rememberThreadEditFailure(attempt, it) } ?: updated
                else -> updated
            }
        }
    }
}

internal fun AppState.finishingThreadSend(taskId: String, nonce: String, epoch: Int, outcome: ThreadSendOutcome): AppState {
    val send = threadSends[taskId].orEmpty().firstOrNull { it.nonce == nonce && it.status == SendStatus.Sending } ?: return this
    if (threadAttempt(nonce)?.threadSendTarget?.let(::matchesThreadSendTarget) == false) {
        return holdingThreadSend(taskId, send.copy(status = SendStatus.Failed))
    }
    val liveReceipt = threadSendEvidence[nonce] is ThreadSendEvidence.Live
    if (threadHistoryEpoch != epoch) {
        return if (liveReceipt) settlingThreadSend(taskId, nonce)
        else holdingThreadSend(taskId, send.copy(status = SendStatus.Failed))
    }
    return when (outcome) {
        is ThreadSendOutcome.Sent -> finishingThreadReply(taskId, send, outcome.entry)
        is ThreadSendOutcome.Failed -> if (liveReceipt) settlingThreadSend(taskId, nonce)
            else holdingThreadSend(taskId, outcome.send)
    }
}

private fun AppState.finishingThreadReply(taskId: String, send: PendingSend, entry: Entry): AppState {
    val nonce = send.nonce
    val removed = supersededThreadReply(send, entry)
    if (entry.confirmsThreadSend(send.expectedThreadId, nonce) && !removed) {
        threadEdits[nonce]?.let { hold ->
            return copy(threadEdits = threadEdits + (nonce to hold.copy(reply = entry, replyEpoch = threadHistoryEpoch)))
                .receivingThreadEntry(entry)
        }
        return settlingThreadSend(taskId, nonce).receivingThreadEntry(entry)
    }
    val state = if (removed && entry.isRemoved) {
        receivingThreadEvents(listOf(MirrorEvent.ThreadEntryChanged(entry.botId, entry)))
    } else this
    if (state.threadSends[taskId].orEmpty().none { it.nonce == nonce }) return state
    if (state.threadSendEvidence[nonce] is ThreadSendEvidence.Live) return state.settlingThreadSend(taskId, nonce)
    val attempt = state.threadAttempt(nonce)
    val observed = if (attempt != null && state.canRetryFailedEdit(attempt, entry)) state.rememberThreadEditFailure(attempt, entry) else state
    val failed = observed.holdingThreadSend(taskId, send.copy(status = SendStatus.Failed))
    return if (removed && (entry.confirmsThreadRemoval(nonce) || threadEntries[entry.botId].orEmpty().any {
            it.id == entry.id && it.rev >= entry.rev && it.confirmsThreadRemoval(nonce)
        })) failed.copy(threadSendEvidence = failed.threadSendEvidence + (nonce to ThreadSendEvidence.Removed(entry.id))) else failed
}

internal fun AppState.releasingUnsupportedThreadEdit(taskId: String, nonce: String, threadId: String, current: Boolean): AppState {
    val hold = threadEdits[nonce] ?: return this
    val released = copy(threadEdits = threadEdits - nonce)
    val receipt = threadSendEvidence[nonce] as? ThreadSendEvidence.Live
    val live = receipt != null && receipt.threadId == threadId && threadEntries[threadId].orEmpty().any {
        it.id == receipt.entryId && it.rev >= receipt.rev && it.confirmsThreadSend(threadId, nonce)
    }
    val reply = hold.reply
    val confirmed = reply != null && hold.replyEpoch == threadHistoryEpoch && reply.confirmsThreadSend(threadId, nonce) &&
        !threadEntryWasRemoved(reply) && threadSendEvidence[nonce] !is ThreadSendEvidence.Removed
    if (current && (live || confirmed)) return released.withoutThreadSend(taskId, nonce)
    return if (reply != null) released.recoveringThreadEdit(taskId, nonce, null) else released
}

private fun AppState.supersededThreadReply(send: PendingSend, entry: Entry): Boolean =
    entry.matchesThreadSend(send.expectedThreadId, send.nonce) && (entry.isRemoved || threadEntryWasRemoved(entry))

private fun AppState.threadEntryWasRemoved(entry: Entry): Boolean {
    val removal = threadSendRemovals[entry.botId]?.get(entry.id)
    if (removal != null && (removal > entry.rev || removal == entry.rev && !entry.isRemoved)) return true
    return threadEntries[entry.botId].orEmpty().any { it.botId == entry.botId && it.id == entry.id && it.isRemoved && it.rev > entry.rev }
}

/** A message to a thread as `send` answered it, in that thread's transcript (the entry's `botId`) when that is open: there before its event. */
internal fun AppState.receivingThreadEntry(entry: Entry): AppState {
    val held = threadEntries[entry.botId] ?: return this
    if (staleQueuedCopy(entry)) return this
    return copy(threadEntries = threadEntries + (entry.botId to mergeThreadEntries(held, listOf(entry))))
}

/**
 * Reads the computer's next page of older threads (`olderThreads`): the newest first, then the ones before the oldest held.
 * Nothing on a host without them, off the link, while a page loads or once none are left. A page that lands after the
 * list was dropped (a new hello, another Delete old threads), or fails after it, is let go and the first page asked again.
 */
internal fun AppStore.loadOlderThreads() {
    val now = state.value
    if (threadKeepDays(now.hello) == null || now.actualConnection !is LinkState.Ready) return
    val held = now.olderThreads
    if (held?.more == false) return
    val listed = !held?.shown.isNullOrEmpty()
    action("olderThreads") {
        val pages = mutableState.readOlderThreads(held?.before, now.olderThreadsGeneration) { before ->
            hostQuery("olderThreads", buildJsonObject { before?.let { put("before", it) } })
        }
        // The first page since launch onto a list that had none: the Threads list grows under the user.
        pages.firstOrNull()?.let { page ->
            ThreadListMove.older(!olderThreadsOpened, listed, page.threads.isNotEmpty())?.let { Analytics.capture(AnalyticsEvent.ThreadListMovedOnOpen(it)) }
            olderThreadsOpened = true
        }
    }
}

/**
 * [loadOlderThreads]'s pages from [from], asked under [asked], through [query] (the host's `olderThreads`); returns the
 * pages taken into the list.
 */
internal suspend fun MutableStateFlow<AppState>.readOlderThreads(from: Long?, asked: Int, query: suspend (before: Long?) -> JsonElement): List<OlderThreads> {
    var before = from
    var generation = asked
    val taken = mutableListOf<OlderThreads>()
    while (true) {
        val reply = try { query(before) }
        catch (cancelled: CancellationException) { throw cancelled }
        catch (error: Exception) { if (value.droppedOlderThreadsSince(generation)) null else throw error }
        val page = reply?.let { OlderThreads.decode(it.jsonObject) }
        val next = page?.let { updateAndGet { it.takingOlderThreads(generation, page) } } ?: value
        if (page != null && !next.droppedOlderThreadsSince(generation)) taken += page
        // Dropped meanwhile (a new hello, another Delete old threads): the first page is asked again.
        if (!next.droppedOlderThreadsSince(generation) || threadKeepDays(next.hello) == null) return taken
        before = null
        generation = next.olderThreadsGeneration
    }
}

/**
 * Opens [taskId]'s thread of [bot] from a row of its chat ([open], once this phone holds it): one long past the bot's
 * `work` is looked for among the computer's older threads first; one that is gone says so.
 */
internal fun AppStore.openThread(bot: Bot, taskId: String, open: () -> Unit) {
    val now = state.value
    if (now.withOlder(bot).work.any { it.id == taskId }) return open()
    action("openThread") {
        val found = if (threadKeepDays(now.hello) == null) null
        else findOlderThread(taskId, { state.value.olderThreadsGeneration }) { before ->
            hostQuery("olderThreads", buildJsonObject { put("botId", bot.id); before?.let { put("before", it) } })
        }
        if (found == null) return@action mutableState.update { it.copy(error = "That thread is no longer here") }
        // None paged yet: stale, so the Threads list still asks for its first page.
        mutableState.update { it.copy(olderThreads = (it.olderThreads ?: OlderThreads(stale = true)).found(found)) }
        open()
    }
}

/** The older thread [taskId], page by page through [query] (the host's `olderThreads`); null once none are left.
 *  Asked from the start again when the list was dropped meanwhile ([generation]): a page from before may hold a thread that went. */
internal suspend fun findOlderThread(taskId: String, generation: () -> Int, query: suspend (before: Long?) -> JsonElement): OlderThread? {
    val asked = generation()
    var before: Long? = null
    while (true) {
        val page = OlderThreads.decode(query(before).jsonObject)
        if (generation() != asked) return findOlderThread(taskId, generation, query)
        page.threads.firstOrNull { it.task.id == taskId }?.let { return it }
        val next = page.before
        if (!page.more || next == null || next == before) return null
        before = next
    }
}

/** [page] after the older threads held, unless they were dropped since it was asked under [generation]. */
internal fun AppState.takingOlderThreads(generation: Int, page: OlderThreads): AppState =
    if (droppedOlderThreadsSince(generation)) this
    else copy(olderThreads = (olderThreads ?: OlderThreads(more = true)) + page)

/** Whether the older threads were dropped since a page was asked under [generation]: that page, or its failure, is let go. */
internal fun AppState.droppedOlderThreadsSince(generation: Int): Boolean = olderThreadsGeneration != generation

/**
 * The older threads are read again from the start; a page on its way is let go. The ones listed stay ([OlderThreads.restarted])
 * until the first page replaces them, so the list doesn't shrink and grow back on every reconnect.
 */
internal fun AppState.droppingOlderThreads(): AppState = copy(olderThreads = olderThreads?.restarted(), olderThreadsGeneration = olderThreadsGeneration + 1)

/** Another computer's database (the mirror started over): its older threads and the switch it kept go at once (iOS `resetOlderThreads(forget:)`). */
internal fun AppState.forgettingOlderThreads(): AppState = copy(olderThreads = null, cachedBotThreadStatus = null, olderThreadsGeneration = olderThreadsGeneration + 1)

/** Whether the Threads list asks this computer's first page of older threads: none yet, or only the stale ones (iOS `wantsFirstPage`). */
internal val AppState.wantsFirstOlderThreads: Boolean get() = olderThreads?.stale != false

/** [bot] with its computer's older threads it doesn't hold among its `work`, as the Threads list and a thread's page show them. */
internal fun AppState.withOlder(bot: Bot): Bot =
    olderThreads?.of(bot.id)?.takeIf { it.isNotEmpty() }?.let { bot.copy(work = mergedWork(bot.work, it)) } ?: bot
