package com.codync.android

import java.io.IOException
import java.util.UUID
import com.codync.android.core.*
import kotlinx.coroutines.*
import kotlinx.coroutines.flow.*
import kotlinx.serialization.json.*

// Conversations: opening a bot, history, sending and its retries.

/** Opens a chat on this computer (the account closes any other computer's) or, with null, closes it. */
fun AppStore.openBot(id: String?) {
    if (id == null && state.value.selectedBot == null) return
    // Leaving a chat drops the call "Talk to Codync" asked for there, waiting or not (iOS `cancelVoiceCallRequest`).
    val leaving = id != state.value.selectedBot
    if (leaving) callWait?.cancel()
    if (id != null) residents.touch(id)
    // The chat left gives its extra rows back, so it pages its earlier ones again if opened later — unless a thread
    // still holds it, in which case its window has to stay until that thread closes.
    if (leaving) {
        val stillHeld = residents.full(id)
        state.value.selectedBot?.takeIf { it !in stillHeld }?.let(::reclaimChat)
        // A request belongs to the visit that opened the chat. Reopening the same bot and task makes an equal pair,
        // so its generation is what tells an older paging action not to clear it.
        if (state.value.cardRequest != null) cardRequestEpoch.incrementAndGet()
    }
    mutableState.update { it.copy(selectedBot = id, backTo = if (leaving) it.backFrom(id) else it.backTo, trace = false, callRequest = it.callRequest.takeUnless { leaving },
        detailsRequest = it.detailsRequest.takeUnless { leaving }, cardRequest = it.cardRequest.takeUnless { leaving }) }
    if (id != null) { opened(this); acknowledgeVisible() }
    // The open chat swaps its preview for its window.
    if (leaving) contextScope.launch { refresh() }
}
/** Where back goes from [id] opened over the chat now open: that chat for a conversation between bots, else the list. */
private fun AppState.backFrom(id: String?): String? =
    if (bots.none { it.id == id && it.conversation != null }) null
    else if (bots.any { it.id == selectedBot && it.conversation != null }) backTo else selectedBot

/**
 * [botId]'s window went back to its preview: it has no open chat and no thread holding it. Its paging state goes with
 * it, so reopening the chat starts from the newest rows again instead of trusting a Complete/MemoryFull stop that no
 * longer describes the rows this app holds.
 */
internal fun AppStore.reclaimChat(botId: String) {
    // Change the owner before dropping its rows: a page loaded for this visit must not write a stop back afterward.
    historyEpochs.compute(botId) { _, epoch -> (epoch ?: 0L) + 1L }
    windows.remove(botId)
    mutableState.update { it.copy(historyEnd = it.historyEnd - botId) }
}

/** [botId]'s paging owner now. A page carries it so a later visit can tell that page is stale. */
private fun AppStore.historyEpoch(botId: String): Long = historyEpochs[botId] ?: 0L

private fun AppStore.ownsHistory(botId: String, epoch: Long): Boolean = historyEpoch(botId) == epoch

/** Commits [end] for [botId] only if the visit that loaded the page still owns it. */
private suspend fun AppStore.commitHistoryEnd(botId: String, epoch: Long, end: HistoryEnd) {
    runBeforeHistoryCommit(botId)
    if (!ownsHistory(botId, epoch)) return
    mutableState.update { it.copy(historyEnd = it.historyEnd + (botId to end)) }
}

fun AppStore.showTrace(show: Boolean) { mutableState.update { it.copy(trace = show) } }

/**
 * The stored-message read one sheet owns: [open] reads a row and takes over from any read still in flight, so a second
 * tap wins and a slow row cannot land after a newer one; [dismiss] drops what is shown, and [close] drops the read for
 * good when the chat that hosts the sheet goes away. A cancelled read says nothing, and a row that cannot be read goes
 * to the error callback instead of being shown.
 */
internal class StoredMessageReader(
    private val scope: CoroutineScope,
    private val read: suspend (Entry) -> String,
    private val onError: (Exception) -> Unit,
) {
    private val shown = MutableStateFlow<String?>(null)

    /** The message the sheet is showing, or null while the sheet is closed. */
    val text: StateFlow<String?> = shown.asStateFlow()
    private var reading: Job? = null
    /** Bumped when a newer open, a dismiss, or a close takes over, so a late result cannot land or report. */
    private var generation = 0

    /** Opens [entry] in the sheet: whatever was shown closes at once and only the newest read can land. */
    fun open(entry: Entry): Job {
        val ticket = ++generation
        reading?.cancel()
        shown.value = null
        val job = scope.launch(start = CoroutineStart.LAZY) {
            try {
                val message = withContext(Dispatchers.IO) { read(entry) }
                if (ticket != generation) throw CancellationException()
                ensureActive()
                shown.value = message
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (error: Exception) {
                if (ticket == generation && isActive) onError(error)
            }
        }
        reading = job
        job.start()
        return job
    }

    /** Closes the sheet, dropping any read still feeding it so a late result cannot open it again. */
    fun dismiss() {
        generation++
        reading?.cancel()
        reading = null
        shown.value = null
    }

    /** Drops the read for good: the chat that owns the sheet is going away. */
    fun close() = dismiss()
}

/** The stored-message reader a chat's sheet owns; the read lives on the store's scope, so [AppStore.retire] ends it. */
internal fun AppStore.storedMessageReader(): StoredMessageReader =
    StoredMessageReader(contextScope, { entry -> storedMessageText(entry) }, { error -> showError(error) })

/**
 * The text of one stored row, for the sheet its stub opens. Call off the main thread. Does not change the
 * resident snapshot. Throws when the row is gone or can't be read, so the tap says so instead of doing nothing.
 * Reads only the row's first [PER_MESSAGE_CHARS] characters (`storedSlice`), so opening a message larger than the
 * sheet shows costs that bound, not the whole row. A whole approval is read by [answerableRows] through
 * `storedPayload`, not here.
 */
internal fun AppStore.storedMessageText(entry: Entry): String {
    val slice = try {
        database?.storedSlice(entry.botId, entry.id)
    } catch (error: CancellationException) {
        throw error
    } catch (error: Exception) {
        reportStoredReadFailure(entry.id, StoredReadFailure.Open)
        throw IOException("Couldn't open the stored message.", error)
    } ?: run {
        reportStoredReadFailure(entry.id, StoredReadFailure.Missing)
        throw IOException("That message is no longer on this phone.")
    }
    return storedTextOfPayload(slice.payload, entry.id, slice.complete)
}

/**
 * The text a stored row's payload shows in that sheet. A [payload] the read cut short is closed at its last whole field
 * ([closedPayloadSlice]) and ends with [STORED_CUT_MARK], so a message longer than the sheet reads says so instead of
 * passing its front off as the whole row. Only a cut payload is read that way: one that is the whole row and does not
 * decode is reported as unreadable, not as a truncation of itself. Throws when the payload cannot be read or has no
 * text, the same failures [AppStore.storedMessageText] reports.
 */
internal fun storedTextOfPayload(payload: String, rowId: String, complete: Boolean): String {
    val text = try {
        storedDisplayOf(payload, complete)
    } catch (error: CancellationException) {
        throw error
    } catch (error: Exception) {
        reportStoredReadFailure(rowId, StoredReadFailure.Unreadable)
        throw IOException("Couldn't read the stored message.", error)
    }
    if (text.isBlank()) {
        reportStoredReadFailure(rowId, StoredReadFailure.Blank)
        throw IOException("That message has no text on this phone.")
    }
    ReadFailureReports.clear(rowId)
    return text
}

/** [payload]'s display text, or the part of it a bounded read kept. A whole row that does not decode is a failure. */
private fun storedDisplayOf(payload: String, complete: Boolean): String = try {
    WireJson.decodeFromString<Entry>(payload).storedDisplayText()
} catch (error: CancellationException) {
    throw error
} catch (error: Exception) {
    if (complete) throw error
    val kept = WireJson.decodeFromString<Entry>(closedPayloadSlice(payload)).storedDisplayText()
    if (kept.isBlank()) kept else kept + STORED_CUT_MARK
}

/** Ends the sheet's text when the stored row is longer than the part of it the sheet reads. */
internal const val STORED_CUT_MARK = "…"

/** One event per row per failure. A later successful read of [rowId] allows a new one. */
private fun reportStoredReadFailure(rowId: String, reason: StoredReadFailure) {
    if (ReadFailureReports.once(rowId, reason.wire)) Analytics.capture(AnalyticsEvent.StoredMessageReadFailed(reason))
}

/**
 * Starts a call in [botId]'s open chat once this computer is connected (iOS `requestVoiceCall`); the chat takes it
 * (`takeCallRequest`). A computer that can't be reached is an error instead.
 */
fun AppStore.requestCall(botId: String) {
    callWait?.cancel()
    callWait = contextScope.launch {
        val connected = withTimeoutOrNull(20_000) { state.first { it.actualConnection is LinkState.Ready } }
        if (connected == null) showError(IOException("Can't reach the computer. Check that it's on, then try again."))
        else mutableState.update { it.copy(callRequest = botId) }
    }
}

/** Opens [botId]'s chat with its details over it, on [tab]; the chat takes the request (`takeDetailsRequest`). */
internal fun AppStore.openDetails(botId: String, tab: DetailsTab = DetailsTab.Details) {
    openBot(botId)
    mutableState.update { it.copy(detailsRequest = botId to tab) }
}

/** Once: what [botId]'s details were asked to open on, or null when they weren't. */
internal fun AppStore.takeDetailsRequest(botId: String): DetailsRequest? {
    val (asked, tab) = state.value.detailsRequest ?: return null
    if (asked != botId) return null
    mutableState.update { it.copy(detailsRequest = null) }
    return DetailsRequest(tab)
}

/** Opens [botId]'s chat at the card its [task] waits on (iOS `requestCard`); the chat takes the request (`takeCardRequest`). */
internal fun AppStore.openCard(botId: String, task: WorkTask) {
    openBot(botId)
    cardRequestEpoch.incrementAndGet()
    mutableState.update { it.copy(cardRequest = botId to task) }
}

/** Once, counting whether the chat [found] the card. */
internal fun AppStore.takeCardRequest(botId: String, found: Boolean): Boolean {
    if (state.value.cardRequest?.first != botId) return false
    cardRequestEpoch.incrementAndGet()
    mutableState.update { it.copy(cardRequest = null) }
    Analytics.capture(AnalyticsEvent.NeedsYouOpened(if (found) NeedsYouTarget.Card else NeedsYouTarget.NoCard))
    return true
}

/**
 * Pages [botId]'s open chat back for the card its [task] waits on while the rows loaded don't hold it (iOS
 * `card(for:in:)`); the chat takes the request once it holds the card. One it can't find drops the request, and the
 * chat stays where it was.
 */
internal fun AppStore.pageToCard(botId: String, task: WorkTask) = action(historyKey(botId)) {
    val owner = historyEpoch(botId)
    val request = cardRequestEpoch.get()
    val found = { pendingCard(state.value.entries.filter { it.botId == botId }, task) != null }
    try {
        // None named (nothing waits in the chat, or an older host): no earlier page holds it.
        pageUntil(found, more = { task.card != null && ownsHistory(botId, owner) && state.value.selectedBot == botId && botId !in state.value.historyEnd }) {
            pageHistory(botId, owner)
        }
    } finally {
        // Equal card requests exist across visits; only the generation that started this page may clear one.
        if (!found() && cardRequestEpoch.get() == request && state.value.cardRequest == (botId to task)) takeCardRequest(botId, found = false)
    }
}

/**
 * Keeps [botId]'s chat in memory while one of its threads is open outside it, for what the thread put there, and pages
 * it back for the card [task] waits on (null: none) while the rows loaded don't hold it (desktop `cardOf`, iOS
 * `card(for:in:)`).
 */
internal fun AppStore.holdChat(botId: String, task: WorkTask?) = action(historyKey(botId)) {
    val owner = historyEpoch(botId)
    residents.touch(botId)
    refresh()
    if (task?.card == null) return@action
    val found = { pendingCard(state.value.entries.filter { it.botId == botId }, task) != null }
    pageUntil(found, more = { ownsHistory(botId, owner) && botId !in state.value.historyEnd }) {
        pageHistory(botId, owner)
    }
}

/** How many older pages opening a task's card loads to find it, like the iPhone. */
private const val CARD_PAGES = 5

/** Pages back ([page]) until [found], while [more] can come, [CARD_PAGES] pages at most. */
internal suspend fun pageUntil(found: () -> Boolean, more: () -> Boolean, page: suspend () -> Unit) {
    repeat(CARD_PAGES) {
        if (found() || !more()) return
        page()
    }
}

/** Once: a chat that already has a call takes it too, so it can't start one later. */
fun AppStore.takeCallRequest(botId: String): Boolean {
    if (state.value.callRequest != botId) return false
    mutableState.update { it.copy(callRequest = null) }
    return true
}

/** The chat being read (iOS `ReadingConversation`): the open one, still on screen under Full conversation. */
internal val AppState.readingChats: List<String> get() = listOfNotNull(selectedBot)

/** What is read now: the open chat, and the threads a thread chat on screen shows (their thread bots' ids, which
 *  `markRead` takes to mark a thread seen); one in a hidden tab isn't. */
internal val AppStore.reading: List<String> get() = readingNow(state.value, threadViews)

internal fun readingNow(state: AppState, views: ThreadViews): List<String> = state.readingChats + views.onScreen

/** The threads among [chats] a thread chat on screen shows: these are seen as they're read. */
internal fun threadsSeen(chats: List<String>, views: ThreadViews): List<String> = chats.filter { it in views.onScreen }

/** The chats events make unread while they're on screen: a message in one, or its bot counting unread messages. A
 *  thread on screen likewise: a message in it, or its row turning white or red (it said something, it ended); amber
 *  waits for the answer. */
internal fun readAfter(events: List<MirrorEvent>, chats: List<String>): List<String> = chats.filter { chat ->
    events.any { event ->
        when (event) {
            is MirrorEvent.EntryChanged -> event.entry.isChat && event.entry.botId == chat
            is MirrorEvent.ThreadEntryChanged -> event.entry.isChat && event.thread == chat
            is MirrorEvent.BotChanged -> event.bot.id == chat && event.bot.unseen > 0 ||
                event.bot.work.any { it.thread == chat && it.dot?.clearsOnOpen == true }
            else -> false
        }
    }
}

/** [bots] with the rows of the [seen] threads without their white or red dot; an amber one stays until answered. */
internal fun withSeenThreads(bots: List<Bot>, seen: Set<String>): List<Bot> {
    if (seen.isEmpty()) return bots
    // A task without a thread is never seen: `null in seen` throws on the ConcurrentHashMap key set AppStore keeps.
    fun cleared(task: WorkTask) = task.thread?.let { it in seen } == true && task.dot?.clearsOnOpen == true
    return bots.map { bot ->
        if (bot.work.none(::cleared)) bot else bot.copy(work = bot.work.map { if (cleared(it)) it.copy(dot = null) else it })
    }
}

/** The chats whose alert (`alerts`: bot, or a thread, → the alert's kind) events have dealt with, here or on another
 *  device: a reply once nothing is unread, a question once the bot (or a thread of its) no longer waits. A failure
 *  never counted unread, so a chat's stays. A thread's alert goes with its row's dot: once seen (on any device), and a
 *  question once its card is answered. */
internal fun readChats(events: List<MirrorEvent>, alerts: Map<String, String>): List<String> {
    val bots = events.filterIsInstance<MirrorEvent.BotChanged>().associateBy { it.bot.id }.values.map { it.bot }
    val chats = bots.filter { bot ->
        bot.unread == 0 && when (alerts[bot.id]) {
            "done" -> true
            // A thread's question waits outside the chat.
            "needsInput" -> "needsYou" !in setOf(bot.status, bot.outsideStatus)
            else -> false
        }
    }.map { it.id }
    val threads = bots.flatMap { it.work }.filter { task ->
        val thread = task.thread ?: return@filter false
        when (alerts[thread]) {
            "needsInput" -> task.dot != NotificationDot.NeedsYou
            null -> false
            else -> task.dot == null
        }
    }.mapNotNull { it.thread }
    return chats + threads
}

/** Marks the chats on screen read (`chats`: only these), and the threads on screen seen: a thread's white or red dot
 *  goes here at once, as the host clears it on every device. The host ignores it when nothing there is new. */
internal fun AppStore.acknowledgeVisible(chats: List<String> = reading) {
    if (!foreground || channel?.state?.value !is LinkState.Ready) return
    for (chat in chats) action("read:" + chat) { channel?.call("markRead", body("botId" to chat)) }
    val threads = threadsSeen(chats, threadViews)
    if (threads.isEmpty()) return
    seenThreads += threads
    mutableState.update { it.copy(bots = withSeenThreads(it.bots, seenThreads)) }
}

/** The bots [events] changed have the host's word on their threads again: what was seen here no longer lies over them. */
internal fun AppStore.forgetSeenThreads(events: List<MirrorEvent>) {
    for (event in events) if (event is MirrorEvent.BotChanged) event.bot.work.mapNotNull { it.thread }.forEach(seenThreads::remove)
}

/** The entries of a host reply (`callEntries`). */
internal fun entriesOf(response: JsonElement): List<Entry> =
    response.jsonObject["entries"]?.jsonArray?.map { Entry.decode(it.jsonObject) }.orEmpty()

/** What a voice call carried (iOS `BotStore.callEntries`): the chat this phone holds may not reach back to it. */
internal suspend fun AppStore.callEntries(botId: String, call: String): List<Entry> =
    entriesOf(hostCall("callEntries", buildJsonObject { put("botId", botId); put("callId", call) }, 20_000))

/** Pages the open chat's earlier rows. [failed] hears when that page didn't load (its error shows as usual). */
fun AppStore.loadHistory(failed: () -> Unit = {}) {
    val id = state.value.selectedBot ?: return
    val owner = historyEpoch(id)
    val started = action(historyKey(id)) {
        try { pageHistory(id, owner) }
        catch (error: CancellationException) { throw error }
        catch (error: Exception) { failed(); throw error }
    }
    if (!started) failed()
}

private suspend fun AppStore.pageHistory(id: String, owner: Long) {
    // beforeSeq is the open window's oldest row, not the preview from before this chat was resident. When that
    // read already reached further back, stop; the screen asks again only while its earlier row is still showing.
    val last = published
    if (last == null || id !in last.full || last.limit(id) != residency().limit(id)) {
        val loadedFrom = floors[id]
        refresh()
        if (floors[id] != loadedFrom || !ownsHistory(id, owner)) return
    }
    // The oldest row SQLite handed the window, counting rows a queued removal hides from the screen.
    val before = floors[id] ?: Long.MAX_VALUE
    // Older rows the phone already stored come from SQLite before the computer is asked for a page of them.
    val stored = withContext(Dispatchers.IO) { requireNotNull(database).hasOlder(id, before) }
    if (!ownsHistory(id, owner)) return
    if (!stored && !fetchHistoryPage(id, before, owner)) return
    if (!ownsHistory(id, owner)) return
    // The older rows are on the phone now. The window grows over them whatever they hold, so a page of only tool or
    // thought rows moves the chat too. A chat held only by a thread keeps this window until that last view closes
    // ([closeThread] reclaims the window and its paging stop then).
    windows[id] = residency().widened(id)
    refresh()
    if (!ownsHistory(id, owner)) return
    // The window grew and the same rows came back: this chat's memory budget is spent.
    if (floors[id] == before) commitHistoryEnd(id, owner, HistoryEnd.MemoryFull)
}

/** Stores the computer's page of [id]'s rows older than [before]. Whether it held any. */
private suspend fun AppStore.fetchHistoryPage(id: String, before: Long, owner: Long): Boolean {
    val mirror = requireNotNull(database)
    if (withContext(Dispatchers.IO) { mirror.historyComplete(id) }) {
        commitHistoryEnd(id, owner, HistoryEnd.Complete)
        return false
    }
    val response = ready().call("history", buildJsonObject { put("botId", id); put("beforeSeq", before); put("limit", 100) })
    val entries = response.jsonObject.getValue("entries").jsonArray.map { Entry.decode(it.jsonObject) }
    withContext(Dispatchers.IO) {
        mirror.receive(entries)
        if (entries.size < 100) mirror.finishHistory(id)
    }
    // The reader may have gone to another chat while the computer answered: its rows are kept, but nothing here is theirs now.
    if (entries.size < 100 && state.value.selectedBot == id) commitHistoryEnd(id, owner, HistoryEnd.Complete)
    return entries.isNotEmpty()
}

/** The earlier row pages only once it is actually on screen, and only when that page would move the chat. */
internal fun pageEarlier(
    settled: Boolean, visible: Boolean, loading: Boolean, shown: Int, floor: Long, askedShown: Int, askedFloor: Long,
): Boolean = settled && visible && !loading && (shown > askedShown || floor < askedFloor)

/**
 * When the open chat's earlier-messages row asks for a page, during one visit ([pageEarlier]). A page that failed is
 * asked for again once the row comes back on screen (the iPhone's `onAppear`), never in a loop while the computer is out of reach.
 */
internal class EarlierPaging {
    private var askedShown = -1
    private var askedFloor = Long.MAX_VALUE
    private var lastFailed = false

    /** Whether to page now. Asking remembers [shown] and [floor], so the next page waits until this one moved them. */
    fun ask(settled: Boolean, visible: Boolean, loading: Boolean, shown: Int, floor: Long): Boolean {
        if (!visible) left()
        if (!pageEarlier(settled, visible, loading, shown, floor, askedShown, askedFloor)) return false
        askedShown = shown; askedFloor = floor; lastFailed = false
        return true
    }

    /** The page asked for last didn't load. */
    fun failed() { lastFailed = true }

    /** The row is off screen, or the list dropped it before it could see that: after a failure, it may ask again when it shows anew. */
    fun left() {
        if (lastFailed) { lastFailed = false; askedShown = -1; askedFloor = Long.MAX_VALUE }
    }
}

/** One history load per chat at a time, so a chat still loading doesn't make the one opened next wait. */
internal fun historyKey(botId: String) = "history:$botId"

fun AppStore.retry(send: PendingSend) = action("send:" + send.nonce) { deliver(send.copy(status = SendStatus.Sending, error = null)) }
fun AppStore.discard(send: PendingSend) = action("discard:" + send.nonce) {
    require(send.status == SendStatus.Failed) { "Cancel a queued message before discarding it." }
    withContext(Dispatchers.IO) { requireNotNull(database).discard(send.nonce) }
    refresh()
}
fun AppStore.cancelQueued(send: PendingSend) = action("cancel:" + send.nonce) {
    if (discardsOnPhone(state.value.computer.cloud, send.status)) {
        withContext(Dispatchers.IO) { requireNotNull(database).discard(send.nonce) }
        refresh()
        return@action
    }
    val active = requireNotNull(channel) { "Reconnect to the relay to cancel this message." }
    when (active.cancelQueued(send.nonce)) {
        "cancelled" -> { withContext(Dispatchers.IO) { requireNotNull(database).discard(send.nonce) }; refresh() }
        "delivering" -> savePending(send.copy(status = SendStatus.Delivering))
        else -> throw IOException("Couldn't take the message back. It may have been delivered already.")
    }
}

/** Sends [text] to chat [botId] outside its message box: a choice card's own answer, or what was said on voice [call]. */
fun AppStore.sendText(botId: String, text: String, call: String? = null) {
    if (state.value.loading || text.isBlank()) return
    val send = PendingSend(UUID.randomUUID().toString(), botId, text.trim(), System.currentTimeMillis(), call = call)
    lastSentNonce = send.nonce
    action("save:" + send.nonce) { savePending(send); deliver(send) }
}

internal suspend fun AppStore.deliver(send: PendingSend) {
    if (!sends.add(send.nonce)) return
    try {
        if (state.value.entries.any { it.botId == send.botId && it.clientNonce == send.nonce }) return
        // The sent message may sit in older rows this phone holds on disk but not in memory.
        if (withContext(Dispatchers.IO) { requireNotNull(database).hasNonce(send.botId, send.nonce) }) return
        savePending(send)
        val active = channel
        // The mailbox seals to the key the computer's own hello pinned: without one, nothing can wait in the relay.
        val boxKey = state.value.computer.pinnedBoxKey
        if (active?.state?.value is LinkState.ComputerOffline && send.files.isEmpty() && boxKey != null) {
            savePending(send.copy(status = SendStatus.Waiting))
            try { active.enqueue(send, boxKey); ReviewPrompt.promptSent(application, send); return }
            catch (error: IOException) {
                if (error.message != "hostOnline") throw error
                // Relay presence can lag; use the same nonce after the channel becomes ready.
            }
        }
        val connection = ready()
        val total = send.files.sumOf { it.size }
        val ids = uploadFiles(connection, send) { sent ->
            val percent = if (total == 0L) 100 else (sent * 100 / total).toInt()
            mutableState.update { it.copy(uploadProgress = it.uploadProgress + (send.nonce to percent)) }
        }
        val result = connection.call("send", send.body(ids))
        val entry = Entry.decode(result.jsonObject.getValue("entry").jsonObject)
        withContext(Dispatchers.IO) { requireNotNull(database).receive(listOf(entry)) }
        refresh()
        // Only once it arrived, so a resend counts once.
        ReviewPrompt.promptSent(application, send)
        val bot = state.value.bots.firstOrNull { it.id == send.botId }
        if (bot != null && PushPreferences.tasks(application) && application.getSystemService(android.app.NotificationManager::class.java).areNotificationsEnabled()) {
            val watch = withContext(Dispatchers.IO) { feed.start(bot) }
            NotificationDisplay.task(application, local.referenceId, id, watch)
            syncPush(); PushDelivery.schedule(application)
        }
    } catch (error: CancellationException) {
        withContext(NonCancellable) { savePending(send.copy(status = SendStatus.Failed, error = "Sending was interrupted. Retry uses the same message ID.")) }
        throw error
    } catch (error: Exception) {
        savePending(afterFailure(send, state.value.computer.cloud, error))
    } finally {
        sends.remove(send.nonce)
        mutableState.update { it.copy(uploadProgress = it.uploadProgress - send.nonce) }
    }
}

/**
 * Uploads [send]'s files for its `send` (to [taskId]'s thread when given), each cached as sent: their upload ids. Each
 * attempt takes new ids, so a retry never appends to a half-sent file. [progress] hears the bytes of all of them sent so far.
 */
internal suspend fun AppStore.uploadFiles(connection: EncryptedChannel, send: PendingSend, taskId: String? = null,
    progress: (Long) -> Unit = {}): List<String> {
    var completed = 0L
    return send.files.map { file ->
        // A recalled message's file is on the computer already.
        file.upload ?: UUID.randomUUID().toString().also { id ->
            HostFiles(connection).upload(send.botId, id, file, taskId) { offset -> progress(completed + offset) }
            completed += file.size
            withContext(Dispatchers.IO) { attachments.cache(id, file) }
        }
    }
}

/** A send that failed. With no relay holding it, a message waits here until the computer can be reached (`reconcileMailbox`). */
internal fun afterFailure(send: PendingSend, cloud: String?, error: Exception): PendingSend =
    if (cloud == null && error is IOException && error !is HostError) send.copy(status = SendStatus.Held)
    else send.copy(status = SendStatus.Failed, error = error.message ?: "Couldn't send.")

/** Can't reach a computer with no relay: text waits on this phone until it can (iOS `BotStore.holdsOnPhone`). */
internal fun holdsOnPhone(cloud: String?, link: LinkState): Boolean = cloud == null && when (link) {
    LinkState.Connecting -> true
    is LinkState.Failed -> !link.isTerminal
    else -> false
}

/** The computer can't take a message now, but text still goes: its relay holds it, or with no relay this phone does. */
internal val AppState.holdsText get() = actualConnection is LinkState.ComputerOffline || holdsOnPhone(computer.cloud, actualConnection)

/** No relay holds it, so taking it back touches only this phone (iOS `BotStore.cancelQueued`). */
internal fun discardsOnPhone(cloud: String?, status: SendStatus): Boolean = cloud == null || status == SendStatus.Held

internal suspend fun AppStore.savePending(send: PendingSend) {
    withContext(Dispatchers.IO) { requireNotNull(database).save(send) }
    refresh()
}
fun AppStore.respond(entry: Entry, option: String?) = action("permission:" + entry.id) {
    val active = ready()
    active.call("respondPermission", body("entryId" to entry.id, "optionId" to option))
    delay(2_000)
}

fun AppStore.decide(entry: Entry, option: String) = action("decision:" + entry.id) {
    ready().call("respondDecision", body("entryId" to entry.id, "option" to option))
    delay(2_000)
}

/** A queued message goes now: into the running turn when the agent can take it, else as the next turn (the host decides). */
internal fun AppStore.steer(entry: Entry) = command("steer", body("botId" to entry.botId, "entryId" to entry.id), queuedKey(entry))

/** A queued message never goes out: gone at once, back if the computer refuses (its error shows). */
internal fun AppStore.unqueue(entry: Entry) {
    pendingRemovals[entry.id] = entry.rev
    mutableState.update { it.copy(entries = withRemovals(it.entries, pendingRemovals)) }
    command("unqueue", body("botId" to entry.botId, "entryId" to entry.id), "unqueue:" + entry.id, onFailure = {
        pendingRemovals.remove(entry.id)
        contextScope.launch { refresh() }
    })
}

/** [entries] as the screens read them, without the messages taken back: for good once the computer says so (the mirror keeps
 *  its copy, for its rev guard), and those [pending] (with the `rev` each had) until its newer copy says what became of them
 *  (removed, or sent because the agent had taken it first). */
internal fun withRemovals(entries: List<Entry>, pending: Map<String, Long>): List<Entry> =
    entries.filterNot { it.isRemoved || pending[it.id] == it.rev }

/** Carries on with the bot's current conversation instead of the handoff. */
internal fun AppStore.keepConversation(entry: Entry) = command("keepConversation", body("entryId" to entry.id), "handoff:" + entry.id)

/** Continue on a chain paused near its usage limit: the bot gets "Continue" from the user; the notice's update drops the button. */
internal fun AppStore.continueChain(entry: Entry) = command("continueChain", body("entryId" to entry.id), "continue:" + entry.id)

/** Saves the user's version of a handoff that hasn't been sent; whether it did (its error shows). */
internal suspend fun AppStore.editHandoff(entry: Entry, text: String): Boolean = try {
    hostCall("editHandoff", body("entryId" to entry.id, "text" to text), 30_000)
    true
} catch (cancelled: CancellationException) { throw cancelled }
catch (error: Exception) { showError(error); false }
