package com.codync.android

import com.codync.android.core.AppVersion
import com.codync.android.core.Entry
import com.codync.android.core.OutgoingFile
import com.codync.android.core.ReplyQuote
import com.codync.android.core.WireJson
import java.io.IOException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.withContext
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.longOrNull
import kotlinx.serialization.json.put

/** The first host that brings a queued message back to the message box (`recallQueued`). */
private const val RECALL_HOST = "2.59.1"

/**
 * Characters of a stored queued row scanned for the pre-recall check: a draft's 64 KiB plus room for the payload's
 * other fields. Bounded, so a huge row cannot be decoded just to decide whether it fits the box.
 */
internal const val RECALL_TEXT_SCAN_CHARS = DraftBook.TEXT_BYTES + 64 * 1024

/**
 * The real text of a queued row from a bounded [payload] slice, for the check that runs before the host removes it.
 * Null when the slice ends inside the text, so the caller must leave the message queued. [complete] says the slice is
 * the whole row; a row without a text member then is a file-only message, not an unreadable one.
 */
internal fun storedTextForRecall(payload: String, complete: Boolean): String? {
    val text = completeDataFields(payload)["text"] as? JsonPrimitive
    return if (text != null) text.contentOrNull else if (complete) "" else null
}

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
        when (answer["refused"]?.jsonPrimitive?.contentOrNull) {
            null -> null
            "sent" -> RecallRefused.Sent
            "sending" -> RecallRefused.Sending
            else -> RecallRefused.Gone
        })
}

/** What a refusal says; the box stays as it was. */
internal fun refusalText(refused: RecallRefused): String = when (refused) {
    RecallRefused.Sent -> "Already handed to the bot, too late to edit."
    RecallRefused.Sending -> "Handing it to the bot. Try again in a moment."
    RecallRefused.Gone -> "That message isn't waiting anymore."
}

/** The real text of a stored queued [entry], read before the host removes it; a huge row is never decoded whole. */
private suspend fun AppStore.storedRecallText(entry: Entry): String {
    val slice = withContext(Dispatchers.IO) {
        database?.storedSlice(entry.botId, entry.id, RECALL_TEXT_SCAN_CHARS)
    } ?: throw IOException("That message isn't on this phone anymore.")
    return storedTextForRecall(slice.payload, slice.complete)
        ?: throw IOException("This message is too large to edit on this phone.")
}

/**
 * Edit on a queued message (`recallQueued`, iOS `BotStore.recallQueued`): once the computer takes it out of the queue, its
 * words go to the box [draftKey] before what was there, its files with the box's (still on the computer, sent again by id),
 * and its quote back to the chat's box ([AppState.lastRecall]). Too late or gone, the box stays and the reason shows. In a
 * thread, [taskId] names the bot's task. Only this phone's box gets it.
 */
internal fun AppStore.recallQueued(entry: Entry, draftKey: String, botId: String = entry.botId, taskId: String? = null) =
    action(queuedKey(entry)) {
        val before = state.value.drafts[draftKey]
        val merged = before != null && (before.text.isNotBlank() || before.files.isNotEmpty())
        // Checked before the host takes it out of the queue: a box that can't hold it would lose it. A stored stub's
        // own text is only the marker, so the real text is read from the row first.
        val book = checkNotNull(draftBook) { "Wait for the account to finish opening before editing." }
        val pending = recalled(entry.data).let { if (entry.isStoredStub) it.copy(text = storedRecallText(entry)) else it }
        book.validate((state.value.drafts + (draftKey to withRecalled(draftKey, pending))).values, checkPaths = false)
        val back = recalled(hostCall("recallQueued", buildJsonObject {
            put("botId", botId); put("entryId", entry.id); taskId?.let { put("taskId", it) }
            put("via", "button"); put("draftMerged", merged)
        }) as JsonObject)
        back.refused?.let { showError(Exception(refusalText(it))); return@action }
        updateDraft(withRecalled(draftKey, back))
        mutableState.update { it.copy(lastRecall = Recall(draftKey, back.reply.takeIf { taskId == null })) }
    }

/** The box [draftKey] with [back] in it: its words before the draft's, its files and what was pasted with the draft's. */
private fun AppStore.withRecalled(draftKey: String, back: Recalled): ComposerDraft {
    val current = state.value.drafts[draftKey] ?: ComposerDraft(draftKey)
    return current.copy(text = refilled(back.text, current.text), files = back.files + current.files, pasted = current.pasted + back.pasted)
}
