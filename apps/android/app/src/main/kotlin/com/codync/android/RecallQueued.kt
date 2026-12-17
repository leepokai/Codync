package com.codync.android

import com.codync.android.core.AppVersion
import com.codync.android.core.Entry
import com.codync.android.core.HostError
import com.codync.android.core.MAX_FILE_BYTES
import com.codync.android.core.OutgoingFile
import com.codync.android.core.ReplyQuote
import com.codync.android.core.SendStatus
import com.codync.android.core.WireJson
import com.codync.android.core.isToldToThread
import com.codync.android.core.threadDraftKey
import java.io.IOException
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.longOrNull
import kotlinx.serialization.json.put

/** The first host that brings a queued message back to the message box (`recallQueued`). */
private const val RECALL_HOST = "2.59.1"

/** An older host shows no Edit on its queued messages; before its `hello` neither does any. */
internal val AppState.supportsRecall: Boolean
    get() = hello?.text("version")?.let { !AppVersion.isBelow(it, RECALL_HOST) } == true

/** What a queued message's row waits on while Send now, Remove or Edit is on its way: its buttons stay off meanwhile. */
internal fun queuedKey(entry: Entry) = "queued:" + entry.id

/** A queued message just brought back to the box [draftKey], with the quote it had; [at] tells one recall from the next. */
data class Recall(val draftKey: String, val reply: ReplyQuote?, val at: Long = System.nanoTime())

/** Why the host kept a queued message: it went to the agent, Send now still waits on the agent, or it isn't there. */
internal enum class RecallRefused { Sent, Sending, Gone }

/** `recallQueued`'s answer, read: the message for the box, or why it stays ([refused]). */
internal data class Recalled(val text: String, val files: List<OutgoingFile>, val reply: ReplyQuote?, val pasted: List<String>,
    val refused: RecallRefused?)

internal fun recalled(answer: JsonObject): Recalled {
    val files = (answer["attachments"] as? JsonArray).orEmpty().mapNotNull { it as? JsonObject }.mapNotNull { a ->
        val id = a["id"]?.jsonPrimitive?.contentOrNull ?: return@mapNotNull null
        OutgoingFile(path = "", name = a["name"]?.jsonPrimitive?.contentOrNull.orEmpty(), size = a["size"]?.jsonPrimitive?.longOrNull ?: 0,
            upload = id)
    }
    val reply = (answer["replyTo"] as? JsonObject)?.let { runCatching { WireJson.decodeFromJsonElement(ReplyQuote.serializer(), it) }.getOrNull() }
    val pasted = (answer["pasted"] as? JsonArray).orEmpty().mapNotNull { it.jsonPrimitive.contentOrNull }
    return Recalled(answer["text"]?.jsonPrimitive?.contentOrNull.orEmpty(), files, reply, pasted,
        answer["refused"]?.jsonPrimitive?.contentOrNull?.let(::recallRefusal))
}

private fun recallRefusal(reason: String) = when (reason) {
    "sent" -> RecallRefused.Sent
    "sending" -> RecallRefused.Sending
    else -> RecallRefused.Gone
}

/** What a refusal says; the box stays as it was. */
internal fun refusalText(refused: RecallRefused): String = when (refused) {
    RecallRefused.Sent -> "Already handed to the bot, too late to edit."
    RecallRefused.Sending -> "Handing it to the bot. Try again in a moment."
    RecallRefused.Gone -> "That message isn't waiting anymore."
}

/**
 * Edit on a queued message (`recallQueued`, iOS `BotStore.recallQueued`): once the computer takes it out of the queue, its
 * words go to the box [draftKey] before what was there, its files with the box's (still on the computer, sent again by id),
 * and its quote back to the chat's box ([AppState.lastRecall]). Too late or gone, the box stays and the reason shows. In a
 * thread, [taskId] names the bot's task. Only this phone's box gets it.
 */
internal fun AppStore.recallQueued(entry: Entry, draftKey: String, botId: String = entry.botId, taskId: String? = null,
    acceptedLink: () -> ThreadDraftLink? = { acceptedThreadDraftLink() }) =
    action(queuedKey(entry)) {
        if (taskId == null) {
            recallChatQueued(entry, draftKey, botId)
        } else {
            val link = acceptedLink() ?: throw recallConnectionChanged()
            recallThreadQueued(entry, draftKey, botId, taskId, link) { sync, checkWrite ->
                val answer = link.write("recallQueuedForEdit", 240_000) {
                    val now = state.value
                    if (!link.isCurrent() || link.sync != sync || now.threadRetrySync() != sync) throw recallConnectionChanged()
                    checkWrite(now)
                    queuedEditRequest(botId, entry.id, now.hasDraftContent(draftKey), taskId, entry.botId)
                }
                checkNotNull(threadEditAnswer(answer)) { "Couldn't confirm Edit. Your draft was kept." }
            }
        }
    }

internal fun queuedEditRequest(botId: String, entryId: String, merged: Boolean, taskId: String? = null,
    expectedThreadId: String? = null) = buildJsonObject {
    put("botId", botId); put("entryId", entryId); taskId?.let { put("taskId", it) }
    expectedThreadId?.let { put("expectedThreadId", it) }
    put("via", "button"); put("draftMerged", merged)
}

internal fun JsonObject.confirmedQueueRecall() =
    "refused" !in this && (this["text"] as? JsonPrimitive)?.isString == true && this["attachments"] is JsonArray

private fun JsonElement?.strictString() = (this as? JsonPrimitive)?.takeIf { it.isString }?.content

private fun threadEditAnswer(payload: JsonElement): Recalled? {
    val answer = payload as? JsonObject ?: return null
    if ("refused" in answer) return answer["refused"].strictString()?.let {
        Recalled("", emptyList(), null, emptyList(), recallRefusal(it))
    }
    val text = answer["text"].strictString() ?: return null
    val attachments = answer["attachments"] as? JsonArray ?: return null
    val files = attachments.map {
        val file = it as? JsonObject ?: return null
        val id = file["id"].strictString()?.takeIf(String::isNotBlank) ?: return null
        val name = file["name"].strictString()?.takeIf(String::isNotBlank) ?: return null
        val size = (file["size"] as? JsonPrimitive)?.takeUnless { it.isString }?.longOrNull
            ?.takeIf { it in 0..MAX_FILE_BYTES } ?: return null
        OutgoingFile("", name, size, upload = id)
    }
    val pasted = answer["pasted"]?.let {
        (it as? JsonArray)?.map { part -> part.strictString() ?: return null } ?: return null
    }.orEmpty()
    val reply = answer["replyTo"]?.let {
        val quote = it as? JsonObject ?: return null
        if (quote["id"].strictString().isNullOrBlank() || quote["author"].strictString() == null || quote["text"].strictString() == null ||
            quote["artifact"]?.let { artifact -> artifact != JsonNull && artifact.strictString() == null } == true ||
            quote["part"]?.let { part -> part != JsonPrimitive(true) && part != JsonPrimitive(false) } == true) return null
        runCatching { WireJson.decodeFromJsonElement(ReplyQuote.serializer(), quote) }.getOrNull() ?: return null
    }
    return Recalled(text, files, reply, pasted, null)
}

private fun recallConnectionChanged() = IOException("The connection changed before Edit finished.")

private fun AppStore.requireRecallBook() = checkNotNull(draftBook) { "Wait for the account to finish opening before editing." }

private fun AppState.hasDraftContent(draftKey: String) =
    drafts[draftKey]?.let { it.text.isNotBlank() || it.files.isNotEmpty() } == true

private suspend fun AppStore.recallChatQueued(entry: Entry, draftKey: String, botId: String) {
    val before = state.value
    val book = requireRecallBook()
    val slot = book.reserveRecall(before.drafts.values, composerKey = draftKey)
    try {
        val preview = before.withRecalled(draftKey, recalled(entry.data))
        book.validateUpdate((before.drafts + (draftKey to preview)).values, using = slot)
        val request = queuedEditRequest(botId, entry.id, before.hasDraftContent(draftKey))
        val back = recalled(hostCall("recallQueued", request) as JsonObject)
        if (draftBook !== book) throw recallConnectionChanged()
        back.refused?.let { throw IOException(refusalText(it)) }
        updateDraft(state.value.withRecalled(draftKey, back), slot)
        mutableState.update { it.copy(lastRecall = Recall(draftKey, back.reply)) }
    } finally {
        book.releaseRecall(slot)
    }
}

data class ThreadEditHold(val action: String, val reply: Entry? = null, val replyEpoch: Int? = null)

internal suspend fun AppStore.recallThreadQueued(
    entry: Entry,
    draftKey: String,
    botId: String,
    taskId: String,
    link: ThreadDraftLink? = null,
    dispatch: suspend (ThreadRetrySync, (AppState) -> Unit) -> Recalled,
) {
    val before = state.value
    val sync = before.threadRetrySync() ?: throw recallConnectionChanged()
    val target = before.threadDraftTarget(botId, taskId, entry.botId) ?: throw recallConnectionChanged()
    val original = ThreadDraftRecall(target, entry.id, entry.seq, recalledOn = sync)
    val book = requireRecallBook()
    val preview = recalled(entry.data)
    fun currentSync(now: AppState) = now.threadRetrySync()?.takeIf { historyLink === channel?.state?.value }
    fun checkTarget(now: AppState) {
        check(now.threadDraftTarget(botId, taskId, entry.botId) == target &&
            draftKey == threadDraftKey(botId, taskId)) { refusalText(RecallRefused.Gone) }
        check(now.drafts[draftKey]?.threadRecalls.orEmpty().all { it.target == target && it.entryId != entry.id }) {
            "This draft already contains a queued edit. Your draft was kept."
        }
    }
    fun checkEntry(now: AppState) {
        checkTarget(now)
        check(entry.id.isNotBlank() && entry.seq in 1 until Long.MAX_VALUE && entry.rev > 0 &&
            entry.isQueued && !entry.isRemoved && !entry.isSteering && !entry.isToldToThread &&
            entry in now.threadEntries[entry.botId].orEmpty()) { refusalText(RecallRefused.Gone) }
    }
    checkEntry(before)
    val nonce = before.threadEditNonce(taskId, botId, entry)
    val slot = book.reserveRecall(before.drafts.values)
    fun checkWrite(now: AppState) {
        if (draftBook !== book) throw recallConnectionChanged()
        checkEntry(now)
        book.validateUpdate(now.drafts.values)
        val merged = now.withRecalled(draftKey, preview, original)
        book.validateUpdate((now.drafts + (draftKey to merged)).values, using = slot)
    }
    var protectingSend = false
    var parked: ComposerDraft? = null
    try {
        checkWrite(before)
        if (nonce != null) {
            mutableState.update { it.protectingThreadEdit(nonce, entry) }
            protectingSend = true
        }
        val back = dispatch(sync, ::checkWrite)
        check(back.refused != null || back.text.isNotBlank() || back.files.isNotEmpty()) { "The computer returned an empty message." }
        // Wait for the current stream, but keep the reply across stream changes within the same mirror epoch.
        withTimeoutOrNull(20_000) {
            var applied = false
            while (!applied) {
                state.first { it.threadHistoryEpoch != sync.epoch || currentSync(it) != null }
                applied = historyChanges.withLock {
                    val now = state.value
                    if (now.threadHistoryEpoch != sync.epoch || draftBook !== book) throw recallConnectionChanged()
                    val current = currentSync(now) ?: return@withLock false
                    if (now.historyHostId != target.hostId || now.computer.id != target.computerId) throw recallConnectionChanged()
                    back.refused?.let { throw IOException(refusalText(it)) }
                    val moved = now.bots.any { it.id == botId && !it.deleted } &&
                        now.threadDraftTarget(botId, taskId, target.threadId) != target
                    val merged = if (moved) null else {
                        checkTarget(now)
                        now.withRecalled(draftKey, back, original).takeIf { draft ->
                            book.canMergeRecall((now.drafts + (draftKey to draft)).values, slot)
                        }
                    }
                    val draft = merged ?: back.asParkedThreadRecall(original)
                    updateDraft(draft, slot)
                    draftWriter?.join()
                    if (draftBook !== book) throw recallConnectionChanged()
                    val saved = savedDrafts[draft.botId]
                    check(if (merged == null) saved == draft else saved?.threadRecalls?.containsAll(draft.threadRecalls) == true) {
                        "Couldn't save this draft. Keep the app open and retry."
                    }
                    if (merged == null) parked = draft
                    settleRecalledThreadSend(taskId, nonce)
                    if (merged != null) mutableState.update { it.copy(lastRecall = Recall(draftKey, null)) }
                    if (current.stream != sync.stream) Analytics.capture(AnalyticsEvent.ThreadRecallRecoveredAfterReconnect)
                    true
                }
            }
        } ?: throw recallConnectionChanged()
    } catch (error: Exception) {
        if (error is HostError && error.status == 404 && error.message == "unknown method") {
            if (nonce != null && nonce !in before.threadEdits) historyChanges.withLock {
                if (draftBook !== book) return@withLock
                val released = updateThreadReceipts { now ->
                    val current = currentSync(now) == sync && now.threadDraftTarget(botId, taskId, entry.botId) == target
                    now.releasingUnsupportedThreadEdit(taskId, nonce, entry.botId, current)
                }
                if (released.threadSends[taskId].orEmpty().none { it.nonce == nonce }) {
                    Analytics.capture(AnalyticsEvent.ThreadEditOlderHostSettledPendingSend)
                }
            }
            throw IOException(THREAD_EDIT_UPDATE_REQUIRED)
        }
        if (nonce != null && protectingSend && draftBook === book) {
            mutableState.update { it.recoveringThreadEdit(taskId, nonce, error.message) }
        }
        throw error
    } finally {
        book.releaseRecall(slot)
    }
    if (link != null) parked?.let { snapshotParkedRecall(book, it, link) }
}

// The composer can change after dispatch; keep the reply separately if it no longer fits.
private fun DraftBook.canMergeRecall(drafts: Collection<ComposerDraft>, slot: DraftBook.RecallSlot): Boolean =
    try {
        validateUpdate(drafts, using = slot)
        true
    } catch (_: IllegalArgumentException) {
        false
    }

private fun AppStore.settleRecalledThreadSend(taskId: String, nonce: String?) {
    if (nonce == null) return
    val pending = state.value.threadSends[taskId].orEmpty().any { it.nonce == nonce }
    updateThreadReceipts { it.withoutThreadSend(taskId, nonce) }
    if (pending) Analytics.capture(AnalyticsEvent.ThreadRecallSettledPendingSend)
}

internal fun AppState.threadEditNonce(taskId: String, botId: String, entry: Entry): String? =
    threadSends[taskId].orEmpty().singleOrNull { send ->
        val receipt = threadSendEvidence[send.nonce] as? ThreadSendEvidence.Live
        send.botId == botId && send.expectedThreadId == entry.botId &&
            threadAttempt(send.nonce)?.threadSendTarget?.let(::matchesThreadSendTarget) != false &&
            (entry.confirmsThreadSend(entry.botId, send.nonce) || entry.clientNonce == null && receipt?.matches(entry) == true)
    }?.nonce

private fun ThreadSendEvidence.Live.matches(entry: Entry): Boolean =
    threadId == entry.botId && entryId == entry.id && rev <= entry.rev

internal fun AppState.protectingThreadEdit(nonce: String, entry: Entry): AppState =
    if (nonce in threadEdits) this else copy(threadEdits = threadEdits + (nonce to ThreadEditHold(queuedKey(entry))))

internal fun AppState.recoveringThreadEdit(taskId: String, nonce: String, message: String?): AppState {
    val send = threadSends[taskId].orEmpty().firstOrNull { it.nonce == nonce } ?: return this
    return holdingThreadSend(taskId, send.copy(status = SendStatus.Failed, error = message))
}

/** The box [draftKey] with [back] in it: its words before the draft's, its files and what was pasted with the draft's. */
private fun AppState.withRecalled(draftKey: String, back: Recalled, original: ThreadDraftRecall? = null): ComposerDraft {
    val current = drafts[draftKey] ?: ComposerDraft(draftKey)
    return current.copy(text = refilled(back.text, current.text), files = back.files + current.files, pasted = current.pasted + back.pasted,
        threadRecalls = if (original == null) current.threadRecalls else current.threadRecalls + original)
}
