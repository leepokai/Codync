package com.codync.android

import com.codync.android.core.*
import java.util.UUID
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.flow.updateAndGet
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.put

// A thread's own transcript, read and written to from its chat ([ThreadChat]). Its entries never enter a chat
// (`AppState.entries`) nor the mirror: they are held per thread id while the thread is open.

sealed interface ThreadSendEvidence {
    data object History : ThreadSendEvidence
    data class Live(val threadId: String, val entryId: String, val rev: Long) : ThreadSendEvidence
}

/**
 * A thread's transcript opened: as the computer has it (newest 500), kept current from `threadEntry` events until
 * [closeThread].
 */
internal suspend fun AppStore.loadThread(botId: String, threadId: String) {
    // Held before the computer answers, so entries arriving meanwhile are kept and merged.
    mutableState.update { it.copy(threadEntries = it.threadEntries + (threadId to it.threadEntries[threadId].orEmpty())) }
    val epoch = state.value.threadHistoryEpoch
    val entries = entriesOf(hostCall("threadEntries", body("botId" to botId, "threadId" to threadId), 20_000))
    receiveThreadHistory(threadId, epoch, entries)
}

internal suspend fun AppStore.receiveThreadHistory(threadId: String, epoch: Int, entries: List<Entry>) {
    historyChanges.withLock {
        updateThreadReceipts { it.receivingThreadHistory(threadId, epoch, entries) }
    }
}

internal fun AppState.receivingThreadHistory(threadId: String, epoch: Int, entries: List<Entry>): AppState {
    if (threadHistoryEpoch != epoch) throw CancellationException("Thread history was reset")
    val held = threadEntries[threadId] ?: return this
    val current = entries.filter { it.botId == threadId && !threadEntryWasRemoved(it) }
    return copy(threadEntries = threadEntries + (threadId to mergeThreadEntries(held, current)),
        threadHistoryRevision = maxOf(threadHistoryRevision, current.maxOfOrNull { it.rev } ?: 0))
        .observingThreadSends(threadId, current) { ThreadSendEvidence.History }
}

internal val AppState.threadRevisionForHello: Long
    get() = maxOf(threadHistoryRevision, threadEntries.values.asSequence().flatten().maxOfOrNull { it.rev } ?: 0L,
        threadSendRemovals.values.maxOfOrNull { it.values.maxOrNull() ?: 0L } ?: 0L)

/** A mirror reset also invalidates the end of each chat; a hello alone checks the separately loaded threads. */
internal fun AppState.resetConversationHistory(hostRev: Long? = null, knownThreadRevision: Long? = null): AppState {
    if (hostRev != null && hostRev >= (knownThreadRevision ?: threadRevisionForHello)) return this
    return copy(historyEnd = if (hostRev == null) emptyMap() else historyEnd,
        threadEntries = threadEntries.mapValues { emptyList() }, threadHistoryEpoch = threadHistoryEpoch + 1,
        threadHistoryRevision = 0, threadSendEvidence = emptyMap(), threadSendRemovals = emptyMap())
}

internal fun AppStore.resetThreadHistoryIfNeeded(
    hostRev: Long? = null,
    knownThreadRevision: Long? = null,
    capture: (AnalyticsEvent) -> Unit = { Analytics.capture(it) },
) {
    val before = state.value
    val after = mutableState.updateAndGet { it.resetConversationHistory(hostRev, knownThreadRevision) }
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
    if (threadViews.close(threadId)) mutableState.update { it.copy(threadEntries = it.threadEntries - threadId) }
}

/** A thread chat of [threadId] came on screen: it is read while it stays, as a chat is, and its white or red dot goes
 *  on every device. */
internal fun AppStore.showThread(threadId: String) {
    if (threadViews.show(threadId)) acknowledgeVisible(listOf(threadId))
}

/** A thread chat of [threadId] left the screen (its tab hid, or it closed): what comes now stays unread. */
internal fun AppStore.hideThread(threadId: String) = threadViews.hide(threadId)

internal fun AppStore.receiveThreads(events: List<MirrorEvent>) = updateThreadReceipts { it.receivingThreadEvents(events) }

internal fun AppState.receivingThreadEvents(events: List<MirrorEvent>): AppState {
    val threadEvents = events.filterIsInstance<MirrorEvent.ThreadEntryChanged>()
        .filter { it.entry.botId == it.thread && !threadEntryWasRemoved(it.entry) }
    val received = threadEntries.receivingThreads(threadEvents)
    val updated = if (received === threadEntries) this else copy(threadEntries = received)
    if (threadSends.isEmpty()) return updated
    return threadEvents.groupBy({ it.thread }, { it.entry })
        .entries.fold(updated) { state, (thread, rows) ->
            state.observingThreadSends(thread, rows) { ThreadSendEvidence.Live(thread, it.id, it.rev) }
        }
}

/**
 * The user writes [text] to the thread of [botId]'s task [taskId], with the files of its box's draft [draftKey], which
 * leaves the draft. It shows at once (`AppState.threadSends`), and one the computer refuses (a task that takes no
 * message, one that ended too long ago) stays with why, to send again or drop.
 */
internal fun AppStore.sendToThread(botId: String, taskId: String, threadId: String, draftKey: String, text: String) {
    val files = state.value.drafts[draftKey]?.files.orEmpty()
    if (text.isBlank() && files.isEmpty()) return
    val send = PendingSend(UUID.randomUUID().toString(), botId, text.trim(), System.currentTimeMillis(), files = files,
        expectedThreadId = threadId)
    lastSentNonce = send.nonce
    mutableState.update { it.copy(drafts = it.drafts - draftKey) }
    persistDrafts()
    deliverToThread(taskId, send, ThreadDelivery.New)
}

internal fun AppStore.retryThreadSend(taskId: String, send: PendingSend) {
    val held = state.value.threadSends[taskId].orEmpty().firstOrNull { it.nonce == send.nonce && it.status == SendStatus.Failed } ?: return
    deliverToThread(taskId, held, ThreadDelivery.Retry)
}

private fun AppStore.deliverToThread(taskId: String, send: PendingSend, delivery: ThreadDelivery) {
    val epoch = state.value.threadHistoryEpoch
    mutableState.update { it.holdingThreadSend(taskId, send.copy(status = SendStatus.Sending, error = null)) }
    contextScope.launch {
        val outcome = deliverThreadMessage(send, taskId, delivery, ::ready, attachments::cache)
        historyChanges.withLock {
            val before = state.value
            val after = updateThreadReceipts { it.finishingThreadSend(taskId, send.nonce, epoch, outcome) }
            if (outcome is ThreadSendOutcome.Sent && after != before &&
                after.threadSends[taskId].orEmpty().any { it.nonce == send.nonce }) {
                if (before.threadHistoryEpoch != epoch) Analytics.capture(AnalyticsEvent.ThreadSendReplyDiscardedAfterReset)
                else if (before.supersededThreadReply(send, outcome.entry)) Analytics.capture(AnalyticsEvent.ThreadSendReplySupersededByRemoval)
            }
        }
    }
}

/** Commit a receipt before releasing its local files. */
private fun AppStore.updateThreadReceipts(update: (AppState) -> AppState): AppState {
    val before = state.value
    val after = mutableState.updateAndGet(update)
    if (before.threadSendEvidence.any { (nonce, evidence) ->
            evidence is ThreadSendEvidence.Live && after.threadSendEvidence[nonce] !is ThreadSendEvidence.Live &&
                after.threadSends.values.any { sends -> sends.any { it.nonce == nonce } }
        }) {
        Analytics.capture(AnalyticsEvent.ThreadSendReceiptRevoked)
    }
    if (before.threadSends === after.threadSends) return after
    val confirmed = before.threadSends.flatMap { (taskId, sends) ->
        sends.filter { send -> after.threadSends[taskId].orEmpty().none { it.nonce == send.nonce } }
    }
    val files = confirmed.flatMap { it.files }
    if (files.isNotEmpty()) contextScope.launch {
        try { withContext(Dispatchers.IO) { files.forEach(attachments::discard) } }
        catch (cancelled: CancellationException) { throw cancelled }
        catch (error: Exception) { showError(error) }
    }
    return after
}

/** A message to [taskId]'s thread that didn't go is dropped. */
internal fun AppStore.discardThreadSend(taskId: String, nonce: String) {
    val files = state.value.threadSends[taskId].orEmpty().firstOrNull { it.nonce == nonce }?.files.orEmpty()
    mutableState.update { it.withoutThreadSend(taskId, nonce) }
    if (files.isNotEmpty()) contextScope.launch(Dispatchers.IO) { files.forEach(attachments::discard) }
}

/** A message waiting in [taskId]'s thread goes now, as a chat's does ([steer]); the caller names the bot's task, never its thread. */
internal fun AppStore.steerThread(botId: String, taskId: String, entry: Entry) =
    command("steer", body("botId" to botId, "taskId" to taskId, "entryId" to entry.id), queuedKey(entry))

/** A message waiting in [taskId]'s thread never goes out: its row leaves when the computer says so (`removed`), its
 *  buttons waiting meanwhile. */
internal fun AppStore.unqueueThread(botId: String, taskId: String, entry: Entry) =
    command("unqueue", body("botId" to botId, "taskId" to taskId, "entryId" to entry.id), queuedKey(entry))

/** [send] among [taskId]'s messages on their way, in the place it had. */
internal fun AppState.holdingThreadSend(taskId: String, send: PendingSend): AppState {
    val held = threadSends[taskId].orEmpty()
    val next = if (held.any { it.nonce == send.nonce }) held.map { if (it.nonce == send.nonce) send else it } else held + send
    return copy(threadSends = threadSends + (taskId to next))
}

internal fun AppState.withoutThreadSend(taskId: String, nonce: String): AppState {
    val held = threadSends[taskId].orEmpty()
    val thread = held.firstOrNull { it.nonce == nonce }?.expectedThreadId
    val rest = held.filterNot { it.nonce == nonce }
    val pending = if (rest.isEmpty()) threadSends - taskId else threadSends + (taskId to rest)
    val removals = if (thread != null && pending.values.none { sends -> sends.any { it.expectedThreadId == thread } })
        threadSendRemovals - thread else threadSendRemovals
    return copy(threadSends = pending, threadSendEvidence = threadSendEvidence - nonce, threadSendRemovals = removals)
}

internal fun Entry.confirmsThreadSend(threadId: String?, nonce: String): Boolean =
    botId == threadId && kind == "user" && !isRemoved && clientNonce == nonce

private fun AppState.observingThreadSends(threadId: String, rows: List<Entry>, evidenceFor: (Entry) -> ThreadSendEvidence): AppState {
    if (threadSends.values.none { sends -> sends.any { it.expectedThreadId == threadId } }) return this
    val held = threadEntries[threadId].orEmpty().associateBy { it.id }
    val batch = mergeThreadEntries(emptyList(), rows)
    val latest = batch.associate { it.id to (held[it.id] ?: it) }
    val removals = threadSendRemovals[threadId].orEmpty()
    val newer = rows.filter { it.isRemoved && it.rev > (removals[it.id] ?: -1) }
        .groupBy { it.id }.mapValues { (_, copies) -> copies.maxOf { it.rev } }
    val recorded = if (newer.isEmpty()) this else copy(threadSendRemovals = threadSendRemovals + (threadId to (removals + newer)))
    val retained = threadSendEvidence.filterNot { (nonce, evidence) ->
        if (evidence !is ThreadSendEvidence.Live || evidence.threadId != threadId) return@filterNot false
        val row = latest[evidence.entryId] ?: return@filterNot false
        row.botId == threadId && row.rev > evidence.rev && !row.confirmsThreadSend(threadId, nonce)
    }
    val state = if (retained.size == threadSendEvidence.size) recorded else recorded.copy(threadSendEvidence = retained)
    val receipts = batch.mapNotNull { row ->
        row.clientNonce?.takeIf { row.confirmsThreadSend(threadId, it) && latest.getValue(row.id).confirmsThreadSend(threadId, it) &&
            !state.threadEntryWasRemoved(row) }
            ?.let { it to row }
    }.toMap()
    if (receipts.isEmpty()) return state
    return threadSends.entries.fold(state) { current, (taskId, sends) ->
        sends.filter { it.expectedThreadId == threadId && it.nonce in receipts }.fold(current) { updated, send ->
            val evidence = evidenceFor(receipts.getValue(send.nonce))
            val previous = updated.threadSendEvidence[send.nonce]
            when {
                evidence is ThreadSendEvidence.Live && send.status == SendStatus.Failed -> updated.withoutThreadSend(taskId, send.nonce)
                evidence == ThreadSendEvidence.History && previous != null -> updated
                evidence is ThreadSendEvidence.Live && previous is ThreadSendEvidence.Live && evidence.rev < previous.rev -> updated
                else -> updated.copy(threadSendEvidence = updated.threadSendEvidence + (send.nonce to evidence))
            }
        }
    }
}

internal fun AppState.finishingThreadSend(taskId: String, nonce: String, epoch: Int, outcome: ThreadSendOutcome): AppState {
    val send = threadSends[taskId].orEmpty().firstOrNull { it.nonce == nonce && it.status == SendStatus.Sending } ?: return this
    val state = if (threadHistoryEpoch == epoch && outcome is ThreadSendOutcome.Sent &&
        outcome.entry.isRemoved && outcome.entry.botId == send.expectedThreadId) {
        receivingThreadEvents(listOf(MirrorEvent.ThreadEntryChanged(outcome.entry.botId, outcome.entry)))
    } else this
    val liveReceipt = state.threadSendEvidence[nonce] is ThreadSendEvidence.Live
    if (threadHistoryEpoch != epoch) {
        return if (liveReceipt) withoutThreadSend(taskId, nonce)
        else holdingThreadSend(taskId, send.copy(status = SendStatus.Failed))
    }
    return when (outcome) {
        is ThreadSendOutcome.Sent -> when {
            !supersededThreadReply(send, outcome.entry) -> withoutThreadSend(taskId, nonce).receivingThreadEntry(outcome.entry)
            liveReceipt -> state.withoutThreadSend(taskId, nonce)
            else -> state.holdingThreadSend(taskId, send.copy(status = SendStatus.Failed))
        }
        is ThreadSendOutcome.Failed -> if (liveReceipt) withoutThreadSend(taskId, nonce)
            else holdingThreadSend(taskId, outcome.send)
    }
}

private fun AppState.supersededThreadReply(send: PendingSend, entry: Entry): Boolean =
    entry.botId == send.expectedThreadId && (entry.isRemoved || threadEntryWasRemoved(entry))

private fun AppState.threadEntryWasRemoved(entry: Entry): Boolean =
    (threadSendRemovals[entry.botId]?.get(entry.id) ?: -1) > entry.rev ||
        threadEntries[entry.botId].orEmpty().any { it.botId == entry.botId && it.id == entry.id && it.isRemoved && it.rev > entry.rev }

/** A message to a thread as `send` answered it, in that thread's transcript (the entry's `botId`) when that is open: there before its event. */
internal fun AppState.receivingThreadEntry(entry: Entry): AppState {
    val held = threadEntries[entry.botId] ?: return this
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
