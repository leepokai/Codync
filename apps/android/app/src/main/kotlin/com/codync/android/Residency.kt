package com.codync.android

import com.codync.android.core.Entry
import com.codync.android.core.WireJson
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.longOrNull
import kotlinx.serialization.json.put

/** Characters counted for one stored payload, however long the row in SQLite is. */
internal const val PER_MESSAGE_CHARS = 32_000

/** Characters of preview payloads the chats that are not open may hold together. */
internal const val AGGREGATE_PREVIEW_BYTES = 480_000L

/** Characters read from the front of an oversized payload. Enough for its id and seq, not its body. */
internal const val PAYLOAD_HEAD_CHARS = 2_048

/** Characters read from the end of an oversized payload: its times sit after the body. */
internal const val PAYLOAD_TAIL_CHARS = 128

/**
 * Characters read from the end of an oversized payload so a voice note's file still fits on the stub.
 * The 128-character tail is only the times. One shared file (a name of 200 bytes, a 64-character sha256) plus
 * `voiceNote` and a quote of 500 characters sits further forward than that. This slice is not the tail.
 */
internal const val STUB_MEDIA_CHARS = 2_048

/**
 * How much of each chat [MirrorDatabase.snapshot] loads. The open chat keeps its
 * newest [window] chat rows ([com.codync.android.core.Entry.isChat]), more while the reader pages back
 * (see [windows]) up to [MAX_WINDOW]. Tool and thought rows between those chat rows come along, so they do not
 * use up the quota; the read still stops after a bounded multiple of [window] and never loads a chat whole.
 * Every other chat keeps its newest [preview] rows. [previewPriority] names those chats newest first.
 * Older rows stay in SQLite and are read on demand.
 */
data class Residency(
    val full: Set<String>,
    val preview: Int = 8,
    val window: Int = DEFAULT_WINDOW,
    val windows: Map<String, Int> = emptyMap(),
    val previewPriority: List<String> = emptyList(),
) {
    fun limit(botId: String): Int = (windows[botId] ?: window).coerceIn(window, maxOf(window, MAX_WINDOW))

    /**
     * [botId]'s window once older rows reached the phone, from SQLite or a page from the computer: a page further back,
     * whatever those rows hold, so a page of only tool or thought rows moves the chat too.
     */
    fun widened(botId: String): Int = limit(botId) + PAGE

    companion object {
        const val DEFAULT_WINDOW = 80
        /** Rows a chat's window grows by each time the reader pages back. */
        const val PAGE = 80
        /** The most rows one chat holds in memory, however far the reader has paged back. */
        const val MAX_WINDOW = 400

        /** Whether the open chat should ask for older rows. [shown] counts rows the chat list shows, not tool or thought rows. */
        fun needsEarlier(shown: Int, complete: Boolean): Boolean = !complete && shown < MAX_WINDOW
    }
}

/**
 * One stored payload. [text] is the whole row, or only its first [PAYLOAD_HEAD_CHARS] when [chars] exceeds
 * [PER_MESSAGE_CHARS]; [tail] is that row's last [PAYLOAD_TAIL_CHARS] then, else null. [routingThread] is the
 * `data.thread.id` stored beside the row by the schema that wrote it: a row's route is read, never recovered from
 * its text, so a body that mentions a thread cannot move it. [controlFlags] are the boolean fields a stub keeps,
 * read from where the row holds them (see [STUB_FLAG_KEYS]): a member written after them can push them past the head
 * and the tail alike, so they do not come from either.
 */
internal class StoredRow(
    val text: String,
    val chars: Long,
    val tail: String? = null,
    val routingThread: String? = null,
    /** The stored route could not be trusted (over the id bound, or holding an embedded NUL): no route and no actions. */
    val routingAmbiguous: Boolean = false,
    val controlFlags: Map<String, Boolean> = emptyMap(),
    /** The bot that wrote the row, read from wherever the row holds it ([stubAuthor]); null when it holds none. */
    val author: String? = null,
    /**
     * The `status` the row itself holds ([statusOf]), resolved before the walk begins from wherever the row keeps it:
     * the host writes it after the request, so a long request leaves it in the middle the bounded slices cannot reach.
     * The walk admits an approval past its budget's edge on this, so a card the computer already settled cannot spend
     * the room one that is still pending needs. Null when the row holds none.
     */
    val resolvedStatus: String? = null,
    /**
     * The last [STUB_MEDIA_CHARS] of an oversized payload. [trailingDataFields] reads `files` and `voiceNote` from it.
     * The short [tail] is still only the times. Null when the row was not stubbed.
     */
    val mediaSuffix: String? = null,
    /**
     * The quote the row answers ([stubReplyTo]), read from wherever the row keeps it: the host writes `replyTo` after
     * the body, so an oversized row's head and tail never hold it. Null when the row holds no quote.
     */
    val replyTo: JsonObject? = null,
)

/** A row the window kept, and the characters it counted toward the budget. [routingThread] is the route the structural
 * check established for it (a stored column, a full-row scan, or a walk of the visible payload), or null for none. */
internal class KeptRow(
    val entry: Entry,
    val cost: Int,
    val routingThread: String? = null,
    val routingAmbiguous: Boolean = false,
)

/**
 * The rows of one chat from stored payloads whose full length is already known. A payload longer than
 * [PER_MESSAGE_CHARS] is not decoded: the window keeps a short entry and counts only that entry's text, so older rows can still load.
 * A row that does not fit stops the rows the chat shows, but pending approvals older than them still join from
 * [approvalReserve]: a card the computer waits on must not stay out of the snapshot because the rows that fill the
 * budget, or the chat's [target] rows, are newer — and that includes the row that trips the edge itself. Each stub is
 * charged to the reserve, so the cards kept past that edge together stay within it. Which candidates are still pending
 * is settled before a candidate is admitted: the stub's own status when the head holds it, else the row's
 * [StoredRow.resolvedStatus], so the cards that were answered before the request was finished elsewhere cannot spend the
 * slice a card that is still pending needs. Only a candidate whose status neither source settles draws on its own half
 * of the reserve ([unprovenReserve]). A queued user message past the edge is kept too, as a stub record outside the
 * transcript budget: the queue strip reads only these resident entries, and paging cannot bring a message back once
 * the 480,000-character cap is spent. A pending agent sign-in card is kept the same way, as itself rather than a stub:
 * its Sign in is the only one a bot's chat offers, and a thread's card lives in that chat, so paging cannot reach it
 * either, as a bounded record of its own small fields ([SIGN_IN_FIELDS]) rather than the row the host grew. A pending choice
 * card, a notice whose data says it is a decision, joins from the
 * same reserve as a pending approval and is marked past the window, so the next read can replace that stub. Nothing
 * else past the edge is kept, and
 * the rows come from a query that is already bounded, so the scan past the edge is bounded too. [seq] missing from an
 * oversized head drops that row.
 */
internal fun windowRows(newestFirst: Sequence<StoredRow>, target: Int, budget: Long,
                        approvalReserve: Long = APPROVAL_RESERVE_CHARS,
                        unprovenReserve: Long = approvalReserve / 2): List<KeptRow> {
    val decoded = mutableListOf<KeptRow>()
    var shown = 0
    var bytes = 0L
    // Characters of [approvalReserve] still unspent on the approvals the walk may admit past the budget's edge.
    var reserve = approvalReserve
    // Characters of the unproven candidates' own slice: half of the reserve, kept apart so they cannot spend it all.
    var unproven = unprovenReserve
    var pastEdge = false
    val rows = newestFirst.iterator()
    /**
     * Whether [entry], built from [row]'s slices, joins the window past the budget's edge and is charged for it. An
     * approval or a choice card is kept there, and one whose status says it was already settled is not. The status the
     * stub itself holds comes first; one the head cut off is the row's own, resolved before the walk
     * ([StoredRow.resolvedStatus]), so the cards that were answered long ago cannot spend the slice a card that is
     * still pending needs. Only a candidate whose status neither source settles draws on the unproven slice.
     */
    fun keepFromReserve(row: StoredRow, entry: Entry): Boolean {
        if (!entry.isApprovalStub && !(entry.isStoredStub && entry.isDecision)) return false
        val status = entry.status ?: row.resolvedStatus
        if (status != null && status != "pending") return false
        val cost = retainedStubChars(entry)
        if (status == null) {
            if (cost > unproven) return false
            unproven -= cost
        } else {
            if (cost > reserve) return false
            reserve -= cost
        }
        decoded += KeptRow(entry.beyondWindow(), cost, entry.routingThreadId(), row.routingAmbiguous)
        return true
    }
    /**
     * A pending agent sign-in card that does not fit the transcript window. The card is the only place a bot's chat
     * offers Sign in, and a thread's card lives in its bot's chat ([ConnectionRequestCard]), so paging cannot bring it
     * back once the budget is spent. Kept as the card, not as a generic stub: [ConnectionRequestCard] decodes
     * `connectionRequest` to offer Sign in, and [boundedEntry] would drop it. It takes nothing from the approval
     * reserve, and it is not marked [Entry.isBeyondWindow], which would widen the mirror's whole-row read by
     * [BEYOND_EDGE_READ_CHARS].
     *
     * Every card is kept, however many a chat has waiting: what is bounded is the record, not how many. One bot's chat
     * can hold a card per waiting thread, and dropping the older ones is exactly the loss this fixes. So each record is
     * [SIGN_IN_FIELDS], one sentence and at most [SIGN_IN_IDS_CHARS] of ids, and the walk admits all of them. What the
     * chat may add is therefore bounded by [SIGN_IN_RESERVE_CHARS] per card, and the scan past the edge is already
     * bounded by the caller's query.
     */
    fun keepSignIn(row: StoredRow): Boolean {
        val request = row.signInRequest() ?: return false
        // Always the rebuilt record, never the row as it stands: a card can carry a list of held ids the host grew, and
        // a chat must be able to keep every card it has waiting. So each card costs the same small record.
        val entry = row.boundedSignIn(request) ?: return false
        // The card belongs to the chat its stored route names, which is read from the row rather than rebuilt, and it
        // carries the marker that keeps it out of the paging floor.
        val placed = entry.withCheckedThread(row.storedThreadId()).outsideSignInWindow()
        decoded += KeptRow(placed, retainedStubChars(placed), placed.routingThreadId(), row.routingAmbiguous)
        return true
    }
    /**
     * A queued user message that does not fit the transcript window. The stub keeps Send now and Remove, and its
     * characters are not charged to [bytes], so a full budget cannot evict it. Not an approval: it does not take the
     * reserve or the beyond-window marker.
     */
    fun keepQueued(row: StoredRow): Boolean {
        if (!row.isQueuedUser()) return false
        val entry = boundedEntry(
            row.text.take(PAYLOAD_HEAD_CHARS),
            row.tail ?: row.text.takeLast(PAYLOAD_TAIL_CHARS),
            row.chars,
            row.routingThread,
            offerAnswers = !row.routingAmbiguous,
            controlFlags = row.controlFlags,
            author = row.author,
            mediaSuffix = row.mediaSuffix,
            replyTo = row.replyTo,
        ) ?: return false
        decoded += KeptRow(
            entry.outsideTranscriptWindow(), retainedStubChars(entry), entry.routingThreadId(), row.routingAmbiguous,
        )
        return true
    }
    while (rows.hasNext()) {
        if (!pastEdge && shown >= target) pastEdge = true
        val row = rows.next()
        val oversized = row.chars > PER_MESSAGE_CHARS
        // A card the window holds whole is an ordinary row and takes the ordinary path. One it cannot hold whole would
        // be stubbed there, losing `connectionRequest` and with it Sign in, so it is decided here instead: kept as the
        // card, or left out when its own slice is spent. Never a stub with no Sign in on it.
        if (oversized && row.namesSignIn()) {
            keepSignIn(row)
            continue
        }
        if (!pastEdge && !oversized && !row.routingAmbiguous && row.chars <= budget - bytes) {
            // A malformed stored row must not abort the whole snapshot: keep what its head identifies as a stub.
            val read = try {
                WireJson.decodeFromString<Entry>(row.text)
            } catch (_: Exception) {
                boundedEntry(row.text, row.text.takeLast(PAYLOAD_TAIL_CHARS), row.chars, row.routingThread,
                    offerAnswers = false, controlFlags = row.controlFlags, author = row.author,
                    mediaSuffix = row.mediaSuffix, replyTo = row.replyTo) ?: continue
            }
            // The decoder accepts duplicate object keys and other routing evidence beside the stored route. An approval
            // whose decoded route disagrees keeps a non-actionable stub in the owner chat instead of offering answers
            // under a thread the row does not name; every other row follows the route stored with it.
            val entry = if (read.isApproval && read.routingThreadId() != row.routingThread) {
                boundedEntry(row.text, row.text.takeLast(PAYLOAD_TAIL_CHARS), row.chars, row.routingThread,
                    offerAnswers = false, controlFlags = row.controlFlags, author = row.author,
                    mediaSuffix = row.mediaSuffix, replyTo = row.replyTo) ?: continue
            } else read.withCheckedThread(row.routingThread)
            decoded += KeptRow(entry, row.chars.toInt(), entry.routingThreadId())
            bytes += row.chars
            if (entry.isChat) shown++
            continue
        }
        // A row already in the window means a normal row that does not fit is the budget's edge. A chat that already
        // shows its window's rows is at the same edge.
        if (!pastEdge && decoded.isNotEmpty() && !oversized && !row.routingAmbiguous) pastEdge = true
        if (pastEdge) {
            // Past the edge a pending approval or a pending choice joins from the reserve, a queued message joins as
            // its own stub, and a pending agent sign-in card joins as itself (its Sign in is not offered anywhere
            // else). The walk does not stop when the reserve is spent: an older queued message or sign-in card can
            // still sit further on in the caller's bounded sequence. Any other row is left out, so the chat still
            // stops at the budget it counted.
            if (keepQueued(row)) continue
            if (keepSignIn(row)) continue
            if (reserve <= 0 && unproven <= 0) continue
            if (!row.namesPermission() && !row.namesDecision()) continue
            val entry = boundedEntry(
                row.text.take(PAYLOAD_HEAD_CHARS),
                row.tail ?: row.text.takeLast(PAYLOAD_TAIL_CHARS),
                row.chars,
                row.routingThread,
                offerAnswers = !row.routingAmbiguous,
                controlFlags = row.controlFlags,
                author = row.author,
                mediaSuffix = row.mediaSuffix,
                replyTo = row.replyTo,
            ) ?: continue
            keepFromReserve(row, entry)
            continue
        }
        val entry = boundedEntry(
            row.text.take(PAYLOAD_HEAD_CHARS),
            row.tail ?: row.text.takeLast(PAYLOAD_TAIL_CHARS),
            row.chars,
            row.routingThread,
            offerAnswers = !row.routingAmbiguous,
            controlFlags = row.controlFlags,
            author = row.author,
            mediaSuffix = row.mediaSuffix,
            replyTo = row.replyTo,
        ) ?: continue
        val cost = retainedStubChars(entry)
        if (decoded.isNotEmpty() && bytes + cost > budget) {
            // This row is the budget's edge. When it is the card the computer waits on, the rows before it must not
            // push it out: it is offered the reserve the rows behind it would get, and the walk goes on past it. A
            // pending sign-in card takes the same place as a queued message: kept as itself, charged to its own slice.
            pastEdge = true
            if (!keepFromReserve(row, entry) && !keepQueued(row)) keepSignIn(row)
            continue
        }
        decoded += KeptRow(entry, cost, entry.routingThreadId(), row.routingAmbiguous)
        bytes += cost
        if (entry.isChat) shown++
        if (!oversized && !row.routingAmbiguous) break
    }
    return decoded.reversed()
}

/**
 * Characters an open chat may hold beyond its budget for pending approvals older than the rows that fill it. A card's
 * stub is a sentence plus its fields, far under this, and the reserve is spent only as such cards are actually found.
 * [UNPROVEN_RESERVE_CHARS] of it goes to candidates whose stub could not say whether they are still pending.
 */
internal const val APPROVAL_RESERVE_CHARS = PER_MESSAGE_CHARS.toLong()

/**
 * The share of [APPROVAL_RESERVE_CHARS] an approval whose stub carries no status may spend. A card that may already be
 * settled must never take the room a card that says it is still pending needs, so the unproven ones draw on this slice
 * alone and the rest of the reserve stays theirs to use.
 */
internal const val UNPROVEN_RESERVE_CHARS = APPROVAL_RESERVE_CHARS / 2

/**
 * Characters the approvals kept past a resident chat's budget edge may add to its whole-row reads: the reserve, and
 * again the unproven slice, because both kinds of candidate are already counted in what the window holds.
 */
internal const val BEYOND_EDGE_READ_CHARS = APPROVAL_RESERVE_CHARS + UNPROVEN_RESERVE_CHARS

/**
 * The most a single pending agent sign-in card's kept record may weigh: its small fields, one sentence, and a bounded
 * list of the ids the host still holds. Every card is kept, so this bounds one card; how many a chat has is bounded by
 * the caller's already-bounded query, not by a shared slice, because dropping the older cards is the loss this fixes.
 */
internal const val SIGN_IN_RESERVE_CHARS = 16_384L

/** Whether [this] row's own fields name a permission: one row the reserve past [windowRows]' edge admits. */
private fun StoredRow.namesPermission(): Boolean = headFields(text)["kind"] == "permission"

/**
 * Whether [this] row is a choice card. [Entry.isDecision] reads `data.decision`, which is not a top-level field, so
 * the head's complete `data` members are what say so. A flag the head cuts off is not read, and that card is not
 * admitted from the slice.
 */
private fun StoredRow.namesDecision(): Boolean {
    if (headFields(text)["kind"] != "notice") return false
    return (completeDataFields(text)["decision"] as? JsonPrimitive)?.booleanOrNull == true
}

/** The small members of a sign-in card's request that Sign in reads, and the order the host writes them in. */
private val SIGN_IN_FIELDS = listOf("kind", "status", "title", "botId", "backend", "loginProfile")

/** Characters of a payload one sign-in field's name and value use, read from where the row holds it. */
internal const val SIGN_IN_FRAGMENT_CHARS = 256

/**
 * Whether [this] row is a pending agent sign-in card, and if so its request's small members. The host writes them in
 * [SIGN_IN_FIELDS] order and appends `entryIds` last (`market/agent_sign_in.rs`), then `loginProfile` after it, so a
 * bounded slice from the request's head cannot rely on the list being last: each field is read from where the row holds
 * it, the way a stub's flags and status are. Only members inside the `connectionRequest` object are read, so a `title`
 * or `status` the row carries elsewhere cannot name a card. A settled card (`status` other than `pending`) is not one.
 */
private fun StoredRow.signInRequest(): Map<String, String>? {
    if (headFields(text)["kind"] != "notice") return null
    val whole = tail == null && chars <= PER_MESSAGE_CHARS
    // A whole row is read as it is. An oversized row is read from every slice it has: the head holds the request's
    // start, the tail its end, and the media suffix the members the host writes after a large list.
    val slices = if (whole) listOf(text) else listOfNotNull(text, tail, mediaSuffix)
    val at = text.indexOf("\"connectionRequest\"")
    if (at < 0) return null
    val found = LinkedHashMap<String, String>()
    for (field in SIGN_IN_FIELDS) {
        // The request's own members first: a bounded read from where the request starts, then anywhere in the row.
        val value = stubFieldAfter(text.substring(at, minOf(text.length, at + SIGN_IN_FRAGMENT_CHARS * 2)), field)
            ?: slices.firstNotNullOfOrNull { stubFieldInRequest(it, field) }
        if (value != null) found[field] = value
    }
    if (found["kind"] != "agent") return null
    if (found["status"] != "pending") return null
    return found
}

/** The string value of [name] anywhere in [text], bounded by [SIGN_IN_FRAGMENT_CHARS] after its name. */
private fun stubFieldAfter(text: String, name: String): String? {
    val at = text.indexOf("\"$name\"")
    if (at < 0) return null
    return stubField(text.substring(at, minOf(text.length, at + SIGN_IN_FRAGMENT_CHARS)), name)
}

/**
 * The string value of the field [name] when it sits inside [slice]'s `connectionRequest` object, else null. A duplicate
 * the row carries outside the request (a `status` on the entry itself, a `title` on a tool row) is not the card's.
 */
private fun stubFieldInRequest(slice: String, name: String): String? {
    val request = slice.indexOf("\"connectionRequest\"")
    // The tail and the media suffix start after the request did, so they carry no such key: what they hold is read.
    if (request < 0) return stubFieldAfter(slice, name)
    val at = slice.indexOf("\"$name\"", request)
    if (at < 0) return null
    // A value must still lie inside the request, not in a member written after it.
    val open = slice.indexOf('{', request)
    if (open in 0 until at) {
        val close = closedObjectEnd(slice, open)
        if (close != null && at > close) return null
    }
    return stubField(slice.substring(at, minOf(slice.length, at + SIGN_IN_FRAGMENT_CHARS)), name)
}

/** The index of the brace that closes the object open at [start] in [text], or null when the text ends inside it. */
private fun closedObjectEnd(text: String, start: Int): Int? {
    if (start < 0 || text.getOrNull(start) != '{') return null
    val end = skipJsonContainer(text, start) ?: return null
    return end - 1
}

/** Whether [this] row holds a pending agent sign-in card, whether or not the window can keep it. */
private fun StoredRow.namesSignIn(): Boolean = signInRequest() != null

/**
 * A bounded stand-in for an oversized sign-in card's row: the card's small fields, `entryIds` cut to the ids that fit
 * [PER_MESSAGE_CHARS], and its `text`. Built rather than copied so the kept record stays small however long the list
 * the host grew is. The card is not a [Entry.isStoredStub]: its data is the card's own, and `storedChars` is never
 * written, so nothing downstream reads it as a large message.
 */
private fun StoredRow.boundedSignIn(request: Map<String, String>): Entry? {
    val fields = headFields(text)
    val seq = fields["seq"]?.toLongOrNull() ?: return null
    val slices = listOfNotNull(text, tail, mediaSuffix)
    val times = tailTimes(tail ?: text.takeLast(PAYLOAD_TAIL_CHARS))
    val ids = entryIds(slices)
    return Entry(
        id = fields["id"].orEmpty(),
        seq = seq,
        botId = fields["botId"].orEmpty(),
        rev = fields["rev"]?.toLongOrNull() ?: 0L,
        kind = fields["kind"].orEmpty(),
        turn = fields["turn"]?.toLongOrNull() ?: 0L,
        data = buildJsonObject {
            put("text", stubText(text) ?: "")
            put("connectionRequest", buildJsonObject {
                for (key in SIGN_IN_FIELDS) request[key]?.let { put(key, it) }
                put("entryIds", JsonArray(ids.map(::JsonPrimitive)))
            })
            storedThreadId()?.let { put("thread", buildJsonObject { put("id", it) }) }
        },
        createdAt = times["createdAt"] ?: 0L,
        updatedAt = times["updatedAt"] ?: 0L,
    )
}

/**
 * The route this row was stored with: the column beside it, or, for a row a unit test handed over whole with no
 * projection, the `thread.id` its own `data` holds. The same source [Entry.routingThreadId] reads.
 */
private fun StoredRow.storedThreadId(): String? {
    if (routingThread != null) return routingThread
    val whole = tail == null && chars <= PER_MESSAGE_CHARS
    val fields = completeDataFields(if (whole) text else closedPayloadSlice(text))
    val id = (fields["thread"] as? JsonObject)?.get("id") as? JsonPrimitive ?: return null
    return id.content.takeIf { id.isString && it.isNotBlank() && it.length <= MAX_ROUTING_ID_CHARS }
}

/** The card's own sentence: the `text` member of its `data`, which the host writes before the request. */
private fun stubText(text: String): String? {
    val at = text.indexOf("\"text\"")
    if (at < 0) return null
    return stubField(text.substring(at, minOf(text.length, at + SIGN_IN_FRAGMENT_CHARS)), "text")
}

/** Characters of `entryIds` an oversized card keeps: the list is only what the host resends, and Sign in never reads it. */
internal const val SIGN_IN_IDS_CHARS = 4_096

/**
 * The ids in an oversized card's `entryIds`, read from every slice the row has (head, tail, media suffix) until
 * [SIGN_IN_IDS_CHARS] is spent. The list is only what the host resends and Sign in never reads it, so what the bound
 * drops is the middle the host appends to.
 */
private fun entryIds(slices: List<String>): List<String> {
    val ids = mutableListOf<String>()
    var spent = 0
    for (source in slices) {
        val at = source.indexOf("\"entryIds\"")
        if (at < 0) continue
        val open = source.indexOf('[', at)
        if (open < 0) continue
        var i = open + 1
        while (i < source.length) {
            while (i < source.length && (source[i].isWhitespace() || source[i] == ',')) i++
            if (i >= source.length || source[i] == ']') break
            val token = readJsonString(source, i) ?: break
            if (spent + token.text.length > SIGN_IN_IDS_CHARS) break
            if (token.text !in ids) { ids += token.text; spent += token.text.length }
            i = token.next
        }
    }
    return ids
}

/**
 * A user message the host has not given to the agent yet. Production fills [resolvedStatus] from the SQL projection
 * on every row. A short row in a unit test arrives whole, with no projection, so its status is read from that payload.
 */
private fun StoredRow.isQueuedUser(): Boolean {
    if (headFields(text)["kind"] != "user") return false
    if (resolvedStatus != null) return resolvedStatus == "queued"
    return tail == null && chars <= PER_MESSAGE_CHARS && statusOf(text) == "queued"
}

/** The marker a stub kept past the window's budget edge carries, so it is not counted as the chat's oldest row. */
private const val BEYOND_WINDOW = "beyondWindow"

/** True for a stub the window admitted past its budget edge: a pending approval a reserved slice kept. */
internal val Entry.isBeyondWindow: Boolean
    get() = data[BEYOND_WINDOW]?.jsonPrimitive?.booleanOrNull == true

/** [this] stub marked as kept past the window's budget edge. The marker is never written back to SQLite. */
private fun Entry.beyondWindow(): Entry =
    if (isBeyondWindow) this else copy(data = JsonObject(data + (BEYOND_WINDOW to JsonPrimitive(true))))

/** A queued stub kept outside the transcript window. Not [BEYOND_WINDOW]: that marker is an approval and widens the read. */
private const val QUEUED_OUTSIDE_WINDOW = "queuedOutsideWindow"

/** True for a queued record [windowRows] kept after the transcript budget was spent. Never written back to SQLite. */
internal val Entry.isQueuedOutsideWindow: Boolean
    get() = data[QUEUED_OUTSIDE_WINDOW]?.jsonPrimitive?.booleanOrNull == true

/** [this] stub marked as a queue record outside the transcript window. */
private fun Entry.outsideTranscriptWindow(): Entry =
    if (isQueuedOutsideWindow) this else copy(data = JsonObject(data + (QUEUED_OUTSIDE_WINDOW to JsonPrimitive(true))))

/** A pending agent sign-in card kept outside the transcript window. Like the queue record, it does not widen the read. */
private const val SIGN_IN_OUTSIDE_WINDOW = "signInOutsideWindow"

/** True for a sign-in card [windowRows] kept after the transcript budget was spent. Never written back to SQLite. */
internal val Entry.isSignInOutsideWindow: Boolean
    get() = data[SIGN_IN_OUTSIDE_WINDOW]?.jsonPrimitive?.booleanOrNull == true

/** [this] card marked as a sign-in request outside the transcript window. */
private fun Entry.outsideSignInWindow(): Entry =
    if (isSignInOutsideWindow) this else copy(data = JsonObject(data + (SIGN_IN_OUTSIDE_WINDOW to JsonPrimitive(true))))

/** [this] row carrying [stub]'s beyond-window marker, when the stub the window built had one. */
internal fun Entry.keepingBeyondWindow(stub: Entry): Entry = if (stub.isBeyondWindow) beyondWindow() else this

/**
 * The oldest row a chat's window holds, which is where its rows stop for paging; `null` when it holds none.
 * A stub kept past the budget's edge (the approval reserve, a queued record or a sign-in card held outside the
 * transcript window) sits before the window's own rows, so it does not count: taking its `seq` as the floor would pin
 * it below every page that loads and stop older messages arriving.
 */
internal fun Iterable<Entry>.windowFloor(botId: String? = null): Long? =
    asSequence().filter { botId == null || it.botId == botId }
        .filterNot { it.isBeyondWindow || it.isQueuedOutsideWindow || it.isSignInOutsideWindow }.minOfOrNull { it.seq }

/**
 * [this] with `data.thread` carrying [thread] as its id, or without a `thread` when the check found none. The strict
 * walk decides where a row belongs: the decoder's own answer never adds a route back to a payload that had none.
 */
internal fun Entry.withCheckedThread(thread: String?): Entry {
    val current = data["thread"] as? JsonObject
    val routed = when {
        thread == null -> JsonObject(data - "thread")
        current == null -> JsonObject(data + ("thread" to buildJsonObject { put("id", thread) }))
        else -> JsonObject(data + ("thread" to JsonObject(current + ("id" to JsonPrimitive(thread)))))
    }
    return copy(data = routed)
}

/** An approval row, whose answers must not be offered from a route the strict walk did not establish. */
private val Entry.isApproval: Boolean
    get() = kind == "permission"

/**
 * The chats to preview, in order: those the reader opened ([priority]) first, then the rest.
 */
internal fun previewOrder(priority: List<String>, chats: List<String>): List<String> {
    val known = chats.toSet()
    val ordered = LinkedHashSet<String>(chats.size)
    for (id in priority) if (id in known) ordered += id
    ordered += chats
    return ordered.toList()
}

/**
 * Previews for [order]'s chats while their counted cost fits in [budget]. [read] builds one chat's rows when it is
 * asked for them, and one that does not fit is dropped at once: no preview the budget refused is held with the ones
 * it kept, so what the previews cost together stays the budget plus one chat's preview.
 */
internal fun previewsWithin(order: List<String>, budget: Long, read: (String) -> List<KeptRow>): List<Entry> {
    val kept = mutableListOf<Entry>()
    var spent = 0L
    for (chat in order) {
        val rows = read(chat)
        val cost = rows.sumOf { it.cost.toLong() }
        if (spent + cost > budget) continue
        spent += cost
        for (row in rows) kept += row.entry
    }
    return kept
}

/**
 * [head] is at most [PAYLOAD_HEAD_CHARS] of a payload, [tail] its last [PAYLOAD_TAIL_CHARS] where its times sit, and
 * [storedThread] the routing metadata kept beside the row. [fullLength] is the stored row, which is not copied.
 * [controlFlags] are the boolean control fields read from the row itself, wherever it holds them.
 */
private fun boundedEntry(
    head: String,
    tail: String,
    fullLength: Long,
    storedThread: String? = null,
    /** False when the route is unproven: the stub must not carry answers. */
    offerAnswers: Boolean = true,
    controlFlags: Map<String, Boolean> = emptyMap(),
    /** The bot that wrote the row, read from wherever the row holds it; overrides a copy from the head or tail. */
    author: String? = null,
    /** Last [STUB_MEDIA_CHARS] of an oversized row. The voice-note file is copied from here, not from the short tail. */
    mediaSuffix: String? = null,
    /** The quote the row answers, read from wherever the row holds it; kept as a bounded record like the rest. */
    replyTo: JsonObject? = null,
): Entry? {
    val fields = headFields(head)
    val seq = fields["seq"]?.toLongOrNull() ?: return null
    val times = tailTimes(tail)
    return Entry(
        id = fields["id"].orEmpty(),
        seq = seq,
        botId = fields["botId"].orEmpty(),
        rev = fields["rev"]?.toLongOrNull() ?: 0L,
        kind = fields["kind"].orEmpty(),
        turn = fields["turn"]?.toLongOrNull() ?: 0L,
        data = stubData(head, tail, fullLength, storedThread, offerAnswers, controlFlags, author, mediaSuffix, replyTo),
        createdAt = times["createdAt"] ?: 0L,
        updatedAt = times["updatedAt"] ?: 0L,
    )
}

/**
 * Fields a stub keeps from the card. The large body is replaced. `toolKind` and `title` name it.
 * `status` and `options` say whether a queued row can still be sent. They do not make an approval
 * answerable: Allow and Deny wait until the full row is read. `steering` is the boolean the host sets
 * while Send now waits on the agent. The stub keeps that boolean and not the body. Without it, Edit,
 * Send now and Remove enable as soon as the request finishes, while the agent can still accept the message.
 * `final` and `bookkeeping` say what kind of row
 * it is: [Entry.isChat] shows a reply only when it is final, and [Entry.isWorkingStep] counts a tool only when it
 * is not the bot's bookkeeping. They are read from the whole row, not only from the head or the tail, so a large
 * member written after them cannot drop them ([STUB_FLAG_KEYS]). `author` is the bot a group reply came from:
 * dropped, a large reply would name no one (or the wrong bot) in a group's chat. `call` is the call a message was
 * said in: it is a small id, and [hidingCalls] reads it to keep a call's replies out of the main chat, so a stubbed
 * reply that lost it would show there as an unrelated placeholder. Unlike `final` and `bookkeeping` it is not projected
 * from the whole row, so the id is kept only where the head or the tail holds it: a call id the row writes behind a large
 * member of its own (a long quote) is not. `files` and `voiceNote` are the player and the Download action: a long
 * caption pushes them out of the head and the 128-character tail, so they are read from the last [STUB_MEDIA_CHARS].
 * `attachments` are the user's uploads, the cards and the image viewer, and a long message pushes them out the same
 * way. `decision` marks a notice as a choice card, so a stub kept past the window is still one when its row is read
 * back. `replyTo` is the message a reply answers: the host writes it after the body, so a long reply never holds it in
 * the head or the tail, and it is rebuilt from the bounded slice the mirror projects ([stubReplyTo]). Dropped, the
 * quote line and the tap to the original message disappear from an oversized reply, which is the one thing a quote is
 * for. Their text counts in [retainedStubChars].
 */
private val STUB_KEPT_KEYS = setOf(
    "status", "steering", "options", "selected", "clientNonce", "removed", "toolKind", "title", "author", "final", "bookkeeping", "call",
    "files", "voiceNote", "attachments", "decision", "replyTo",
)

/** Copied from the long media suffix only. Everything else still comes from the head or the 128-character tail. */
private val STUB_MEDIA_KEYS = setOf("files", "voiceNote", "attachments")

/**
 * The boolean control fields a stub keeps, and the only ones it reads from the whole row ([StoredRow.controlFlags]).
 * They are written after the body, so a large `replyTo` or `files` member after them leaves them in the unread middle:
 * neither the head nor the tail holds them. [stubFlag] reads one from where the row keeps it.
 */
internal val STUB_FLAG_KEYS = listOf("final", "bookkeeping")

/** The value of a boolean field a stub keeps, read from [text] starting at its name: `"final":true`. Null when the
 *  text does not start with one of these names, or its value is not a whole boolean. */
internal fun stubFlag(text: String): Pair<String, Boolean>? {
    val name = STUB_FLAG_KEYS.firstOrNull { text.startsWith("\"$it\"") } ?: return null
    var i = name.length + 2
    while (i < text.length && text[i].isWhitespace()) i++
    if (i >= text.length || text[i] != ':') return null
    i++
    while (i < text.length && text[i].isWhitespace()) i++
    val value = when {
        text.startsWith("true", i) -> true
        text.startsWith("false", i) -> false
        else -> return null
    }
    return name to value
}

/** Characters of a payload an author's name and value use, read from where the row holds it. */
internal const val AUTHOR_FRAGMENT_CHARS = 128

/**
 * The value of the string field [name] when [text] starts at its name (`"author":"bot-b"`), else null. A fragment that
 * starts anywhere else, or a value that is not a whole string, is not the field.
 */
private fun stubField(text: String, name: String): String? {
    if (!text.startsWith("\"$name\"")) return null
    var i = name.length + 2
    while (i < text.length && text[i].isWhitespace()) i++
    if (i >= text.length || text[i] != ':') return null
    i++
    while (i < text.length && text[i].isWhitespace()) i++
    if (i >= text.length || text[i] != '"') return null
    return readJsonString(text, i)?.text
}

/** The value of a row's `author` when [text] starts at its name (`"author":"bot-b"`), else null. */
internal fun stubAuthor(text: String): String? = stubField(text, "author")

/**
 * Characters of a payload a quote's fields use. The host keeps at most 4,000 bytes of a selected part (500 of a whole
 * message); JSON escaping can make the text longer than its bytes, so 5,000 covers ordinary quotes, and a slice cut
 * inside the text still gives the id, which is written first.
 */
internal const val REPLY_TO_FRAGMENT_CHARS = 5_000

/** How much of a quoted message a stub keeps. The host keeps 500 characters, or 4,000 of a part the user selected. */
private const val REPLY_TO_TEXT_CHARS = 4_096

/** The quote's string fields a stub rebuilds: the id opens the original, the author and text stand in the quote line. */
private val REPLY_TO_KEYS = setOf("id", "author", "text", "artifact")

/**
 * The quote a row holds, rebuilt from [text] starting at its name (`"replyTo":{"id":...}`), else null. The host writes
 * `replyTo` after the body, so an oversized row never holds it whole in the head or the tail: this reads the bounded
 * slice the mirror projects from wherever the row keeps it. A slice that ends inside the quote still gives every field
 * before the cut, and the id comes first. Text is cut to [REPLY_TO_TEXT_CHARS]. A quote with no id is left out: there
 * is nothing to open, and a quote line that cannot be tapped is worse than the placeholder.
 */
internal fun stubReplyTo(text: String): JsonObject? {
    if (!text.startsWith("\"replyTo\"")) return null
    var i = "\"replyTo\"".length
    while (i < text.length && text[i].isWhitespace()) i++
    if (i >= text.length || text[i] != ':') return null
    i++
    while (i < text.length && text[i].isWhitespace()) i++
    if (i >= text.length || text[i] != '{') return null
    i++
    val found = LinkedHashMap<String, String>()
    var part = false
    while (i < text.length) {
        while (i < text.length && (text[i].isWhitespace() || text[i] == ',')) i++
        if (i >= text.length || text[i] == '}') break
        if (text[i] != '"') break
        val key = readJsonString(text, i) ?: break
        i = key.next
        while (i < text.length && text[i].isWhitespace()) i++
        if (i >= text.length || text[i] != ':') break
        i++
        while (i < text.length && text[i].isWhitespace()) i++
        if (i >= text.length) break
        when {
            text[i] == '"' -> {
                val value = readJsonString(text, i) ?: break
                i = value.next
                if (key.text in REPLY_TO_KEYS) {
                    found[key.text] = if (key.text == "text") value.text.take(REPLY_TO_TEXT_CHARS)
                    else value.text.take(MAX_ROUTING_ID_CHARS)
                }
            }
            text.startsWith("true", i) -> { if (key.text == "part") part = true; i += 4 }
            text.startsWith("false", i) -> i += 5
            text.startsWith("null", i) -> i += 4
            else -> break
        }
    }
    val id = found["id"]?.takeIf { it.isNotBlank() } ?: return null
    return buildJsonObject {
        put("id", id)
        found["author"]?.let { put("author", it) }
        found["text"]?.let { put("text", it) }
        found["artifact"]?.let { put("artifact", it) }
        if (part) put("part", true)
    }
}

/** Characters of a payload a status's name and value use, read from where the row holds it. */
internal const val STATUS_FRAGMENT_CHARS = 64

/** The value of a row's `status` when [text] starts at its name (`"status":"pending"`), else null. */
internal fun stubStatus(text: String): String? = stubField(text, "status")

/**
 * The status a whole [payload] holds, wherever it holds it. The host writes it after the card's request, so a long
 * request, or a long marker after it, leaves it in the middle neither the head nor the tail reaches. As with the author field,
 * a name only appears outside a string in a JSON payload, so the first mention is the field's. Read before the walk
 * admits the row ([StoredRow.resolvedStatus]), so a card that was already settled cannot take a still-pending card's room.
 */
internal fun statusOf(payload: String): String? {
    val at = payload.indexOf("\"status\"")
    if (at < 0) return null
    return stubStatus(payload.substring(at, minOf(payload.length, at + STATUS_FRAGMENT_CHARS)))
}

/** Characters of a payload a control field's name and value use, read from where the row holds it. */
internal const val FLAG_FRAGMENT_CHARS = 32

/** The fields that offer an answer. They stay off a stub whose route was not proven. */
private val ANSWER_KEYS = setOf("options", "selected")

/** A name copied only when the head holds it whole. The tail is not a source for it. */
private val HEAD_ONLY_KEYS = setOf("toolKind", "title")

/**
 * Characters a bounded stub counts. The sentence replaces the body. Each key in [STUB_KEPT_KEYS] that the stub still
 * holds adds the characters of its value, and a thread id does too. A key the stub dropped adds nothing. The sum is
 * those characters: string values as themselves, nested text the same way, and no extra allowance on top.
 */
internal fun retainedStubChars(entry: Entry): Int {
    val sentence = entry.storedStubSentence()?.length ?: entry.text.length
    val kept = STUB_KEPT_KEYS.sumOf { key -> entry.data[key]?.let(::retainedChars) ?: 0 }
    // A sign-in card's request is the whole reason it is kept: Sign in reads it, so it counts too.
    val request = entry.data["connectionRequest"]?.let(::retainedChars) ?: 0
    return sentence + kept + request + retainedThreadIdChars(entry.data)
}

/** Characters of a value the stub kept. A string counts as its text. Nested values count the same way, key names aside. */
private fun retainedChars(element: JsonElement): Int = when (element) {
    is JsonNull -> 0
    is JsonPrimitive -> element.content.length
    is JsonArray -> element.sumOf(::retainedChars)
    is JsonObject -> element.values.sumOf(::retainedChars)
}

/** Characters of `data.thread.id` when the stub still carries one. The key itself is not part of the sum. */
private fun retainedThreadIdChars(data: JsonObject): Int {
    val id = (data["thread"] as? JsonObject)?.get("id") as? JsonPrimitive ?: return 0
    return if (id.isString) id.content.length else 0
}

/**
 * The stub's `data`: the large text becomes [storedStubText]. Control fields that fit whole in [head] stay, and a
 * field that sits after the body is taken from [tail] when the head never finished it. A name is not. A cut-off value is left out.
 * [controlFlags] are the boolean fields read from the whole row, which stay whatever the row writes after them.
 * [mediaSuffix] is the longer end of an oversized row. Only [STUB_MEDIA_KEYS] are copied from it. The short tail
 * still supplies every other field it holds whole.
 */
private fun stubData(head: String, tail: String, fullLength: Long, thread: String?, offerAnswers: Boolean,
    controlFlags: Map<String, Boolean>, author: String? = null, mediaSuffix: String? = null,
    replyTo: JsonObject? = null): JsonObject {
    // `author` is left to the row's projection (the mirror's query): a head or a tail
    // cannot tell the row's own name from the one inside its `replyTo`, and a user's message carries only the quote's.
    // `replyTo` is left to [stubReplyTo] the same way: a head copy would keep whatever length the slice holds and could
    // keep a quote with no id, which the bounded rebuild leaves out.
    val copyable = STUB_KEPT_KEYS - "author" - "replyTo"
    val fromHead = if (offerAnswers) copyable else copyable - ANSWER_KEYS
    // Answers sit with the card's fields. A value that only finishes in the tail is not copied: an unproven route's
    // options often land there, and offering them would answer under a thread nothing checked.
    val fromTail = copyable - ANSWER_KEYS - HEAD_ONLY_KEYS
    val kept = LinkedHashMap<String, JsonElement>()
    for ((key, value) in completeDataFields(head)) if (key in fromHead) kept[key] = value
    for ((key, value) in trailingDataFields(tail)) if (key in fromTail && key !in kept) kept[key] = value
    // The longer suffix is only for the player, Download, and the user's attachments. A status the short tail cannot see stays unseen.
    val suffix = mediaSuffix
    if (suffix != null) {
        for ((key, value) in trailingDataFields(suffix)) {
            if (key in STUB_MEDIA_KEYS && key in fromTail && key !in kept) kept[key] = value
        }
    }
    for ((key, flag) in controlFlags) if (key in STUB_KEPT_KEYS) kept[key] = JsonPrimitive(flag)
    // Who wrote the row is read from wherever it sits (see [stubAuthor]): the host writes it after the body, and a
    // quoted reply's own `author` follows it, so neither the head nor the tail can be trusted to hold it. This is the
    // only source for it: a name found inside `replyTo` is the quoted bot's.
    author?.let { kept["author"] = JsonPrimitive(it) }
    // The quote is written after the body too, so it comes from its own projection wherever the row keeps it. It is
    // rebuilt bounded: the quote line and its tap open the original, and neither is reachable once the stub drops it.
    replyTo?.let { kept["replyTo"] = it }
    // A compaction notice stays out of the chat while `compaction` is present (Entry.isChat). The summary is what
    // pushed the row past [PER_MESSAGE_CHARS], and [completeDataFields] drops that unfinished value, so the stub keeps
    // an empty object. The summary text is not copied, and an empty object adds nothing to [retainedStubChars].
    if (sliceHasCompactionKey(head) || sliceHasCompactionKey(tail)) kept["compaction"] = buildJsonObject { }
    return buildJsonObject {
        for ((key, value) in kept) put(key, value)
        put("text", storedStubText(fullLength))
        put("storedChars", fullLength)
        put("storedOnly", true)
        // What a thread put in its bot's chat must stay there even when its row cannot be read: the warning card
        // belongs in the affected thread, not only in the owner's main chat.
        thread?.let { put("thread", buildJsonObject { put("id", it) }) }
    }
}

/** Whether [slice] holds a `compaction` key (`"compaction":`), not the letters inside a string or `compactionTokens`. */
private fun sliceHasCompactionKey(slice: String): Boolean {
    var from = 0
    val name = "\"compaction\""
    while (from < slice.length) {
        val at = slice.indexOf(name, from)
        if (at < 0) return false
        var i = at + name.length
        while (i < slice.length && slice[i].isWhitespace()) i++
        if (i < slice.length && slice[i] == ':') return true
        from = at + 1
    }
    return false
}

/**
 * Control fields that sit after a large body, read from the end of [tail] back to the first value it does not finish.
 * The times follow `data`, so the walk starts at the brace that closes `data` and never treats a time as a data field.
 */
private fun trailingDataFields(tail: String): Map<String, JsonElement> {
    val marker = tail.lastIndexOf("\"createdAt\":")
    if (marker < 0) return emptyMap()
    var i = marker
    while (i > 0 && tail[i - 1].isWhitespace()) i--
    if (i > 0 && tail[i - 1] == ',') i--
    while (i > 0 && tail[i - 1].isWhitespace()) i--
    if (i == 0 || tail[i - 1] != '}') return emptyMap()
    val found = LinkedHashMap<String, JsonElement>()
    var pos = i - 2
    while (pos >= 0) {
        while (pos >= 0 && tail[pos].isWhitespace()) pos--
        if (pos < 0) break
        val valueEnd = pos
        val valueStart = startOfValueBackward(tail, valueEnd) ?: break
        pos = valueStart - 1
        while (pos >= 0 && tail[pos].isWhitespace()) pos--
        if (pos < 0 || tail[pos] != ':') break
        pos--
        while (pos >= 0 && tail[pos].isWhitespace()) pos--
        if (pos < 0 || tail[pos] != '"') break
        val keyStart = startOfStringBackward(tail, pos) ?: break
        val key = try {
            (WireJson.parseToJsonElement(tail.substring(keyStart, pos + 1)) as? JsonPrimitive)?.contentOrNull
        } catch (_: Exception) {
            null
        } ?: break
        val element = try {
            WireJson.parseToJsonElement(tail.substring(valueStart, valueEnd + 1))
        } catch (_: Exception) {
            break
        }
        if (key in STUB_KEPT_KEYS) found[key] = element
        pos = keyStart - 1
        while (pos >= 0 && tail[pos].isWhitespace()) pos--
        if (pos < 0 || tail[pos] == '{') break
        if (tail[pos] != ',') break
        pos--
    }
    return found
}

/** The index of the value that ends at [end], or null when [text] does not hold that value whole. */
private fun startOfValueBackward(text: String, end: Int): Int? {
    if (end < 0 || end >= text.length) return null
    return when (text[end]) {
        '"' -> startOfStringBackward(text, end)
        '}', ']' -> startOfContainerBackward(text, end)
        else -> {
            var i = end
            while (i >= 0 && text[i] != ',' && text[i] != '{' && text[i] != '[' && text[i] != ':' && !text[i].isWhitespace()) i--
            if (i == end) null else i + 1
        }
    }
}

/** The opening quote of the string whose closing quote is at [endQuote]. An escaped quote stays inside the string. */
private fun startOfStringBackward(text: String, endQuote: Int): Int? {
    var i = endQuote - 1
    while (i >= 0) {
        if (text[i] == '"') {
            var slashes = 0
            var j = i - 1
            while (j >= 0 && text[j] == '\\') {
                slashes++
                j--
            }
            if (slashes % 2 == 0) return i
        }
        i--
    }
    return null
}

/** The opening brace or bracket of the container that ends at [end], or null when [text] starts inside it. */
private fun startOfContainerBackward(text: String, end: Int): Int? {
    if (text.getOrNull(end) != '}' && text.getOrNull(end) != ']') return null
    var depth = 0
    var i = end
    while (i >= 0) {
        when (text[i]) {
            '"' -> {
                i = startOfStringBackward(text, i)?.minus(1) ?: return null
                continue
            }
            '}', ']' -> depth++
            '{', '[' -> {
                depth--
                if (depth == 0) return i
            }
        }
        i--
    }
    return null
}

/** The times a payload's last [PAYLOAD_TAIL_CHARS] hold, written after its body. Each is taken from its last mention. */
private fun tailTimes(tail: String): Map<String, Long> {
    val times = HashMap<String, Long>()
    for (key in listOf("createdAt", "updatedAt")) {
        val at = tail.lastIndexOf("\"$key\":")
        if (at < 0) continue
        val start = at + key.length + 3
        var end = start
        while (end < tail.length && tail[end].isDigit()) end++
        if (end > start) tail.substring(start, end).toLongOrNull()?.let { times[key] = it }
    }
    return times
}

/** Id stored in place of a large body. Not a sentence, and not written back to SQLite. */
internal const val STORED_STUB_ID = "stored-stub"

/** Catalog key for the sentence a stub shows. `{count}` is the stored row's length. */
internal const val STORED_STUB_CAPTION = "Large message kept in storage ({count} characters)."

/** The id a stub stores. [fullLength] is kept beside it as `storedChars`, not inside the text. */
internal fun storedStubText(fullLength: Long) = STORED_STUB_ID.also { check(fullLength >= 0) }

/**
 * The English sentence a stub stands in for, or null when [this] does not carry the id and a count.
 * The budget counts this sentence. The screen translates [STORED_STUB_CAPTION] instead of storing it.
 */
internal fun Entry.storedStubSentence(): String? {
    if (text != STORED_STUB_ID) return null
    val count = (data["storedChars"] as? JsonPrimitive)?.longOrNull ?: return null
    return "Large message kept in storage ($count characters)."
}

/** True only for a row this process built instead of decoding. Never written back to SQLite. */
internal val Entry.isStoredStub: Boolean
    get() = data["storedOnly"]?.jsonPrimitive?.booleanOrNull == true

/** The length of the stored row a stub stands in for (`storedChars`); null for a row that is not a stub. */
internal val Entry.storedChars: Long?
    get() = (data["storedChars"] as? JsonPrimitive)?.longOrNull

/**
 * An approval the chat kept as a stub. Status and options are copied onto it when they fit in the head. A pending card
 * is still read whole (`MirrorDatabase.answerable`) when that row fits the window budget.
 */
internal val Entry.isApprovalStub: Boolean
    get() = isStoredStub && kind == "permission"

/** A routing id is a small identifier, not a message body. Larger ids are malformed and never stored or queried. */
internal const val MAX_ROUTING_ID_CHARS = 1_024

/** The thread this entry belongs to (`data.thread.id`), stored beside its payload so routing never depends on field order. */
internal fun Entry.routingThreadId(): String? =
    ((data["thread"] as? JsonObject)?.get("id") as? JsonPrimitive)
        ?.takeIf { it.isString }?.content?.takeIf { it.isNotBlank() && it.length <= MAX_ROUTING_ID_CHARS }

/** An approval stub whose stored row could not be read: it stays on screen, and says so, instead of looking answerable. */
internal val Entry.approvalReadFailed: Boolean
    get() = data[APPROVAL_READ_FAILED]?.jsonPrimitive?.booleanOrNull == true

/** [this] approval stub marked with a read failure, keeping its stored text; the marker is never written back. */
internal fun Entry.withApprovalReadFailure(): Entry =
    if (approvalReadFailed) this else copy(data = JsonObject(data + (APPROVAL_READ_FAILED to JsonPrimitive(true))))

private const val APPROVAL_READ_FAILED = "approvalReadFailed"

/**
 * Text to show for one decoded payload: the message, a tool row's output, the request a permission row asks, a plan's
 * steps, or the patches a row made. A patch-only row would otherwise open an empty sheet, and so would a permission row
 * (its request sits in `command` and `detail`, not its text) and a plan longer than [PER_MESSAGE_CHARS] (its steps sit in
 * `data.entries[].content`).
 */
internal fun Entry.storedDisplayText(): String {
    if (text.isNotBlank()) return text
    fun field(key: String) = (data[key] as? JsonPrimitive)?.contentOrNull
    val output = field("output")?.takeIf { it.isNotBlank() }
    val request = listOfNotNull(field("command")?.takeIf { it.isNotBlank() }, field("detail")?.takeIf { it.isNotBlank() })
        .joinToString("\n\n").takeIf { it.isNotEmpty() }
    val steps = (data["entries"] as? JsonArray).orEmpty().mapNotNull { (it as? JsonObject)?.text("content") }
        .filter { it.isNotBlank() }.joinToString("\n").takeIf { it.isNotEmpty() }
    val patches = (data["diffs"] as? JsonArray).orEmpty().mapNotNull { it as? JsonObject }.mapNotNull(::patchText)
    val body = listOfNotNull(output, request, steps, patches.joinToString("\n\n").takeIf { it.isNotEmpty() })
        .joinToString("\n\n")
    return body.ifEmpty { field("title").orEmpty() }
}

/** One stored file change, its path over its patch. Null for a diff that carries no lines this sheet can show. */
private fun patchText(diff: JsonObject): String? {
    val patch = (diff["patch"] as? JsonPrimitive)?.contentOrNull?.takeIf { it.isNotBlank() } ?: return null
    val path = (diff["path"] as? JsonPrimitive)?.contentOrNull?.takeIf { it.isNotBlank() } ?: return patch
    return "$path\n$patch"
}

/** Top-level JSON fields that [head] holds in full. A value cut off at the end is left out. */
private fun headFields(head: String): Map<String, String> {
    val fields = LinkedHashMap<String, String>()
    var i = 0
    while (i < head.length && head[i].isWhitespace()) i++
    if (i >= head.length || head[i] != '{') return fields
    i++
    while (i < head.length) {
        while (i < head.length && (head[i].isWhitespace() || head[i] == ',')) i++
        if (i >= head.length || head[i] == '}') break
        if (head[i] != '"') break
        val key = readJsonString(head, i) ?: return fields
        i = key.next
        while (i < head.length && head[i].isWhitespace()) i++
        if (i >= head.length || head[i] != ':') return fields
        i++
        while (i < head.length && head[i].isWhitespace()) i++
        if (i >= head.length) return fields
        when (head[i]) {
            '"' -> {
                val value = readJsonString(head, i) ?: return fields
                fields[key.text] = value.text
                i = value.next
            }
            '{', '[' -> {
                val end = skipJsonContainer(head, i) ?: return fields
                i = end
            }
            else -> {
                val start = i
                while (i < head.length && head[i] != ',' && head[i] != '}' && !head[i].isWhitespace()) i++
                if (i == start) return fields
                fields[key.text] = head.substring(start, i)
            }
        }
    }
    return fields
}
